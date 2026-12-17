//! Same-thread native driver. Only completion tickets cross threads.
use super::{Failure, HostCapabilities, Output, OwnedInvocation, Status};
use crate::host::HTTPControl;
pub use dexvm::vm::scheduler::{Completion, Reply, Submission};
use dexvm::vm::scheduler::{Coroutine, CoroutineResult, DefaultStack, Yielder};
use std::{
    collections::BTreeMap,
    sync::{
        atomic::{AtomicBool, AtomicPtr, Ordering},
        Arc, Mutex, Weak,
    },
    task::{Context, Waker},
    time::{Duration, Instant},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OperationKind {
    Http,
    Command,
}

#[derive(Default)]
struct Registry {
    next: u64,
    entries: BTreeMap<u64, (OperationKind, Completion)>,
}

// The host must not keep the invocation or any dispatcher alive.
struct Ticket(Weak<Mutex<Registry>>, u64);
impl Ticket {
    fn deliver(&self, reply: Option<Reply>) {
        let Some(registry) = self.0.upgrade() else {
            return;
        };
        let entry = registry.lock().unwrap().entries.remove(&self.1);
        if let Some((kind, complete)) = entry {
            complete(reply.unwrap_or_else(|| match kind {
                OperationKind::Http => Reply::Http(crate::ffi_execute::unavailable()),
                OperationKind::Command => Reply::Command(Err("host dropped completion".into())),
            }));
        }
    }
    fn finish(mut self, reply: Reply) {
        self.deliver(Some(reply));
        self.0 = Weak::new();
    }
}
impl Drop for Ticket {
    fn drop(&mut self) {
        self.deliver(None);
    }
}

#[derive(Debug)]
pub enum Step {
    /// Resume on a wake or at this deadline, whichever comes first.
    Waiting(Option<Instant>),
    Complete(Output),
}

type Pause = Yielder<(), Option<Instant>>;
struct Hook(Arc<AtomicPtr<Pause>>);
impl Drop for Hook {
    fn drop(&mut self) {
        self.0.store(std::ptr::null_mut(), Ordering::Release);
    }
}

/// Thread-affine. Dropping a parked execution cancels and drains its guest jobs.
#[must_use]
pub struct Execution {
    task: Coroutine<(), Option<Instant>, Output>,
    registry: Arc<Mutex<Registry>>,
    cancelled: Arc<AtomicBool>,
    wake: Arc<Mutex<Option<Waker>>>,
    cancel: Option<HTTPControl>,
}

impl OwnedInvocation {
    /// Lazy; supply a nonblocking submitter and leave suspend unset.
    pub fn start(self, host: HostCapabilities) -> Result<Execution, Failure> {
        Execution::build(host, move |host| self.execute(&host))
    }
}
pub const STACK_BYTES: usize = 8 * 1024 * 1024;
impl Execution {
    pub(crate) fn build(
        mut host: HostCapabilities,
        run: impl FnOnce(HostCapabilities) -> Output + 'static,
    ) -> Result<Self, Failure> {
        if host.suspend.is_some() {
            return Err("start owns the suspension hook".into());
        }
        let submit = host.submit.take().ok_or("start requires a submitter")?;
        let stack = DefaultStack::new(STACK_BYTES)
            .map_err(|e| Failure::new(Status::ResourceLimit, e.to_string()))?;
        let registry = Arc::new(Mutex::new(Registry::default()));
        let requests = registry.clone();
        host.submit = Some(Arc::new(move |input, done| {
            let kind = match input {
                Submission::Http(_) => OperationKind::Http,
                Submission::Command(_) => OperationKind::Command,
            };
            let id = {
                let mut r = requests.lock().unwrap();
                r.next += 1;
                let id = r.next;
                r.entries.insert(id, (kind, done));
                id
            };
            let ticket = Ticket(Arc::downgrade(&requests), id);
            submit(input, Box::new(move |reply| ticket.finish(reply)));
        }));
        let cancelled = Arc::new(AtomicBool::new(false));
        let flag = cancelled.clone();
        let check = host.cancelled.take();
        host.cancelled = Some(Arc::new(move || {
            flag.load(Ordering::Acquire) || check.as_ref().is_some_and(|f| f())
        }));
        let cancel = host.cancel_http.take();
        let control = cancel.clone();
        let requests = registry.clone();
        let stopping = cancelled.clone();
        host.cancel_http = Some(Arc::new(move || {
            requests.lock().unwrap().entries.clear();
            if !stopping.load(Ordering::Acquire) {
                if let Some(stop) = &control {
                    stop()
                }
            }
        }));
        let wake = Arc::new(Mutex::new(None::<Waker>));
        let waiter = wake.clone();
        let task = Coroutine::with_stack(stack, move |pause: &Pause, ()| {
            let hook = Hook(Arc::new(AtomicPtr::new(
                std::ptr::from_ref(pause).cast_mut(),
            )));
            let ptr = hook.0.clone();
            let owner = std::thread::current().id();
            host.suspend = Some(Arc::new(move |mut ready, timeout: Option<Duration>| {
                assert_eq!(owner, std::thread::current().id());
                let pointer = ptr.load(Ordering::Acquire);
                assert!(!pointer.is_null());
                let waker = waiter.lock().unwrap().clone().unwrap();
                if ready
                    .as_mut()
                    .poll(&mut Context::from_waker(&waker))
                    .is_pending()
                {
                    // SAFETY: only the private dispatcher calls this hook, on
                    // this coroutine's stack. Hook invalidates it on every exit.
                    unsafe { &*pointer }
                        .suspend(timeout.and_then(|t| Instant::now().checked_add(t)));
                }
            }));
            run(host)
        });
        Ok(Execution {
            task,
            registry,
            cancelled,
            wake,
            cancel,
        })
    }
}
impl Execution {
    /// IDs are local to this invocation and never reused between guest batches.
    pub fn pending(&self) -> Vec<(u64, OperationKind)> {
        self.registry
            .lock()
            .unwrap()
            .entries
            .iter()
            .map(|(&id, (kind, _))| (id, *kind))
            .collect()
    }
    /// Returns None after the terminal result has been consumed.
    pub fn resume(&mut self, waker: &Waker) -> Option<Step> {
        if self.task.done() {
            return None;
        }
        *self.wake.lock().unwrap() = Some(waker.clone());
        let next = self.task.resume(());
        self.wake.lock().unwrap().take();
        Some(match next {
            CoroutineResult::Yield(deadline) => Step::Waiting(deadline),
            CoroutineResult::Return(result) => {
                self.registry.lock().unwrap().entries.clear();
                Step::Complete(result)
            }
        })
    }
    pub fn cancel(&mut self) {
        if self.task.done() || self.cancelled.swap(true, Ordering::AcqRel) {
            return;
        }
        self.registry.lock().unwrap().entries.clear();
        if self.task.started() {
            if let Some(stop) = self.cancel.take() {
                stop()
            }
        }
    }
}
impl Drop for Execution {
    fn drop(&mut self) {
        if self.task.started() && !self.task.done() {
            self.cancel();
            while matches!(self.resume(Waker::noop()), Some(Step::Waiting(_))) {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::HttpResp;
    use std::task::Wake;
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
            done(Reply::Http(HttpResp {
                code: 200 + i32::from(i),
                body: Some(vec![i + 1]),
                media_prefix: None,
                redirect: None,
                headers: vec![],
                message: String::new(),
            }));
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
