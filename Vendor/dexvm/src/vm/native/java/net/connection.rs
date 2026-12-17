//! Java URLConnection reads through the same permission-checked HTTP callback as OkHttp.
use crate::vm::native::http::{check_network_url, ConnectionResponse, HttpData};
use crate::vm::native::*;
use std::rc::Rc;

fn open(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::URI(url));
    let url = url.clone();
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err(NatErr::Throw(vm.err_ioe("unsupported connection protocol")));
    }
    if args.get(1).is_some_and(|p| p.is_null_ref()) {
        return Err(iae(vm, "null proxy"));
    }
    let proxy = args.get(1).copied().and_then(super::proxy::reference);
    alloc(
        vm,
        if url.starts_with("https://") {
            "Ljavax/net/ssl/HttpsURLConnection;"
        } else {
            "Ljava/net/HttpURLConnection;"
        },
        Native::UrlConnection {
            url,
            method: "GET",
            headers: vec![],
            connect_timeout: 0,
            read_timeout: 0,
            proxy,
            follow_redirects: true,
            use_caches: true,
            do_output: false,
            output: None,
            committed: false,
            response: None,
        },
    )
}

fn set_output(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::UrlConnection { do_output, output, committed, .. });
    if *committed || output.is_some() {
        return Err(NatErr::Throw(vm.err_ise("connection already established")));
    }
    *do_output = !args[1].is_zero();
    Ok(JValue::Null)
}

fn output_stream(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::UrlConnection { method, do_output, output, committed, .. });
    if *committed || !*do_output || matches!(*method, "HEAD" | "TRACE") {
        return Err(ioe(vm, "connection is not writable"));
    }
    if output.is_some() {
        return Ok(super::proxy::value(*output));
    }
    let stream = alloc(
        vm,
        "Ljava/io/OutputStream;",
        Native::LimitedOutputStream {
            bytes: Vec::new(),
            limit: MAX_GUEST_BYTE_BUFFER,
        },
    )?;
    require_payload!(mut vm, args[0] => Native::UrlConnection { output, method, .. });
    if *method == "GET" {
        *method = "POST";
    }
    *output = super::proxy::reference(stream);
    Ok(stream)
}

// Move the bounded buffer into the broker request. A failed submission is
// terminal too: subsequent reads must not duplicate a non-idempotent request.
fn commit_body(vm: &mut Vm, connection: JValue) -> Result<Option<Vec<u8>>, NatErr> {
    require_payload!(mut vm, connection => Native::UrlConnection { output, committed, .. });
    if *committed {
        return Err(ioe(vm, "connection failed"));
    }
    *committed = true;
    let stream = super::proxy::value(*output);
    if stream.is_null_ref() {
        return Ok(None);
    }
    let Some(Native::LimitedOutputStream { bytes, limit }) = payload_mut(vm, stream) else {
        return Err(ioe(vm, "invalid request stream"));
    };
    *limit = 0;
    Ok(Some(std::mem::take(bytes)))
}

fn response(vm: &mut Vm, connection: JValue) -> Result<Rc<ConnectionResponse>, NatErr> {
    let proxy = match payload(vm, connection) {
        Some(Native::UrlConnection {
            proxy,
            response: None,
            ..
        }) => super::proxy::value(*proxy),
        _ => JValue::Null,
    };
    let route = super::proxy::route(vm, proxy)?;
    let mut request = match payload(vm, connection) {
        Some(Native::UrlConnection {
            response: Some(response),
            ..
        }) => return Ok(response.clone()),
        Some(Native::UrlConnection {
            url,
            method,
            headers,
            connect_timeout,
            read_timeout,
            follow_redirects,
            use_caches,
            ..
        }) => HttpData {
            url: url.clone(),
            method: (*method).to_owned(),
            headers: headers.clone(),
            body: None,
            connect_timeout_ms: (*connect_timeout > 0).then_some(*connect_timeout as u32),
            read_timeout_ms: (*read_timeout > 0).then_some(*read_timeout as u32),
            proxy: route,
            follow_redirects: Some(*follow_redirects),
            use_caches: Some(*use_caches),
        },
        _ => return Err(npe(vm)),
    };
    check_network_url(vm, &request.url)?;
    request.body = commit_body(vm, connection)?;
    let mut metadata = crate::vm::native::http::execute_http(vm, request)?;
    if metadata.code == 599 {
        return Err(NatErr::Throw(vm.err_ioe("connection failed")));
    }
    let body = Rc::new(metadata.body.take().unwrap_or_default());
    let result = Rc::new(ConnectionResponse { metadata, body });
    if let Some(Native::UrlConnection { response, .. }) = payload_mut(vm, connection) {
        *response = Some(result.clone());
    }
    Ok(result)
}

