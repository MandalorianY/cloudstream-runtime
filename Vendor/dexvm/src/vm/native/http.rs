//! Host-owned HTTP capability shared by Java and OkHttp backends.
pub use super::http_cookie::eligible as cookie_eligible;
use super::*;
use crate::permission::{NetworkPermission, Permission};
use std::rc::Rc;
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpProxy {
    pub kind: &'static str,
    pub host: String,
    pub port: u16,
}

/// A request built by the extension, handed to the host HTTP callback.
#[derive(Clone)]
pub struct HttpData {
    pub url: String,
    pub method: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<Vec<u8>>,
    /// Optional guest URLConnection deadlines, still bounded by the host budget.
    pub connect_timeout_ms: Option<u32>,
    pub read_timeout_ms: Option<u32>,
    pub proxy: Option<HttpProxy>,
    pub follow_redirects: Option<bool>,
    pub use_caches: Option<bool>,
    /// Zero shares the default transport. A new epoch retires only this
    /// guest pool's eligibility to reuse earlier connections.
    pub pool_epoch: u32,
    /// Optional transport-only PKCS#8 key followed by a leaf-first DER chain.
    /// Never serialize as HTTP content, probe captures or diagnostics.
    pub client_identity: Vec<Vec<u8>>,
}

impl std::fmt::Debug for HttpData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HttpData")
            .field("header_count", &self.headers.len())
            .field("body_len", &self.body.as_ref().map(Vec::len))
            .field("mutual_tls", &!self.client_identity.is_empty())
            .finish_non_exhaustive()
    }
}

/// A transport failure never occupies the HTTP status space.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransportFailure {
    Cancelled,
    Deadline,
    InvalidReply,
    Dropped,
    Unavailable,
    Limit,
    Network,
}

impl TransportFailure {
    pub fn message(self) -> &'static str {
        match self {
            Self::Cancelled => "runtime cancelled",
            Self::Deadline => "transport deadline exceeded",
            Self::InvalidReply => "unexpected host reply type",
            Self::Dropped => "host dropped completion",
            Self::Unavailable => "HTTP unavailable",
            Self::Limit => "HTTP request limit",
            Self::Network => "network failure",
        }
    }

    pub(crate) fn exception(self, vm: &mut Vm) -> NatErr {
        use crate::vm::execution::Fault;
        let fault = match self {
            Self::Cancelled => Fault::Cancelled,
            Self::Deadline => Fault::Timeout,
            Self::Unavailable => Fault::HttpUnavailable,
            Self::Limit => Fault::Limit,
            Self::Network => Fault::Network,
            Self::InvalidReply | Self::Dropped => Fault::Host,
        };
        let error = NatErr::Throw(vm.err_ioe(self.message()));
        vm.host_exception(error, fault)
    }
}

pub type HttpResult = Result<HttpResp, TransportFailure>;

/// The host HTTP callback output; becomes an `okhttp3.Response` object.
#[derive(Debug, Clone)]
pub struct HttpResp {
    /// Bytes delivered before an interrupted media transfer. Never a complete body.
    pub media_prefix: Option<Vec<u8>>,
    pub redirect: Option<RedirectRequest>,
    pub code: i32,
    pub message: String,
    pub headers: Vec<(String, String)>,
    /// Raw response payload; text bodies arrive as UTF-8 bytes.
    pub body: Option<Vec<u8>>,
}

pub const RESPONSE_MEMORY_PRESSURE: &str =
    "runtime memory budget exceeded while receiving HTTP response";

fn await_reply_budget(vm: &mut Vm, bytes: usize) -> Result<(), NatErr> {
    let permits = |vm: &Vm| {
        vm.execution
            .permits_exact_allocation(bytes.saturating_mul(2))
    };
    if crate::vm::scheduler::active(vm) {
        // Allow sibling jobs to free space before materializing the guest body.
        for _ in 0..8 {
            if permits(vm) {
                return Ok(());
            }
            crate::vm::scheduler::sleep(
                vm,
                std::time::Instant::now() + std::time::Duration::from_millis(10),
            )?;
            vm.execution.check_cancellation().map_err(nat_fatal)?;
            check_coroutine_deadline(vm)?;
        }
    }
    if permits(vm) {
        Ok(())
    } else {
        vm.execution.denied_http_bodies += 1;
        Err(ioe(vm, RESPONSE_MEMORY_PRESSURE))
    }
}

