//! Host shims for the OkHttp network stack used by extensions.
//! Requests use the injected host HTTP callback; clients and builders retain
//! interceptor lists and redirect policy across client copies.

pub(crate) const HEADERS: &str = "Lokhttp3/Headers;";
pub(crate) const RESPONSE: &str = "Lokhttp3/Response;";
pub(crate) const REQUEST: &str = "Lokhttp3/Request;";
pub(crate) const HTTP_URL: &str = "Lokhttp3/HttpUrl;";

use log::{debug, warn};

use super::http_cookie::{self as cookie, http_url_parts};
use super::java::{form_decode, form_encode};
use super::*;
use crate::vm::object::{OkHttpConfig, ResponseContent};

mod multipart;
mod websocket;
pub(crate) use multipart::multipart_form_type;
pub(crate) use multipart::TABLE as MULTIPART_TABLE;

// ---------------------------------------------------------------------------

// Bridge entry: executes the request through the registered HTTP callback
// and builds an `okhttp3.Response` object for the extension to parse.
// ---------------------------------------------------------------------------
// okhttp3: Request / Request$Builder / Headers / Cookie / Response
// ---------------------------------------------------------------------------

pub(crate) fn request_builder_init(vm: &mut Vm, _args: &[JValue]) -> R {
    alloc(
        vm,
        "Lokhttp3/Request$Builder;",
        Native::RequestBuilder {
            url: String::new(),
            method: "GET".into(),
            headers: Vec::new(),
            body: None,
        },
    )
}

pub(crate) fn request_builder_url(vm: &mut Vm, args: &[JValue]) -> R {
    let s = match jstr(vm, args[1]) {
        Ok(s) => s,
        Err(_) => return Err(npe(vm)),
    };
    let s = s.trim();
    let s = if s
        .get(..3)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("ws:"))
    {
        format!("http:{}", &s[3..])
    } else if s
        .get(..4)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("wss:"))
    {
        format!("https:{}", &s[4..])
    } else {
        s.to_owned()
    };
    if !valid_http_url(&s) {
        return Err(iae(vm, "invalid HTTP URL"));
    }
    require_payload!(mut vm, args[0] => Native::RequestBuilder { url, .. });
    *url = okhttp_url_encode(&s);
    Ok(args[0])
}

fn set_request_method(vm: &mut Vm, receiver: JValue, name: String, content: Option<JValue>) -> R {
    require_payload!(mut vm, receiver => Native::RequestBuilder { method, body, .. });
    *method = name;
    *body = content;
    Ok(receiver)
}

pub(crate) fn request_builder_method(vm: &mut Vm, args: &[JValue]) -> R {
    let name = jstr(vm, args[1])?;
    let content = (!name.eq_ignore_ascii_case("GET")).then(|| args[2]);
    set_request_method(vm, args[0], name.to_uppercase(), content)
}

enum HeaderEdit {
    Append,
    Replace,
    Remove,
}

fn edit_headers(
    vm: &mut Vm,
    args: &[JValue],
    edit: HeaderEdit,
    select: impl FnOnce(&mut Native) -> Option<&mut Vec<(String, String)>>,
) -> R {
    let name = jstr(vm, args[1])?;
    let value = match edit {
        HeaderEdit::Remove => None,
        _ => Some(jstr(vm, args[2])?),
    };
    let Some(headers) = payload_mut(vm, args[0]).and_then(select) else {
        return Err(npe(vm));
    };
    match (edit, value) {
        (HeaderEdit::Append, Some(value)) => headers.push((name, value)),
        (_, value) => http::replace_header(headers, name, value),
    }
    Ok(args[0])
}

fn request_fields(native: &mut Native) -> Option<&mut Vec<(String, String)>> {
    match native {
        Native::RequestBuilder { headers, .. } => Some(headers),
        _ => None,
    }
}

fn response_fields(native: &mut Native) -> Option<&mut Vec<(String, String)>> {
    match native {
        Native::ResponseBuilder { headers, .. } => Some(headers),
        _ => None,
    }
}

fn header_fields(native: &mut Native) -> Option<&mut Vec<(String, String)>> {
    match native {
        Native::Headers(headers) => Some(headers),
        _ => None,
    }
}

// OkHttp returns the last matching value, not the first.
fn last_header(headers: &[(String, String)], name: &str) -> Option<String> {
    http::header_values(headers, name)
        .next_back()
        .map(str::to_owned)
}

pub(crate) fn request_builder_header(vm: &mut Vm, args: &[JValue]) -> R {
    edit_headers(vm, args, HeaderEdit::Replace, request_fields)
}

pub(crate) fn request_builder_add_header(vm: &mut Vm, args: &[JValue]) -> R {
    edit_headers(vm, args, HeaderEdit::Append, request_fields)
}

/// `Request$Builder.headers(Headers)` — copy all headers from the Headers
/// object into the builder.
pub(crate) fn request_builder_headers(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[1] => Native::Headers(src));
    let src = src.clone();
    require_payload!(mut vm, args[0] => Native::RequestBuilder { headers, .. });
    headers.extend(src);
    Ok(args[0])
}

/// `Request$Builder.cacheControl(CacheControl)` — materializes the
/// `Cache-Control` header the interceptor chain sees on the final request.
pub(crate) fn request_builder_cache_control(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[1] => Native::CacheControl { max_age, no_cache, .. });
    let mut hdr = String::new();
    if *no_cache {
        hdr.push_str("no-cache");
    }
    if *max_age >= 0 {
        if !hdr.is_empty() {
            hdr.push_str(", ");
        }
        hdr.push_str(&format!("max-age={max_age}"));
    }
    require_payload!(mut vm, args[0] => Native::RequestBuilder { headers, .. });
    if !hdr.is_empty() {
        headers.push(("Cache-Control".to_string(), hdr));
    }
    Ok(args[0])
}

pub(crate) fn request_builder_build(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::RequestBuilder { url, method, headers, body });
    if url.is_empty() {
        return Err(NatErr::Throw(vm.err_ise("url == null")));
    }
    let copy = Native::Request {
        url: url.clone(),
        method: method.clone(),
        headers: headers.clone(),
        body: *body,
    };
    alloc(vm, REQUEST, copy)
}

pub(crate) fn request_url(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Request { url, .. });
    alloc(vm, HTTP_URL, Native::HttpUrl(url.clone()))
}

pub(crate) fn request_method(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Request { method, .. });
    let m = method.clone();
    Ok(vm.alloc_string(&m))
}

pub(crate) fn request_header(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(n) = jstr(vm, args[1]).ok() else {
        return Err(npe(vm));
    };
    require_payload!(vm, args[0] => Native::Request { headers, .. });
    let v = last_header(headers, &n).map(|value| vm.alloc_owned_string(value));
    Ok(v.unwrap_or(JValue::Null))
}

pub(crate) fn request_new_builder(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Request { url, method, headers, body });
    let copy = Native::RequestBuilder {
        url: url.clone(),
        method: method.clone(),
        headers: headers.clone(),
        body: *body,
    };
    alloc(vm, "Lokhttp3/Request$Builder;", copy)
}

pub(crate) fn headers_builder_init(vm: &mut Vm, _args: &[JValue]) -> R {
    alloc(vm, "Lokhttp3/Headers$Builder;", Native::Headers(Vec::new()))
}

pub(crate) fn headers_builder_add(vm: &mut Vm, args: &[JValue]) -> R {
    edit_headers(vm, args, HeaderEdit::Append, header_fields)
}

pub(crate) fn headers_builder_set(vm: &mut Vm, args: &[JValue]) -> R {
    edit_headers(vm, args, HeaderEdit::Replace, header_fields)
}

pub(crate) fn headers_builder_build(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Headers(headers));
    alloc(vm, HEADERS, Native::Headers(headers.clone()))
}

pub(crate) fn headers_new_builder(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Headers(headers));
    alloc(
        vm,
        "Lokhttp3/Headers$Builder;",
        Native::Headers(headers.clone()),
    )
}

pub(crate) fn headers_size(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Headers(headers));
    Ok(JValue::Int(headers.len() as i32))
}

pub(crate) fn headers_get(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(n) = jstr(vm, args[1]).ok() else {
        return Ok(JValue::Null);
    };
    let Some(Native::Headers(headers)) = payload(vm, args[0]) else {
        return Ok(JValue::Null);
    };
    let v = last_header(headers, &n).map(|value| vm.alloc_owned_string(value));
    Ok(v.unwrap_or(JValue::Null))
}

fn matching_values(headers: &[(String, String)], name: &str) -> Vec<String> {
    http::header_values(headers, name)
        .map(str::to_owned)
        .collect()
}

fn string_list(vm: &mut Vm, values: Vec<String>) -> R {
    let items = values
        .into_iter()
        .map(|value| vm.alloc_owned_string(value))
        .collect();
    list_alloc(vm, items)
}

pub(crate) fn headers_values(vm: &mut Vm, args: &[JValue]) -> R {
    let name = jstr(vm, args[1])?;
    require_payload!(vm, args[0] => Native::Headers(headers));
    let values = matching_values(headers, &name);
    string_list(vm, values)
}

pub(crate) fn headers_to_string(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Headers(headers));
    let s = headers
        .iter()
        .map(|(k, v)| format!("{k}: {v}"))
        .collect::<Vec<_>>()
        .join("\n");
    Ok(vm.alloc_string(&s))
}

pub(crate) fn cookie_companion_parse(vm: &mut Vm, args: &[JValue]) -> R {
    let raw = jstr(vm, args[2])?;
    require_payload!(vm, args[1] => Native::HttpUrl(url));
    match cookie::parse(url, &raw, now_millis()) {
        Some(cookie) => alloc(vm, "Lokhttp3/Cookie;", cookie),
        None => Ok(JValue::Null),
    }
}

fn cookie_parse_all(vm: &mut Vm, args: &[JValue]) -> R {
    let [.., url, headers] = args else {
        return Err(npe(vm));
    };
    require_payload!(vm, *url => Native::HttpUrl(url));
    require_payload!(vm, *headers => Native::Headers(headers));
    let now = now_millis();
    let parsed: Vec<_> = headers
        .iter()
        .filter(|(name, _)| name.eq_ignore_ascii_case("set-cookie"))
        .filter_map(|(_, header)| cookie::parse(url, header, now))
        .collect();
    let mut cookies = Vec::with_capacity(parsed.len());
    for cookie in parsed {
        cookies.push(alloc(vm, "Lokhttp3/Cookie;", cookie)?);
    }
    list_alloc(vm, cookies)
}

fn cookie_domain(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Cookie { scope: Some(scope), .. });
    let domain = scope
        .declared_domain
        .as_ref()
        .unwrap_or(&scope.host)
        .clone();
    Ok(vm.alloc_string(&domain))
}

fn http_url_default_port(vm: &mut Vm, args: &[JValue]) -> R {
    let scheme = jstr(vm, args[args.len() - 1])?;
    Ok(JValue::Int(match scheme.as_str() {
        "http" => 80,
        "https" => 443,
        _ => -1,
    }))
}

pub(crate) fn cookie_parse_static(vm: &mut Vm, args: &[JValue]) -> R {
    cookie_companion_parse(vm, &[JValue::Null, args[0], args[1]])
}

pub(crate) fn response_code(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Response { code, .. });
    Ok(JValue::Int(*code))
}

pub(crate) fn response_message(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Response { message, .. });
    let m = message.clone();
    Ok(vm.alloc_string(&m))
}

pub(crate) fn response_is_successful(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Response { code, .. });
    Ok(JValue::Int(i32::from((200..300).contains(code))))
}

pub(crate) fn response_header(vm: &mut Vm, args: &[JValue]) -> R {
    let fallback = args.get(2).copied().unwrap_or(JValue::Null);
    let Some(name) = peek_str(vm, args[1]) else {
        return Ok(fallback);
    };
    let Some(Native::Response { headers, .. }) = payload(vm, args[0]) else {
        return Ok(fallback);
    };
    Ok(last_header(headers, name).map_or(fallback, |value| vm.alloc_owned_string(value)))
}

pub(crate) fn response_body(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Response { body, .. });
    let body = body
        .clone()
        .unwrap_or_else(|| ResponseContent::from(Vec::new()));
    alloc(vm, "Lokhttp3/ResponseBody;", Native::RespBody(body))
}

pub(crate) fn response_body_bytes_stream(vm: &mut Vm, args: &[JValue]) -> R {
    if let Some(Native::RespBody(body)) = payload(vm, args[0]) {
        if let Some(bytes) = body.take_prefix() {
            return alloc(
                vm,
                "Ljava/io/InputStream;",
                Native::InterruptedStream { bytes, pos: 0 },
            );
        }
    }
    let bytes = resp_body_bytes(vm, args[0])?;
    byte_input(vm, bytes)
}

pub(crate) fn response_body_bytes_arr(vm: &mut Vm, args: &[JValue]) -> R {
    let bytes = match payload(vm, args[0]) {
        Some(Native::RespBody(body)) => body
            .take_bytes()
            .ok_or_else(|| ioe(vm, "closed response body"))?,
        _ => resp_body_bytes(vm, args[0])?,
    };
    alloc_arr(vm, "B", bytes.len(), move || {
        let bytes = std::rc::Rc::unwrap_or_clone(bytes);
        ArrayData::Byte(bytes.into_iter().map(|byte| byte as i8).collect())
    })
}

pub(crate) fn resp_body_bytes(vm: &mut Vm, v: JValue) -> Result<std::rc::Rc<Vec<u8>>, NatErr> {
    match payload(vm, v) {
        Some(Native::RespBody(b)) => b.bytes().ok_or_else(|| ioe(vm, "closed response body")),
        Some(Native::Str(s)) => Ok(s.as_bytes().to_vec().into()),
        _ => Err(npe(vm)),
    }
}

pub(crate) fn response_request(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Response { request, .. });
    Ok(*request)
}

pub(crate) fn response_close(vm: &mut Vm, args: &[JValue]) -> R {
    match args.first().and_then(|&arg| payload(vm, arg)) {
        Some(
            Native::Response {
                body: Some(body), ..
            }
            | Native::RespBody(body),
        ) => {
            body.take_bytes();
        }
        _ => {}
    }
    Ok(JValue::Null)
}

pub(crate) fn response_body_len(vm: &mut Vm, args: &[JValue]) -> R {
    let len = match payload(vm, args[0]) {
        Some(Native::RespBody(b)) => b.content_length(),
        Some(Native::Str(s)) => s.len(),
        _ => return Err(npe(vm)),
    };
    Ok(JValue::Long(if len == usize::MAX {
        -1
    } else {
        len as i64
    }))
}

pub(crate) fn response_body_string(vm: &mut Vm, args: &[JValue]) -> R {
    let s = match payload(vm, args[0]) {
        Some(Native::RespBody(body)) => {
            let charset = declared_charset(body.media_type().unwrap_or("")).unwrap_or("UTF-8");
            let Some(bytes) = body.take_bytes() else {
                return Err(ioe(vm, "closed response body"));
            };
            super::http::decode_text(std::rc::Rc::unwrap_or_clone(bytes), charset)
        }
        _ => match jstr(vm, args[0]) {
            Ok(s) => s,
            Err(_) => return Err(npe(vm)),
        },
    };
    Ok(vm.alloc_text(s.into()))
}

