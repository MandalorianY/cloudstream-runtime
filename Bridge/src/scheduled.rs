//! Submission borrows inputs. Only the channel completion crosses the call boundary.
use super::{buffer, unavailable, RuntimeBuffer, MAX_HTTP_CALLBACK_BYTES};
use dexvm::vm::scheduler::{Completion, Reply, Submission, Submit};
use std::{
    ffi::c_void,
    ptr,
    sync::{Arc, Weak},
};

include!("http_request.rs");

pub type Start =
    unsafe extern "C" fn(*const HttpRequest, *const RuntimeBuffer, *mut c_void, *mut c_void);
enum Ticket {
    Http(Completion, Weak<()>),
    Command(Completion),
    Media(Box<dyn FnOnce(Option<u16>) + Send>),
}

fn span(bytes: &[u8]) -> RuntimeBuffer {
    RuntimeBuffer {
        data: bytes.as_ptr(),
        length: bytes.len(),
    }
}

use dexvm::vm::scheduler::Suspend;
use std::{
    sync::Mutex,
    task::Waker,
    time::{Duration, Instant},
};

struct Slot<T> {
    value: Option<T>,
    wake: Option<Waker>,
}
fn exchange<T: Send + 'static>(
    cancelled: &super::host::Cancellation,
    suspend: &Suspend,
    start: impl FnOnce(Box<dyn FnOnce(T) + Send>),
) -> Option<T> {
    if cancelled() {
        return None;
    }
    let slot = Arc::new(Mutex::new(Slot {
        value: None,
        wake: None,
    }));
    let weak = Arc::downgrade(&slot);
    start(Box::new(move |value| {
        if let Some(slot) = weak.upgrade() {
            let wake = {
                let mut slot = slot.lock().unwrap();
                slot.value = Some(value);
                slot.wake.take()
            };
            if let Some(w) = wake {
                w.wake()
            }
        }
    }));
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        if cancelled() || Instant::now() >= deadline {
            return None;
        }
        if let Some(v) = slot.lock().unwrap().value.take() {
            return Some(v);
        }
        let mut ready = std::pin::pin!(std::future::poll_fn(|cx| {
            let mut slot = slot.lock().unwrap();
            if slot.value.is_some() {
                std::task::Poll::Ready(())
            } else {
                slot.wake = Some(cx.waker().clone());
                std::task::Poll::Pending
            }
        }));
        suspend(
            ready.as_mut(),
            Some(
                deadline
                    .saturating_duration_since(Instant::now())
                    .min(Duration::from_millis(50)),
            ),
        );
    }
}

use crate::status::{BROWSER, ENVIRONMENT, EVENTS, HTTP, MEDIA, SOCKET};
pub(super) fn install(
    host: &mut super::host::HostCapabilities,
    start: Start,
    user: usize,
    services: u32,
) {
    let send = host.submit.clone().unwrap();
    let pump = host.suspend.clone().unwrap();
    let deadline = host.transport_deadline.clone();
    let check = host.cancelled.clone();
    let stopped: super::host::Cancellation = Arc::new(move || {
        check.as_ref().is_some_and(|f| f())
            || deadline
                .as_ref()
                .and_then(|d| d.get())
                .is_some_and(|d| Instant::now() >= *d)
    });
    if services & HTTP != 0 {
        let http = send.clone();
        let pump = pump.clone();
        let cancelled = stopped.clone();
        host.http = Some(Arc::new(move |request| {
            match exchange(&cancelled, &pump, |done| {
                http(Submission::Http(request), done)
            }) {
                Some(Reply::Http(reply)) => reply,
                _ => unavailable(),
            }
        }));
    }
    let command_pump = pump.clone();
    let cancelled = stopped.clone();
    let command: super::host::CommandTransport = Arc::new(move |request| {
        match exchange(&cancelled, &command_pump, |done| {
            send(Submission::Command(request), done)
        }) {
            Some(Reply::Command(reply)) => reply,
            _ => Err("host command unavailable".into()),
        }
    });
    if services & BROWSER != 0 {
        host.browser = Some(command.clone());
    }
    if services & SOCKET != 0 {
        host.websocket = Some(command.clone());
    }
    if services & ENVIRONMENT != 0 {
        host.environment = Some(command.clone());
    }
    let cancelled = stopped.clone();
    if services & MEDIA != 0 {
        host.guest_media = Some(Arc::new(move |frame| {
            exchange(&cancelled, &pump, |tx| {
                let ticket = Box::into_raw(Box::new(Ticket::Media(tx)));
                unsafe { start(ptr::null(), &span(frame), ticket.cast(), user as *mut _) };
            })
            .flatten()
        }));
    }
    let notify = move |data: &[u8]| unsafe {
        start(ptr::null(), &span(data), ptr::null_mut(), user as *mut _)
    };
    if services & EVENTS != 0 {
        host.events = Some(Arc::new(move |event| notify(event.to_string().as_bytes())));
    }
}

