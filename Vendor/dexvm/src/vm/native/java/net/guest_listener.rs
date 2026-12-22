//! VM-local loopback listeners for host-owned HTTP requests. No OS sockets.

use crate::vm::native::*;
use crate::vm::scheduler;
use std::time::{Duration, Instant};

const LISTENER: &str = "Ljava/net/ServerSocket;";
const SOCKET: &str = "Ljava/net/Socket;";
const BUFFERED: &str = "Ljava/io/BufferedInputStream;";
const MAXIMUM_LISTENERS: usize = 8;
const MAXIMUM_PENDING: usize = 16;
const MAXIMUM_RESPONSE: usize = 512 * 1024;

fn denied(vm: &mut Vm, reason: &str) -> NatErr {
    guest_exception(vm, "Ljava/net/BindException;", reason)
}

fn unbound(vm: &mut Vm, a: &[JValue]) -> R {
    let id = receiver_id(vm, a)?;
    if matches!(payload(vm, a[0]), Some(Native::GuestListener { .. })) {
        return Err(denied(vm, "listener already initialized"));
    }
    vm.arena.objects[id as usize].native = Some(Native::GuestListener {
        port: 0,
        timeout: 0,
        reuse_address: false,
        pending: Default::default(),
        capacity: 0,
        closed: false,
    });
    Ok(JValue::Null)
}

fn bind_address(vm: &mut Vm, a: &[JValue]) -> R {
    let port = if a[1].is_null_ref() {
        0
    } else {
        let (host, port) = super::proxy::endpoint(vm, a[1])?;
        if !matches!(host.as_str(), "127.0.0.1" | "localhost" | "0.0.0.0") {
            return Err(denied(vm, "guest listeners must bind to loopback"));
        }
        port
    };
    bind(
        vm,
        &[
            a[0],
            JValue::Int(port),
            a.get(2).copied().unwrap_or(JValue::Int(50)),
        ],
    )
}

fn bind(vm: &mut Vm, args: &[JValue]) -> R {
    let (timeout, reuse_address) = match payload(vm, args[0]) {
        Some(Native::GuestListener {
            port: 0,
            closed: false,
            timeout,
            reuse_address,
            ..
        }) => (*timeout, *reuse_address),
        Some(Native::GuestListener { .. }) => {
            return Err(denied(vm, "guest listener closed or already bound"))
        }
        _ => (0, false),
    };
    // Wildcard addresses name only this VM's private loopback namespace.
    if let Some(address) = args.get(3).filter(|v| !v.is_null_ref()) {
        if !matches!(payload(vm,*address), Some(Native::Str(host)) if matches!(host.as_str(),"127.0.0.1"|"localhost"|"0.0.0.0"))
        {
            return Err(denied(vm, "guest listeners must bind to loopback"));
        }
    }
    let Some(listeners) = vm.guest_listeners.as_ref() else {
        return Err(denied(
            vm,
            "this guest invocation cannot bind a listening socket",
        ));
    };
    if listeners.len() >= MAXIMUM_LISTENERS {
        return Err(denied(vm, "guest listener limit"));
    }
    let port = match u16::try_from(args[1].as_int()) {
        Ok(0) => (49_152..=u16::MAX).find(|port| !listeners.contains_key(port)),
        Ok(port) if !listeners.contains_key(&port) => Some(port),
        _ => None,
    };
    let Some(port) = port else {
        return Err(denied(vm, "guest port unavailable"));
    };
    let capacity = usize::try_from(args.get(2).map_or(50, JValue::as_int))
        .unwrap_or_default()
        .clamp(1, MAXIMUM_PENDING);
    let id = args[0].as_obj();
    vm.arena.objects[id as usize].native = Some(Native::GuestListener {
        port,
        timeout,
        reuse_address,
        pending: Default::default(),
        capacity,
        closed: false,
    });
    vm.guest_listeners.as_mut().unwrap().insert(port, id);
    Ok(JValue::Null)
}