pub(crate) fn http_url_host(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::HttpUrl(url));
    let url = url.clone();
    let host = url
        .split("://")
        .nth(1)
        .and_then(|r| r.split(['/', '?']).next())
        .unwrap_or("");
    let h = host.to_string();
    Ok(vm.alloc_string(&h))
}

pub(crate) fn http_url_scheme(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::HttpUrl(url));
    let url = url.clone();
    let scheme = url.split("://").next().unwrap_or("");
    let s = scheme.to_string();
    Ok(vm.alloc_string(&s))
}

fn protocol_string(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Enum { ordinal, .. });
    let names = [
        "http/1.0",
        "http/1.1",
        "spdy/3.1",
        "h2",
        "h2_prior_knowledge",
        "quic",
    ];
    let Some(name) = names.get(*ordinal as usize) else {
        return Err(iae(vm, "invalid protocol"));
    };
    Ok(vm.alloc_string(name))
}

fn url_userinfo(vm: &mut Vm, receiver: JValue, password: bool) -> R {
    require_payload!(vm, receiver => Native::HttpUrl(url));
    let authority = url
        .split_once("://")
        .map_or("", |(_, s)| s.split(['/', '?', '#']).next().unwrap_or(""));
    let info = authority.rsplit_once('@').map_or("", |(s, _)| s);
    let (user, pass) = info.split_once(':').unwrap_or((info, ""));
    // Plus is literal in userinfo, unlike form-encoded query parameters.
    let bytes = form_decode(&(if password { pass } else { user }).replace('+', "%2B"));
    Ok(vm.alloc_string(&String::from_utf8_lossy(&bytes)))
}

fn url_query_at(vm: &mut Vm, args: &[JValue], value: bool) -> R {
    require_payload!(vm, args[0] => Native::HttpUrl(url));
    let query = url
        .split('#')
        .next()
        .and_then(|s| s.split_once('?'))
        .map(|(_, q)| q);
    if args.len() == 1 {
        return Ok(JValue::Int(
            query.map_or(0, |q| q.split('&').count() as i32),
        ));
    }
    let i = args[1].as_int();
    let Some(field) = query.and_then(|s| s.split('&').nth(i as usize)) else {
        return Err(ioobe(vm, i));
    };
    let raw = match (field.split_once('='), value) {
        (Some((_, v)), true) => v,
        (Some((k, _)), false) => k,
        (None, false) => field,
        (None, true) => return Ok(JValue::Null),
    };
    let decoded = form_decode(raw);
    Ok(vm.alloc_string(&String::from_utf8_lossy(&decoded)))
}

pub(crate) fn http_url_query_parameter(vm: &mut Vm, args: &[JValue]) -> R {
    let url = match payload(vm, args[0]) {
        Some(Native::HttpUrl(url)) => url.clone(),
        _ => return Ok(JValue::Null),
    };
    let Some(name) = jstr(vm, args[1]).ok() else {
        return Ok(JValue::Null);
    };
    let query = url.split('?').nth(1).unwrap_or("");
    let mut out = None;
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            if k == name.as_str() {
                out = Some(v.to_string());
                break;
            }
        }
    }
    Ok(out.map(|s| vm.alloc_string(&s)).unwrap_or(JValue::Null))
}

pub(crate) fn http_url_path_segments(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::HttpUrl(url));
    let path = url
        .split("://")
        .nth(1)
        .and_then(|s| s.split(['?', '#']).next())
        .unwrap_or("");
    let path_owned = path.to_string();
    // The authority (host[:port]) precedes the first '/'; path segments
    // start after it.
    let segments = match path_owned.split_once('/') {
        Some((_, rest)) => rest
            .split('/')
            .filter(|s| !s.is_empty())
            .map(|s| vm.alloc_string(s))
            .collect::<Vec<_>>(),
        None => Vec::new(),
    };
    list_alloc(vm, segments)
}

pub(crate) fn http_url_to_string(vm: &mut Vm, args: &[JValue]) -> R {
    let s = require_payload!(vm, args[0] => Native::HttpUrl(url) => url.clone());
    Ok(vm.alloc_string(&s))
}

fn http_url_encoded_path_value(url: &str) -> &str {
    let after_authority = url.find("://").map(|index| index + 3).unwrap_or_default();
    let path_start = url[after_authority..]
        .find('/')
        .map(|index| after_authority + index);
    let suffix_start = url[after_authority..]
        .find(['?', '#'])
        .map(|index| after_authority + index)
        .unwrap_or(url.len());
    path_start
        .filter(|start| *start < suffix_start)
        .map(|start| &url[start..suffix_start])
        .unwrap_or("/")
}

pub(crate) fn http_url_encoded_path(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::HttpUrl(url));
    let path = http_url_encoded_path_value(url).to_string();
    Ok(new_str(vm, &path))
}

pub(crate) fn http_url_fragment(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::HttpUrl(url));
    let fragment = url
        .split_once('#')
        .map(|(_, fragment)| fragment.to_string());
    Ok(fragment
        .map(|fragment| new_str(vm, &fragment))
        .unwrap_or(JValue::Null))
}

pub(crate) fn http_url_port(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::HttpUrl(url));
    let scheme = url.split("://").next().unwrap_or_default();
    let authority = url
        .split("://")
        .nth(1)
        .unwrap_or_default()
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default();
    let port = authority
        .rsplit_once(':')
        .and_then(|(_, port)| port.parse::<i32>().ok())
        .unwrap_or(if scheme.eq_ignore_ascii_case("https") {
            443
        } else {
            80
        });
    Ok(JValue::Int(port))
}

// ---------------------------------------------------------------------------
// OkHttpClient / FormBody / HttpUrl / builder shims
// ---------------------------------------------------------------------------

pub(crate) fn okhttp_client_new_builder(vm: &mut Vm, args: &[JValue]) -> R {
    let config = match args.first().and_then(|client| payload(vm, *client)) {
        Some(Native::OkHttpClient(config)) => config.clone(),
        _ => OkHttpConfig::default(),
    };
    alloc(
        vm,
        "Lokhttp3/OkHttpClient$Builder;",
        Native::OkHttpBuilder(config),
    )
}

fn okhttp_client_init(vm: &mut Vm, args: &[JValue]) -> R {
    let JValue::Obj(id) = args[0] else {
        return Err(npe(vm));
    };
    vm.arena.objects[id as usize].native = Some(Native::OkHttpClient(OkHttpConfig::default()));
    Ok(JValue::Null)
}

fn okhttp_builder_init(vm: &mut Vm, args: &[JValue]) -> R {
    let JValue::Obj(id) = args[0] else {
        return Err(npe(vm));
    };
    vm.arena.objects[id as usize].native = Some(Native::OkHttpBuilder(OkHttpConfig::default()));
    Ok(JValue::Null)
}

pub(crate) fn okhttp_builder_follow_redirects(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::OkHttpBuilder(config));
    config.follow_redirects = matches!(args[1], JValue::Int(value) if value != 0);
    Ok(args[0])
}

fn call_proxy(vm: &Vm, call: JValue) -> JValue {
    if let Some(Native::Call { client, .. }) = payload(vm, call) {
        if let Some(Native::OkHttpClient(config)) = payload(vm, *client) {
            return proxy::value(config.proxy);
        }
    }
    JValue::Null
}

fn call_follow_redirects(vm: &Vm, call: JValue) -> bool {
    let Some(Native::Call { client, .. }) = payload(vm, call) else {
        return true;
    };
    match payload(vm, *client) {
        Some(Native::OkHttpClient(config)) => config.follow_redirects,
        _ => true,
    }
}

/// Ignores the interceptor and proceeds: used by the default-client stubs
/// and the compression library shims.
pub(crate) fn interceptor_pass_through(vm: &mut Vm, args: &[JValue]) -> R {
    let chain = args[1];
    let request = require_payload!(vm, chain => Native::Chain { request, .. } => *request);
    chain_proceed(vm, &[chain, request])
}

/// `Request.cacheControl()` — parses the request's `Cache-Control` header
/// into a real CacheControl (max-age in seconds, -1 when absent).
pub(crate) fn request_cache_control(vm: &mut Vm, args: &[JValue]) -> R {
    let headers =
        require_payload!(vm, args[0] => Native::Request { headers, .. } => headers.clone());
    let mut max_age = -1i64;
    let mut no_cache = false;
    for (k, v) in &headers {
        if k.eq_ignore_ascii_case("Cache-Control") {
            for part in v.split(',') {
                let part = part.trim();
                if part.eq_ignore_ascii_case("no-cache") || part.eq_ignore_ascii_case("no-store") {
                    no_cache = true;
                }
                if let Some(rest) = part.strip_prefix("max-age=") {
                    if let Ok(n) = rest.trim().parse::<i64>() {
                        max_age = n;
                    }
                }
            }
        }
    }
    alloc(
        vm,
        "Lokhttp3/CacheControl;",
        Native::CacheControl {
            max_age,
            no_cache,
            no_store: match payload(vm, args[0]) {
                Some(Native::CacheControlBuilder { no_store, .. }) => *no_store,
                _ => false,
            },
            max_stale: match payload(vm, args[0]) {
                Some(Native::CacheControlBuilder { max_stale, .. }) => *max_stale,
                _ => 0,
            },
        },
    )
}

pub(crate) fn cache_control_no_cache(vm: &mut Vm, args: &[JValue]) -> R {
    let no_cache =
        require_payload!(vm, args[0] => Native::CacheControl { no_cache, .. } => *no_cache);
    Ok(JValue::Int(i32::from(no_cache)))
}

/// `CacheControl$Builder.<init>()` — fresh builder, max-age in seconds.
pub(crate) fn cache_control_builder_init(vm: &mut Vm, args: &[JValue]) -> R {
    let state = Native::CacheControlBuilder {
        max_age: -1,
        no_cache: false,
        no_store: false,
        max_stale: -1,
    };
    if let Some(JValue::Obj(this)) = args.first().copied() {
        vm.arena.objects[this as usize].native = Some(state);
        Ok(JValue::Null)
    } else {
        alloc(vm, "Lokhttp3/CacheControl$Builder;", state)
    }
}

/// `CacheControl$Builder.maxAge-LRDsOJo(J)` — kotlin.time.Duration is the
/// inline long; the VM stores raw milliseconds, so translate to seconds.
fn cache_control_builder_max_age_unit(vm: &mut Vm, args: &[JValue]) -> R {
    let value = int_of(vm, args[1]);
    if value < 0 {
        return Err(iae(vm, "maxAge < 0"));
    }
    let seconds = vm
        .invoke_virtual_args(
            args[2],
            "toSeconds",
            "(J)J",
            vec![JValue::Long(value as i64)],
        )
        .map_err(nat_fatal)?
        .as_long()
        .min(i32::MAX as i64);
    require_payload!(mut vm, args[0] => Native::CacheControlBuilder { max_age, .. });
    *max_age = seconds;
    Ok(args[0])
}

pub(crate) fn cache_control_builder_max_age(vm: &mut Vm, args: &[JValue]) -> R {
    let millis = long_of(vm, args[1]);
    require_payload!(mut vm, args[0] => Native::CacheControlBuilder { max_age, .. });
    *max_age = millis / 1000;
    Ok(args[0])
}

/// `CacheControl$Builder.build()` — materialize the parsed CacheControl.
pub(crate) fn cache_control_builder_build(vm: &mut Vm, args: &[JValue]) -> R {
    let max_age =
        require_payload!(vm, args[0] => Native::CacheControlBuilder { max_age, .. } => *max_age);
    alloc(
        vm,
        "Lokhttp3/CacheControl;",
        Native::CacheControl {
            max_age,
            no_cache: match payload(vm, args[0]) {
                Some(Native::CacheControlBuilder { no_cache, .. }) => *no_cache,
                _ => return Err(npe(vm)),
            },
            no_store: match payload(vm, args[0]) {
                Some(Native::CacheControlBuilder { no_store, .. }) => *no_store,
                _ => false,
            },
            max_stale: match payload(vm, args[0]) {
                Some(Native::CacheControlBuilder { max_stale, .. }) => *max_stale,
                _ => 0,
            },
        },
    )
}

/// `Call.isCanceled()` — reads the real canceled flag on the Call.
pub(crate) fn call_is_canceled(vm: &mut Vm, args: &[JValue]) -> R {
    let canceled = require_payload!(vm, args[0] => Native::Call { canceled, .. } => *canceled);
    Ok(JValue::Int(i32::from(canceled)))
}

/// `Call.cancel()` — sets the real canceled flag; subsequent executes throw
/// IOException("Canceled") like OkHttp.
pub(crate) fn call_cancel(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::Call { canceled, .. });
    *canceled = true;
    Ok(JValue::Null)
}

/// `Call.timeout()` — a real per-call Timeout (defaults to the client's
/// call timeout; none set here means zero, matching no configured value).
pub(crate) fn call_timeout(vm: &mut Vm, _args: &[JValue]) -> R {
    alloc(vm, "Lokhttp3/Timeout;", Native::Timeout { millis: 0 })
}

/// `Timeout.timeout(long)` — real setter (millis units as okio).
pub(crate) fn timeout_timeout(vm: &mut Vm, args: &[JValue]) -> R {
    let millis = long_of(vm, args[1]);
    require_payload!(mut vm, args[0] => Native::Timeout { millis: dst });
    *dst = millis;
    Ok(args[0])
}

/// `Timeout.timeoutMillis()` — real getter.
pub(crate) fn timeout_timeout_millis(vm: &mut Vm, args: &[JValue]) -> R {
    let millis = require_payload!(vm, args[0] => Native::Timeout { millis } => *millis);
    Ok(JValue::Long(millis))
}

/// `Response.priorResponse()` — the response before a redirect chain, or
/// null when there is none (the host bridge never redirects).
pub(crate) fn response_prior_response(vm: &mut Vm, args: &[JValue]) -> R {
    let prior = require_payload!(vm, args[0] => Native::Response { prior, .. } => *prior);
    Ok(prior)
}

/// `Response.Builder.priorResponse(Response)` — real setter.
pub(crate) fn response_builder_prior_response(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::ResponseBuilder { prior, .. });
    *prior = Some(args[1]);
    Ok(args[0])
}

pub(crate) fn okhttp_builder_add_interceptor(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::OkHttpBuilder(OkHttpConfig { interceptors, .. }));
    interceptors.push(args[1]);
    Ok(args[0])
}

pub(crate) fn okhttp_builder_add_network_interceptor(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::OkHttpBuilder(OkHttpConfig { network_interceptors, .. }));
    network_interceptors.push(args[1]);
    Ok(args[0])
}

pub(crate) fn okhttp_builder_interceptors(vm: &mut Vm, args: &[JValue]) -> R {
    let items = require_payload!(vm, args[0] => Native::OkHttpBuilder(config) => config.interceptors.clone());
    list_alloc(vm, items)
}

pub(crate) fn okhttp_builder_network_interceptors(vm: &mut Vm, args: &[JValue]) -> R {
    let items = require_payload!(vm, args[0] => Native::OkHttpBuilder(config) =>
        config.network_interceptors.clone());
    list_alloc(vm, items)
}

