//! One HTTP/1.x exchange over a guest Socket. No descriptors or raw network
//! access: the injected transport still owns DNS, TLS, redirects and quotas.
use crate::vm::native::http::{self, HttpData, HttpResp};
use crate::vm::native::*;

const SOCKET: &str = "Ljava/net/Socket;";
const FACTORY: &str = "Ljavax/net/ssl/SSLSocketFactory;";
const LIMIT: usize = 32 * 1024;

fn factory(vm: &mut Vm, _: &[JValue]) -> R {
    alloc(vm, FACTORY, Native::Opaque)
}

fn unconnected(vm: &mut Vm, a: &[JValue]) -> R {
    let id = receiver_id(vm, a)?;
    if matches!(payload(vm, a[0]), Some(Native::GuestSocket { .. })) {
        return Err(ioe(vm, "socket already initialized"));
    }
    vm.arena.objects[id as usize].native = Some(Native::GuestSocket {
        port: 0,
        connect_timeout: 0,
        timeout: 0,
        origin: None,
        keep_alive: false,
        reuse_address: false,
        tcp_no_delay: false,
        input: JValue::Null,
        output: JValue::Null,
        closed: false,
    });
    Ok(JValue::Null)
}

fn connect_address(vm: &mut Vm, a: &[JValue]) -> R {
    let (host, port) = super::proxy::endpoint(vm, a[1])?;
    let timeout = a.get(2).map_or(0, JValue::as_int);
    if timeout < 0 {
        return Err(iae(vm, "negative connect timeout"));
    }
    if !matches!(
        payload(vm, a[0]),
        Some(Native::GuestSocket {
            closed: false,
            port: 0,
            ..
        })
    ) {
        return Err(ioe(vm, "closed or already connected"));
    }
    open::<false>(vm, a[0], host, port, timeout as u32)
}

fn keep_alive(vm: &mut Vm, a: &[JValue]) -> R {
    // Like TcpNoDelay this is a per-socket preference. The host owns TCP;
    // a guest cannot change kernel options on a shared connection.
    require_payload!(mut vm,a[0]=>Native::GuestSocket{closed:false,keep_alive,..});
    if let Some(value) = a.get(1) {
        *keep_alive = value.as_int() != 0;
        Ok(JValue::Null)
    } else {
        Ok(JValue::Int(i32::from(*keep_alive)))
    }
}

fn peer(vm: &mut Vm, a: &[JValue]) -> R {
    require_payload!(vm,a[0]=>Native::GuestSocket{origin,port,..});
    if *port == 0 {
        return Ok(JValue::Null);
    }
    let host = origin
        .as_deref()
        .and_then(|v| v.split_once("://"))
        .and_then(|(_, v)| v.split(':').next())
        .unwrap_or("127.0.0.1");
    let name = host.to_owned();
    let value = new_str(vm, &name);
    super::inet_address::get_by_name(vm, &[value])
}

fn connect<const TLS: bool>(vm: &mut Vm, a: &[JValue]) -> R {
    let host = jstr(vm, a[1])?;
    open::<TLS>(vm, a[0], host, a[2].as_int(), 0)
}