pub(super) fn transport(start: Option<Start>, user: usize, services: u32) -> Submit {
    let Some(start) = start else {
        return Arc::new(|_, _| unreachable!("no services enabled"));
    };
    transport_enabled(start, user, services)
}
fn transport_enabled(start: Start, user: usize, services: u32) -> Submit {
    // Each invocation owns its submitter. Outstanding C tickets must not
    // extend that lifetime or inherit a replacement invocation's owner.
    let owner = Arc::new(());
    Arc::new(move |input, finish| match input {
        Submission::Http(request) => {
            if services & HTTP == 0 {
                return finish(Reply::Http(unavailable()));
            }
            let body = request.body.as_deref();
            let proxy = request.proxy.as_ref();
            let size = request.headers.iter().fold(
                request.url.len() + request.method.len() + body.map_or(0, <[u8]>::len),
                |n, (key, value)| n.saturating_add(key.len() + value.len()),
            );
            if size.saturating_add(proxy.map_or(0, |p| p.host.len() + p.kind.len())) > 512 * 1024
                || request.headers.len() > 128
            {
                return finish(Reply::Http(unavailable()));
            }
            let headers: Vec<_> = request
                .headers
                .iter()
                .flat_map(|(key, value)| [span(key.as_bytes()), span(value.as_bytes())])
                .collect();
            let input = HttpRequest {
                proxy_kind: span(proxy.map_or("", |p| p.kind).as_bytes()),
                proxy_host: span(proxy.map_or("", |p| p.host.as_str()).as_bytes()),
                proxy_port: proxy.map_or(0, |p| p.port),
                url: span(request.url.as_bytes()),
                method: span(request.method.as_bytes()),
                body: body.map(span).unwrap_or(RuntimeBuffer {
                    data: ptr::null(),
                    length: 0,
                }),
                headers: headers.as_ptr(),
                header_count: request.headers.len(),
                connect_millis: request.connect_timeout_ms.map_or(-1, i64::from),
                read_millis: request.read_timeout_ms.map_or(-1, i64::from),
                follow_redirects: request.follow_redirects.unwrap_or(true).into(),
                use_caches: request.use_caches.unwrap_or(true).into(),
            };
            let ticket = Box::into_raw(Box::new(Ticket::Http(finish, Arc::downgrade(&owner))));
            unsafe { start(&input, ptr::null(), ticket.cast(), user as *mut _) };
        }
        Submission::Command(command) => {
            let bit = crate::profile::command_service(command);
            if services & bit == 0 {
                return finish(Reply::Command(Err("command unavailable".into())));
            }
            let mut bytes = Vec::new();
            if command["capability"] == "websocket" {
                bytes.push(1);
            }
            if serde_json::to_writer(&mut bytes, command).is_err() || bytes.len() > 512 * 1024 {
                return finish(Reply::Command(Err("command request limit".into())));
            }
            let ticket = Box::into_raw(Box::new(Ticket::Command(finish)));
            unsafe { start(ptr::null(), &span(&bytes), ticket.cast(), user as *mut _) };
        }
    })
}