pub(crate) fn okhttp_builder_build(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::OkHttpBuilder(config));
    let mut config = config.clone();
    if config.dispatcher.is_null_ref() {
        config.dispatcher = alloc(vm, "Lokhttp3/Dispatcher;", default_dispatcher())?;
        require_payload!(mut vm, args[0] => Native::OkHttpBuilder(builder));
        builder.dispatcher = config.dispatcher;
    }
    alloc(vm, "Lokhttp3/OkHttpClient;", Native::OkHttpClient(config))
}

// The host owns transport reuse. Keep the guest pool identity across newBuilder().
fn pool_init(vm: &mut Vm, args: &[JValue]) -> R {
    if args.len() > 1 {
        if args[3].is_null_ref() {
            return Err(npe(vm));
        }
        if args[2].as_long() <= 0 {
            return Err(iae(vm, "keepAliveDuration must be positive"));
        }
    }
    Ok(JValue::Null)
}

fn builder_pool(vm: &mut Vm, args: &[JValue]) -> R {
    if args[1].is_null_ref() {
        return Err(npe(vm));
    }
    require_payload!(mut vm, args[0] => Native::OkHttpBuilder(config));
    config.connection_pool = std::num::NonZeroU32::new(args[1].as_obj() + 1);
    Ok(args[0])
}

fn client_pool(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::OkHttpClient(config));
    if let Some(pool) = config.connection_pool {
        return Ok(JValue::Obj(pool.get() - 1));
    }
    let pool = opaque_object(vm, "Lokhttp3/ConnectionPool;")?;
    require_payload!(mut vm, args[0] => Native::OkHttpClient(config));
    config.connection_pool = std::num::NonZeroU32::new(pool.as_obj() + 1);
    Ok(pool)
}

fn okhttp_builder_dispatcher(vm: &mut Vm, args: &[JValue]) -> R {
    if args[1].is_null_ref() {
        return Err(npe(vm));
    }
    require_payload!(mut vm, args[0] => Native::OkHttpBuilder(config));
    config.dispatcher = args[1];
    Ok(args[0])
}

fn okhttp_client_dispatcher(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::OkHttpClient(config));
    Ok(config.dispatcher)
}

fn okhttp_builder_dns(vm: &mut Vm, args: &[JValue]) -> R {
    if args[1].is_null_ref() {
        return Err(npe(vm));
    }
    require_payload!(mut vm, args[0] => Native::OkHttpBuilder(config));
    config.dns = args[1];
    Ok(args[0])
}

fn okhttp_client_dns(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::OkHttpClient(config));
    if !config.dns.is_null_ref() {
        return Ok(config.dns);
    }
    let dns = opaque_object(vm, "Lokhttp3/Dns;")?;
    require_payload!(mut vm, args[0] => Native::OkHttpClient(config));
    config.dns = dns;
    Ok(dns)
}

// ---- request building (FormBody / HttpUrl / RequestsKt) ----

pub(crate) fn lazy_cache_control_force_network(vm: &mut Vm) -> JValue {
    alloc(
        vm,
        "Lokhttp3/CacheControl;",
        Native::CacheControl {
            max_age: -1,
            no_cache: true,
            no_store: false,
            max_stale: -1,
        },
    )
    .expect("CacheControl alloc")
}

pub(crate) fn lazy_cache_control_force_cache(vm: &mut Vm) -> JValue {
    alloc(
        vm,
        "Lokhttp3/CacheControl;",
        Native::CacheControl {
            max_age: -1,
            no_cache: false,
            no_store: false,
            max_stale: i64::MAX,
        },
    )
    .expect("CacheControl alloc")
}

pub(crate) fn okhttp_form_builder_init(vm: &mut Vm, _args: &[JValue]) -> R {
    alloc(
        vm,
        "Lokhttp3/FormBody$Builder;",
        Native::FormBody(Vec::new()),
    )
}

pub(crate) fn okhttp_form_builder_add(vm: &mut Vm, args: &[JValue]) -> R {
    form_builder_add(vm, args, false)
}

fn okhttp_form_builder_add_encoded(vm: &mut Vm, args: &[JValue]) -> R {
    form_builder_add(vm, args, true)
}

fn form_builder_add(vm: &mut Vm, args: &[JValue], encoded: bool) -> R {
    let (Some(name), Some(value)) = (jstr(vm, args[1]).ok(), jstr(vm, args[2]).ok()) else {
        return Err(npe(vm));
    };
    require_payload!(mut vm, args[0] => Native::FormBody(fields));
    let encode = |value: &str| {
        if !encoded {
            return form_encode(value.as_bytes());
        }
        value
            .bytes()
            .filter(|b| !matches!(b, b'\t' | b'\n' | b'\r' | 12))
            .map(|b| {
                if b == b'%' || b == b'+' {
                    char::from(b).to_string()
                } else {
                    form_encode(&[b])
                }
            })
            .collect::<String>()
    };
    fields.push((encode(&name), encode(&value)));
    Ok(args[0])
}

pub(crate) fn okhttp_form_builder_build(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::FormBody(fields));
    alloc(vm, "Lokhttp3/FormBody;", Native::FormBody(fields.clone()))
}

/// Reads the media type payload (a `Native::Str`) out of a `Lokhttp3/MediaType;`
/// value; returns `None` for null or unknown payloads.
fn media_type_of(vm: &mut Vm, v: JValue) -> Option<String> {
    match payload(vm, v) {
        Some(Native::Str(mt)) => Some(mt.clone()),
        _ => None,
    }
}

pub(crate) fn okhttp_http_url_parse(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(url) = jstr(vm, args[1]).ok() else {
        return Err(npe(vm));
    };
    let url = url.trim();
    if !valid_http_url(url) {
        return Ok(JValue::Null);
    }
    alloc(
        vm,
        "Lokhttp3/HttpUrl;",
        Native::HttpUrl(okhttp_url_encode(url)),
    )
}

/// okhttp percent-encodes characters that are illegal in a raw URL when
/// parsing a string (spaces, control chars, `"`, `<`, `>`, `{}`, `|`, `\`,
/// `^`, backtick, non-ASCII). We mirror that minimally so the transport
/// layer always receives a well-formed request (e.g. search queries
/// containing spaces). Already-encoded `%XX` sequences are left untouched.
fn okhttp_url_encode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'%' {
            let hex_ok = i + 2 < bytes.len()
                && bytes[i + 1].is_ascii_hexdigit()
                && bytes[i + 2].is_ascii_hexdigit();
            if hex_ok {
                out.push_str(&s[i..i + 3]);
                i += 3;
                continue;
            }
        }
        let raw_ok = b.is_ascii_alphanumeric()
            || matches!(
                b,
                b'-' | b'.'
                    | b'_'
                    | b'~'
                    | b':'
                    | b'/'
                    | b'?'
                    | b'#'
                    | b'['
                    | b']'
                    | b'@'
                    | b'!'
                    | b'$'
                    | b'&'
                    | b'\''
                    | b'('
                    | b')'
                    | b'*'
                    | b'+'
                    | b','
                    | b';'
                    | b'='
            );
        if raw_ok {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
        i += 1;
    }
    out
}

/// okhttp's `HttpUrl.parse` returns `null` for anything that is not a
/// well-formed URL (missing scheme, missing host, invalid characters).
fn valid_http_url(s: &str) -> bool {
    let Some((scheme, rest)) = s.split_once("://") else {
        return false;
    };
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return false;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let hostport = authority.rsplit('@').next().unwrap_or("");
    let host = if hostport.starts_with('[') {
        hostport
            .find(']')
            .map(|end| &hostport[1..end])
            .unwrap_or("")
    } else {
        hostport.split(':').next().unwrap_or("")
    };
    !host.is_empty()
}

pub(crate) fn okhttp_http_url_new_builder(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::HttpUrl(url));
    alloc(
        vm,
        "Lokhttp3/HttpUrl$Builder;",
        Native::HttpUrl(url.clone()),
    )
}

// DEX const/4 zero represents null in a reference slot, not the string "0".
fn nullable_url_string(vm: &mut Vm, value: JValue) -> Result<Option<String>, NatErr> {
    if value.is_null_ref() {
        Ok(None)
    } else {
        jstr(vm, value).map(Some)
    }
}

pub(crate) fn okhttp_http_url_builder_add_query(vm: &mut Vm, args: &[JValue]) -> R {
    let name = jstr(vm, args[1])?;
    let value = nullable_url_string(vm, args[2])?;
    require_payload!(mut vm, args[0] => Native::HttpUrl(url));
    let fragment = url.split_off(url.find('#').unwrap_or(url.len()));
    url.push(if url.contains('?') { '&' } else { '?' });
    url.push_str(&name);
    if let Some(value) = value {
        url.push('=');
        url.push_str(&value);
    }
    url.push_str(&fragment);
    Ok(args[0])
}

fn encode_path_segment(segment: &str) -> String {
    let mut encoded = String::with_capacity(segment.len());
    for byte in segment.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~!$&'()*+,;=:@".contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            use std::fmt::Write as _;
            write!(encoded, "%{byte:02X}").expect("writing to String cannot fail");
        }
    }
    encoded
}

fn append_path_segment(url: &mut String, segment: &str) {
    let suffix_at = url.find(['?', '#']).unwrap_or(url.len());
    let suffix = url.split_off(suffix_at);
    if !url.ends_with('/') {
        url.push('/');
    }
    url.push_str(&encode_path_segment(segment));
    url.push_str(&suffix);
}

pub(crate) fn okhttp_http_url_builder_add_path_segment(vm: &mut Vm, args: &[JValue]) -> R {
    let segment = jstr(vm, args[1])?;
    require_payload!(mut vm, args[0] => Native::HttpUrl(url));
    append_path_segment(url, &segment);
    Ok(args[0])
}

pub(crate) fn okhttp_http_url_builder_add_path_segments(vm: &mut Vm, args: &[JValue]) -> R {
    let path = jstr(vm, args[1])?;
    require_payload!(mut vm, args[0] => Native::HttpUrl(url));
    for segment in path.split(['/', '\\']) {
        append_path_segment(url, segment);
    }
    Ok(args[0])
}

pub(crate) fn okhttp_http_url_builder_set_path_segment(vm: &mut Vm, args: &[JValue]) -> R {
    let index = int_of(vm, args[1]);
    let segment = jstr(vm, args[2])?;
    if index < 0 {
        return Err(iae(vm, "unexpected path segment index"));
    }
    require_payload!(mut vm, args[0] => Native::HttpUrl(url));
    let suffix_at = url.find(['?', '#']).unwrap_or(url.len());
    let suffix = url[suffix_at..].to_string();
    let prefix_end = url
        .find("://")
        .map(|scheme| scheme + 3)
        .and_then(|start| url[start..].find('/').map(|slash| start + slash))
        .unwrap_or(suffix_at);
    let prefix = url[..prefix_end].to_string();
    let mut segments: Vec<String> = http_url_encoded_path_value(url)
        .trim_start_matches('/')
        .split('/')
        .map(str::to_string)
        .collect();
    let Some(slot) = segments.get_mut(index as usize) else {
        return Err(iae(vm, "unexpected path segment index"));
    };
    *slot = encode_path_segment(&segment);
    *url = format!("{prefix}/{}{suffix}", segments.join("/"));
    Ok(args[0])
}

pub(crate) fn okhttp_http_url_builder_fragment(vm: &mut Vm, args: &[JValue]) -> R {
    let fragment = nullable_url_string(vm, args[1])?;
    require_payload!(mut vm, args[0] => Native::HttpUrl(url));
    if let Some(index) = url.find('#') {
        url.truncate(index);
    }
    if let Some(fragment) = fragment {
        url.push('#');
        url.push_str(&fragment.replace(' ', "%20"));
    }
    Ok(args[0])
}

pub(crate) fn okhttp_request_builder_url(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(url) = payload(vm, args[1]).and_then(|n| match n {
        Native::HttpUrl(u) => Some(u.clone()),
        _ => None,
    }) else {
        return Err(npe(vm));
    };
    require_payload!(mut vm, args[0] => Native::RequestBuilder { url: dst, .. });
    *dst = url.clone();
    Ok(args[0])
}

pub(crate) fn okhttp_http_url_builder_build(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::HttpUrl(url));
    alloc(vm, "Lokhttp3/HttpUrl;", Native::HttpUrl(url.clone()))
}

pub(crate) fn okhttp_http_url_builder_set_query(vm: &mut Vm, args: &[JValue]) -> R {
    http_url_builder_remove_all_query_parameters(vm, args)?;
    okhttp_http_url_builder_add_query(vm, args)
}

pub(crate) fn okhttp_http_url_builder_to_string(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::HttpUrl(url));
    let s = url.clone();
    Ok(vm.alloc_string(&s))
}

// ---------------------------------------------------------------------------
// audit-gap natives: companions, cookies, headers, HttpUrl building, misc
// ---------------------------------------------------------------------------

fn normalize_dot_segments(url: &str) -> String {
    let Some((scheme, authority, path, suffix)) = http_url_parts(url) else {
        return url.to_string();
    };
    if path.is_empty() {
        return url.to_string();
    }
    let mut segments = Vec::new();
    let mut components = path
        .strip_prefix('/')
        .unwrap_or(&path)
        .split('/')
        .peekable();
    while let Some(segment) = components.next() {
        match segment {
            "." | ".." => {
                if segment == ".." {
                    segments.pop();
                }
                if components.peek().is_none() {
                    segments.push("");
                }
            }
            part => segments.push(part),
        }
    }
    format!("{scheme}://{authority}/{}{suffix}", segments.join("/"))
}

pub(crate) fn has_uri_scheme(uri: &str) -> bool {
    uri.split_once(':').is_some_and(|(scheme, _)| {
        scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    })
}

pub(crate) fn http_resolve(base: &str, link: &str) -> String {
    if has_uri_scheme(link) {
        return normalize_dot_segments(link);
    }
    let Some((scheme, authority, path, suffix)) = http_url_parts(base) else {
        return link.to_string();
    };
    if link.starts_with("//") {
        return normalize_dot_segments(&format!("{scheme}:{link}"));
    }
    let origin = format!("{scheme}://{authority}");
    if link.is_empty() {
        return base.to_string();
    }
    if link.starts_with('?') {
        return format!("{origin}{path}{link}");
    }
    if link.starts_with('#') {
        return format!(
            "{origin}{path}{}{link}",
            suffix.split('#').next().unwrap_or("")
        );
    }
    let joined = if link.starts_with('/') {
        format!("{origin}{link}")
    } else {
        let dir = path.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
        format!("{origin}{dir}/{link}")
    };
    normalize_dot_segments(&joined)
}

fn query_pairs(query: &str) -> Vec<(String, String)> {
    query
        .split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| match pair.split_once('=') {
            Some((k, v)) => (k.to_string(), v.to_string()),
            None => (pair.to_string(), String::new()),
        })
        .collect()
}

fn split_query_fragment(suffix: &str) -> (String, String) {
    let index = suffix.find('#').unwrap_or(suffix.len());
    let (query, fragment) = suffix.split_at(index);
    (
        query.strip_prefix('?').unwrap_or("").to_string(),
        fragment.to_string(),
    )
}

fn append_raw_path_segment(url: &mut String, segment: &str) {
    let suffix_at = url.find(['?', '#']).unwrap_or(url.len());
    let suffix = url.split_off(suffix_at);
    if !url.ends_with('/') {
        url.push('/');
    }
    url.push_str(segment);
    url.push_str(&suffix);
}