fn accept(vm: &mut Vm, args: &[JValue]) -> R {
    let until = match payload(vm, args[0]) {
        Some(Native::GuestListener { port: 0, .. }) => {
            return Err(ioe(vm, "guest listener not bound"))
        }
        Some(Native::GuestListener { timeout, .. }) if *timeout > 0 => {
            Some(Instant::now() + Duration::from_millis(u64::from(*timeout)))
        }
        _ => None,
    };
    loop {
        match payload_mut(vm, args[0]) {
            Some(Native::GuestListener {
                pending,
                closed: false,
                ..
            }) => {
                if let Some(socket) = pending.pop_front() {
                    return Ok(socket);
                }
            }
            _ => return Err(ioe(vm, "guest listener closed")),
        }
        if let Some(deadline) = until {
            if Instant::now() >= deadline {
                return Err(guest_exception(
                    vm,
                    "Ljava/net/SocketTimeoutException;",
                    "accept timed out",
                ));
            }
            scheduler::wait_on_until(vm, args[0].as_obj(), deadline)?;
        } else {
            scheduler::wait_on(vm, args[0].as_obj())?;
        }
    }
}

fn port(vm: &mut Vm, args: &[JValue]) -> R {
    let port = match payload(vm, args[0]) {
        Some(Native::GuestListener { port, .. } | Native::GuestSocket { port, .. }) => {
            if *port == 0 {
                -1
            } else {
                i32::from(*port)
            }
        }
        _ => -1,
    };
    Ok(JValue::Int(port))
}

fn is_closed(vm: &mut Vm, args: &[JValue]) -> R {
    let closed = matches!(
        payload(vm, args[0]),
        Some(Native::GuestListener { closed: true, .. } | Native::GuestSocket { closed: true, .. })
    );
    Ok(JValue::Int(i32::from(closed)))
}

fn close(vm: &mut Vm, args: &[JValue]) -> R {
    if let Some(Native::GuestSocket {
        origin: Some(_),
        output,
        ..
    }) = payload(vm, args[0])
    {
        super::http_socket::seal(vm, *output);
    }
    let listener_port = match payload_mut(vm, args[0]) {
        Some(Native::GuestListener { port, closed, .. }) => {
            *closed = true;
            Some(*port)
        }
        Some(Native::GuestSocket { closed, .. }) => {
            *closed = true;
            None
        }
        _ => return Ok(JValue::Null),
    };
    if let Some(port) = listener_port {
        if let Some(listeners) = &mut vm.guest_listeners {
            if listeners.get(&port) == Some(&args[0].as_obj()) {
                listeners.remove(&port);
            }
        }
    }
    scheduler::notify_for(vm, args[0].as_obj())?;
    Ok(JValue::Null)
}

fn reuse(vm: &mut Vm, a: &[JValue]) -> R {
    let flag = match payload_mut(vm, a[0]) {
        Some(
            Native::GuestListener {
                closed: false,
                reuse_address,
                ..
            }
            | Native::GuestSocket {
                closed: false,
                reuse_address,
                ..
            },
        ) => reuse_address,
        _ => return Err(ioe(vm, "guest socket closed")),
    };
    if let Some(value) = a.get(1) {
        *flag = value.as_int() != 0;
        Ok(JValue::Null)
    } else {
        Ok(JValue::Int(i32::from(*flag)))
    }
}

fn read_timeout(vm: &mut Vm, a: &[JValue]) -> R {
    let slot = match payload_mut(vm, a[0]) {
        Some(
            Native::GuestListener {
                closed: false,
                timeout,
                ..
            }
            | Native::GuestSocket {
                closed: false,
                timeout,
                ..
            },
        ) => timeout,
        _ => return Err(ioe(vm, "guest socket closed")),
    };
    if let Some(value) = a.get(1) {
        if value.as_int() < 0 {
            return Err(iae(vm, "negative timeout"));
        }
        *slot = value.as_int() as u32;
        Ok(JValue::Null)
    } else {
        Ok(JValue::Int(*slot as i32))
    }
}

fn input(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::GuestSocket { port: 0, .. }) => Err(ioe(vm, "guest socket not connected")),
        Some(Native::GuestSocket {
            origin: Some(_),
            input: JValue::Null,
            closed: false,
            ..
        }) => super::http_socket::exchange(vm, args[0]),
        Some(Native::GuestSocket {
            input,
            closed: false,
            ..
        }) => Ok(*input),
        _ => Err(ioe(vm, "guest socket closed")),
    }
}

fn output(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::GuestSocket { port: 0, .. }) => Err(ioe(vm, "guest socket not connected")),
        Some(Native::GuestSocket {
            output,
            closed: false,
            ..
        }) => Ok(*output),
        _ => Err(ioe(vm, "guest socket closed")),
    }
}

fn buffer(vm: &mut Vm, args: &[JValue]) -> R {
    if args.get(2).is_some_and(|size| size.as_int() <= 0) {
        return Err(iae(vm, "buffer size must be positive"));
    }
    vm.arena.objects[args[0].as_obj() as usize].native = Some(Native::StreamDelegate(args[1]));
    Ok(JValue::Null)
}