/// A connection and its open streams share the same immutable response bytes.
pub struct ConnectionResponse {
    pub(crate) metadata: HttpResp,
    pub(crate) body: Rc<Vec<u8>>,
}

#[derive(Clone, Debug)]
pub struct RedirectRequest {
    pub url: String,
    pub method: String,
    pub header_names: Vec<String>,
}

/// Preserve wire order. Each API chooses first, last or all matching values.
pub(crate) fn header_values<'a, 'b>(
    headers: &'a [(String, String)],
    name: &'b str,
) -> impl DoubleEndedIterator<Item = &'a str> + 'b
where
    'a: 'b,
{
    headers
        .iter()
        .filter(move |(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.as_str())
}

pub(crate) fn replace_header(
    headers: &mut Vec<(String, String)>,
    name: String,
    value: Option<String>,
) {
    headers.retain(|(key, _)| !key.eq_ignore_ascii_case(&name));
    if let Some(value) = value {
        headers.push((name, value));
    }
}

pub(crate) fn grouped_headers(headers: &[(String, String)]) -> Vec<(String, Vec<String>)> {
    let mut groups: Vec<(String, Vec<String>)> = Vec::new();
    for (name, value) in headers {
        match groups
            .iter_mut()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
        {
            Some((_, values)) => values.push(value.clone()),
            None => groups.push((name.clone(), vec![value.clone()])),
        }
    }
    groups
}

impl HttpResp {
    pub fn ok(body: impl Into<String>) -> Self {
        HttpResp {
            media_prefix: None,
            redirect: None,
            code: 200,
            message: "OK".into(),
            headers: Vec::new(),
            body: Some(body.into().into_bytes()),
        }
    }
    pub fn ok_bytes(bytes: Vec<u8>) -> Self {
        HttpResp {
            media_prefix: None,
            redirect: None,
            code: 200,
            message: "OK".into(),
            headers: Vec::new(),
            body: Some(bytes),
        }
    }
    pub fn header(&self, name: &str) -> Option<&str> {
        header_values(&self.headers, name).next_back()
    }
}

/// Adapter requests use the same permission gate, scheduler and deadlines as Java HTTP.
pub fn checked_request(vm: &mut Vm, request: HttpData) -> Result<HttpResp, NatErr> {
    check_network_url(vm, &request.url)?;
    execute_http(vm, request)
}

/// Bound every HTTP backend by both the host and the enclosing Kotlin scope.
/// A scope timeout is catchable by the provider; host cancellation remains fatal.
pub(crate) fn execute_http(vm: &mut Vm, mut request: HttpData) -> Result<HttpResp, NatErr> {
    vm.execution.check().map_err(nat_fatal)?;
    check_coroutine_deadline(vm)?;
    if !request.client_identity.is_empty()
        && (request.proxy.is_some()
            || !origin(&request.url).is_some_and(|origin| origin.scheme == "https"))
    {
        return Err(ioe(vm, "client authentication requires direct HTTPS"));
    }
    if let Some(proxy) = &request.proxy {
        let host = if proxy.host.contains(':') {
            format!("[{}]", proxy.host)
        } else {
            proxy.host.clone()
        };
        check_native_permission(
            vm,
            &Permission::Network(NetworkPermission::Connect(format!("{host}:{}", proxy.port))),
        )?;
    }
    let remaining = [vm.execution.deadline, vm.execution.coroutine_deadline]
        .into_iter()
        .flatten()
        .map(|deadline| {
            deadline
                .saturating_duration_since(std::time::Instant::now())
                .as_millis()
        })
        .min()
        .map(|millis| millis.clamp(1, u32::MAX as u128) as u32);
    if let Some(remaining) = remaining {
        request.connect_timeout_ms = Some(
            request
                .connect_timeout_ms
                .filter(|value| *value > 0)
                .map_or(remaining, |value| value.min(remaining)),
        );
        request.read_timeout_ms = Some(
            request
                .read_timeout_ms
                .filter(|value| *value > 0)
                .map_or(remaining, |value| value.min(remaining)),
        );
    }
    if let Some(origin) = origin(&request.url) {
        let (agent, cookie) = vm
            .host_headers
            .as_ref()
            .map(|resolve| resolve(&origin.host))
            .unwrap_or_default();
        apply_identity(
            &mut request.headers,
            agent.as_deref().or(vm.user_agent.as_deref()),
            cookie.as_deref(),
        );
    }
    let callback = vm.http.clone().ok_or_else(|| {
        let error = uoe(vm, "HTTP transport unavailable");
        vm.host_exception(error, crate::vm::execution::Fault::HttpUnavailable)
    })?;
    let diagnostic_host = vm.http_diagnostics.as_ref().and_then(|events| {
        if events.len() >= 32 {
            return None;
        }
        let (_, authority) = request.url.split_once("://")?;
        let host = authority
            .split(['/', '?', '#'])
            .next()?
            .rsplit('@')
            .next()?;
        Some(host.chars().take(120).collect::<String>())
    });
    let response = if crate::vm::scheduler::active(vm) {
        crate::vm::scheduler::http(vm, request)?
    } else {
        callback(&request).map_err(|error| error.exception(vm))?
    };
    vm.execution.check().map_err(nat_fatal)?;
    check_coroutine_deadline(vm)?;
    if let Some(body) = &response.body {
        if vm.execution.memory_pressure.is_some() || vm.execution.exact_memory_pressure.is_some() {
            await_reply_budget(vm, body.len())?;
        }
    }
    vm.execution.check().map_err(nat_fatal)?;
    check_coroutine_deadline(vm)?;
    if let Some(events) = &mut vm.http_diagnostics {
        record_http(events, diagnostic_host, &response);
    }
    Ok(response)
}

// Multi-host providers can finish the initial 32-request trace before the
// final extractors return. Retain status only for the rest of the host budget.
fn record_http(events: &mut Vec<String>, host: Option<String>, response: &HttpResp) {
    if events.len() < 32 {
        if let Some(host) = host {
            let has_cookie = response.header("Set-Cookie").is_some();
            events.push(format!(
                "HTTP {} {host} (Set-Cookie: {has_cookie})",
                response.code
            ));
            return;
        }
    }
    if events.len() < 256 {
        events.push(format!("HTTP {} (status only)", response.code));
    }
}

#[test]
fn late_extractor_status_is_retained_without_host_or_cookie_details() {
    let mut events = vec![String::new(); 32];
    let mut response = HttpResp::ok("");
    response.code = 502;
    for _ in 0..300 {
        record_http(&mut events, Some("private.invalid".into()), &response);
    }
    assert_eq!(events.len(), 256);
    assert!(events[32..]
        .iter()
        .all(|entry| entry == "HTTP 502 (status only)"));
}

fn check_coroutine_deadline(vm: &mut Vm) -> Result<(), NatErr> {
    if vm
        .execution
        .coroutine_deadline
        .is_some_and(|deadline| std::time::Instant::now() >= deadline)
    {
        return Err(guest_exception(
            vm,
            "Lkotlinx/coroutines/TimeoutCancellationException;",
            "coroutine timeout",
        ));
    }
    Ok(())
}

pub(crate) fn check_network_url(vm: &mut Vm, url: &str) -> Result<(), NatErr> {
    let origin =
        origin(url).ok_or_else(|| nat_fatal(JvmError::Resolution("invalid network URL".into())))?;
    let target = if origin.host.contains(':') {
        format!("[{}]:{}", origin.host, origin.port)
    } else {
        format!("{}:{}", origin.host, origin.port)
    };
    check_native_permission(vm, &Permission::Network(NetworkPermission::Connect(target)))
}

pub(crate) type HttpCall = Rc<dyn Fn(&HttpData) -> HttpResult>;

/// Per-host header resolver: given the lowercase request host, returns an
/// optional User-Agent and Cookie header value (see
/// [`Context::set_host_headers`](crate::Context::set_host_headers)).
pub(crate) type HostHeaderFn = Rc<dyn Fn(&str) -> (Option<String>, Option<String>)>;

pub(crate) fn _http_client(vm: &mut Vm) -> Option<HttpCall> {
    vm.http.clone()
}

#[test]
fn projected_http_memory_rejection_preserves_other_requests() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    vm.execution.memory_pressure = Some(Rc::new(|reserved| reserved > 1024));
    vm.http = Some(Rc::new(|request| {
        if request.url.ends_with("/large") {
            Ok(HttpResp::ok(&"a".repeat(1024)))
        } else {
            Ok(HttpResp::ok("small response"))
        }
    }));
    let request = |path| HttpData {
        url: format!("https://fixture.invalid/{path}"),
        method: "GET".into(),
        headers: vec![],
        body: None,
        connect_timeout_ms: None,
        read_timeout_ms: None,
        proxy: None,
        follow_redirects: None,
        use_caches: None,
        pool_epoch: 0,
        client_identity: Vec::new(),
    };
    assert!(matches!(
        execute_http(&mut vm, request("large")),
        Err(NatErr::Throw(_))
    ));
    let reply = execute_http(&mut vm, request("small")).unwrap();
    assert_eq!(reply.body.as_deref(), Some(b"small response".as_slice()));
}