fn input(vm: &mut Vm, args: &[JValue]) -> R {
    let response = response(vm, args[0])?;
    if response.metadata.code >= 400 {
        return Err(NatErr::Throw(
            vm.err_fnf(format!("HTTP {}", response.metadata.code)),
        ));
    }
    byte_input(vm, response.body.clone())
}
fn error_stream(vm: &mut Vm, args: &[JValue]) -> R {
    let response = response(vm, args[0])?;
    if response.metadata.code < 400 {
        return Ok(JValue::Null);
    }
    byte_input(vm, response.body.clone())
}
fn connection_url(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::UrlConnection { url, response, .. });
    let current = response
        .as_ref()
        .and_then(|r| r.metadata.redirect.as_ref())
        .map_or(url, |r| &r.url)
        .clone();
    alloc(vm, "Ljava/net/URL;", Native::URI(current))
}

fn connect(vm: &mut Vm, args: &[JValue]) -> R {
    response(vm, args[0])?;
    Ok(JValue::Null)
}
fn code(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(JValue::Int(response(vm, args[0])?.metadata.code))
}
fn message(vm: &mut Vm, args: &[JValue]) -> R {
    let response = response(vm, args[0])?;
    Ok(new_str(vm, &response.metadata.message))
}
fn header(vm: &mut Vm, args: &[JValue]) -> R {
    let key = jstr(vm, args[1])?;
    let response = response(vm, args[0])?;
    let value = http::header_values(&response.metadata.headers, &key).next();
    Ok(value.map_or(JValue::Null, |value| new_str(vm, value)))
}
fn property(vm: &mut Vm, args: &[JValue]) -> R {
    let key = jstr(vm, args[1])?;
    let value = jstr(vm, args[2])?;
    if key.is_empty() || key.contains(['\r', '\n']) || value.contains(['\r', '\n']) {
        return Err(iae(vm, "invalid request header"));
    }
    require_payload!(mut vm, args[0] => Native::UrlConnection { headers, output, committed, .. });
    if *committed || output.is_some() {
        return Err(NatErr::Throw(vm.err_ise("connection already established")));
    }
    http::replace_header(headers, key, Some(value));
    Ok(JValue::Null)
}
fn method(vm: &mut Vm, args: &[JValue]) -> R {
    let value = jstr(vm, args[1])?;
    let Some(value) = ["GET", "HEAD", "POST", "PUT", "DELETE", "OPTIONS", "TRACE"]
        .into_iter()
        .find(|&allowed| allowed == value)
    else {
        return Err(ioe(vm, "unsupported HTTP method"));
    };
    require_payload!(mut vm, args[0] => Native::UrlConnection { method, output, committed, .. });
    if *committed || output.is_some() {
        return Err(NatErr::Throw(vm.err_ise("connection already established")));
    }
    *method = value;
    Ok(JValue::Null)
}
fn connect_timeout(vm: &mut Vm, args: &[JValue]) -> R {
    let value = args[1].as_int();
    if value < 0 {
        return Err(iae(vm, "negative timeout"));
    }
    require_payload!(mut vm, args[0] => Native::UrlConnection { connect_timeout, .. });
    *connect_timeout = value;
    Ok(JValue::Null)
}
fn read_timeout(vm: &mut Vm, args: &[JValue]) -> R {
    let value = args[1].as_int();
    if value < 0 {
        return Err(iae(vm, "negative timeout"));
    }
    require_payload!(mut vm, args[0] => Native::UrlConnection { read_timeout, .. });
    *read_timeout = value;
    Ok(JValue::Null)
}
fn disconnect(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::UrlConnection { response, output, committed, method, .. });
    *response = None;
    *committed = !matches!(*method, "GET" | "HEAD");
    let stream = super::proxy::value(output.take());
    if let Some(Native::LimitedOutputStream { bytes, limit }) = payload_mut(vm, stream) {
        *bytes = Vec::new();
        *limit = 0;
    }
    Ok(JValue::Null)
}