fn http_url_host_opt(vm: &Vm, v: JValue) -> Option<String> {
    let url = match payload(vm, v) {
        Some(Native::HttpUrl(url)) => url.clone(),
        _ => return None,
    };
    Some(
        url.split("://")
            .nth(1)?
            .split(['/', '?', '#'])
            .next()
            .unwrap_or("")
            .to_string(),
    )
}

fn build_response_body(
    vm: &mut Vm,
    bytes: impl Into<std::rc::Rc<Vec<u8>>>,
    media_type: JValue,
) -> R {
    let media_type = media_type_of(vm, media_type);
    alloc(
        vm,
        "Lokhttp3/ResponseBody;",
        Native::RespBody(ResponseContent::new(bytes.into(), media_type)),
    )
}

pub(crate) fn response_body_companion_create_source(vm: &mut Vm, args: &[JValue]) -> R {
    let bytes = match payload(vm, args[1]) {
        // Whole buffers are immutable snapshots: Okio detaches on write.
        Some(Native::OkioBuf { bytes, pos: 0 }) => bytes.clone(),
        Some(Native::OkioBuf { bytes, pos }) => bytes[*pos..].to_vec().into(),
        _ => Default::default(),
    };
    build_response_body(vm, bytes, args[2])
}

pub(crate) fn response_body_content_type(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::RespBody(body)) => match body.media_type().map(str::to_owned) {
            Some(text) => alloc(vm, "Lokhttp3/MediaType;", Native::Str(text)),
            None => Ok(JValue::Null),
        },
        _ => Err(npe(vm)),
    }
}

fn declared_charset(media_type: &str) -> Option<&str> {
    media_type.split(';').skip(1).find_map(|parameter| {
        let (key, value) = parameter.split_once('=')?;
        key.trim()
            .eq_ignore_ascii_case("charset")
            .then(|| value.trim().trim_matches(['"', '\'']))
    })
}

fn media_type_charset(vm: &mut Vm, args: &[JValue]) -> R {
    let media_type = media_type_of(vm, args[0]).ok_or_else(|| npe(vm))?;
    match declared_charset(&media_type).and_then(normalize_charset) {
        Some(name) => alloc(vm, "Ljava/nio/charset/Charset;", Native::Str(name)),
        None => Ok(args.get(1).copied().unwrap_or(JValue::Null)),
    }
}

pub(crate) fn cookie_name(vm: &mut Vm, args: &[JValue]) -> R {
    let name = match payload(vm, args[0]) {
        Some(Native::Cookie { name, .. }) => name.clone(),
        _ => return Ok(JValue::Null),
    };
    Ok(vm.alloc_string(&name))
}

pub(crate) fn cookie_value(vm: &mut Vm, args: &[JValue]) -> R {
    let value = match payload(vm, args[0]) {
        Some(Native::Cookie { value, .. }) => value.clone(),
        _ => return Ok(JValue::Null),
    };
    Ok(vm.alloc_string(&value))
}

pub(crate) fn cookie_to_string(vm: &mut Vm, args: &[JValue]) -> R {
    let (name, value) = match payload(vm, args[0]) {
        Some(Native::Cookie { name, value, .. }) => (name.clone(), value.clone()),
        _ => (String::new(), String::new()),
    };
    Ok(vm.alloc_string(&format!("{name}={value}")))
}

pub(crate) fn cookie_expires_at(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Cookie { expires_at, .. });
    Ok(JValue::Long(*expires_at))
}

pub(crate) fn cookie_matches(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Cookie { scope, .. });
    require_payload!(vm, args[1] => Native::HttpUrl(url));
    Ok(JValue::Int(i32::from(
        scope
            .as_deref()
            .is_none_or(|scope| cookie::matches(scope, url)),
    )))
}

pub(crate) fn cookie_builder_init(vm: &mut Vm, args: &[JValue]) -> R {
    initialize_receiver!(
        vm,
        args,
        Native::Cookie {
            name: String::new(),
            value: String::new(),
            expires_at: cookie::MAX_DATE,
            scope: None,
        }
    )
}

fn cookie_builder_set(vm: &mut Vm, args: &[JValue], set_value: bool) -> R {
    let s = jstr(vm, args[1])?;
    require_payload!(mut vm, args[0] => Native::Cookie { name, value, .. });
    if set_value {
        *value = s;
    } else {
        *name = s;
    }
    Ok(args[0])
}

pub(crate) fn cookie_builder_build(vm: &mut Vm, args: &[JValue]) -> R {
    let cookie = match payload(vm, args[0]) {
        Some(cookie @ Native::Cookie { .. }) => cookie.clone(),
        _ => return Err(npe(vm)),
    };
    alloc(vm, "Lokhttp3/Cookie;", cookie)
}

/// Cookie persistence is host-owned (see [`Context::set_host_headers`]);
/// the in-VM jar stays empty.
pub(crate) fn cookie_jar_load_for_request(vm: &mut Vm, _args: &[JValue]) -> R {
    list_alloc(vm, Vec::new())
}

/// `OkHttpClient.cookieJar()` — Cookie persistence is host-owned, so the
/// jar is an inert placeholder.
pub(crate) fn okhttp_client_cookie_jar(vm: &mut Vm, _args: &[JValue]) -> R {
    opaque_object(vm, "Lokhttp3/CookieJar;")
}

pub(crate) fn headers_companion_of_array(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[1] => Native::Array(ArrayData::Obj(items)));
    let items = items.clone();
    let mut headers = Vec::new();
    let mut iter = items.iter();
    while let (Some(k), Some(v)) = (iter.next(), iter.next()) {
        headers.push((jstr(vm, *k)?, jstr(vm, *v)?));
    }
    alloc(vm, HEADERS, Native::Headers(headers))
}

pub(crate) fn headers_companion_of_map(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[1] => Native::Map(pairs));
    let pairs = pairs.clone();
    let mut headers = Vec::new();
    for (k, v) in pairs {
        headers.push((jstr(vm, k)?, jstr(vm, v)?));
    }
    alloc(vm, HEADERS, Native::Headers(headers))
}

pub(crate) fn headers_builder_add_line(vm: &mut Vm, args: &[JValue]) -> R {
    let line = jstr(vm, args[1])?;
    let Some((name, value)) = line.split_once(':') else {
        return Err(iae(vm, "Header must contain a ':'"));
    };
    require_payload!(mut vm, args[0] => Native::Headers(headers));
    headers.push((name.trim().to_string(), value.trim().to_string()));
    Ok(args[0])
}

pub(crate) fn headers_builder_add_all(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[1] => Native::Headers(src));
    let src = src.clone();
    require_payload!(mut vm, args[0] => Native::Headers(headers));
    headers.extend(src);
    Ok(args[0])
}

pub(crate) fn headers_iterator(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Headers(headers));
    let headers = headers.clone();
    let mut pairs = Vec::with_capacity(headers.len());
    for (name, value) in headers {
        let name = vm.alloc_string(&name);
        let value = vm.alloc_string(&value);
        pairs.push(alloc(vm, "Lkotlin/Pair;", Native::Pair(name, value))?);
    }
    let list = list_alloc(vm, pairs)?;
    alloc(
        vm,
        "Ljava/util/Iterator;",
        Native::Iter(IterKind::List {
            list: list.as_obj(),
            idx: 0,
        }),
    )
}

pub(crate) fn headers_names(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Headers(headers));
    let mut seen = std::collections::HashSet::new();
    let names: Vec<_> = headers
        .iter()
        .map(|(key, _)| key)
        .filter(|key| seen.insert(key.to_ascii_lowercase()))
        .cloned()
        .collect();
    let items = names
        .into_iter()
        .map(|name| vm.alloc_owned_string(name))
        .collect();
    set_alloc(vm, items)
}

pub(crate) fn headers_to_multimap(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Headers(headers));
    let groups = http::grouped_headers(headers);
    let mut pairs = Vec::new();
    for (k, vals) in groups {
        pairs.push((vm.alloc_owned_string(k), string_list(vm, vals)?));
    }
    alloc(vm, "Ljava/util/LinkedHashMap;", Native::Map(pairs))
}

pub(crate) fn http_url_query_parameter_names(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::HttpUrl(url));
    let url = url.clone();
    let query = url
        .split_once('?')
        .map(|(_, q)| q.split('#').next().unwrap_or(""))
        .unwrap_or("");
    let mut names = Vec::new();
    let mut seen = Vec::new();
    for (k, _) in query_pairs(query) {
        if !seen.contains(&k) {
            seen.push(k.clone());
            names.push(vm.alloc_string(&k));
        }
    }
    set_alloc(vm, names)
}

pub(crate) fn http_url_query_parameter_values(vm: &mut Vm, args: &[JValue]) -> R {
    let name = match jstr(vm, args[1]) {
        Ok(name) => name,
        Err(_) => return list_alloc(vm, Vec::new()),
    };
    require_payload!(vm, args[0] => Native::HttpUrl(url));
    let url = url.clone();
    let query = url
        .split_once('?')
        .map(|(_, q)| q.split('#').next().unwrap_or(""))
        .unwrap_or("");
    let values: Vec<JValue> = query_pairs(query)
        .into_iter()
        .filter(|(k, _)| k == &name)
        .map(|(_, v)| vm.alloc_string(&v))
        .collect();
    list_alloc(vm, values)
}

pub(crate) fn http_url_path_size(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::HttpUrl(url));
    let count = http_url_encoded_path_value(url)
        .trim_start_matches('/')
        .split('/')
        .filter(|s| !s.is_empty())
        .count();
    Ok(JValue::Int(count as i32))
}

pub(crate) fn http_url_encoded_query(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::HttpUrl(url));
    let url = url.clone();
    let query = url
        .split_once('?')
        .map(|(_, q)| q.split('#').next().unwrap_or(""))
        .unwrap_or("")
        .to_string();
    Ok(vm.alloc_string(&query))
}

pub(crate) fn http_url_resolve(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::HttpUrl(base));
    let base = base.clone();
    let link = match jstr(vm, args[1]) {
        Ok(link) => link,
        Err(_) => return Ok(JValue::Null),
    };
    let resolved = http_resolve(&base, &link);
    alloc(vm, "Lokhttp3/HttpUrl;", Native::HttpUrl(resolved))
}

pub(crate) fn http_url_new_builder_string(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::HttpUrl(base));
    let base = base.clone();
    let link = match jstr(vm, args[1]) {
        Ok(link) => link,
        Err(_) => return Err(npe(vm)),
    };
    let resolved = http_resolve(&base, &link);
    alloc(vm, "Lokhttp3/HttpUrl$Builder;", Native::HttpUrl(resolved))
}

pub(crate) fn http_url_encoded_fragment(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::HttpUrl(url));
    let fragment = url
        .split_once('#')
        .map(|(_, fragment)| fragment.to_string());
    Ok(fragment
        .map(|fragment| new_str(vm, &fragment))
        .unwrap_or(JValue::Null))
}

pub(crate) fn http_url_is_https(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::HttpUrl(url));
    let url = url.clone();
    Ok(JValue::Int(i32::from(url.starts_with("https://"))))
}

pub(crate) fn http_url_builder_scheme(vm: &mut Vm, args: &[JValue]) -> R {
    let scheme = jstr(vm, args[1])?;
    if scheme != "http" && scheme != "https" {
        return Err(iae(vm, "unexpected scheme"));
    }
    require_payload!(mut vm, args[0] => Native::HttpUrl(url));
    if let Some(end) = url.find("://") {
        url.replace_range(..end, &scheme);
    }
    Ok(args[0])
}

pub(crate) fn http_url_builder_host(vm: &mut Vm, args: &[JValue]) -> R {
    let host = jstr(vm, args[1])?;
    require_payload!(mut vm, args[0] => Native::HttpUrl(url));
    let Some((scheme, authority, path, suffix)) = http_url_parts(url) else {
        return Err(iae(vm, "unexpected url"));
    };
    let port = authority
        .rsplit_once(':')
        .map(|(_, p)| format!(":{p}"))
        .unwrap_or_default();
    *url = format!("{scheme}://{host}{port}{path}{suffix}");
    Ok(args[0])
}

pub(crate) fn http_url_builder_port(vm: &mut Vm, args: &[JValue]) -> R {
    let port = int_of(vm, args[1]);
    require_payload!(mut vm, args[0] => Native::HttpUrl(url));
    let Some((scheme, authority, path, suffix)) = http_url_parts(url) else {
        return Err(iae(vm, "unexpected url"));
    };
    let host = authority
        .split(':')
        .next()
        .unwrap_or(&authority)
        .to_string();
    *url = format!("{scheme}://{host}:{port}{path}{suffix}");
    Ok(args[0])
}

fn http_url_builder_set_query_impl(vm: &mut Vm, args: &[JValue]) -> R {
    let new_query = nullable_url_string(vm, args[1])?;
    require_payload!(mut vm, args[0] => Native::HttpUrl(url));
    let Some((scheme, authority, path, suffix)) = http_url_parts(url) else {
        return Err(iae(vm, "unexpected url"));
    };
    let (_, fragment) = split_query_fragment(&suffix);
    let query = new_query.map(|q| format!("?{q}")).unwrap_or_default();
    *url = format!("{scheme}://{authority}{path}{query}{fragment}");
    Ok(args[0])
}

pub(crate) fn http_url_builder_query(vm: &mut Vm, args: &[JValue]) -> R {
    http_url_builder_set_query_impl(vm, args)
}

pub(crate) fn http_url_builder_encoded_query(vm: &mut Vm, args: &[JValue]) -> R {
    http_url_builder_set_query_impl(vm, args)
}

pub(crate) fn http_url_builder_remove_all_query_parameters(vm: &mut Vm, args: &[JValue]) -> R {
    let name = jstr(vm, args[1])?;
    require_payload!(mut vm, args[0] => Native::HttpUrl(url));
    let Some((scheme, authority, path, suffix)) = http_url_parts(url) else {
        return Err(iae(vm, "unexpected url"));
    };
    let (query, fragment) = split_query_fragment(&suffix);
    // Keep unrelated fields byte-for-byte, including bare flags and signed values.
    let kept = query
        .split('&')
        .filter(|pair| pair.split_once('=').map_or(*pair, |(key, _)| key) != name)
        .collect::<Vec<_>>()
        .join("&");
    let separator = if kept.is_empty() { "" } else { "?" };
    *url = format!("{scheme}://{authority}{path}{separator}{kept}{fragment}");
    Ok(args[0])
}

pub(crate) fn http_url_builder_set_encoded_query_parameter(vm: &mut Vm, args: &[JValue]) -> R {
    okhttp_http_url_builder_set_query(vm, args)
}

pub(crate) fn http_url_builder_encoded_path(vm: &mut Vm, args: &[JValue]) -> R {
    let path = jstr(vm, args[1])?;
    if !path.is_empty() && !path.starts_with('/') {
        return Err(iae(vm, format!("unexpected path: {path}")));
    }
    require_payload!(mut vm, args[0] => Native::HttpUrl(url));
    let Some((scheme, authority, _, suffix)) = http_url_parts(url) else {
        return Err(iae(vm, "unexpected url"));
    };
    *url = format!("{scheme}://{authority}{path}{suffix}");
    Ok(args[0])
}

