//! Bind the native host result and owned invocation to Core's thread-affine driver.
use super::{Failure, HostCapabilities, Output, OwnedInvocation};
use extension_runtime_core::resumable;
pub use resumable::{Completion, OperationKind, Reply, Submission, STACK_BYTES};
pub type Step = resumable::Step<Output>;
pub type Execution = resumable::Execution<Output>;

pub(crate) fn build(
    host: HostCapabilities,
    run: impl FnOnce(HostCapabilities) -> Output + 'static,
) -> Result<Execution, Failure> {
    // SAFETY: both native entry points execute the adapter synchronously on the
    // driver's stack. Only completion tickets, not the suspension hook, escape.
    unsafe { Execution::build(host, run) }.map_err(Failure::from)
}

impl OwnedInvocation {
    /// Lazy; supply a nonblocking submitter and leave suspend unset.
    pub fn start(self, host: HostCapabilities) -> Result<Execution, Failure> {
        build(host, move |host| self.execute(&host))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::HttpResp;
    use crate::host::Status;
    use std::task::Wake;
    use std::{
        sync::{
            atomic::{AtomicBool, Ordering},
            Arc, Mutex,
        },
        task::Waker,
    };
    #[derive(Default)]
    struct Signal(AtomicBool);
    impl Wake for Signal {
        fn wake(self: Arc<Self>) {
            self.0.store(true, Ordering::Release)
        }
    }
    fn fixture() -> OwnedInvocation {
        OwnedInvocation {
            adapter: "cloudstream".into(),
            package: Arc::from(
                &include_bytes!("../../../Tests/Fixtures/concurrent-lookup.cs3")[..],
            ),
            libraries: vec![],
            request: serde_json::json!({"schemaVersion":1,"operation":"streams","provider":0,
                "pluginClass":"Lapp/cloudstream/ConcurrentLookupFixture;","useBundledSDK":true,
                "preferences":{},"page":1,"query":"fixture"})
            .to_string(),
        }
    }
    type Queue = Arc<Mutex<Vec<(u8, Completion)>>>;
    fn start() -> (Execution, Queue) {
        setup(false)
    }
    fn setup(inline: bool) -> (Execution, Queue) {
        let queue = Queue::default();
        let requests = queue.clone();
        let execution = fixture()
            .start(HostCapabilities {
                http: Some(Arc::new(|_| panic!("blocking transport"))),
                submit: Some(Arc::new(move |input, done| {
                    let Submission::Http(data) = input else {
                        panic!("unexpected command")
                    };
                    let index = data
                        .url
                        .strip_prefix("https://fixture.example/source/0/")
                        .unwrap()
                        .parse()
                        .unwrap();
                    requests.lock().unwrap().push((index, done));
                    if inline {
                        answer(requests.clone())
                    }
                })),
                ..Default::default()
            })
            .unwrap();
        (execution, queue)
    }
    fn answer(queue: Queue) {
        for (i, done) in std::mem::take(&mut *queue.lock().unwrap())
            .into_iter()
            .rev()
        {
            done(Reply::Http(Ok(HttpResp {
                code: 200 + i32::from(i),
                body: Some(vec![i + 1]),
                media_prefix: None,
                redirect: None,
                headers: vec![],
                message: String::new(),
            })));
        }
    }
    #[test]
    fn dropped_completion_releases_slot() {
        let (mut run, queue) = start();
        let signal = Arc::new(Signal::default());
        assert!(matches!(
            run.resume(&Waker::from(signal.clone())),
            Some(Step::Waiting(_))
        ));
        let (_, abandoned) = queue.lock().unwrap().pop().unwrap();
        drop(abandoned);
        assert!(signal.0.load(Ordering::Acquire));
        assert_eq!(run.pending().len(), 7);
        answer(queue);
        assert!(matches!(run.resume(Waker::noop()), Some(Step::Complete(_))));
    }
    #[test]
    fn cancelled_before_start_never_submits() {
        let (mut run, queue) = start();
        run.cancel();
        assert!(matches!(
            run.resume(Waker::noop()),
            Some(Step::Complete(Err(Failure {
                code: Status::Cancelled,
                ..
            })))
        ));
        assert!(queue.lock().unwrap().is_empty());
    }
    #[test]
    fn reverse_replies_resume_once() {
        let (mut run, queue) = start();
        let signal = Arc::new(Signal::default());
        let waker = Waker::from(signal.clone());
        assert!(run.pending().is_empty());
        assert!(matches!(run.resume(&waker), Some(Step::Waiting(_))));
        let ids = run.pending();
        assert_eq!(ids.len(), 8);
        assert!(matches!(run.resume(&waker), Some(Step::Waiting(_))));
        assert_eq!(ids, run.pending());
        std::thread::spawn(move || answer(queue)).join().unwrap();
        assert!(signal.0.load(Ordering::Acquire));
        assert!(run.pending().is_empty());
        let result = run.resume(&waker);
        let Some(Step::Complete(Ok(ref json))) = result else {
            panic!("{result:?}")
        };
        let value =
            |json: &str| serde_json::from_str::<serde_json::Value>(json).unwrap()["value"].clone();
        assert!(value(json)["links"].is_array());
        let (mut inline, requests) = setup(true);
        let Some(Step::Complete(Ok(expected))) = inline.resume(Waker::noop()) else {
            panic!("inline delivery must not park")
        };
        assert_eq!(value(json), value(&expected));
        assert!(requests.lock().unwrap().is_empty());
        assert!(run.resume(&waker).is_none());
    }
    #[test]
    fn cancellation_retires_only_own_tickets() {
        let (mut a, late) = start();
        let (mut b, other) = start();
        let signal = Arc::new(Signal::default());
        assert!(matches!(
            a.resume(&Waker::from(signal.clone())),
            Some(Step::Waiting(_))
        ));
        assert!(matches!(b.resume(Waker::noop()), Some(Step::Waiting(_))));
        a.cancel();
        a.cancel();
        assert!(a.pending().is_empty());
        answer(late);
        assert!(!signal.0.load(Ordering::Acquire));
        assert!(matches!(
            a.resume(Waker::noop()),
            Some(Step::Complete(Err(Failure {
                code: Status::Cancelled,
                ..
            })))
        ));
        assert_eq!(b.pending().len(), 8);
        answer(other);
        assert!(matches!(
            b.resume(Waker::noop()),
            Some(Step::Complete(Ok(_)))
        ));
    }
    #[test]
    fn drop_parked_rejects_late_replies() {
        let (mut run, late) = start();
        let signal = Arc::new(Signal::default());
        assert!(matches!(
            run.resume(&Waker::from(signal.clone())),
            Some(Step::Waiting(_))
        ));
        drop(run);
        answer(late);
        assert!(!signal.0.load(Ordering::Acquire));
    }
}

#[test]
fn start_requires_submitter_and_owns_suspension() {
    for host in [
        HostCapabilities::default(),
        HostCapabilities {
            submit: Some(std::sync::Arc::new(|_, _| panic!("unexpected submit"))),
            suspend: Some(std::sync::Arc::new(|_, _| panic!("unexpected suspension"))),
            ..Default::default()
        },
    ] {
        let expected = if host.suspend.is_some() {
            "start owns the suspension hook"
        } else {
            "start requires a submitter"
        };
        let result = build(host, |_| panic!("unexpected execution"));
        let Err(failure) = result else {
            panic!("invalid host accepted")
        };
        assert_eq!(failure.code, crate::host::Status::InvalidRequest);
        assert_eq!(failure.message, expected);
    }
}