fn read(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(Native::StreamDelegate(input)) = payload(vm, args[0]) else {
        return Err(ioe(vm, "stream closed"));
    };
    inv_virt(vm, *input, "read", "()I", &[])
}

fn parse_endpoint(url: &str) -> Option<(&str, u16, &str)> {
    let address = url.strip_prefix("http://")?;
    let (authority, path) = address.split_at(address.find('/')?);
    let (host, port) = authority.split_once(':')?;
    if !matches!(host, "127.0.0.1" | "localhost")
        || path.len() > 4096
        || path
            .bytes()
            .any(|byte| byte <= b' ' || byte >= 127 || byte == b'#' || byte == b'\\')
    {
        return None;
    }
    Some((authority, port.parse().ok()?, path))
}

impl Vm {
    /// Enables listener emulation for a host operation that owns all incoming requests.
    pub fn enable_guest_loopback(&mut self) {
        self.guest_listeners.get_or_insert_with(Default::default);
    }

    pub fn owns_guest_endpoint(&self, url: &str) -> bool {
        parse_endpoint(url).is_some_and(|(_, port, _)| {
            self.guest_listeners
                .as_ref()
                .is_some_and(|set| set.contains_key(&port))
        })
    }

    /// Request a response from this interpreter's registered listener. Accept and
    /// socket close run through the scheduler on this same interpreter thread.
    pub fn request_guest_playlist(&mut self, url: &str) -> Result<Option<Vec<u8>>, JvmError> {
        self.request_guest_http(url, None, MAXIMUM_RESPONSE)
    }

    /// Fetch one bounded, inclusive range without exposing arbitrary HTTP headers.
    pub fn request_guest_range(
        &mut self,
        url: &str,
        start: u64,
        end: u64,
    ) -> Result<Option<Vec<u8>>, JvmError> {
        if end < start || end - start >= 256 * 1024 || end > i64::MAX as u64 {
            return Ok(None);
        }
        self.request_guest_http(url, Some((start, end)), MAXIMUM_RESPONSE)
    }

    /// One complete, bounded segment for a registered virtual listener.
    pub fn request_guest_media(&mut self, url: &str) -> Result<Option<Vec<u8>>, JvmError> {
        self.request_guest_http(url, None, 2 * 1024 * 1024)
    }