fn follow_redirects(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::UrlConnection { follow_redirects, .. });
    *follow_redirects = args[1].as_int() != 0;
    Ok(JValue::Null)
}
fn caches(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::UrlConnection { use_caches, output, committed, .. });
    if *committed || output.is_some() {
        return Err(NatErr::Throw(vm.err_ise("connection already established")));
    }
    *use_caches = args[1].as_int() != 0;
    Ok(JValue::Null)
}
fn content_type(vm: &mut Vm, args: &[JValue]) -> R {
    let name = new_str(vm, "Content-Type");
    header(vm, &[args[0], name])
}
fn header_fields(vm: &mut Vm, args: &[JValue]) -> R {
    let grouped = http::grouped_headers(&response(vm, args[0])?.metadata.headers);
    let mut entries = vec![];
    for (key, values) in grouped {
        let key = new_str(vm, &key);
        let items = values
            .iter()
            .rev()
            .map(|value| new_str(vm, value))
            .collect();
        let list = alloc(vm, "Ljava/util/ArrayList;", Native::List(items))?;
        entries.push((key, list));
    }
    alloc(vm, "Ljava/util/LinkedHashMap;", Native::Map(entries))
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/net/URLConnection;"]
        instance "setDoOutput" "(Z)V" => set_output;
        instance "getDoOutput" "()Z" => |vm,a| {
            let Some(Native::UrlConnection { do_output, .. }) = payload(vm,a[0]) else { return Err(npe(vm)); };
            Ok(JValue::Int((*do_output).into()))
        };
        instance "getOutputStream" "()Ljava/io/OutputStream;" => output_stream;
    ["Ljava/net/HttpURLConnection;"]
        instance "getRequestMethod" "()Ljava/lang/String;" => |vm,a| {
            let Some(Native::UrlConnection { method, .. }) = payload(vm,a[0]) else { return Err(npe(vm)); };
            let method = *method;
            Ok(vm.alloc_string(method))
        };
    ["Ljava/net/URLConnection;"] instance "getURL" "()Ljava/net/URL;" => connection_url;
    ["Ljava/net/HttpURLConnection;"] instance "setInstanceFollowRedirects" "(Z)V" => follow_redirects;
    ["Ljava/net/URLConnection;"]
        instance "setUseCaches" "(Z)V" => caches;
        instance "getContentType" "()Ljava/lang/String;" => content_type;
        instance "getHeaderFields" "()Ljava/util/Map;" => header_fields;
    ["Ljava/net/URL;"] instance "openConnection" ["(Ljava/net/Proxy;)Ljava/net/URLConnection;", "()Ljava/net/URLConnection;"] => open;
    ["Ljava/net/URLConnection;"]
        instance "connect" "()V" => rooted_native!(connect);
        instance "getInputStream" "()Ljava/io/InputStream;" => rooted_native!(input);
        instance "getHeaderField" "(Ljava/lang/String;)Ljava/lang/String;" => rooted_native!(header);
        instance "setRequestProperty" "(Ljava/lang/String;Ljava/lang/String;)V" => property;
        instance "setConnectTimeout" "(I)V" => connect_timeout;
        instance "setReadTimeout" "(I)V" => read_timeout;
    ["Ljava/net/HttpURLConnection;"]
        instance "getResponseCode" "()I" => rooted_native!(code);
        instance "getResponseMessage" "()Ljava/lang/String;" => rooted_native!(message);
        instance "getErrorStream" "()Ljava/io/InputStream;" => rooted_native!(error_stream);
        instance "setRequestMethod" "(Ljava/lang/String;)V" => method;
        instance "disconnect" "()V" => disconnect;
};