/// # Safety
/// Consume a ticket once. Both borrowed spans must be readable until return.
/// has_body distinguishes an empty successful body from no response body.
#[no_mangle]
pub unsafe extern "C" fn er_runtime_complete_v1(
    ticket: *mut c_void,
    bytes: *const u8,
    len: usize,
    body: *const u8,
    size: usize,
    has_body: u8,
) {
    if ticket.is_null() {
        return;
    }
    match *Box::from_raw(ticket.cast::<Ticket>()) {
        Ticket::Media(tx) => {
            tx(buffer(bytes, len, 2)
                .ok()
                .and_then(|b| b.try_into().ok())
                .map(u16::from_be_bytes));
        }
        Ticket::Http(finish, owner) => {
            if owner.strong_count() == 0 {
                // Consume the C ticket and settle the Rust completion without
                // reading either borrowed span after its transport has retired.
                return finish(Reply::Http(unavailable()));
            }
            let reply = buffer(bytes, len, crate::status::HTTP_METADATA_BYTES)
                .ok()
                .and_then(|fields| {
                    let raw = match (has_body, size) {
                        (0, 0) => None,
                        (1, _) => Some(buffer(body, size, MAX_HTTP_CALLBACK_BYTES - len).ok()?),
                        _ => return None,
                    };
                    super::http_reply(fields, raw)
                })
                .unwrap_or_else(unavailable);
            finish(Reply::Http(reply));
        }
        Ticket::Command(finish) => {
            let reply = buffer(bytes, len, 1024 * 1024).and_then(|bytes| {
                serde_json::from_slice(bytes).map_err(|_| "invalid command response".to_owned())
            });
            finish(Reply::Command(reply));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dexvm::vm::native::http::HttpData;
    use std::sync::mpsc;

    #[test]
    fn direct_command_yields_to_its_driver() {
        use crate::pending::{Execution, Step};
        unsafe extern "C" fn submit(
            _: *const HttpRequest,
            _: *const RuntimeBuffer,
            ticket: *mut c_void,
            user: *mut c_void,
        ) {
            *user.cast::<*mut c_void>() = ticket;
        }
        let mut ticket = ptr::null_mut::<c_void>();
        let user = std::ptr::addr_of_mut!(ticket) as usize;
        let mut host = crate::host::HostCapabilities::default();
        host.submit = Some(transport(Some(submit), user, BROWSER));
        let mut run = Execution::build(host, move |mut host| {
            install(&mut host, submit, user, BROWSER);
            let value = host.browser.unwrap()(
                &serde_json::json!({"capability":"browser","command":{"op":"poll"}}),
            )?;
            Ok(value.to_string())
        })
        .unwrap();
        assert!(matches!(run.resume(Waker::noop()), Some(Step::Waiting(_))));
        assert!(!ticket.is_null());
        unsafe { er_runtime_complete_v1(ticket, b"{}".as_ptr(), 2, ptr::null(), 0, 0) };
        assert!(matches!(run.resume(Waker::noop()),Some(Step::Complete(Ok(s))) if s=="{}"));
    }
    #[test]
    fn typed_http_keeps_nuls_duplicates_and_late_completion_ownership() {
        struct State {
            valid: bool,
            ticket: *mut c_void,
        }
        unsafe extern "C" fn submit(
            input: *const HttpRequest,
            command: *const RuntimeBuffer,
            ticket: *mut c_void,
            user: *mut c_void,
        ) {
            let state = &mut *user.cast::<State>();
            state.ticket = ticket;
            if let Some(request) = input.as_ref() {
                let body = std::slice::from_raw_parts(request.body.data, request.body.length);
                state.valid = command.is_null()
                    && request.proxy_port == 1080
                    && std::slice::from_raw_parts(
                        request.proxy_kind.data,
                        request.proxy_kind.length,
                    ) == b"socks5"
                    && std::slice::from_raw_parts(
                        request.proxy_host.data,
                        request.proxy_host.length,
                    ) == b"proxy.invalid"
                    && body == [0, 0xff, 0]
                    && request.header_count == 2
                    && request.read_millis == 0
                    && request.connect_millis == -1
                    && request.follow_redirects == 0;
            }
        }
        let mut state = State {
            valid: false,
            ticket: ptr::null_mut(),
        };
        let request = HttpData {
            url: "https://fixture.invalid".into(),
            method: "POST".into(),
            headers: vec![("A".into(), "1".into()), ("A".into(), "2".into())],
            body: Some(vec![0, 255, 0]),
            proxy: Some(dexvm::vm::native::http::HttpProxy {
                kind: "socks5",
                host: "proxy.invalid".into(),
                port: 1080,
            }),
            connect_timeout_ms: None,
            read_timeout_ms: Some(0),
            follow_redirects: Some(false),
            use_caches: None,
        };
        let (send, receive) = mpsc::channel();
        let transport = transport(Some(submit), ptr::addr_of_mut!(state) as usize, 63);
        transport(
            Submission::Http(&request),
            Box::new(move |reply| {
                let _ = send.send(reply);
            }),
        );
        assert!(state.valid);
        drop(request);
        let bytes = &[0, 200, 0, 0, 0, 0, 0, 0];
        let mut body = [0, 255, 0];
        unsafe {
            er_runtime_complete_v1(
                state.ticket,
                bytes.as_ptr(),
                bytes.len(),
                body.as_ptr(),
                body.len(),
                1,
            )
        };
        body.fill(1);
        let Reply::Http(reply) = receive.recv().unwrap() else {
            panic!("wrong reply")
        };
        assert_eq!(reply.body.unwrap(), [0, 255, 0]);
        drop(transport);
    }

    #[test]
    fn retired_transport_settles_http_ticket_without_materializing_the_body() {
        unsafe extern "C" fn remember(
            _: *const HttpRequest,
            _: *const RuntimeBuffer,
            ticket: *mut c_void,
            user: *mut c_void,
        ) {
            *user.cast::<*mut c_void>() = ticket;
        }
        let mut ticket = ptr::null_mut::<c_void>();
        let submit = transport(Some(remember), ptr::addr_of_mut!(ticket) as usize, HTTP);
        let (send, receive) = mpsc::channel();
        let request = HttpData {
            url: "https://fixture.invalid".into(),
            method: "GET".into(),
            headers: Vec::new(),
            body: None,
            connect_timeout_ms: None,
            read_timeout_ms: None,
            proxy: None,
            follow_redirects: None,
            use_caches: None,
        };
        submit(
            Submission::Http(&request),
            Box::new(move |reply| {
                let _ = send.send(reply);
            }),
        );
        assert!(!ticket.is_null());
        drop(submit);
        let metadata = [0, 200, 0, 0, 0, 0, 0, 0];
        let body = b"valid late response";
        unsafe {
            er_runtime_complete_v1(
                ticket,
                metadata.as_ptr(),
                metadata.len(),
                body.as_ptr(),
                body.len(),
                1,
            );
        }
        let Reply::Http(reply) = receive.recv().unwrap() else {
            panic!("wrong reply")
        };
        assert_eq!(reply.code, 599);
        assert!(reply.body.is_none());
        assert!(matches!(
            receive.try_recv(),
            Err(mpsc::TryRecvError::Disconnected)
        ));
    }

    #[test]
    fn native_frames_and_scheduled_commands_use_the_same_submitter() {
        unsafe extern "C" fn submit(
            _: *const HttpRequest,
            command: *const RuntimeBuffer,
            ticket: *mut c_void,
            _: *mut c_void,
        ) {
            if ticket.is_null() {
                return;
            }
            let Some(command) = command.as_ref() else {
                return;
            };
            assert_eq!(*command.data, 1);
            er_runtime_complete_v1(
                ticket,
                command.data.add(1),
                command.length - 1,
                ptr::null(),
                0,
                0,
            )
        }
        let mut host = super::super::host::HostCapabilities::default();
        host.submit = Some(transport(Some(submit), 0, SOCKET));
        host.suspend = Some(Arc::new(|_, _| panic!()));
        install(&mut host, submit, 0, SOCKET);
        assert!(host.browser.is_none() && host.environment.is_none() && host.http.is_none());
        assert!(host.events.is_none() && host.guest_media.is_none());
        let mut host = super::super::host::HostCapabilities::default();
        host.submit = Some(transport(Some(submit), 0, crate::status::ALL_SERVICES));
        host.suspend = Some(Arc::new(|_, _| panic!()));
        install(&mut host, submit, 0, crate::status::ALL_SERVICES);
        let message = serde_json::json!({"capability":"websocket","command":{"op":"poll"}});
        assert_eq!(host.websocket.unwrap()(&message).unwrap(), message);
        let (tx, rx) = mpsc::channel();
        host.submit.unwrap()(
            Submission::Command(&message),
            Box::new(move |reply| tx.send(reply).unwrap()),
        );
        let Reply::Command(Ok(value)) = rx.recv().unwrap() else {
            panic!("wrong reply")
        };
        assert_eq!(message, value);
    }
}

#[cfg(test)]
impl HttpRequest {
    pub(super) fn url(&self) -> RuntimeBuffer {
        self.url
    }
}