pub(crate) fn http_url_builder_add_encoded_path_segment(vm: &mut Vm, args: &[JValue]) -> R {
    let segment = jstr(vm, args[1])?;
    require_payload!(mut vm, args[0] => Native::HttpUrl(url));
    append_raw_path_segment(url, &segment);
    Ok(args[0])
}

pub(crate) fn http_url_builder_add_encoded_path_segments(vm: &mut Vm, args: &[JValue]) -> R {
    let path = jstr(vm, args[1])?;
    require_payload!(mut vm, args[0] => Native::HttpUrl(url));
    for segment in path.split(['/', '\\']) {
        append_raw_path_segment(url, segment);
    }
    Ok(args[0])
}

pub(crate) fn http_url_builder_remove_path_segment(vm: &mut Vm, args: &[JValue]) -> R {
    let index = int_of(vm, args[1]);
    if index < 0 {
        return Err(iae(vm, "unexpected path segment index"));
    }
    require_payload!(mut vm, args[0] => Native::HttpUrl(url));
    let Some((scheme, authority, path, suffix)) = http_url_parts(url) else {
        return Err(iae(vm, "unexpected url"));
    };
    let mut segments: Vec<String> = path
        .trim_start_matches('/')
        .split('/')
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    if index as usize >= segments.len() {
        return Err(iae(vm, "unexpected path segment index"));
    }
    segments.remove(index as usize);
    let new_path = if segments.is_empty() {
        String::new()
    } else {
        format!("/{}", segments.join("/"))
    };
    *url = format!("{scheme}://{authority}{new_path}{suffix}");
    Ok(args[0])
}

fn request_builder_patch(vm: &mut Vm, args: &[JValue]) -> R {
    if args[1].is_null_ref() {
        return Err(npe(vm));
    }
    set_request_method(vm, args[0], "PATCH".into(), Some(args[1]))
}

pub(crate) fn response_peek_body(vm: &mut Vm, args: &[JValue]) -> R {
    let limit = usize::try_from(args[1].as_long()).map_err(|_| iae(vm, "negative byte count"))?;
    let content = match payload(vm, args[0]) {
        Some(Native::Response {
            body: Some(body), ..
        }) => {
            let Some(bytes) = body.bytes() else {
                return Err(ioe(vm, "closed response body"));
            };
            let bytes = if bytes.len() > limit {
                bytes[..limit].to_vec().into()
            } else {
                bytes
            };
            ResponseContent::new(bytes, body.media_type().map(str::to_owned))
        }
        Some(Native::Response { body: None, .. }) => ResponseContent::from(Vec::new()),
        _ => return Err(npe(vm)),
    };
    alloc(vm, "Lokhttp3/ResponseBody;", Native::RespBody(content))
}

pub(crate) fn response_headers_string(vm: &mut Vm, args: &[JValue]) -> R {
    let name = match jstr(vm, args[1]) {
        Ok(name) => name,
        Err(_) => return list_alloc(vm, Vec::new()),
    };
    require_payload!(vm, args[0] => Native::Response { headers, .. });
    let values = matching_values(headers, &name);
    string_list(vm, values)
}

pub(crate) fn response_builder_headers(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[1] => Native::Headers(src));
    let src = src.clone();
    require_payload!(mut vm, args[0] => Native::ResponseBuilder { headers, .. });
    *headers = src;
    Ok(args[0])
}

pub(crate) fn media_type_companion_parse(vm: &mut Vm, args: &[JValue]) -> R {
    match jstr(vm, args[1]) {
        Ok(mt) => alloc(vm, "Lokhttp3/MediaType;", Native::Str(mt)),
        Err(_) => Ok(JValue::Null),
    }
}

pub(crate) fn form_body_name(vm: &mut Vm, args: &[JValue]) -> R {
    let index = int_of(vm, args[1]);
    require_payload!(vm, args[0] => Native::FormBody(fields));
    let Some((name, _)) = fields.get(index as usize) else {
        return Err(ioobe(vm, index));
    };
    Ok(vm.alloc_string(&String::from_utf8_lossy(&form_decode(name))))
}

pub(crate) fn form_body_value(vm: &mut Vm, args: &[JValue]) -> R {
    let index = int_of(vm, args[1]);
    require_payload!(vm, args[0] => Native::FormBody(fields));
    let Some((_, value)) = fields.get(index as usize) else {
        return Err(ioobe(vm, index));
    };
    Ok(vm.alloc_string(&String::from_utf8_lossy(&form_decode(value))))
}

pub(crate) fn form_body_content_length(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::FormBody(fields));
    let len = fields
        .iter()
        .map(|(k, v)| k.len() + v.len() + 1)
        .sum::<usize>()
        .saturating_add(fields.len().saturating_sub(1));
    Ok(JValue::Long(len as i64))
}

pub(crate) fn form_body_content_type(vm: &mut Vm, _args: &[JValue]) -> R {
    alloc(
        vm,
        "Lokhttp3/MediaType;",
        Native::Str("application/x-www-form-urlencoded".into()),
    )
}

pub(crate) fn request_body_content_length(vm: &mut Vm, args: &[JValue]) -> R {
    let len = match payload(vm, args[0]) {
        Some(Native::Str(s)) => s.len(),
        Some(Native::RespBody(b)) => b.content_length(),
        Some(Native::RequestBody { data, .. }) => data.len(),
        _ => 0,
    };
    Ok(JValue::Long(len as i64))
}

pub(crate) fn request_body_content_type(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(Native::RequestBody { content_type, .. }) = payload(vm, args[0]) else {
        return Ok(JValue::Null);
    };
    match content_type {
        Some(mt) => alloc(vm, "Lokhttp3/MediaType;", Native::Str(mt.clone())),
        None => Ok(JValue::Null),
    }
}

pub(crate) fn request_body_write_to(vm: &mut Vm, args: &[JValue]) -> R {
    let data = match payload(vm, args[0]) {
        Some(Native::Str(s)) => s.as_bytes().to_vec(),
        Some(Native::RespBody(b)) => b
            .bytes()
            .ok_or_else(|| ioe(vm, "closed response body"))?
            .to_vec(),
        Some(Native::RequestBody { data, .. }) => data.clone(),
        _ => return Err(npe(vm)),
    };
    append_bytes_bounded(vm, args[1], &data)?;
    Ok(JValue::Null)
}

pub(crate) fn request_body_companion_create_bytes(vm: &mut Vm, args: &[JValue]) -> R {
    let bytes = bytes_of(vm, args[1]).ok_or_else(|| npe(vm))?;
    let content_type = media_type_of(vm, args[2]);
    alloc(
        vm,
        "Lokhttp3/RequestBody;",
        Native::RequestBody {
            data: bytes,
            content_type,
        },
    )
}

pub(crate) fn cache_control_builder_no_cache(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::CacheControlBuilder { no_cache, .. });
    *no_cache = true;
    Ok(args[0])
}

pub(crate) fn cache_control_builder_max_stale(vm: &mut Vm, args: &[JValue]) -> R {
    let value = long_of(vm, args[1]).max(0);
    require_payload!(mut vm, args[0] => Native::CacheControlBuilder { max_stale, .. });
    *max_stale = value;
    Ok(args[0])
}

pub(crate) fn cache_init(vm: &mut Vm, args: &[JValue]) -> R {
    let this = receiver_id(vm, args)?;
    vm.arena.objects[this as usize].native = Some(Native::Cache { closed: false });
    warn!("Lokhttp3/Cache: on-disk response caching is not implemented");
    Ok(JValue::Null)
}

fn default_dispatcher() -> Native {
    Native::Dispatcher {
        executor: JValue::Null,
        max_requests: 64,
        max_requests_per_host: 5,
    }
}

fn dispatcher_executor(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Dispatcher { executor, .. });
    if !executor.is_null_ref() {
        return Ok(*executor);
    }
    let service = vm
        .invoke_static(
            "Ljava/util/concurrent/Executors;",
            "newCachedThreadPool",
            "()Ljava/util/concurrent/ExecutorService;",
            vec![],
        )
        .map_err(nat_fatal)?;
    require_payload!(mut vm, args[0] => Native::Dispatcher { executor, .. });
    *executor = service;
    Ok(service)
}

fn dispatcher_max_requests(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Dispatcher { max_requests, .. });
    Ok(JValue::Int(*max_requests))
}

pub(crate) fn dispatcher_init(vm: &mut Vm, args: &[JValue]) -> R {
    initialize_receiver!(vm, args, default_dispatcher())
}

pub(crate) fn dispatcher_set_max_requests(vm: &mut Vm, args: &[JValue]) -> R {
    let value = int_of(vm, args[1]);
    if value < 1 {
        return Err(iae(vm, "maximum requests must be positive"));
    }
    require_payload!(mut vm, args[0] => Native::Dispatcher { max_requests, .. });
    *max_requests = value;
    Ok(JValue::Null)
}

pub(crate) fn dispatcher_set_max_requests_per_host(vm: &mut Vm, args: &[JValue]) -> R {
    let value = int_of(vm, args[1]);
    if value < 1 {
        return Err(iae(vm, "maximum requests must be positive"));
    }
    match payload_mut(vm, args[0]) {
        Some(Native::Dispatcher {
            max_requests_per_host,
            ..
        }) => *max_requests_per_host = value,
        _ => return Err(npe(vm)),
    }
    Ok(JValue::Null)
}

pub(crate) fn credentials_basic_default(vm: &mut Vm, args: &[JValue]) -> R {
    let (user, pass) = match (jstr(vm, args[1]), jstr(vm, args[2])) {
        (Ok(user), Ok(pass)) => (user, pass),
        _ => return Err(npe(vm)),
    };
    use base64::engine::general_purpose::STANDARD;
    use base64::Engine as _;
    let token = STANDARD.encode(format!("{user}:{pass}"));
    Ok(new_str(vm, &format!("Basic {token}")))
}

pub(crate) fn http_url_query(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::HttpUrl(url));
    let query = url
        .split_once('?')
        .map(|(_, q)| q.split('#').next().unwrap_or("").to_string())
        .unwrap_or_default();
    if query.is_empty() {
        Ok(JValue::Null)
    } else {
        Ok(vm.alloc_string(&query))
    }
}

pub(crate) fn request_body_companion_create_string_default(vm: &mut Vm, args: &[JValue]) -> R {
    let content = jstr(vm, args[1])?;
    let mask = int_of(vm, args[3]);
    let content_type = if mask & 1 != 0 {
        None
    } else {
        media_type_of(vm, args[2])
    };
    string_request_body(vm, content, content_type)
}

pub(crate) fn request_body_companion_create_bytes_default(vm: &mut Vm, args: &[JValue]) -> R {
    let mut data = bytes_of(vm, args[1]).ok_or_else(|| npe(vm))?;
    let length = data.len();
    let mask = int_of(vm, args[5]);
    let offset = if mask & 2 != 0 {
        0
    } else {
        int_of(vm, args[3])
    };
    let byte_count = if mask & 4 != 0 {
        length as i32
    } else {
        int_of(vm, args[4])
    };
    let Some(end) = offset
        .checked_add(byte_count)
        .filter(|end| offset >= 0 && byte_count >= 0 && *end as usize <= length)
    else {
        return Err(aioobe(vm, offset, length as i32));
    };
    data.truncate(end as usize);
    data.drain(..offset as usize);
    let content_type = if mask & 1 != 0 {
        None
    } else {
        media_type_of(vm, args[2])
    };
    alloc(
        vm,
        "Lokhttp3/RequestBody;",
        Native::RequestBody { data, content_type },
    )
}

// ---------------------------------------------------------------------------
// okhttp3 native table
// ---------------------------------------------------------------------------
#[cfg(feature = "okhttp")]
pub(crate) fn okhttp_client_new_call(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::OkHttpClient(_)) | Some(Native::Opaque) => {}
        _ => return Err(npe(vm)),
    };
    alloc(
        vm,
        "Lokhttp3/Call;",
        Native::Call {
            request: args[1],
            client: args[0],
            canceled: false,
        },
    )
}

pub(crate) fn okhttp_call_execute(vm: &mut Vm, args: &[JValue]) -> R {
    let call = args[0];
    let (request, client) = match payload(vm, call) {
        Some(Native::Call {
            request,
            client,
            canceled,
        }) => {
            if *canceled {
                return Err(ioe(vm, "Canceled"));
            }
            (*request, *client)
        }
        // legacy: Call payload was a bare Request
        Some(Native::Request { .. }) => (call, JValue::Null),
        _ => return Err(npe(vm)),
    };
    let interceptors = match payload(vm, client) {
        Some(Native::OkHttpClient(config)) => {
            let mut v = config.interceptors.clone();
            v.extend(config.network_interceptors.iter().copied());
            v
        }
        _ => Vec::new(),
    };
    if interceptors.is_empty() {
        return host_execute(
            vm,
            request,
            call_follow_redirects(vm, call),
            call_proxy(vm, call),
        );
    }
    let chain = alloc(
        vm,
        "Lokhttp3/Interceptor$Chain;",
        Native::Chain {
            interceptors,
            pos: 0,
            request,
            call,
        },
    )?;
    // Enter through proceed so the cursor advances before the first interceptor.
    // Normalize only at the outer boundary: inner interceptors can catch guest errors.
    match chain_proceed(vm, &[chain, request]) {
        Err(NatErr::Throw(id)) => Err(interceptor_error(vm, id)),
        result => result,
    }
}

fn interceptor_error(vm: &mut Vm, id: u32) -> NatErr {
    let Some(class) = vm.object_class(JValue::Obj(id)) else {
        return NatErr::Throw(id);
    };
    let passthrough = vm
        .ensure_class_by_desc("Ljava/io/IOException;")
        .and_then(|io| vm.is_assignable(class, io))
        .and_then(|io| {
            if io {
                return Ok(true);
            }
            let cancel = vm.ensure_class_by_desc("Ljava/util/concurrent/CancellationException;")?;
            vm.is_assignable(class, cancel)
        });
    match passthrough {
        Ok(true) => NatErr::Throw(id),
        Err(error) => nat_fatal(error),
        Ok(false) => {
            let outer = vm.err_ioe("HTTP interceptor failed");
            if let Some(Native::Throwable { cause, .. }) = payload_mut(vm, JValue::Obj(outer)) {
                *cause = JValue::Obj(id);
            }
            NatErr::Throw(outer)
        }
    }
}

fn okhttp_call_enqueue(vm: &mut Vm, args: &[JValue]) -> R {
    let call = args[0];
    let callback = args[1];
    match okhttp_call_execute(vm, &[call]) {
        Ok(response) => {
            inv_virt(
                vm,
                callback,
                "onResponse",
                "(Lokhttp3/Call;Lokhttp3/Response;)V",
                &[call, response],
            )?;
        }
        Err(NatErr::Throw(error)) => {
            inv_virt(
                vm,
                callback,
                "onFailure",
                "(Lokhttp3/Call;Ljava/io/IOException;)V",
                &[call, JValue::Obj(error)],
            )?;
        }
        Err(error) => return Err(error),
    }
    Ok(JValue::Null)
}

