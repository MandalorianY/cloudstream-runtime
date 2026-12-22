use super::{Operation, Reply, Submission, Submit, Suspend, Transport};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::task::{Poll, Waker};
use std::thread::{self, Scope};
use std::time::Duration;

pub(super) fn with_transport<T>(
    suspend: Option<Suspend>,
    run: impl FnOnce(&mut Dispatcher<'_, '_>) -> T,
) -> T {
    thread::scope(|scope| {
        let (send, receive) = mpsc::channel();
        run(&mut Dispatcher {
            wake: suspend.as_ref().map(|_| Arc::default()),
            suspend,
            scope,
            send,
            receive,
            first_ready: None,
        })
    })
}

pub(super) struct Dispatcher<'scope, 'env> {
    scope: &'scope Scope<'scope, 'env>,
    send: Sender<(usize, Reply)>,
    receive: Receiver<(usize, Reply)>,
    suspend: Option<Suspend>,
    wake: Option<Arc<Mutex<Option<Waker>>>>,
    first_ready: Option<(usize, Reply)>,
}

impl Dispatcher<'_, '_> {
    pub(super) fn start(
        &mut self,
        id: usize,
        request: Operation,
        transport: Transport,
        submit: Option<&Submit>,
    ) {
        let send = self.send.clone();
        let direct = match &request {
            Operation::Http(input) => Submission::Http(input),
            Operation::Command(_, input) => Submission::Command(input),
        };
        // The same wake registration serves both inline and remote completions.
        let wake = self.wake.as_ref().map(Arc::downgrade);
        let deliver = move |reply| {
            if send.send((id, reply)).is_ok() {
                let waiter = wake
                    .and_then(|w| w.upgrade())
                    .and_then(|w| w.lock().unwrap().take());
                if let Some(waiter) = waiter {
                    waiter.wake();
                }
            }
        };
        if let Some(submit) = submit {
            submit(direct, Box::new(deliver));
        } else {
            self.scope
                .spawn(move || deliver(request.execute(&transport)));
        }
    }

    pub(super) fn poll(&mut self) -> impl Iterator<Item = (usize, Reply)> + '_ {
        self.first_ready
            .take()
            .into_iter()
            .chain(self.receive.try_iter())
    }

    pub(super) fn wait(&mut self, timeout: Option<Duration>) {
        if let (Some(suspend), Some(wake)) = (&self.suspend, &self.wake) {
            let mut ready = std::pin::pin!(std::future::poll_fn(|cx| {
                // Serialize readiness testing with wake registration so even
                // inline completions between poll() and wait() are observed.
                let mut slot = wake.lock().unwrap();
                if let Ok(reply) = self.receive.try_recv() {
                    self.first_ready = Some(reply);
                    Poll::Ready(())
                } else {
                    *slot = Some(cx.waker().clone());
                    Poll::Pending
                }
            }));
            suspend(ready.as_mut(), timeout);
            wake.lock().unwrap().take();
            return;
        }
        self.first_ready = match timeout {
            Some(delay) => self.receive.recv_timeout(delay).ok(),
            None => self.receive.recv().ok(),
        };
    }
}

#[test]
fn suspended_host_is_woken_by_completion() {
    use super::{run, Completion};
    use crate::vm::{
        native::http::{HttpData, HttpResp},
        value::JValue,
        Vm,
    };
    use std::{
        sync::atomic::{AtomicBool, Ordering},
        task::{Context, Wake},
    };
    #[derive(Default)]
    struct Signal(AtomicBool);
    impl Wake for Signal {
        fn wake(self: Arc<Self>) {
            self.0.store(true, Ordering::Release);
        }
    }
    let pending = Arc::new(Mutex::new(None::<Completion>));
    let slot = pending.clone();
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    vm.submit = Some(Arc::new(move |_, done| *slot.lock().unwrap() = Some(done)));
    vm.suspend = Some(Arc::new(move |mut ready, _| {
        let signal = Arc::new(Signal::default());
        let waker = Waker::from(signal.clone());
        let mut cx = Context::from_waker(&waker);
        assert!(ready.as_mut().poll(&mut cx).is_pending());
        let complete = pending.lock().unwrap().take().unwrap();
        complete(Reply::Http(Ok(HttpResp::ok("done"))));
        assert!(signal.0.load(Ordering::Acquire));
        assert!(ready.as_mut().poll(&mut cx).is_ready());
    }));
    run(
        &mut vm,
        Arc::new(|_| panic!("blocking transport")),
        || {},
        |vm| {
            let reply = super::http(
                vm,
                HttpData {
                    url: "https://fixture.invalid".into(),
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
                },
            )?;
            assert_eq!(reply.body.unwrap(), b"done");
            Ok(JValue::Null)
        },
    )
    .unwrap();
}
