//! Same-thread native driver. Only completion tickets cross threads.
use crate::{status::Status, AdapterFailure, HTTPControl, HostCapabilities};
pub use dexvm::vm::scheduler::{Completion, Reply, Submission, Submit};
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

// A completion can own a ticket or a waker with arbitrary drop behavior.
// Detach pending work under the lock, but never run destructors inside it.
fn discard_pending(registry: &Mutex<Registry>) {
    let pending = std::mem::take(&mut registry.lock().unwrap().entries);
    drop(pending);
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
                OperationKind::Http => Reply::Http(Err(crate::TransportFailure::Dropped)),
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
pub enum Step<T> {
    /// Resume on a wake or at this deadline, whichever comes first.
    Waiting(Option<Instant>),
    Complete(T),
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
pub struct Execution<T> {
    task: Coroutine<(), Option<Instant>, T>,
    registry: Arc<Mutex<Registry>>,
    cancelled: Arc<AtomicBool>,
    wake: Arc<Mutex<Option<Waker>>>,
    cancel: Option<HTTPControl>,
}

pub const STACK_BYTES: usize = 8 * 1024 * 1024;
impl<T> Execution<T> {
    /// Create a lazy same-thread execution.
    ///
    /// # Safety
    /// The runner must keep the installed suspension hook private to this
    /// execution and invoke it only on its own coroutine stack, never from
    /// a nested driver, external callback or after the runner returns.
    pub unsafe fn build(
        mut host: HostCapabilities,
        run: impl FnOnce(HostCapabilities) -> T + 'static,
    ) -> Result<Self, AdapterFailure>
    where
        T: 'static,
    {
        let invalid = |message| AdapterFailure::new(Status::InvalidRequest, message);
        if host.suspend.is_some() {
            return Err(invalid("start owns the suspension hook"));
        }
        let submit = host
            .submit
            .take()
            .ok_or_else(|| invalid("start requires a submitter"))?;
        let stack = DefaultStack::new(STACK_BYTES)
            .map_err(|e| AdapterFailure::new(Status::ResourceLimit, e.to_string()))?;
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
            discard_pending(&requests);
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
impl<T> Execution<T> {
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
    pub fn resume(&mut self, waker: &Waker) -> Option<Step<T>> {
        if self.task.done() {
            return None;
        }
        *self.wake.lock().unwrap() = Some(waker.clone());
        let next = self.task.resume(());
        self.wake.lock().unwrap().take();
        Some(match next {
            CoroutineResult::Yield(deadline) => Step::Waiting(deadline),
            CoroutineResult::Return(result) => {
                discard_pending(&self.registry);
                Step::Complete(result)
            }
        })
    }
    pub fn cancel(&mut self) {
        if self.task.done() || self.cancelled.swap(true, Ordering::AcqRel) {
            return;
        }
        discard_pending(&self.registry);
        if self.task.started() {
            if let Some(stop) = self.cancel.take() {
                stop()
            }
        }
    }
}
impl<T> Drop for Execution<T> {
    fn drop(&mut self) {
        if self.task.started() && !self.task.done() {
            self.cancel();
            while matches!(self.resume(Waker::noop()), Some(Step::Waiting(_))) {}
        }
    }
}

#[test]
fn parked_task_resumes_once_without_a_bridge_or_adapter() {
    let host = HostCapabilities {
        submit: Some(Arc::new(|_, _| panic!("unexpected submission"))),
        ..Default::default()
    };
    // SAFETY: this runner invokes the suspension hook on its own stack and never shares it.
    let mut execution = unsafe {
        Execution::build(host, |host| {
            let suspend = host.suspend.unwrap();
            let mut pending = std::pin::pin!(std::future::pending::<()>());
            suspend(pending.as_mut(), None);
            42
        })
    }
    .unwrap();
    assert!(matches!(
        execution.resume(Waker::noop()),
        Some(Step::Waiting(None))
    ));
    assert!(matches!(
        execution.resume(Waker::noop()),
        Some(Step::Complete(42))
    ));
    assert!(execution.resume(Waker::noop()).is_none());
}