    fn request_guest_http(
        &mut self,
        url: &str,
        range: Option<(u64, u64)>,
        limit: usize,
    ) -> Result<Option<Vec<u8>>, JvmError> {
        let Some((authority, port, path)) = parse_endpoint(url) else {
            return Ok(None);
        };
        let Some(listener) = self
            .guest_listeners
            .as_ref()
            .and_then(|set| set.get(&port))
            .copied()
        else {
            return Ok(None);
        };
        if !scheduler::active(self) {
            return Ok(None);
        }
        let listener = JValue::Obj(listener);
        let available = matches!(payload(self, listener), Some(Native::GuestListener { pending, capacity, closed: false, .. }) if pending.len() < *capacity);
        if !available {
            return Ok(None);
        }
        let range = range
            .map(|(start, end)| format!("Range: bytes={start}-{end}\r\n"))
            .unwrap_or_default();
        let request =
            format!("GET {path} HTTP/1.1\r\nHost: {authority}\r\n{range}Connection: close\r\n\r\n");
        let input = alloc(
            self,
            "Ljava/io/ByteArrayInputStream;",
            Native::ByteArrayInputStream {
                bytes: request.into_bytes().into(),
                pos: 0,
            },
        )?;
        self.with_native_roots(&[input], |vm, _| {
            let output = alloc(
                vm,
                "Ljava/io/OutputStream;",
                Native::LimitedOutputStream {
                    bytes: Vec::new(),
                    limit,
                },
            )?;
            let socket = alloc(
                vm,
                SOCKET,
                Native::GuestSocket {
                    origin: None,
                    connect_timeout: 0,
                    keep_alive: false,
                    reuse_address: false,
                    timeout: 0,
                    tcp_no_delay: false,
                    port,
                    input,
                    output,
                    closed: false,
                },
            )?;
            if let Some(Native::GuestListener { pending, .. }) = payload_mut(vm, listener) {
                pending.push_back(socket);
            }
            scheduler::notify_for(vm, listener.as_obj())?;
            let deadline = Instant::now() + Duration::from_secs(8);
            while Instant::now() < deadline {
                if matches!(
                    payload(vm, socket),
                    Some(Native::GuestSocket { closed: true, .. })
                ) {
                    return Ok(match payload_mut(vm, output) {
                        Some(Native::LimitedOutputStream { bytes, .. }) => {
                            Some(std::mem::take(bytes))
                        }
                        _ => None,
                    });
                }
                scheduler::wait_on_until(vm, socket.as_obj(), deadline)?;
            }
            if let Some(Native::GuestListener { pending, .. }) = payload_mut(vm, listener) {
                pending.retain(|queued| *queued != socket);
            }
            close(vm, &[socket])?;
            Ok(None)
        })
        .map_err(Into::into)
    }
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    // VM-local streams already deliver bytes without TCP batching.
    [SOCKET]
        instance "setTcpNoDelay" "(Z)V" => |vm, a| {
            let Some(Native::GuestSocket {
                closed: false,
                tcp_no_delay,
                ..
            }) = payload_mut(vm, a[0])
            else {
                return Err(ioe(vm, "guest socket closed"));
            };
            *tcp_no_delay = a[1].as_int() != 0;
            Ok(JValue::Null)
        };
        instance "getTcpNoDelay" "()Z" => |vm, a| {
            let Some(Native::GuestSocket {
                closed: false,
                tcp_no_delay,
                ..
            }) = payload(vm, a[0])
            else {
                return Err(ioe(vm, "guest socket closed"));
            };
            Ok(JValue::Int(i32::from(*tcp_no_delay)))
        };
    [LISTENER]
        instance "<init>" "()V" => unbound;
        instance "bind" ["(Ljava/net/SocketAddress;I)V","(Ljava/net/SocketAddress;)V"] => bind_address;
        instance "isBound" "()Z" => |vm,a| Ok(JValue::Int(i32::from(port(vm,a)?.as_int()!=-1)));
        instance "getSoTimeout" "()I" => read_timeout;
        instance "setSoTimeout" "(I)V" => read_timeout;
        instance "getReuseAddress" "()Z" => reuse;
        instance "setReuseAddress" "(Z)V" => reuse;
        instance "<init>" ["(I)V", "(II)V", "(IILjava/net/InetAddress;)V"] => bind;
        instance "getLocalPort" "()I" => port;
        instance "isClosed" "()Z" => is_closed;
        instance "accept" "()Ljava/net/Socket;" => rooted_native!(accept);
        instance "close" "()V" => rooted_native!(close);
    [SOCKET]
        instance "getLocalPort" "()I" => port;
        instance "isClosed" "()Z" => is_closed;
        instance "getInputStream" "()Ljava/io/InputStream;" => input;
        instance "getOutputStream" "()Ljava/io/OutputStream;" => output;
        instance "getSoTimeout" "()I" => read_timeout;
        instance "setSoTimeout" "(I)V" => read_timeout;
        instance "getReuseAddress" "()Z" => reuse;
        instance "setReuseAddress" "(Z)V" => reuse;
        instance "close" "()V" => rooted_native!(close);
    [BUFFERED]
        instance "<init>" ["(Ljava/io/InputStream;I)V", "(Ljava/io/InputStream;)V"] => buffer;
        instance "read" "()I" => rooted_native!(read);
};

#[cfg(test)]
mod tests {
    use super::*;

    const HANDLER: &str = "Ltest/LoopbackHandler;";
    const RESPONSE: &[u8] = b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\nHLS";

    fn handler(vm: &mut Vm, args: &[JValue]) -> R {
        require_payload!(vm, args[0] => Native::List(values));
        let listener = values[0];
        loop {
            let socket = accept(vm, &[listener])?;
            vm.with_native_roots(&[socket], |vm, _| {
                let request = input(vm, &[socket])?;
                assert_eq!(
                    inv_virt(vm, request, "read", "()I", &[])?,
                    JValue::Int(i32::from(b'G'))
                );
                let Some(Native::ByteArrayInputStream { bytes, .. }) = payload(vm, request) else {
                    panic!("missing request")
                };
                let wire = std::str::from_utf8(bytes).unwrap();
                assert!(wire.contains("Host: 127.0.0.1:"));
                assert_eq!(
                    wire.contains("Range: bytes=0-4095\r\n"),
                    wire.starts_with("GET /media ")
                );
                let response = output(vm, &[socket])?;
                append_bytes_bounded(vm, response, RESPONSE)?;
                close(vm, &[socket])
            })?;
        }
    }

