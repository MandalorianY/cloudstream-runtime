//! Manual polling and the bounded native executor share a thread-affine handle.
use super::{
    prepare, Captured, ERExecutionPolicy, ERHostServices, ERInvocation, ERResult, PackageCheck,
    PackageOwner,
};
use crate::host::{Failure, Status};
use crate::pending::{Execution, STACK_BYTES};

mod session;
pub use session::*;
use std::{
    collections::VecDeque,
    ffi::c_void,
    panic::{catch_unwind, AssertUnwindSafe},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc, Arc,
    },
    task::{Wake, Waker},
    thread,
    time::{Duration, Instant},
};

pub(super) struct Prepared {
    pub cancelled: Option<extension_runtime_core::Cancellation>,
    pub changed: Arc<AtomicBool>,
    pub snapshot: dexvm::PackageSnapshot,
    pub start: Box<dyn FnOnce(dexvm::PackageSnapshot) -> Result<Execution, Failure> + Send>,
}
type Input = Result<Prepared, Failure>;
type Borrowed<'a> = Result<Captured<'a>, Failure>;
unsafe fn capture<'a>(
    i: Option<&'a mut ERInvocation>,
    s: *const ERHostServices,
    p: *const ERExecutionPolicy,
    package_check: PackageCheck,
) -> Borrowed<'a> {
    catch_unwind(AssertUnwindSafe(|| {
        let i = i.ok_or("missing invocation")?;
        let owner = PackageOwner(std::mem::take(&mut i.package));
        prepare(
            i,
            owner,
            s.as_ref().ok_or("missing services")?,
            p.as_ref().ok_or("missing policy")?,
            package_check,
        )
    }))
    .unwrap_or_else(|_| Err(internal()))
}
fn materialize(captured: Borrowed<'_>) -> Input {
    catch_unwind(AssertUnwindSafe(|| captured.map(Captured::into_prepared)))
        .unwrap_or_else(|_| Err(internal()))
}
fn internal() -> Failure {
    Failure::new(Status::InternalFailure, "native execution failure")
}
fn failure(f: Failure) -> ERResult {
    ERResult::reply(f.envelope().to_string(), f.code, f.missing, false)
}

struct Signal(thread::Thread);
impl Wake for Signal {
    fn wake(self: Arc<Self>) {
        self.0.unpark()
    }
}
fn signal() -> Waker {
    Waker::from(Arc::new(Signal(thread::current())))
}

type Finish = unsafe extern "C" fn(ERResult, *mut c_void);
struct Callback(Finish, usize);
impl Callback {
    fn finish(self, result: ERResult) {
        unsafe { (self.0)(result, self.1 as *mut _) }
    }
}
type Job = (Input, Callback);
type Queued = (Job, LanePermit);

struct LaneUsage {
    pending_slots: AtomicUsize,
    outstanding: AtomicUsize,
}

impl LaneUsage {
    fn reserve(self: &Arc<Self>) -> Option<LanePermit> {
        self.pending_slots
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
            .ok()?;
        self.outstanding.fetch_add(1, Ordering::Relaxed);
        Some(LanePermit {
            usage: self.clone(),
            queued: true,
        })
    }
}

struct LanePermit {
    usage: Arc<LaneUsage>,
    queued: bool,
}

impl LanePermit {
    fn begin(&mut self) {
        debug_assert!(self.queued);
        self.queued = false;
        self.usage.pending_slots.fetch_add(1, Ordering::Relaxed);
    }
}

impl Drop for LanePermit {
    fn drop(&mut self) {
        if self.queued {
            self.usage.pending_slots.fetch_add(1, Ordering::Relaxed);
        }
        self.usage.outstanding.fetch_sub(1, Ordering::Relaxed);
    }
}

struct Lane {
    send: mpsc::SyncSender<Queued>,
    usage: Arc<LaneUsage>,
    thread: thread::Thread,
}
pub struct ERExecutor {
    lanes: Vec<Lane>,
    next: AtomicUsize,
}