#[test]
fn binary_body_can_wait_for_a_sibling_to_free_memory() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let attempts = Rc::new(std::cell::Cell::new(0));
    let observed = attempts.clone();
    vm.execution.exact_memory_pressure = Some(Rc::new(move |bytes| {
        assert_eq!(bytes, 1024);
        let count = observed.get();
        observed.set(count + 1);
        count == 0
    }));
    let transport = std::sync::Arc::new(|_: &HttpData| Ok(HttpResp::ok("")));
    crate::vm::scheduler::run(
        &mut vm,
        transport,
        || {},
        |vm| {
            await_reply_budget(vm, 512).unwrap();
            Ok(JValue::Null)
        },
    )
    .unwrap();
    assert_eq!(attempts.get(), 2);
}

#[derive(Debug, PartialEq, Eq)]
pub struct Origin {
    pub scheme: String,
    pub host: String,
    pub port: u16,
}

/// Compare origins without reconstructing the path, query or signed request.
pub fn origin(url: &str) -> Option<Origin> {
    let (scheme, rest) = url.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    let default = match scheme.as_str() {
        "https" | "wss" => 443,
        "http" | "ws" => 80,
        _ => return None,
    };
    let authority = rest.split(['/', '?', '#']).next()?;
    if authority.contains(['@', '\\', '%'])
        || authority
            .chars()
            .any(|c| c.is_control() || c.is_whitespace())
    {
        return None;
    }
    let (host, port) = if let Some(rest) = authority.strip_prefix('[') {
        let (ip, suffix) = rest.split_once(']')?;
        (
            ip.parse::<std::net::Ipv6Addr>().ok()?.to_string(),
            if suffix.is_empty() {
                None
            } else {
                Some(suffix.strip_prefix(':')?)
            },
        )
    } else {
        let (name, port) = authority
            .split_once(':')
            .map_or((authority, None), |(n, p)| (n, Some(p)));
        if name.is_empty() || name.contains(['[', ']']) {
            return None;
        }
        (name.to_ascii_lowercase(), port)
    };
    let port = match port {
        None => default,
        Some(p) if p.bytes().all(|c| c.is_ascii_digit()) => p.parse().ok()?,
        _ => return None,
    };
    (port != 0).then_some(Origin { scheme, host, port })
}
pub fn forward_credentials(from: &str, to: &str) -> bool {
    origin(from)
        .is_some_and(|a| matches!(a.scheme.as_str(), "http" | "https") && Some(a) == origin(to))
}
pub fn sync_cookies(active: bool, explicit: bool) -> bool {
    active && !explicit
}

pub fn apply_identity(
    headers: &mut Vec<(String, String)>,
    agent: Option<&str>,
    cookie: Option<&str>,
) {
    for (name, value) in [("User-Agent", agent), ("Cookie", cookie)] {
        if let Some(value) = value.filter(|s| !s.is_empty() && !s.chars().any(char::is_control)) {
            if !headers
                .iter()
                .any(|(key, _)| key.eq_ignore_ascii_case(name))
            {
                headers.push((name.into(), value.into()));
            }
        }
    }
}

/// Host transports return raw bytes. Only guest text access consumes the charset.
pub fn decode_text(bytes: Vec<u8>, declared: &str) -> String {
    let (name, skip) = if bytes.starts_with(&[239, 187, 191]) {
        ("UTF-8", 3)
    } else if bytes.starts_with(&[255, 254]) || bytes.starts_with(&[254, 255]) {
        ("UTF-16", 0)
    } else {
        (declared, 0)
    };
    let canonical = super::java::http_charset(name);
    let name = canonical.as_deref().unwrap_or("UTF-8");
    if name == "UTF-8" && skip == 0 {
        return String::from_utf8(bytes)
            .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned());
    }
    super::java::form_text(&bytes[skip..], name)
}
