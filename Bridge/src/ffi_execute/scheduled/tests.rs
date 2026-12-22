use super::*;
use crate::status::{BROWSER, SOCKET};
use dexvm::vm::native::http::HttpData;
use std::sync::mpsc;
use std::task::Waker;

#[test]
fn direct_command_yields_to_its_driver() {
    use crate::pending::{build, Step};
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
    let mut run = build(host, move |mut host| {
        install(&mut host, submit, user, BROWSER).unwrap();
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
fn identity_framing_rejects_truncation_and_excess_before_submission() {
    assert_eq!(identity_size(&[]), Some(0));
    assert_eq!(identity_size(&[vec![1]]), None);
    assert_eq!(identity_size(&[vec![1], vec![]]), None);
    assert_eq!(identity_size(&vec![vec![1]; MAX_IDENTITY_PARTS + 1]), None);
    assert_eq!(
        identity_size(&[vec![1], vec![0; MAX_IDENTITY_PART_BYTES + 1]]),
        None
    );
    let mut parts = vec![vec![1; MAX_IDENTITY_PART_BYTES]; 4];
    assert_eq!(identity_size(&parts), Some(MAX_IDENTITY_BYTES));
    parts.push(vec![1]);
    assert_eq!(identity_size(&parts), None);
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
                && request.pool_epoch == 87
                && request.client_identity_count == 3
                && std::slice::from_raw_parts(
                    request.client_identity,
                    request.client_identity_count,
                )
                .iter()
                .map(|part| std::slice::from_raw_parts(part.data, part.length))
                .eq([&[0, 255][..], &[1], &[2]])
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
        pool_epoch: 87,
        client_identity: vec![vec![0, 255], vec![1], vec![2]],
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
    assert_eq!(reply.unwrap().body.unwrap(), [0, 255, 0]);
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
        pool_epoch: 0,
        client_identity: vec![],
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
    assert_eq!(reply.unwrap_err(), TransportFailure::Cancelled);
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
    install(&mut host, submit, 0, SOCKET).unwrap();
    assert!(host.browser.is_none() && host.environment.is_none() && host.http.is_none());
    assert!(host.events.is_none() && host.guest_media.is_none());
    let mut host = super::super::host::HostCapabilities::default();
    host.submit = Some(transport(Some(submit), 0, crate::status::ALL_SERVICES));
    host.suspend = Some(Arc::new(|_, _| panic!()));
    install(&mut host, submit, 0, crate::status::ALL_SERVICES).unwrap();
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

#[test]
fn http_completion_distinguishes_empty_malformed_and_server_replies() {
    fn complete(header: &[u8]) -> crate::host::HttpResult {
        let owner = Arc::new(());
        let (tx, rx) = mpsc::channel();
        let ticket = Ticket::Http(
            Box::new(move |reply| tx.send(reply).unwrap()),
            Arc::downgrade(&owner),
        );
        // SAFETY: the ticket is consumed exactly once, with a live header and no body.
        unsafe {
            er_runtime_complete_v1(
                Box::into_raw(Box::new(ticket)).cast(),
                header.as_ptr(),
                header.len(),
                ptr::null(),
                0,
                0,
            )
        };
        let Reply::Http(result) = rx.try_recv().unwrap() else {
            panic!("expected HTTP completion")
        };
        result
    }
    assert_eq!(complete(&[]).unwrap_err(), TransportFailure::Network);
    assert_eq!(complete(&[2]).unwrap_err(), TransportFailure::InvalidReply);
    let mut header = [0; 8];
    header[..2].copy_from_slice(&599u16.to_be_bytes());
    assert_eq!(complete(&header).unwrap().code, 599);
}
