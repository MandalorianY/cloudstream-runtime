//! Call lifecycle, interceptor dispatch and host request execution.

use super::*;

fn pool_epoch(vm: &Vm, call: JValue) -> u32 {
    let Some(Native::Call { client, .. }) = payload(vm, call) else {
        return 0;
    };
    let Some(Native::OkHttpClient(config)) = payload(vm, *client) else {
        return 0;
    };
    match payload(vm, proxy::value(config.connection_pool)) {
        Some(Native::GuestPool(id)) => *id,
        _ => 0,
    }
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
pub(super) fn interceptor_pass_through(vm: &mut Vm, args: &[JValue]) -> R {
    let chain = args[1];
    let request = require_payload!(vm, chain => Native::Chain { request, .. } => *request);
    chain_proceed(vm, &[chain, request])
}

/// `Call.isCanceled()` — reads the real canceled flag on the Call.
pub(super) fn call_is_canceled(vm: &mut Vm, args: &[JValue]) -> R {
    let canceled = require_payload!(vm, args[0] => Native::Call { canceled, .. } => *canceled);
    Ok(JValue::Int(i32::from(canceled)))
}

/// `Call.cancel()` — sets the real canceled flag; subsequent executes throw
/// IOException("Canceled") like OkHttp.
pub(super) fn call_cancel(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::Call { canceled, .. });
    *canceled = true;
    Ok(JValue::Null)
}

/// `Call.timeout()` — a real per-call Timeout (defaults to the client's
/// call timeout; none set here means zero, matching no configured value).
pub(super) fn call_timeout(vm: &mut Vm, _args: &[JValue]) -> R {
    alloc(vm, "Lokhttp3/Timeout;", Native::Timeout { millis: 0 })
}

/// `Timeout.timeout(long)` — real setter (millis units as okio).
pub(super) fn timeout_timeout(vm: &mut Vm, args: &[JValue]) -> R {
    let millis = long_of(vm, args[1]);
    require_payload!(mut vm, args[0] => Native::Timeout { millis: dst });
    *dst = millis;
    Ok(args[0])
}

/// `Timeout.timeoutMillis()` — real getter.
pub(super) fn timeout_timeout_millis(vm: &mut Vm, args: &[JValue]) -> R {
    let millis = require_payload!(vm, args[0] => Native::Timeout { millis } => *millis);
    Ok(JValue::Long(millis))
}

#[cfg(feature = "okhttp")]
pub(super) fn okhttp_client_new_call(vm: &mut Vm, args: &[JValue]) -> R {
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

pub(super) fn okhttp_call_execute(vm: &mut Vm, args: &[JValue]) -> R {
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
        return host_execute(vm, request, call);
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

pub(super) fn interceptor_error(vm: &mut Vm, id: u32) -> NatErr {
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

pub(super) fn okhttp_call_enqueue(vm: &mut Vm, args: &[JValue]) -> R {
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
pub(super) fn host_execute(vm: &mut Vm, request: JValue, call: JValue) -> R {
    let proxy = proxy::route(vm, call_proxy(vm, call))?;
    let follow_redirects = call_follow_redirects(vm, call);
    let pool_epoch = pool_epoch(vm, call);
    let (url, method, mut headers, body) = request_parts(vm, request)?;
    let url = okhttp_url_encode(&url);
    crate::vm::native::http::check_network_url(vm, &url)?;
    let factory = match payload(vm, call) {
        Some(Native::Call { client, .. }) => match payload(vm, *client) {
            Some(Native::OkHttpClient(config)) => proxy::value(config.tls_factory),
            _ => JValue::Null,
        },
        _ => JValue::Null,
    };
    let client_identity = super::super::java::client_identity(vm, factory).unwrap_or_default();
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
            pool_epoch,
            client_identity,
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

pub(super) const INTERCEPT_SIG: &str = "(Lokhttp3/Interceptor$Chain;)Lokhttp3/Response;";

pub(super) fn chain_request(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Chain { request, .. });
    Ok(*request)
}

pub(super) fn chain_call(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Chain { call, .. });
    Ok(*call)
}

pub(super) fn chain_proceed(vm: &mut Vm, args: &[JValue]) -> R {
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
            host_execute(vm, request, call)
        }
    }
}