fn open<const TLS: bool>(
    vm: &mut Vm,
    receiver: JValue,
    host: String,
    port: i32,
    connect_timeout: u32,
) -> R {
    if host.len() > 253
        || host.split('.').any(|label| {
            label.is_empty()
                || label.len() > 63
                || label.starts_with('-')
                || label.ends_with('-')
                || !label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
    {
        return Err(ioe(vm, "invalid HTTP endpoint"));
    }
    let port = u16::try_from(port)
        .ok()
        .filter(|p| *p != 0)
        .ok_or_else(|| iae(vm, "invalid socket port"))?;
    let scheme = if TLS { "https" } else { "http" };
    let mut origin = format!("{scheme}://{host}");
    if port != if TLS { 443 } else { 80 } {
        origin.push_str(&format!(":{port}"));
    }
    http::check_network_url(vm, &origin)?;
    let output = alloc(
        vm,
        "Ljava/io/OutputStream;",
        Native::LimitedOutputStream {
            bytes: Vec::new(),
            limit: LIMIT,
        },
    )?;
    let (timeout, tcp_no_delay, keep_alive, reuse_address) = match payload(vm, receiver) {
        Some(Native::GuestSocket {
            port: 0,
            closed: false,
            timeout,
            tcp_no_delay,
            keep_alive,
            reuse_address,
            ..
        }) => (*timeout, *tcp_no_delay, *keep_alive, *reuse_address),
        Some(Native::GuestSocket { .. }) => return Err(ioe(vm, "socket already initialized")),
        _ => (0, false, false, false),
    };
    let state = Native::GuestSocket {
        origin: Some(origin),
        timeout,
        connect_timeout,
        keep_alive,
        reuse_address,
        port,
        input: JValue::Null,
        output,
        closed: false,
        tcp_no_delay,
    };
    if TLS {
        return alloc(vm, SOCKET, state);
    }
    vm.arena.objects[receiver.as_obj() as usize].native = Some(state);
    Ok(JValue::Null)
}

fn header_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
}

fn request(origin: &str, data: &[u8], timeout: u32) -> Option<HttpData> {
    let mut lines = std::str::from_utf8(data)
        .ok()?
        .strip_suffix("\r\n\r\n")?
        .split("\r\n");
    let mut start = lines.next()?.split(' ');
    let method = start.next()?;
    let path = start.next()?;
    let version = start.next()?;
    if !matches!(method, "GET" | "HEAD")
        || !matches!(version, "HTTP/1.1" | "HTTP/1.0")
        || start.next().is_some()
        || !path.starts_with('/')
        || path.starts_with("//")
        || path
            .bytes()
            .any(|b| !b.is_ascii_graphic() || matches!(b, b'#' | b'\\'))
    {
        return None;
    }
    let (scheme, authority) = origin.split_once("://")?;
    let default = if scheme == "https" { 443 } else { 80 };
    let mut host_seen = false;
    let mut headers = Vec::new();
    for line in lines {
        let (key, value) = line.split_once(':')?;
        if !header_name(key) || value.bytes().any(|b| b.is_ascii_control() && b != b'\t') {
            return None;
        }
        let value = value.trim();
        match key.to_ascii_lowercase().as_str() {
            "host" => {
                if host_seen
                    || !(value.eq_ignore_ascii_case(authority)
                        || value.eq_ignore_ascii_case(&format!("{authority}:{default}"))
                        || authority
                            .split_once(':')
                            .is_some_and(|(host, _)| value.eq_ignore_ascii_case(host)))
                {
                    return None;
                }
                host_seen = true;
            }
            "connection"
                if value.eq_ignore_ascii_case("close")
                    || value.eq_ignore_ascii_case("keep-alive") => {}
            "content-length" if value == "0" => {}
            "connection"
            | "content-length"
            | "transfer-encoding"
            | "upgrade"
            | "proxy-authorization"
            | "proxy-connection"
            | "trailer"
            | "te"
            | "expect" => return None,
            _ if headers.len() < 128 => headers.push((key.to_owned(), value.to_owned())),
            _ => return None,
        }
    }
    if !host_seen && version == "HTTP/1.1" {
        return None;
    }
    Some(HttpData {
        url: format!("{origin}{path}"),
        method: method.into(),
        headers,
        body: None,
        connect_timeout_ms: None,
        read_timeout_ms: (timeout > 0).then_some(timeout),
        proxy: None,
        follow_redirects: Some(false),
        use_caches: Some(false),
        pool_epoch: 0,
        client_identity: Vec::new(),
    })
}

fn wire(vm: &mut Vm, response: HttpResp, head: bool) -> R {
    if !(100..=599).contains(&response.code)
        || response.message.len() > 512
        || response.message.contains(['\r', '\n'])
    {
        return Err(ioe(vm, "invalid HTTP response"));
    }
    let mut text = format!("HTTP/1.1 {} {}\r\n", response.code, response.message);
    for (key, value) in response.headers {
        if key.eq_ignore_ascii_case("connection")
            || key.eq_ignore_ascii_case("transfer-encoding")
            || (!head && key.eq_ignore_ascii_case("content-length"))
        {
            continue;
        }
        if !header_name(&key)
            || value.contains(['\r', '\n'])
            || text.len() + key.len() + value.len() > LIMIT
        {
            return Err(ioe(vm, "invalid HTTP response header"));
        }
        text.push_str(if key.eq_ignore_ascii_case("location") {
            "Location"
        } else {
            &key
        });
        text.push_str(": ");
        text.push_str(&value);
        text.push_str("\r\n");
    }
    let mut body = response.body.unwrap_or_default();
    if head {
        body.clear();
    } else {
        text.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    text.push_str("Connection: close\r\n\r\n");
    let len = body.len();
    let total = len
        .checked_add(text.len())
        .ok_or_else(|| ioe(vm, "response overflow"))?;
    vm.execution.check_allocation(total).map_err(nat_fatal)?;
    body.try_reserve_exact(text.len())
        .map_err(|_| ioe(vm, "response too large"))?;
    body.resize(total, 0);
    body.copy_within(..len, text.len());
    body[..text.len()].copy_from_slice(text.as_bytes());
    byte_input(vm, body.into())
}

pub(super) fn exchange(vm: &mut Vm, socket: JValue) -> R {
    let Some(Native::GuestSocket {
        origin: Some(origin),
        output,
        timeout,
        connect_timeout,
        ..
    }) = payload(vm, socket)
    else {
        return Err(ioe(vm, "not an HTTP socket"));
    };
    let output = *output;
    let Some(Native::LimitedOutputStream {
        bytes,
        limit: LIMIT,
    }) = payload(vm, output)
    else {
        return Err(ioe(vm, "socket exchange already started"));
    };
    let Some(mut req) = request(origin, bytes, *timeout) else {
        return Err(ioe(vm, "expected one HTTP GET or HEAD"));
    };
    req.connect_timeout_ms = (*connect_timeout > 0).then_some(*connect_timeout);
    let head = req.method == "HEAD";
    // Seal before yielding to the broker; other fibers cannot replay this operation.
    seal(vm, output);
    let response = http::checked_request(vm, req)?;
    let stream = wire(vm, response, head)?;
    let Some(Native::GuestSocket {
        input,
        closed: false,
        ..
    }) = payload_mut(vm, socket)
    else {
        return Err(ioe(vm, "socket closed during exchange"));
    };
    *input = stream;
    Ok(stream)
}

pub(super) fn seal(vm: &mut Vm, output: JValue) {
    if let Some(Native::LimitedOutputStream { bytes, limit }) = payload_mut(vm, output) {
        *bytes = Vec::new();
        *limit = 0;
    }
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    [SOCKET]
        instance "<init>" "()V" => unconnected;
        instance "connect" ["(Ljava/net/SocketAddress;I)V","(Ljava/net/SocketAddress;)V"] => connect_address;
        instance "setKeepAlive" "(Z)V" => keep_alive;
        instance "getKeepAlive" "()Z" => keep_alive;
        instance "getInetAddress" "()Ljava/net/InetAddress;" => peer;
        instance "isConnected" "()Z" => |vm,a| {
            require_payload!(vm,a[0]=>Native::GuestSocket{port,..});
            Ok(JValue::Int(i32::from(*port!=0)))
        };
        instance "<init>" "(Ljava/lang/String;I)V" => connect::<false>;
    ["Ljavax/net/ssl/HttpsURLConnection;"] static "getDefaultSSLSocketFactory" "()Ljavax/net/ssl/SSLSocketFactory;" => factory;
    [FACTORY] instance "createSocket" "(Ljava/lang/String;I)Ljava/net/Socket;" => connect::<true>;
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::permission::{NetworkPermission, Permission};
    use std::rc::Rc;
    #[test]
    fn brokered_socket_delivers_redirect_once_and_honors_scope() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let host = vm.alloc_string("media.example");
        let factory = vm
            .invoke_static(
                "Ljavax/net/ssl/HttpsURLConnection;",
                "getDefaultSSLSocketFactory",
                "()Ljavax/net/ssl/SSLSocketFactory;",
                vec![],
            )
            .unwrap();
        assert!(connect::<true>(&mut vm, &[factory, host, JValue::Int(443)]).is_err());
        vm.perms
            .grant(Permission::Network(NetworkPermission::Connect(
                "media.example:443".into(),
            )));
        let socket = vm
            .invoke_virtual_args(
                factory,
                "createSocket",
                "(Ljava/lang/String;I)Ljava/net/Socket;",
                vec![host, JValue::Int(443)],
            )
            .unwrap();
        vm.invoke_virtual_args(socket, "setSoTimeout", "(I)V", vec![JValue::Int(4200)])
            .unwrap();
        let calls = Rc::new(std::cell::Cell::new(0));
        let counter = calls.clone();
        vm.http = Some(Rc::new(move |r| {
            counter.set(counter.get() + 1);
            assert_eq!(r.url, "https://media.example/sample?a=1");
            assert_eq!(r.method, "GET");
            assert_eq!(r.read_timeout_ms, Some(4200));
            assert_eq!(r.follow_redirects, Some(false));
            assert_eq!(r.headers, vec![("Accept".into(), "*/*".into())]);
            let mut response = HttpResp::ok("");
            response.code = 302;
            response.message = "Found".into();
            response.headers = vec![("location".into(), "/audio".into())];
            Ok(response)
        }));
        let output = vm
            .invoke_virtual_args(
                socket,
                "getOutputStream",
                "()Ljava/io/OutputStream;",
                vec![],
            )
            .unwrap();
        let data=b"GET /sample?a=1 HTTP/1.1\r\nHost: media.example\r\nAccept: */*\r\nConnection: close\r\n\r\n";
        let array = alloc_arr(&mut vm, "B", data.len(), || {
            ArrayData::Byte(data.iter().map(|b| *b as i8).collect())
        })
        .unwrap();
        vm.invoke_virtual_args(output, "write", "([B)V", vec![array])
            .unwrap();
        vm.invoke_virtual_args(output, "flush", "()V", vec![])
            .unwrap();
        vm.gc(&[socket.as_obj()]);
        let input = vm
            .invoke_virtual_args(socket, "getInputStream", "()Ljava/io/InputStream;", vec![])
            .unwrap();
        assert_eq!(
            input,
            vm.invoke_virtual_args(socket, "getInputStream", "()Ljava/io/InputStream;", vec![])
                .unwrap()
        );
        assert_eq!(calls.get(), 1);
        let reader = alloc(&mut vm, "Ljava/io/InputStreamReader;", Native::Opaque).unwrap();
        vm.invoke_virtual_args(reader, "<init>", "(Ljava/io/InputStream;)V", vec![input])
            .unwrap();
        let buffer = alloc(&mut vm, "Ljava/io/BufferedReader;", Native::Opaque).unwrap();
        vm.invoke_virtual_args(buffer, "<init>", "(Ljava/io/Reader;)V", vec![reader])
            .unwrap();
        for line in [
            "HTTP/1.1 302 Found",
            "Location: /audio",
            "Content-Length: 0",
            "Connection: close",
            "",
        ] {
            let value = vm
                .invoke_virtual_args(buffer, "readLine", "()Ljava/lang/String;", vec![])
                .unwrap();
            assert_eq!(jstr(&mut vm, value).unwrap(), line);
        }
        vm.invoke_virtual_args(socket, "close", "()V", vec![])
            .unwrap();
        assert!(exchange(&mut vm, socket).is_err());
    }

    #[test]
    fn socket_rejects_mismatched_destination_and_ambiguous_framing() {
        for headers in [
            "Host: other.example",
            "Host: media.example\r\nHost: media.example",
            "Host: media.example\r\nTransfer-Encoding: chunked",
            "Host: media.example\r\nContent-Length: 5",
            "Host: media.example\r\n\r\nGET / HTTP/1.1",
        ] {
            let data = format!("GET / HTTP/1.1\r\n{headers}\r\n\r\n");
            assert!(request("https://media.example", data.as_bytes(), 0).is_none());
        }
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        vm.perms
            .grant(Permission::Network(NetworkPermission::Connect(
                "media.example:80".into(),
            )));
        let host = vm.alloc_string("media.example");
        let socket = alloc(&mut vm, SOCKET, Native::Opaque).unwrap();
        vm.invoke_virtual_args(
            socket,
            "<init>",
            "(Ljava/lang/String;I)V",
            vec![host, JValue::Int(80)],
        )
        .unwrap();
        let output = vm
            .invoke_virtual_args(
                socket,
                "getOutputStream",
                "()Ljava/io/OutputStream;",
                vec![],
            )
            .unwrap();
        assert!(append_bytes_bounded(&mut vm, output, &vec![0; LIMIT + 1]).is_err());
        append_bytes_bounded(&mut vm, output, b"HEAD / HTTP/1.0\r\n\r\n").unwrap();
        vm.http = Some(Rc::new(|r| {
            assert_eq!(r.url, "http://media.example/");
            assert_eq!(r.method, "HEAD");
            Ok(HttpResp::ok("not returned"))
        }));
        let input = exchange(&mut vm, socket).unwrap();
        let Some(Native::ByteArrayInputStream { bytes, .. }) = payload(&vm, input) else {
            panic!()
        };
        assert!(bytes.ends_with(b"\r\n\r\n"));
    }
}
