use crate::{
    install_scheduled,
    status::{BROWSER, HTTP, MEDIA},
    HostCapabilities, HttpResp,
};
use dexvm::vm::scheduler::Reply;
use std::{sync::Arc, task::Waker, time::Instant};

#[test]
fn cancelled_exchange_never_submits_or_suspends() {
    let mut host = HostCapabilities {
        cancelled: Some(Arc::new(|| true)),
        submit: Some(Arc::new(|_, _| panic!("cancelled submission"))),
        suspend: Some(Arc::new(|_, _| panic!("cancelled suspension"))),
        ..Default::default()
    };
    install_scheduled(&mut host, MEDIA, |_, _| panic!("cancelled media")).unwrap();
    assert_eq!(host.guest_media.unwrap()(b"frame"), None);
    assert!(host.browser.is_none() && host.http.is_none());
}

fn request() -> crate::HttpData {
    crate::HttpData {
        url: "https://example.invalid/".into(),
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
    }
}

#[test]
fn stopped_services_preserve_the_reason_without_submitting() {
    for (cancelled, reason) in [
        (true, "runtime cancelled"),
        (false, "transport deadline exceeded"),
    ] {
        let mut host = HostCapabilities {
            cancelled: Some(Arc::new(move || cancelled)),
            transport_deadline: Some(Arc::new(Instant::now().into())),
            submit: Some(Arc::new(|_, _| panic!("unexpected submission"))),
            suspend: Some(Arc::new(|_, _| panic!("unexpected suspension"))),
            ..Default::default()
        };
        install_scheduled(&mut host, HTTP | BROWSER, |_, _| unreachable!()).unwrap();
        let reply = host.http.unwrap()(&request());
        assert_eq!(reply.unwrap_err().message(), reason);
        assert_eq!(
            host.browser.unwrap()(&Default::default()).unwrap_err(),
            reason
        );
    }
}

#[test]
fn wrong_reply_is_not_an_unavailable_network() {
    let mut host = HostCapabilities {
        submit: Some(Arc::new(|_, done| {
            done(Reply::Command(Err("wrong".into())))
        })),
        suspend: Some(Arc::new(|_, _| unreachable!())),
        ..Default::default()
    };
    install_scheduled(&mut host, HTTP, |_, _| unreachable!()).unwrap();
    assert_eq!(
        host.http.unwrap()(&request()).unwrap_err().message(),
        "unexpected host reply type"
    );
}

#[test]
fn parked_http_cancels_once_and_ignores_late_completion() {
    use crate::resumable::{Execution, OperationKind, Step};
    use std::sync::atomic::{AtomicUsize, Ordering};
    for explicit in [true, false] {
        let (tx, rx) = std::sync::mpsc::channel();
        let stops = Arc::new(AtomicUsize::new(0));
        let count = stops.clone();
        let host = HostCapabilities {
            submit: Some(Arc::new(move |_, done| tx.send(done).unwrap())),
            cancel_http: Some(Arc::new(move || {
                count.fetch_add(1, Ordering::SeqCst);
            })),
            ..Default::default()
        };
        // SAFETY: the scheduled callback stays on the driver's stack. Only its ticket escapes.
        let mut execution = unsafe {
            Execution::build(host, |mut host| {
                install_scheduled(&mut host, HTTP, |_, _| unreachable!()).unwrap();
                host.http.unwrap()(&request()).unwrap_err().message()
            })
        }
        .unwrap();
        assert!(matches!(
            execution.resume(Waker::noop()),
            Some(Step::Waiting(_))
        ));
        assert_eq!(execution.pending(), [(1, OperationKind::Http)]);
        let finish = rx.try_recv().unwrap();
        if explicit {
            execution.cancel();
            execution.cancel();
            assert!(execution.pending().is_empty());
            assert!(
                matches!(execution.resume(Waker::noop()), Some(Step::Complete(reason)) if reason == "runtime cancelled")
            );
        }
        drop(execution);
        assert_eq!(stops.load(Ordering::SeqCst), 1);
        std::thread::spawn(move || finish(Reply::Http(Ok(HttpResp::ok("late")))))
            .join()
            .unwrap();
    }
}
