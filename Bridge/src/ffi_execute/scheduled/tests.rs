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
                && std::slice::from_raw_parts(request.proxy_kind.data, request.proxy_kind.length)
                    == b"socks5"
                && std::slice::from_raw_parts(request.proxy_host.data, request.proxy_host.length)
                    == b"proxy.invalid"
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