/// Runs the real host HTTP request for `request` and wraps it as a Response.
/// Before dispatch, the registered host header resolver (see
/// [`Context::set_host_headers`](crate::Context::set_host_headers)) supplies
/// the User-Agent and Cookie header values for the request host, unless the
/// request already sets them.
fn host_execute(vm: &mut Vm, request: JValue, follow_redirects: bool, route: JValue) -> R {
    let proxy = proxy::route(vm, route)?;
    let (url, method, mut headers, body) = request_parts(vm, request)?;
    let url = okhttp_url_encode(&url);
    crate::vm::native::http::check_network_url(vm, &url)?;
    let body_bytes = request_body_bytes(vm, &body);
    if let Some(JValue::Obj(id)) = body.as_ref() {
        let content_type = match vm.arena.get(*id).and_then(|o| o.native.as_ref()) {
            Some(Native::RequestBody { content_type, .. }) => content_type.as_deref(),
            Some(Native::FormBody(_)) => Some("application/x-www-form-urlencoded"),
            _ => None,
        };
        if let Some(content_type) = content_type {
            headers.retain(|(name, _)| !name.eq_ignore_ascii_case("Content-Type"));
            headers.push(("Content-Type".into(), content_type.into()));
        }
    }
    if vm.trace_enabled {
        eprintln!(
            "DEXVM_TRACE http request: headers={} body_bytes={:?}",
            headers.len(),
            body_bytes.as_ref().map(Vec::len)
        );
    }
    let resp = crate::vm::native::http::execute_http(
        vm,
        crate::vm::native::http::HttpData {
            url,
            method,
            headers,
            body: body_bytes,
            connect_timeout_ms: None,
            read_timeout_ms: None,
            proxy,
            follow_redirects: Some(follow_redirects),
            use_caches: None,
        },
    )?;
    if vm.trace_enabled {
        eprintln!(
            "DEXVM_TRACE http response: status={} headers={} body_bytes={:?}",
            resp.code,
            resp.headers.len(),
            resp.body.as_ref().map(Vec::len)
        );
    }
    let media_type = resp.header("Content-Type").map(str::to_owned);
    let request = if let Some(final_request) = resp.redirect {
        let (_, method, mut headers, body) = request_parts(vm, request)?;
        headers.retain(|(name, _)| {
            final_request
                .header_names
                .iter()
                .any(|key| key.eq_ignore_ascii_case(name))
        });
        let body = if final_request.method == method {
            body
        } else {
            None
        };
        alloc(
            vm,
            "Lokhttp3/Request;",
            Native::Request {
                url: final_request.url,
                method: final_request.method,
                headers,
                body,
            },
        )?
    } else {
        request
    };
    alloc(
        vm,
        RESPONSE,
        Native::Response {
            code: resp.code,
            message: resp.message,
            headers: resp.headers,
            body: match resp.body {
                Some(bytes) => Some(ResponseContent::new(bytes.into(), media_type)),
                None => resp
                    .media_prefix
                    .map(|prefix| ResponseContent::interrupted(prefix, media_type)),
            },
            request,
            prior: JValue::Null,
        },
    )
}

// ---------------------------------------------------------------------------
// interceptor chains
// ---------------------------------------------------------------------------

const INTERCEPT_SIG: &str = "(Lokhttp3/Interceptor$Chain;)Lokhttp3/Response;";

pub(crate) fn chain_request(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Chain { request, .. });
    Ok(*request)
}

pub(crate) fn chain_call(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Chain { call, .. });
    Ok(*call)
}

pub(crate) fn chain_proceed(vm: &mut Vm, args: &[JValue]) -> R {
    let request = args[1];
    let mut next = None;
    {
        require_payload!(mut vm, args[0] => Native::Chain { interceptors, pos, request: rq, .. });
        *rq = request;
        if *pos < interceptors.len() {
            next = Some(interceptors[*pos]);
            *pos += 1;
        }
    }
    if next.is_some() {
        let cls = match next {
            Some(JValue::Obj(o)) => vm.class_desc_str(vm.object_class(JValue::Obj(o)).unwrap_or(0)),
            _ => String::new(),
        };
        debug!("DBG chain.proceed -> {cls}");
    }
    match next {
        Some(interceptor) => vm
            .invoke_virtual_args(interceptor, "intercept", INTERCEPT_SIG, vec![args[0]])
            .map_err(nat_fatal),
        None => {
            let call = chain_call(vm, &[args[0]])?;
            host_execute(
                vm,
                request,
                call_follow_redirects(vm, call),
                call_proxy(vm, call),
            )
        }
    }
}

pub(crate) fn response_new_builder(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Response { code, message, headers, body, request, prior });
    let (code, request, prior) = (*code, *request, *prior);
    let (message, headers, bytes) = (message.clone(), headers.clone(), body.clone());
    let body = match bytes {
        Some(bytes) => Some(alloc(
            vm,
            "Lokhttp3/ResponseBody;",
            Native::RespBody(bytes),
        )?),
        None => None,
    };
    alloc(
        vm,
        "Lokhttp3/Response$Builder;",
        Native::ResponseBuilder {
            code,
            message,
            headers,
            body,
            request: Some(request),
            prior: Some(prior),
        },
    )
}

pub(crate) fn response_builder_header(vm: &mut Vm, args: &[JValue]) -> R {
    edit_headers(vm, args, HeaderEdit::Replace, response_fields)
}

pub(crate) fn response_builder_code(vm: &mut Vm, args: &[JValue]) -> R {
    let value = int_of(vm, args[1]);
    require_payload!(mut vm, args[0] => Native::ResponseBuilder { code, .. });
    *code = value;
    Ok(args[0])
}

pub(crate) fn response_builder_message(vm: &mut Vm, args: &[JValue]) -> R {
    let message = jstr(vm, args[1])?;
    require_payload!(mut vm, args[0] => Native::ResponseBuilder { message: dst, .. });
    *dst = message;
    Ok(args[0])
}

pub(crate) fn request_body_create_string(vm: &mut Vm, args: &[JValue]) -> R {
    let content = jstr(vm, args[1])?;
    let content_type = media_type_of(vm, args[2]);
    string_request_body(vm, content, content_type)
}

fn string_request_body(vm: &mut Vm, content: String, mut content_type: Option<String>) -> R {
    let charset = content_type
        .as_deref()
        .and_then(declared_charset)
        .and_then(normalize_charset);
    if charset.is_none() {
        if let Some(media_type) = content_type.as_mut() {
            media_type.push_str("; charset=utf-8");
        }
    }
    let data =
        crate::vm::native::java::encode_bytes(&content, charset.as_deref().unwrap_or("UTF-8"))
            .into_iter()
            .map(|byte| byte as u8)
            .collect();
    alloc(
        vm,
        "Lokhttp3/RequestBody;",
        Native::RequestBody { data, content_type },
    )
}

pub(crate) fn response_builder_build(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::ResponseBuilder { code, message, headers, body, request, prior });
    let (code, request, prior) = (*code, *request, *prior);
    let (message, headers, body) = (message.clone(), headers.clone(), *body);
    let body = match body {
        Some(b) => match payload(vm, b) {
            Some(Native::RespBody(bs)) => Some(bs.clone()),
            Some(Native::Str(s)) => Some(s.as_bytes().to_vec().into()),
            _ => vm.object_bytes(b).map(Into::into),
        },
        None => None,
    };
    alloc(
        vm,
        RESPONSE,
        Native::Response {
            code,
            message,
            headers,
            body,
            request: request.unwrap_or(JValue::Null),
            prior: prior.unwrap_or(JValue::Null),
        },
    )
}