    #[test]
    fn listener_keeps_vm_local_state_while_requests_and_handlers_overlap() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let class = vm.ensure_class_by_desc(LISTENER).unwrap();
        let listener = JValue::Obj(vm.alloc_instance(class).unwrap());
        let loopback = alloc(
            &mut vm,
            "Ljava/net/InetAddress;",
            Native::Str("127.0.0.1".into()),
        )
        .unwrap();
        let args = [listener, JValue::Int(0), JValue::Int(2), loopback];
        assert!(matches!(bind(&mut vm, &args), Err(NatErr::Throw(_))));
        vm.enable_guest_loopback();
        let public = alloc(
            &mut vm,
            "Ljava/net/InetAddress;",
            Native::Str("192.0.2.1".into()),
        )
        .unwrap();
        assert!(matches!(
            bind(&mut vm, &[listener, args[1], args[2], public]),
            Err(NatErr::Throw(_))
        ));
        vm.register_native(ne!(HANDLER, "run", "()V", true, rooted_native!(handler)))
            .unwrap();
        scheduler::run(
            &mut vm,
            std::sync::Arc::new(|_| panic!("guest listener must stay in the VM")),
            || {},
            move |vm| {
                bind(vm, &args)?;
                let address = format!(
                    "http://127.0.0.1:{}/master.m3u8",
                    port(vm, &[listener])?.as_int()
                );
                assert!(vm.owns_guest_endpoint(&address));
                let media = address.replace("master.m3u8", "media");
                assert!(vm.request_guest_range(&media, 3, 2)?.is_none());
                assert!(vm.request_guest_range(&media, 0, 262144)?.is_none());
                assert!(vm
                    .request_guest_range(&format!("{media}\r\nX: bad"), 0, 1)?
                    .is_none());
                assert!(vm
                    .request_guest_range("http://127.0.0.1:1/media", 0, 1)?
                    .is_none());
                let handler = alloc(vm, HANDLER, Native::List(vec![listener]))?;
                let class = vm.ensure_class_by_desc("Ljava/lang/Thread;")?;
                let thread = JValue::Obj(vm.alloc_instance(class)?);
                inv_virt(vm, thread, "<init>", "(Ljava/lang/Runnable;)V", &[handler])?;
                inv_virt(vm, thread, "start", "()V", &[])?;
                for _ in 0..2 {
                    assert_eq!(
                        vm.request_guest_playlist(&address)?.as_deref(),
                        Some(RESPONSE)
                    );
                }
                assert_eq!(
                    vm.request_guest_range(&media, 0, 4095)?.as_deref(),
                    Some(RESPONSE)
                );
                close(vm, &[listener])?;
                assert!(vm.request_guest_range(&media, 0, 4095)?.is_none());
                Ok(JValue::Null)
            },
        )
        .unwrap();
    }
}

#[test]
fn default_buffer_preserves_unsigned_bytes_and_eof() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let input = alloc(
        &mut vm,
        "Ljava/io/ByteArrayInputStream;",
        Native::ByteArrayInputStream {
            bytes: vec![0, 255].into(),
            pos: 0,
        },
    )
    .unwrap();
    let stream = alloc(&mut vm, BUFFERED, Native::Opaque).unwrap();
    vm.invoke_virtual_args(stream, "<init>", "(Ljava/io/InputStream;)V", vec![input])
        .unwrap();
    for expected in [0, 255, -1] {
        assert_eq!(
            vm.invoke_virtual_args(stream, "read", "()I", vec![])
                .unwrap()
                .as_int(),
            expected
        );
    }
}

#[test]
fn implicit_listener_address_is_invocation_local() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let class = vm.ensure_class_by_desc(LISTENER).unwrap();
    let listener = JValue::Obj(vm.alloc_instance(class).unwrap());
    assert!(matches!(
        bind(&mut vm, &[listener, JValue::Int(0)]),
        Err(NatErr::Throw(_))
    ));
    vm.enable_guest_loopback();
    bind(&mut vm, &[listener, JValue::Int(0)]).unwrap();
    let assigned = port(&mut vm, &[listener]).unwrap();
    assert!(assigned.as_int() >= 49152);
    let second = JValue::Obj(vm.alloc_instance(class).unwrap());
    assert!(matches!(
        bind(&mut vm, &[second, assigned, JValue::Int(4)]),
        Err(NatErr::Throw(_))
    ));
    close(&mut vm, &[listener]).unwrap();
    bind(&mut vm, &[second, assigned, JValue::Int(4)]).unwrap();
}

#[cfg(test)]
#[path = "endpoint_tests.rs"]
mod endpoint_tests;