fn worker(rx: mpsc::Receiver<Queued>, limit: usize) {
    let wake = signal();
    let mut active = Vec::new();
    let mut pending = VecDeque::with_capacity(limit);
    loop {
        if active.is_empty() && pending.is_empty() {
            let Ok(job) = rx.recv() else { return };
            pending.push_back(job);
        }
        // The channel and this FIFO share one admission budget. Inspect even
        // the tail for cancellation without allocating another guest stack.
        pending.extend(rx.try_iter());
        for _ in 0..pending.len() {
            let ((input, done), mut permit) = pending.pop_front().unwrap();
            let input = match input {
                Ok(input) => input,
                Err(error) => {
                    // Input validation was already terminal; it does not need a guest stack.
                    drop(permit);
                    done.finish(failure(error));
                    continue;
                }
            };
            let cancelled = input.cancelled.as_ref().is_some_and(|check| check());
            if !cancelled && active.len() == limit {
                pending.push_back(((Ok(input), done), permit));
                continue;
            }
            if cancelled {
                drop(input);
                drop(permit);
                done.finish(failure(Failure::new(Status::Cancelled, "cancelled")));
            } else {
                permit.begin();
                active.push((ERExecution::new(Ok(input)), done, permit));
            }
        }
        let mut next = Instant::now() + Duration::from_millis(50);
        let mut i = 0;
        while i < active.len() {
            match active[i].0.poll(&wake) {
                Ok(result) => {
                    let (run, done, permit) = active.swap_remove(i);
                    drop(run);
                    drop(permit);
                    done.finish(result);
                    next = Instant::now();
                }
                Err(until) => {
                    next = next.min(until);
                    i += 1;
                }
            }
        }
        if !active.is_empty() {
            thread::park_timeout(next.saturating_duration_since(Instant::now()))
        }
    }
}
#[no_mangle]
pub extern "C" fn er_executor_create(threads: usize, stack_budget: usize) -> *mut ERExecutor {
    if !(1..=64).contains(&threads) {
        return std::ptr::null_mut();
    }
    let limit = (stack_budget / STACK_BYTES / threads).min(256);
    if limit == 0 {
        return std::ptr::null_mut();
    }
    let mut lanes = Vec::new();
    for _ in 0..threads {
        let (send, rx) = mpsc::sync_channel(limit);
        let usage = Arc::new(LaneUsage {
            pending_slots: AtomicUsize::new(limit),
            outstanding: AtomicUsize::new(0),
        });
        let Ok(worker) = thread::Builder::new()
            .name("runtime".into())
            .spawn(move || worker(rx, limit))
        else {
            return std::ptr::null_mut();
        };
        lanes.push(Lane {
            send,
            usage,
            thread: worker.thread().clone(),
        });
    }
    Box::into_raw(Box::new(ERExecutor {
        lanes,
        next: Default::default(),
    }))
}
#[no_mangle]
pub unsafe extern "C" fn er_executor_destroy(pool: *mut ERExecutor) {
    if !pool.is_null() {
        drop(Box::from_raw(pool))
    }
}
#[no_mangle]
pub unsafe extern "C" fn er_executor_submit(
    pool: &ERExecutor,
    i: *mut ERInvocation,
    s: *const ERHostServices,
    p: *const ERExecutionPolicy,
    finish: Finish,
    context: *mut c_void,
) {
    let mut borrowed = Some(capture(i.as_mut(), s, p, PackageCheck::OnWorker));
    let mut unsent: Option<Queued> = None;
    let count = pool.lanes.len();
    let rotation = pool.next.fetch_add(1, Ordering::Relaxed) % count;
    // Prefer a free worker over queuing behind parked work. Rotating breaks ties;
    // the load is only a hint, while the independent queue/stack bounds are strict.
    let first = (0..count)
        .map(|offset| (rotation + offset) % count)
        .min_by_key(|&index| pool.lanes[index].usage.outstanding.load(Ordering::Relaxed))
        .unwrap();
    for offset in 0..count {
        let lane = &pool.lanes[(first + offset) % count];
        let Some(permit) = lane.usage.reserve() else {
            continue;
        };
        let job = if let Some((job, previous)) = unsent.take() {
            drop(previous);
            job
        } else {
            (
                materialize(borrowed.take().unwrap()),
                Callback(finish, context as usize),
            )
        };
        match lane.send.try_send((job, permit)) {
            Ok(()) => {
                lane.thread.unpark();
                return;
            }
            Err(mpsc::TrySendError::Full(j) | mpsc::TrySendError::Disconnected(j)) => {
                unsent = Some(j)
            }
        }
    }
    let rejected = failure(Failure::new(Status::ResourceLimit, "executor saturated"));
    if let Some(((input, done), permit)) = unsent {
        // Release already-copied inputs before returning the lane reservation,
        // but keep the immutable package owner through the terminal callback.
        let owner = input.ok().map(|Prepared { snapshot, .. }| snapshot);
        drop(permit);
        done.finish(rejected);
        drop(owner);
    } else {
        // No slot: discard the borrows without copying. As before, a valid
        // package owner survives the inline terminal callback.
        let owner = borrowed
            .and_then(Result::ok)
            .map(|Captured { snapshot, host, .. }| (snapshot, host));
        Callback(finish, context as usize).finish(rejected);
        drop(owner);
    }
}

#[cfg(test)]
mod tests;