pub(crate) const OKHTTP_TABLE: &[NativeEntry] = binding_table! {
    ["Lokhttp3/OkHttpClient;"]
        instance "newWebSocket" "(Lokhttp3/Request;Lokhttp3/WebSocketListener;)Lokhttp3/WebSocket;" => rooted_native!(websocket::connect);
    [websocket::HOST] instance "run" "()V" => rooted_native!(websocket::run);
    ["Lokhttp3/WebSocket;"]
        instance "request" "()Lokhttp3/Request;" => websocket::request;
        instance "send" "(Ljava/lang/String;)Z" => rooted_native!(websocket::text);
        instance "send" "(Lokio/ByteString;)Z" => rooted_native!(websocket::binary);
        instance "close" "(ILjava/lang/String;)Z" => rooted_native!(websocket::close);
        instance "cancel" "()V" => rooted_native!(websocket::cancel);
    [websocket::LISTENER]
        instance "<init>" "()V" => websocket::default_callback;
        instance "onOpen" "(Lokhttp3/WebSocket;Lokhttp3/Response;)V" => websocket::default_callback;
        instance "onMessage" "(Lokhttp3/WebSocket;Ljava/lang/String;)V" => websocket::default_callback;
        instance "onMessage" "(Lokhttp3/WebSocket;Lokio/ByteString;)V" => websocket::default_callback;
        instance "onClosing" "(Lokhttp3/WebSocket;ILjava/lang/String;)V" => websocket::default_callback;
        instance "onClosed" "(Lokhttp3/WebSocket;ILjava/lang/String;)V" => websocket::default_callback;
        instance "onFailure" "(Lokhttp3/WebSocket;Ljava/lang/Throwable;Lokhttp3/Response;)V" => websocket::default_callback;
    ["Lokhttp3/OkHttpClient;"]
        #[cfg(feature = "okhttp")]
        instance "newCall" "(Lokhttp3/Request;)Lokhttp3/Call;" => okhttp_client_new_call;
    ["Lokhttp3/Call;"]
        instance "execute" "()Lokhttp3/Response;" => rooted_native!(okhttp_call_execute);
        instance "enqueue" "(Lokhttp3/Callback;)V" => rooted_native!(okhttp_call_enqueue);
    ["Lokhttp3/Request$Builder;"]
        instance "<init>" "()V" => request_builder_init;
        instance "url" "(Ljava/lang/String;)Lokhttp3/Request$Builder;" => request_builder_url;
        instance "method" "(Ljava/lang/String;Lokhttp3/RequestBody;)Lokhttp3/Request$Builder;" => request_builder_method;
        instance "header" "(Ljava/lang/String;Ljava/lang/String;)Lokhttp3/Request$Builder;" => request_builder_header;
        instance "addHeader" "(Ljava/lang/String;Ljava/lang/String;)Lokhttp3/Request$Builder;" => request_builder_add_header;
        instance "headers" "(Lokhttp3/Headers;)Lokhttp3/Request$Builder;" => request_builder_headers;
        instance "cacheControl" "(Lokhttp3/CacheControl;)Lokhttp3/Request$Builder;" => request_builder_cache_control;
        instance "tag" "(Ljava/lang/Class;)Lokhttp3/Request$Builder;" => return_first;
        instance "tag" "(Ljava/lang/Class;Ljava/lang/Object;)Lokhttp3/Request$Builder;" => return_first;
        instance "build" "()Lokhttp3/Request;" => request_builder_build;
    ["Lokhttp3/Request;"] instance "cacheControl" "()Lokhttp3/CacheControl;" => request_cache_control;
    ["Lokhttp3/CacheControl;"]
        instance "maxAgeSeconds" "()I" => |vm, args| {
            let max_age = require_payload!(vm, args[0] => Native::CacheControl { max_age, .. } => *max_age);
            Ok(JValue::Int(max_age as i32))
        };
        instance "noCache" "()Z" => cache_control_no_cache;
    ["Lokhttp3/CacheControl$Builder;"]
        instance "<init>" "()V" => cache_control_builder_init;
        instance "maxAge" "(ILjava/util/concurrent/TimeUnit;)Lokhttp3/CacheControl$Builder;" => cache_control_builder_max_age_unit;
        instance "maxAge-LRDsOJo" "(J)Lokhttp3/CacheControl$Builder;" => cache_control_builder_max_age;
        instance "build" "()Lokhttp3/CacheControl;" => cache_control_builder_build;
    ["Lokhttp3/Request;"]
        instance "newBuilder" "()Lokhttp3/Request$Builder;" => request_new_builder;
        instance "url" "()Lokhttp3/HttpUrl;" => request_url;
        instance "method" "()Ljava/lang/String;" => request_method;
        instance "header" "(Ljava/lang/String;)Ljava/lang/String;" => request_header;
        instance "tag" "(Ljava/lang/Class;)Ljava/lang/Object;" => return_void;
    ["Lokhttp3/Headers$Builder;"]
        instance "<init>" "()V" => headers_builder_init;
        instance "add" "(Ljava/lang/String;Ljava/lang/String;)Lokhttp3/Headers$Builder;" => headers_builder_add;
        instance "set" "(Ljava/lang/String;Ljava/lang/String;)Lokhttp3/Headers$Builder;" => headers_builder_set;
        instance "removeAll" "(Ljava/lang/String;)Lokhttp3/Headers$Builder;" =>
            |vm, args| edit_headers(vm, args, HeaderEdit::Remove, header_fields);
        instance "build" "()Lokhttp3/Headers;" => headers_builder_build;
    ["Lokhttp3/Headers;"]
        instance "newBuilder" "()Lokhttp3/Headers$Builder;" => headers_new_builder;
        instance "size" "()I" => headers_size;
        instance "get" "(Ljava/lang/String;)Ljava/lang/String;" => headers_get;
        instance "values" "(Ljava/lang/String;)Ljava/util/List;" => headers_values;
        instance "toString" "()Ljava/lang/String;" => headers_to_string;
    ["Lokhttp3/Cookie$Companion;"] instance "parseAll" "(Lokhttp3/HttpUrl;Lokhttp3/Headers;)Ljava/util/List;" => cookie_parse_all;
    ["Lokhttp3/Cookie;"]
        static "parseAll" "(Lokhttp3/HttpUrl;Lokhttp3/Headers;)Ljava/util/List;" => cookie_parse_all;
        instance "domain" "()Ljava/lang/String;" => cookie_domain;
        instance "path" "()Ljava/lang/String;" => |vm, args| {
            require_payload!(vm, args[0] => Native::Cookie { scope, .. });
            let path = scope.as_ref().map_or("/", |scope| scope.path.as_str()).to_owned();
            Ok(vm.alloc_string(&path))
        };
    ["Lokhttp3/HttpUrl$Companion;"] instance "defaultPort" "(Ljava/lang/String;)I" => http_url_default_port;
    ["Lokhttp3/HttpUrl;"] static "defaultPort" "(Ljava/lang/String;)I" => http_url_default_port;
    ["Lokhttp3/Cookie$Companion;"] instance "parse" "(Lokhttp3/HttpUrl;Ljava/lang/String;)Lokhttp3/Cookie;" => cookie_companion_parse;
    ["Lokhttp3/Cookie;"] static "parse" "(Lokhttp3/HttpUrl;Ljava/lang/String;)Lokhttp3/Cookie;" => cookie_parse_static;
    ["Lokhttp3/Response;"]
        instance "code" "()I" => response_code;
        instance "message" "()Ljava/lang/String;" => response_message;
        instance "isSuccessful" "()Z" => response_is_successful;
        instance "headers" "()Lokhttp3/Headers;" => |vm, args| {
            require_payload!(vm, args[0] => Native::Response { headers, .. });
            alloc(vm, HEADERS, Native::Headers(headers.clone()))
        };
        instance "header" "(Ljava/lang/String;)Ljava/lang/String;" => response_header;
        static "header$default" "(Lokhttp3/Response;Ljava/lang/String;Ljava/lang/String;ILjava/lang/Object;)Ljava/lang/String;" => response_header;
        instance "body" "()Lokhttp3/ResponseBody;" => response_body;
        instance "request" "()Lokhttp3/Request;" => response_request;
        instance "close" "()V" => response_close;
    ["Lokhttp3/ResponseBody;"]
        instance "string" "()Ljava/lang/String;" => response_body_string;
        instance "byteStream" "()Ljava/io/InputStream;" => response_body_bytes_stream;
        instance "bytes" "()[B" => response_body_bytes_arr;
        instance "contentLength" "()J" => response_body_len;
        instance "close" "()V" => response_close;
        instance "source" "()Lokio/BufferedSource;" => okio_source_response_body;
    ["Lokhttp3/Interceptor$Chain;"]
        instance "request" "()Lokhttp3/Request;" => chain_request;
        instance "proceed" "(Lokhttp3/Request;)Lokhttp3/Response;" => rooted_native!(chain_proceed);
        instance "call" "()Lokhttp3/Call;" => chain_call;
    ["Lokhttp3/Call;"]
        instance "isCanceled" "()Z" => call_is_canceled;
        instance "cancel" "()V" => call_cancel;
        instance "timeout" "()Lokhttp3/Timeout;" => call_timeout;
    ["Lokhttp3/Timeout;"]
        instance "timeout" "(J)Lokhttp3/Timeout;" => timeout_timeout;
        instance "timeoutMillis" "()J" => timeout_timeout_millis;
    ["Lokhttp3/Response;"] instance "priorResponse" "()Lokhttp3/Response;" => response_prior_response;
    ["Lokhttp3/Interceptor$Chain;"] instance "connection" "()Lokhttp3/Connection;" => return_void;
    ["Lokhttp3/Response;"] instance "newBuilder" "()Lokhttp3/Response$Builder;" => response_new_builder;
    ["Lokhttp3/Response$Builder;"]
        instance "body" "(Lokhttp3/ResponseBody;)Lokhttp3/Response$Builder;" => |vm, args| {
            require_payload!(mut vm, args[0] => Native::ResponseBuilder { body, .. });
            *body = Some(args[1]);
            Ok(args[0])
        };
        instance "addHeader" "(Ljava/lang/String;Ljava/lang/String;)Lokhttp3/Response$Builder;" =>
            |vm, args| edit_headers(vm, args, HeaderEdit::Append, response_fields);
        instance "header" "(Ljava/lang/String;Ljava/lang/String;)Lokhttp3/Response$Builder;" => response_builder_header;
        instance "code" "(I)Lokhttp3/Response$Builder;" => response_builder_code;
        instance "message" "(Ljava/lang/String;)Lokhttp3/Response$Builder;" => response_builder_message;
        instance "priorResponse" "(Lokhttp3/Response;)Lokhttp3/Response$Builder;" => response_builder_prior_response;
        instance "build" "()Lokhttp3/Response;" => response_builder_build;
    ["Lokhttp3/HttpUrl;"] instance "host" "()Ljava/lang/String;" => http_url_host;
    ["Lokhttp3/CompressionInterceptor;"]
        instance "<init>" "([Lokhttp3/CompressionInterceptor$DecompressionAlgorithm;)V" => return_void;
        instance "intercept" INTERCEPT_SIG => interceptor_pass_through;
    ["Lokhttp3/brotli/BrotliInterceptor;"] instance "intercept" INTERCEPT_SIG => interceptor_pass_through;
    ["Lokhttp3/HttpUrl;"]
        instance "scheme" "()Ljava/lang/String;" => http_url_scheme;
        instance "username" "()Ljava/lang/String;" => |vm, a| url_userinfo(vm, a[0], false);
        instance "password" "()Ljava/lang/String;" => |vm, a| url_userinfo(vm, a[0], true);
        instance "querySize" "()I" => |vm, a| url_query_at(vm, a, false);
        instance "queryParameterName" "(I)Ljava/lang/String;" => |vm, a| url_query_at(vm, a, false);
        instance "queryParameterValue" "(I)Ljava/lang/String;" => |vm, a| url_query_at(vm, a, true);
    ["Lokhttp3/Protocol;"] instance "toString" "()Ljava/lang/String;" => protocol_string;
    ["Lokhttp3/HttpUrl;"]
        instance "queryParameter" "(Ljava/lang/String;)Ljava/lang/String;" => http_url_query_parameter;
        instance "pathSegments" "()Ljava/util/List;" => http_url_path_segments;
        instance "encodedPath" "()Ljava/lang/String;" => http_url_encoded_path;
        instance "fragment" "()Ljava/lang/String;" => http_url_fragment;
        instance "port" "()I" => http_url_port;
        instance "toString" "()Ljava/lang/String;" => http_url_to_string;
    ["Lokhttp3/HttpUrl$Companion;"] instance "get" "(Ljava/lang/String;)Lokhttp3/HttpUrl;" => okhttp_http_url_parse;
    ["Lokhttp3/MediaType$Companion;"]
        instance "get" "(Ljava/lang/String;)Lokhttp3/MediaType;" => |vm, args| {
            let mt = jstr(vm, args[1])?;
            alloc(vm, "Lokhttp3/MediaType;", Native::Str(mt))
        };
    ["Lokhttp3/OkHttpClient;"] instance "<init>" "()V" => okhttp_client_init;
    ["Lokhttp3/ConnectionPool;"] instance "<init>" ["()V", "(IJLjava/util/concurrent/TimeUnit;)V"] => pool_init;
    ["Lokhttp3/OkHttpClient$Builder;"] instance "connectionPool" "(Lokhttp3/ConnectionPool;)Lokhttp3/OkHttpClient$Builder;" => builder_pool;
    ["Lokhttp3/OkHttpClient;"]
        instance "connectionPool" "()Lokhttp3/ConnectionPool;" => client_pool;
        instance "newBuilder" "()Lokhttp3/OkHttpClient$Builder;" => okhttp_client_new_builder;
    ["Lokhttp3/OkHttpClient$Builder;"]
        instance "<init>" "()V" => okhttp_builder_init;
        instance "addInterceptor" "(Lokhttp3/Interceptor;)Lokhttp3/OkHttpClient$Builder;" => okhttp_builder_add_interceptor;
        instance "addNetworkInterceptor" "(Lokhttp3/Interceptor;)Lokhttp3/OkHttpClient$Builder;" => okhttp_builder_add_network_interceptor;
        instance "interceptors" "()Ljava/util/List;" => okhttp_builder_interceptors;
        instance "networkInterceptors" "()Ljava/util/List;" => okhttp_builder_network_interceptors;
        instance "build" "()Lokhttp3/OkHttpClient;" => okhttp_builder_build;
    ["Lokhttp3/FormBody$Builder;"]
        instance "<init>" "(Ljava/nio/charset/Charset;ILkotlin/jvm/internal/DefaultConstructorMarker;)V" => okhttp_form_builder_init;
        instance "add" "(Ljava/lang/String;Ljava/lang/String;)Lokhttp3/FormBody$Builder;" => okhttp_form_builder_add;
        instance "build" "()Lokhttp3/FormBody;" => okhttp_form_builder_build;
    ["Lokhttp3/HttpUrl$Companion;"] instance "parse" "(Ljava/lang/String;)Lokhttp3/HttpUrl;" => okhttp_http_url_parse;
    ["Lokhttp3/HttpUrl;"] instance "newBuilder" "()Lokhttp3/HttpUrl$Builder;" => okhttp_http_url_new_builder;
    ["Lokhttp3/HttpUrl$Builder;"]
        instance "addQueryParameter" "(Ljava/lang/String;Ljava/lang/String;)Lokhttp3/HttpUrl$Builder;" => okhttp_http_url_builder_add_query;
        instance "addPathSegment" "(Ljava/lang/String;)Lokhttp3/HttpUrl$Builder;" => okhttp_http_url_builder_add_path_segment;
        instance "addPathSegments" "(Ljava/lang/String;)Lokhttp3/HttpUrl$Builder;" => okhttp_http_url_builder_add_path_segments;
        instance "setPathSegment" "(ILjava/lang/String;)Lokhttp3/HttpUrl$Builder;" => okhttp_http_url_builder_set_path_segment;
        instance "fragment" "(Ljava/lang/String;)Lokhttp3/HttpUrl$Builder;" => okhttp_http_url_builder_fragment;
    ["Lokhttp3/RequestBody$Companion;"]
        instance "create" "(Lokhttp3/MediaType;Ljava/lang/String;)Lokhttp3/RequestBody;" =>
            |vm, args| request_body_create_string(vm, &[args[0], args[2], args[1]]);
        instance "create" "(Ljava/lang/String;Lokhttp3/MediaType;)Lokhttp3/RequestBody;" => request_body_create_string;
    ["Lokhttp3/Request$Builder;"]
        instance "post" "(Lokhttp3/RequestBody;)Lokhttp3/Request$Builder;" => |vm, a| set_request_method(vm, a[0], "POST".into(), Some(a[1]));
    ["Lokhttp3/HttpUrl$Builder;"]
        instance "addEncodedQueryParameter" "(Ljava/lang/String;Ljava/lang/String;)Lokhttp3/HttpUrl$Builder;" => okhttp_http_url_builder_add_query;
        instance "setQueryParameter" "(Ljava/lang/String;Ljava/lang/String;)Lokhttp3/HttpUrl$Builder;" => okhttp_http_url_builder_set_query;
        instance "build" "()Lokhttp3/HttpUrl;" => okhttp_http_url_builder_build;
    ["Lokhttp3/Request$Builder;"] instance "url" "(Lokhttp3/HttpUrl;)Lokhttp3/Request$Builder;" => okhttp_request_builder_url;
    ["Lokhttp3/HttpUrl$Builder;"] instance "toString" "()Ljava/lang/String;" => okhttp_http_url_builder_to_string;
    // ---- audit-gap natives: companions, cookies, HttpUrl building, client config ----
    ["Lokhttp3/ResponseBody$Companion;"]
        instance "create" "(Lokio/BufferedSource;Lokhttp3/MediaType;J)Lokhttp3/ResponseBody;" => response_body_companion_create_source;
        instance "create" "([BLokhttp3/MediaType;)Lokhttp3/ResponseBody;" => |vm, args| {
            let bytes = bytes_of(vm, args[1]).ok_or_else(|| npe(vm))?;
            build_response_body(vm, bytes, args[2])
        };
        instance "create" "(Ljava/lang/String;Lokhttp3/MediaType;)Lokhttp3/ResponseBody;" => |vm, args| {
            let s = jstr(vm, args[1])?;
            build_response_body(vm, s.into_bytes(), args[2])
        };
        static "create$default" "(Lokhttp3/ResponseBody$Companion;Lokio/BufferedSource;Lokhttp3/MediaType;JILjava/lang/Object;)Lokhttp3/ResponseBody;" =>
            |vm, args| response_body_companion_create_source(vm, &[args[0], args[1], args[2], args[3]]);
    ["Lokhttp3/RequestBody$Companion;"]
        instance "create" "([BLokhttp3/MediaType;)Lokhttp3/RequestBody;" => request_body_companion_create_bytes;
        static "create$default" "(Lokhttp3/RequestBody$Companion;[BLokhttp3/MediaType;IIILjava/lang/Object;)Lokhttp3/RequestBody;" => request_body_companion_create_bytes_default;
        static "create$default" "(Lokhttp3/RequestBody$Companion;Ljava/lang/String;Lokhttp3/MediaType;ILjava/lang/Object;)Lokhttp3/RequestBody;" => request_body_companion_create_string_default;
    ["Lokhttp3/Cookie;"]
        instance "name" "()Ljava/lang/String;" => cookie_name;
        instance "value" "()Ljava/lang/String;" => cookie_value;
        instance "toString" "()Ljava/lang/String;" => cookie_to_string;
        instance "expiresAt" "()J" => cookie_expires_at;
        instance "matches" "(Lokhttp3/HttpUrl;)Z" => cookie_matches;
    ["Lokhttp3/CookieJar;"]
        instance "loadForRequest" "(Lokhttp3/HttpUrl;)Ljava/util/List;" => cookie_jar_load_for_request;
        instance "saveFromResponse" "(Lokhttp3/HttpUrl;Ljava/util/List;)V" => return_void;
    ["Lokhttp3/Cookie$Builder;"]
        instance "<init>" "()V" => cookie_builder_init;
        instance "build" "()Lokhttp3/Cookie;" => cookie_builder_build;
        instance "name" "(Ljava/lang/String;)Lokhttp3/Cookie$Builder;" => |vm, args| cookie_builder_set(vm, args, false);
        instance "value" "(Ljava/lang/String;)Lokhttp3/Cookie$Builder;" => |vm, args| cookie_builder_set(vm, args, true);
        instance "domain" "(Ljava/lang/String;)Lokhttp3/Cookie$Builder;" => |_vm, args| {
            warn!("Cookie$Builder.domain(): cookie attributes are not modeled");
            Ok(args[0])
        };
        instance "path" "(Ljava/lang/String;)Lokhttp3/Cookie$Builder;" => |_vm, args| {
            warn!("Cookie$Builder.path(): cookie attributes are not modeled");
            Ok(args[0])
        };
        instance "expiresAt" "(J)Lokhttp3/Cookie$Builder;" => |_vm, args| {
            warn!("Cookie$Builder.expiresAt(): cookie attributes are not modeled");
            Ok(args[0])
        };
    ["Lokhttp3/Headers$Companion;"]
        instance "of" "([Ljava/lang/String;)Lokhttp3/Headers;" => headers_companion_of_array;
        instance "of" "(Ljava/util/Map;)Lokhttp3/Headers;" => headers_companion_of_map;
    ["Lokhttp3/Headers$Builder;"]
        instance "add" "(Ljava/lang/String;)Lokhttp3/Headers$Builder;" => headers_builder_add_line;
        instance "addAll" "(Lokhttp3/Headers;)Lokhttp3/Headers$Builder;" => headers_builder_add_all;
    ["Lokhttp3/Headers;"]
        instance "iterator" "()Ljava/util/Iterator;" => headers_iterator;
        instance "names" "()Ljava/util/Set;" => headers_names;
        instance "toMultimap" "()Ljava/util/Map;" => headers_to_multimap;
    ["Lokhttp3/Credentials;"]
        static "basic$default" "(Ljava/lang/String;Ljava/lang/String;Ljava/nio/charset/Charset;ILjava/lang/Object;)Ljava/lang/String;" => credentials_basic_default;
    ["Lokhttp3/Cache;"]
        instance "<init>" "(Ljava/io/File;J)V" => cache_init;
        instance "close" "()V" => |vm, args| {
            require_payload!(mut vm, args[0] => Native::Cache { closed });
            *closed = true;
            Ok(JValue::Null)
        };
    ["Lokhttp3/Dispatcher;"]
        instance "executorService" "()Ljava/util/concurrent/ExecutorService;" => rooted_native!(dispatcher_executor);
        instance "<init>" "()V" => dispatcher_init;
        instance "getMaxRequests" "()I" => dispatcher_max_requests;
        instance "getMaxRequestsPerHost" "()I" =>
            getter!(Dispatcher { max_requests_per_host, .. } => JValue::Int(*max_requests_per_host));
        instance "setMaxRequests" "(I)V" => dispatcher_set_max_requests;
        instance "setMaxRequestsPerHost" "(I)V" => dispatcher_set_max_requests_per_host;
    ["Lokhttp3/Dns;"]
        instance "lookup" "(Ljava/lang/String;)Ljava/util/List;" => |vm, _args| {
            warn!("Dns.lookup(): hostname resolution is owned by the host transport");
            list_alloc(vm, Vec::new())
        };
    ["Lokhttp3/internal/_UtilCommonKt;"] static "closeQuietly" "(Ljava/io/Closeable;)V" => return_void;
    ["Lokhttp3/OkHttpClient;"]
        instance "cookieJar" "()Lokhttp3/CookieJar;" => okhttp_client_cookie_jar;
        instance "interceptors" "()Ljava/util/List;" => |vm, args| {
            let items = require_payload!(vm, args[0] => Native::OkHttpClient(config) => config.interceptors.clone());
            list_alloc(vm, items)
        };
    ["Lokhttp3/OkHttpClient$Builder;"]
        instance "callTimeout" "(JLjava/util/concurrent/TimeUnit;)Lokhttp3/OkHttpClient$Builder;" => return_first;
        instance "connectTimeout" "(JLjava/util/concurrent/TimeUnit;)Lokhttp3/OkHttpClient$Builder;" => return_first;
        instance "readTimeout" "(JLjava/util/concurrent/TimeUnit;)Lokhttp3/OkHttpClient$Builder;" => return_first;
        instance "writeTimeout" "(JLjava/util/concurrent/TimeUnit;)Lokhttp3/OkHttpClient$Builder;" => return_first;
        instance "readTimeout-LRDsOJo" "(J)Lokhttp3/OkHttpClient$Builder;" => return_first;
        instance "connectTimeout-LRDsOJo" "(J)Lokhttp3/OkHttpClient$Builder;" => return_first;
        instance "writeTimeout-LRDsOJo" "(J)Lokhttp3/OkHttpClient$Builder;" => return_first;
        instance "callTimeout-LRDsOJo" "(J)Lokhttp3/OkHttpClient$Builder;" => return_first;
        instance "proxy" "(Ljava/net/Proxy;)Lokhttp3/OkHttpClient$Builder;" => |vm, args| {
            require_payload!(mut vm, args[0] => Native::OkHttpBuilder(config));
            config.proxy = proxy::reference(args[1]);
            Ok(args[0])
        };
    ["Lokhttp3/OkHttpClient;"] instance "proxy" "()Ljava/net/Proxy;" => getter!(OkHttpClient(config) => proxy::value(config.proxy));
    ["Lokhttp3/OkHttpClient$Builder;"]
        instance "followRedirects" "(Z)Lokhttp3/OkHttpClient$Builder;" => okhttp_builder_follow_redirects;
        instance "followSslRedirects" "(Z)Lokhttp3/OkHttpClient$Builder;" => return_first;
        instance "retryOnConnectionFailure" "(Z)Lokhttp3/OkHttpClient$Builder;" => return_first;
        instance "hostnameVerifier" "(Ljavax/net/ssl/HostnameVerifier;)Lokhttp3/OkHttpClient$Builder;" => return_first;
        instance "sslSocketFactory" "(Ljavax/net/ssl/SSLSocketFactory;Ljavax/net/ssl/X509TrustManager;)Lokhttp3/OkHttpClient$Builder;" => return_first;
        instance "cookieJar" "(Lokhttp3/CookieJar;)Lokhttp3/OkHttpClient$Builder;" => return_first;
        instance "proxySelector" "(Ljava/net/ProxySelector;)Lokhttp3/OkHttpClient$Builder;" => return_first;
    ["Lokhttp3/OkHttpClient;"] instance "dns" "()Lokhttp3/Dns;" => okhttp_client_dns;
    ["Lokhttp3/OkHttpClient$Builder;"]
        instance "dns" "(Lokhttp3/Dns;)Lokhttp3/OkHttpClient$Builder;" => okhttp_builder_dns;
        instance "cache" "(Lokhttp3/Cache;)Lokhttp3/OkHttpClient$Builder;" => return_first;
    ["Lokhttp3/OkHttpClient;"] instance "dispatcher" "()Lokhttp3/Dispatcher;" => okhttp_client_dispatcher;
    ["Lokhttp3/OkHttpClient$Builder;"]
        instance "dispatcher" "(Lokhttp3/Dispatcher;)Lokhttp3/OkHttpClient$Builder;" => okhttp_builder_dispatcher;
        instance "authenticator" "(Lokhttp3/Authenticator;)Lokhttp3/OkHttpClient$Builder;" => return_first;
        instance "protocols" "(Ljava/util/List;)Lokhttp3/OkHttpClient$Builder;" => return_first;
    ["Lokhttp3/Response$Builder;"]
        instance "protocol" "(Lokhttp3/Protocol;)Lokhttp3/Response$Builder;" => return_first;
        instance "removeHeader" "(Ljava/lang/String;)Lokhttp3/Response$Builder;" =>
            |vm, args| edit_headers(vm, args, HeaderEdit::Remove, response_fields);
        instance "request" "(Lokhttp3/Request;)Lokhttp3/Response$Builder;" => |vm, args| {
            require_payload!(mut vm, args[0] => Native::ResponseBuilder { request, .. });
            *request = Some(args[1]);
            Ok(args[0])
        };
        instance "headers" "(Lokhttp3/Headers;)Lokhttp3/Response$Builder;" => response_builder_headers;
    ["Lokhttp3/Response;"]
        instance "peekBody" "(J)Lokhttp3/ResponseBody;" => response_peek_body;
        instance "isRedirect" "()Z" => |vm, args| {
            let code = require_payload!(vm, args[0] => Native::Response { code, .. } => *code);
            Ok(JValue::Int(i32::from((300..400).contains(&code))))
        };
        instance "headers" "(Ljava/lang/String;)Ljava/util/List;" => response_headers_string;
        instance "header" "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;" => response_header;
    ["Lokhttp3/ResponseBody;"] instance "contentType" "()Lokhttp3/MediaType;" => response_body_content_type;
    ["Lokhttp3/HttpUrl;"]
        instance "queryParameterNames" "()Ljava/util/Set;" => http_url_query_parameter_names;
        instance "queryParameterValues" "(Ljava/lang/String;)Ljava/util/List;" => http_url_query_parameter_values;
        instance "resolve" "(Ljava/lang/String;)Lokhttp3/HttpUrl;" => http_url_resolve;
        instance "pathSize" "()I" => http_url_path_size;
        instance "encodedQuery" "()Ljava/lang/String;" => http_url_encoded_query;
        instance "encodedPathSegments" "()Ljava/util/List;" => http_url_path_segments;
        instance "query" "()Ljava/lang/String;" => http_url_query;
        instance "topPrivateDomain" "()Ljava/lang/String;" => |vm, args| {
            let host = http_url_host_opt(vm, args[0]).unwrap_or_default();
            let domain = host.strip_prefix("www.").unwrap_or(&host).to_string();
            Ok(new_str(vm, &domain))
        };
        instance "url" "()Ljava/net/URL;" => |vm, args| {
            require_payload!(vm, args[0] => Native::HttpUrl(url));
            let url = url.clone();
            alloc(vm, "Ljava/net/URL;", Native::URI(url))
        };
        instance "encodedFragment" "()Ljava/lang/String;" => http_url_encoded_fragment;
        instance "isHttps" "()Z" => http_url_is_https;
        instance "uri" "()Ljava/net/URI;" => |vm, args| {
            let s = require_payload!(vm, args[0] => Native::HttpUrl(url) => url.clone());
            alloc(vm, "Ljava/net/URI;", Native::URI(s))
        };
        instance "newBuilder" "(Ljava/lang/String;)Lokhttp3/HttpUrl$Builder;" => http_url_new_builder_string;
    ["Lokhttp3/HttpUrl$Builder;"]
        instance "addEncodedPathSegments" "(Ljava/lang/String;)Lokhttp3/HttpUrl$Builder;" => http_url_builder_add_encoded_path_segments;
        instance "addEncodedPathSegment" "(Ljava/lang/String;)Lokhttp3/HttpUrl$Builder;" => http_url_builder_add_encoded_path_segment;
        instance "encodedPath" "(Ljava/lang/String;)Lokhttp3/HttpUrl$Builder;" => http_url_builder_encoded_path;
        instance "host" "(Ljava/lang/String;)Lokhttp3/HttpUrl$Builder;" => http_url_builder_host;
        instance "port" "(I)Lokhttp3/HttpUrl$Builder;" => http_url_builder_port;
        instance "removeAllQueryParameters" "(Ljava/lang/String;)Lokhttp3/HttpUrl$Builder;" => http_url_builder_remove_all_query_parameters;
        instance "setEncodedQueryParameter" "(Ljava/lang/String;Ljava/lang/String;)Lokhttp3/HttpUrl$Builder;" => http_url_builder_set_encoded_query_parameter;
        instance "removePathSegment" "(I)Lokhttp3/HttpUrl$Builder;" => http_url_builder_remove_path_segment;
        instance "query" "(Ljava/lang/String;)Lokhttp3/HttpUrl$Builder;" => http_url_builder_query;
        instance "encodedQuery" "(Ljava/lang/String;)Lokhttp3/HttpUrl$Builder;" => http_url_builder_encoded_query;
        instance "scheme" "(Ljava/lang/String;)Lokhttp3/HttpUrl$Builder;" => http_url_builder_scheme;
    ["Lokhttp3/MediaType$Companion;"] instance "parse" "(Ljava/lang/String;)Lokhttp3/MediaType;" => media_type_companion_parse;
    ["Lokhttp3/MediaType;"]
        instance "type" "()Ljava/lang/String;" => |vm, args| {
            let s = jstr(vm, args[0])?;
            let t = s.split('/').next().unwrap_or(&s).to_string();
            Ok(new_str(vm, &t))
        };
        instance "charset" "(Ljava/nio/charset/Charset;)Ljava/nio/charset/Charset;" => media_type_charset;
        instance "charset" "()Ljava/nio/charset/Charset;" => media_type_charset;
        static "charset$default" "(Lokhttp3/MediaType;Ljava/nio/charset/Charset;ILjava/lang/Object;)Ljava/nio/charset/Charset;" => |vm, args| {
            let fallback = if args[2].as_int() & 1 != 0 { JValue::Null } else { args[1] };
            media_type_charset(vm, &[args[0], fallback])
        };
        instance "subtype" "()Ljava/lang/String;" => |vm, args| {
            let s = jstr(vm, args[0])?;
            let st = s.split(';').next().unwrap_or("").split('/').nth(1).unwrap_or("").to_ascii_lowercase();
            Ok(new_str(vm, &st))
        };
    ["Lokhttp3/Request;"]
        instance "headers" "()Lokhttp3/Headers;" => |vm, args| {
            let headers = require_payload!(vm, args[0] => Native::Request { headers, .. } => headers.clone());
            alloc(vm, HEADERS, Native::Headers(headers))
        };
        instance "body" "()Lokhttp3/RequestBody;" => getter!(Request { body, .. } => body.unwrap_or(JValue::Null));
        instance "tag" ["()Ljava/lang/Object;", "(Lkotlin/reflect/KClass;)Ljava/lang/Object;"] => return_void;
    ["Lokhttp3/Request$Builder;"]
        instance "removeHeader" "(Ljava/lang/String;)Lokhttp3/Request$Builder;" =>
            |vm, args| edit_headers(vm, args, HeaderEdit::Remove, request_fields);
        instance "head" "()Lokhttp3/Request$Builder;" => |vm, a| set_request_method(vm, a[0], "HEAD".into(), None);
        instance "get" "()Lokhttp3/Request$Builder;" => |vm, a| set_request_method(vm, a[0], "GET".into(), None);
        instance "patch" "(Lokhttp3/RequestBody;)Lokhttp3/Request$Builder;" => request_builder_patch;
        instance "put" "(Lokhttp3/RequestBody;)Lokhttp3/Request$Builder;" => |vm, a| set_request_method(vm, a[0], "PUT".into(), Some(a[1]));
        static "delete$default" "(Lokhttp3/Request$Builder;Lokhttp3/RequestBody;ILjava/lang/Object;)Lokhttp3/Request$Builder;" => |vm, a| set_request_method(vm, a[0], "DELETE".into(), Some(a[1]));
        instance "tag" "(Ljava/lang/Object;)Lokhttp3/Request$Builder;" => return_first;
        instance "tag" "(Lkotlin/reflect/KClass;Ljava/lang/Object;)Lokhttp3/Request$Builder;" => return_first;
    ["Lokhttp3/FormBody$Builder;"]
        instance "addEncoded" "(Ljava/lang/String;Ljava/lang/String;)Lokhttp3/FormBody$Builder;" => okhttp_form_builder_add_encoded;
    ["Lokhttp3/FormBody;"]
        instance "value" "(I)Ljava/lang/String;" => form_body_value;
        instance "name" "(I)Ljava/lang/String;" => form_body_name;
        instance "size" "()I" => getter!(FormBody(fields) => JValue::Int(fields.len() as i32));
        instance "contentLength" "()J" => form_body_content_length;
        instance "contentType" "()Lokhttp3/MediaType;" => form_body_content_type;
    ["Lokhttp3/RequestBody;"]
        instance "contentLength" "()J" => request_body_content_length;
        instance "contentType" "()Lokhttp3/MediaType;" => request_body_content_type;
        instance "writeTo" "(Lokio/BufferedSink;)V" => request_body_write_to;
    ["Lokhttp3/CacheControl$Builder;"]
        instance "maxStale-LRDsOJo" "(J)Lokhttp3/CacheControl$Builder;" => cache_control_builder_max_stale;
        instance "maxStale" "(ILjava/util/concurrent/TimeUnit;)Lokhttp3/CacheControl$Builder;" => cache_control_builder_max_stale;
        instance "noCache" "()Lokhttp3/CacheControl$Builder;" => cache_control_builder_no_cache;
        instance "noStore" "()Lokhttp3/CacheControl$Builder;" => |vm, args| {
            require_payload!(mut vm, args[0] => Native::CacheControlBuilder { no_store, .. });
            *no_store = true;
            Ok(args[0])
        };
};

#[cfg(test)]
mod tests;

#[test]
fn patch_builder_preserves_body_identity_and_rejects_null() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let builder = request_builder_init(&mut vm, &[]).unwrap();
    let body = alloc(
        &mut vm,
        "Lokhttp3/RequestBody;",
        Native::RequestBody {
            data: b"{}".to_vec(),
            content_type: Some("application/json".into()),
        },
    )
    .unwrap();
    let result = vm
        .invoke_virtual_args(
            builder,
            "patch",
            "(Lokhttp3/RequestBody;)Lokhttp3/Request$Builder;",
            vec![body],
        )
        .unwrap();
    assert_eq!(result, builder);
    assert!(
        matches!(payload(&vm, builder), Some(Native::RequestBuilder {
        method, body: Some(value), ..
    }) if method == "PATCH" && *value == body)
    );
    assert!(request_builder_patch(&mut vm, &[builder, JValue::Null]).is_err());
}
