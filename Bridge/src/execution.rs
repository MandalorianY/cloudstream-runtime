//! Manual polling and the bounded native executor share a thread-affine handle.
use super::*;
use crate::pending::{Execution, Step, STACK_BYTES};
use std::{
    collections::VecDeque,
    sync::{atomic::AtomicUsize, mpsc},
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

pub struct ERExecution {
    run: Result<Execution, Failure>,
    changed: Arc<AtomicBool>,
}
impl ERExecution {
    fn new(input: Input) -> Self {
        match input {
            Ok(Prepared {
                snapshot,
                changed,
                start,
                ..
            }) => Self {
                run: catch_unwind(AssertUnwindSafe(|| start(snapshot)))
                    .unwrap_or_else(|_| Err(internal())),
                changed,
            },
            Err(e) => Self {
                run: Err(e),
                changed: Arc::default(),
            },
        }
    }
    fn poll(&mut self, waker: &Waker) -> Result<ERResult, Instant> {
        let step = catch_unwind(AssertUnwindSafe(|| match &mut self.run {
            Ok(run) => run.resume(waker),
            Err(e) => Some(Step::Complete(Err(std::mem::replace(e, internal())))),
        }));
        Ok(match step {
            Ok(Some(Step::Complete(Ok(text)))) => ERResult::reply(
                text,
                Status::Success,
                0,
                self.changed.load(Ordering::Acquire),
            ),
            Ok(Some(Step::Complete(Err(e)))) => failure(e),
            Ok(Some(Step::Waiting(until))) => {
                return Err(until.unwrap_or_else(|| Instant::now() + Duration::from_millis(50)))
            }
            _ => failure(internal()),
        })
    }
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

#[no_mangle]
pub unsafe extern "C" fn er_execution_create(
    i: *mut ERInvocation,
    s: *const ERHostServices,
    p: *const ERExecutionPolicy,
) -> *mut ERExecution {
    Box::into_raw(Box::new(ERExecution::new(materialize(capture(
        i.as_mut(),
        s,
        p,
        PackageCheck::Immediate,
    )))))
}
#[no_mangle]
pub unsafe extern "C" fn er_execution_resume(handle: &mut ERExecution, out: &mut ERResult) -> i64 {
    match handle.poll(Waker::noop()) {
        Ok(result) => {
            *out = result;
            -1
        }
        Err(until) => until
            .saturating_duration_since(Instant::now())
            .as_millis()
            .min(50) as i64,
    }
}
#[no_mangle]
pub unsafe extern "C" fn er_execution_cancel(handle: &mut ERExecution) {
    if let Ok(run) = &mut handle.run {
        run.cancel()
    }
}
#[no_mangle]
pub unsafe extern "C" fn er_execution_destroy(handle: *mut ERExecution) {
    if !handle.is_null() {
        drop(Box::from_raw(handle))
    }
}
#[no_mangle]
pub unsafe extern "C" fn er_runtime_execute(
    i: *mut ERInvocation,
    s: *const ERHostServices,
    p: *const ERExecutionPolicy,
) -> ERResult {
    let mut handle = ERExecution::new(materialize(capture(
        i.as_mut(),
        s,
        p,
        PackageCheck::Immediate,
    )));
    let wake = signal();
    loop {
        match handle.poll(&wake) {
            Ok(result) => return result,
            Err(until) => thread::park_timeout(until.saturating_duration_since(Instant::now())),
        }
    }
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
            let cancelled = input
                .as_ref()
                .is_ok_and(|p| p.cancelled.as_ref().is_some_and(|check| check()));
            if !cancelled && active.len() == limit {
                pending.push_back(((input, done), permit));
                continue;
            }
            if cancelled {
                drop(input);
                drop(permit);
                done.finish(failure(Failure::new(Status::Cancelled, "cancelled")));
            } else {
                permit.begin();
                active.push((ERExecution::new(input), done, permit));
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
mod tests {
    use super::*;
    use std::ffi::CString;
    enum Event {
        Request(usize, u8),
        Finished(u32),
    }
    struct Client {
        tx: mpsc::Sender<Event>,
        stop: Arc<AtomicBool>,
    }
    unsafe extern "C" fn submit(
        http: *const scheduled::HttpRequest,
        _: *const RuntimeBuffer,
        ticket: *mut c_void,
        user: *mut c_void,
    ) {
        if !ticket.is_null() {
            let url = (*http).url();
            let index = (*url.data.add(url.length - 1)).wrapping_sub(b'0');
            let _ = (*user.cast::<Client>())
                .tx
                .send(Event::Request(ticket as usize, index));
        }
    }
    unsafe extern "C" fn stopped(user: *mut c_void) -> i32 {
        (*user.cast::<Client>()).stop.load(Ordering::Acquire) as i32
    }
    unsafe extern "C" fn finish(result: ERResult, context: *mut c_void) {
        let client = Box::from_raw(context.cast::<Client>());
        crate::er_runtime_string_free(result.data);
        let _ = client.tx.send(Event::Finished(result.code));
    }
    unsafe extern "C" fn release(_: *mut c_void) {}
    unsafe fn start(pool: *mut ERExecutor) -> (mpsc::Receiver<Event>, Arc<AtomicBool>) {
        start_operation(pool, "streams")
    }
    unsafe fn start_operation(
        pool: *mut ERExecutor,
        operation: &str,
    ) -> (mpsc::Receiver<Event>, Arc<AtomicBool>) {
        let (tx, rx) = mpsc::channel();
        let flag = Arc::new(AtomicBool::new(false));
        let client = Box::into_raw(Box::new(Client {
            tx,
            stop: flag.clone(),
        }));
        let data = include_bytes!("../../Tests/Fixtures/concurrent-lookup.cs3");
        let expected = CString::new(crate::host::package_fingerprint(data)).unwrap();
        let text = CString::new(
            serde_json::json!({"schemaVersion":1,"operation":operation,"provider":0,
                "pluginClass":"Lapp/cloudstream/ConcurrentLookupFixture;","useBundledSDK":true,
                "preferences":{},"page":1,"query":"fixture"})
            .to_string(),
        )
        .unwrap();
        let mut i = ERInvocation {
            adapter: c"cloudstream".as_ptr(),
            package: RuntimePackage {
                data: data.as_ptr(),
                length: data.len(),
                owner: data.as_ptr().cast_mut().cast(),
                release: Some(release),
            },
            request: RuntimeBuffer {
                data: text.as_ptr().cast(),
                length: text.as_bytes().len(),
            },
            expected: expected.as_ptr(),
            ..Default::default()
        };
        let services = ERHostServices {
            submit: Some(submit),
            cancelled: Some(stopped),
            user: client.cast(),
            available: crate::status::HTTP,
            ..Default::default()
        };
        let policy = ERExecutionPolicy {
            granted: crate::status::HTTP,
            timezone_mode: crate::status::TIMEZONE_UTC,
            ..Default::default()
        };
        er_executor_submit(&*pool, &mut i, &services, &policy, finish, client.cast());
        assert!(i.package.owner.is_null());
        (rx, flag)
    }
    fn tickets(rx: &mpsc::Receiver<Event>) -> Vec<(usize, u8)> {
        (0..8)
            .map(|_| match rx.recv_timeout(Duration::from_secs(5)).unwrap() {
                Event::Request(ticket, index) => (ticket, index),
                Event::Finished(code) => panic!("premature return {code}"),
            })
            .collect()
    }
    unsafe fn deliver(tickets: Vec<(usize, u8)>) {
        for (ticket, index) in tickets.into_iter().rev() {
            assert!(index < 8);
            let meta = [0, 200 + index, 0, 0, 0, 0, 0, 0];
            scheduled::er_runtime_complete_v1(
                ticket as *mut _,
                meta.as_ptr(),
                meta.len(),
                [index + 1].as_ptr(),
                1,
                1,
            );
        }
    }
    #[test]
    fn one_lane_interleaves_parked_invocations() {
        unsafe {
            let pool = er_executor_create(1, 2 * STACK_BYTES);
            assert!(!pool.is_null());
            let (a, client) = start(pool);
            let late = tickets(&a);
            let (b, _) = start(pool);
            let replies = tickets(&b);
            er_executor_destroy(pool);
            client.store(true, Ordering::Release);
            assert!(
                matches!(a.recv_timeout(Duration::from_secs(5)),Ok(Event::Finished(code)) if code==Status::Cancelled as u32)
            );
            deliver(late);
            deliver(replies);
            assert!(
                matches!(b.recv_timeout(Duration::from_secs(5)),Ok(Event::Finished(code)) if code==Status::Success as u32)
            );
        }
    }
    #[test]
    fn lane_permit_balances_queued_and_running_work_on_unwind() {
        let usage = Arc::new(LaneUsage {
            pending_slots: AtomicUsize::new(1),
            outstanding: AtomicUsize::new(0),
        });
        for running in [false, true] {
            let unwind = catch_unwind(|| {
                let mut permit = usage.reserve().unwrap();
                if running {
                    permit.begin();
                }
                assert_eq!(
                    usage.pending_slots.load(Ordering::Relaxed),
                    usize::from(running)
                );
                assert_eq!(usage.outstanding.load(Ordering::Relaxed), 1);
                std::panic::resume_unwind(Box::new("fixture"));
            })
            .unwrap_err();
            assert_eq!(unwind.downcast_ref::<&str>(), Some(&"fixture"));
            assert_eq!(usage.pending_slots.load(Ordering::Relaxed), 1);
            assert_eq!(usage.outstanding.load(Ordering::Relaxed), 0);
        }
    }

    #[test]
    fn new_discovery_uses_the_idle_lane_while_other_invocations_wait() {
        unsafe {
            let pool = er_executor_create(2, 4 * STACK_BYTES);
            assert!(!pool.is_null());
            let mut active: Vec<_> = (0..4)
                .map(|_| {
                    let (rx, _) = start(pool);
                    (tickets(&rx), rx)
                })
                .collect();
            // A and C remain parked; the other lane has fully drained B and D.
            for index in [3, 1] {
                let (requests, rx) = active.remove(index);
                deliver(requests);
                expect_finish(&rx, Status::Success);
            }
            let (fast, _) = start_operation(pool, "discover");
            let terminal_while_parked = fast.recv_timeout(Duration::from_secs(2)).ok();
            er_executor_destroy(pool);
            for (requests, rx) in active {
                deliver(requests);
                expect_finish(&rx, Status::Success);
            }
            let result = terminal_while_parked.unwrap_or_else(|| {
                expect_finish(&fast, Status::Success);
                panic!("discovery was queued behind work despite an idle lane");
            });
            assert!(matches!(result, Event::Finished(code) if code == Status::Success as u32));
        }
    }

    #[test]
    fn queued_package_integrity_is_checked_after_submission() {
        unsafe extern "C" fn released(owner: *mut c_void) {
            let tx = Box::from_raw(owner.cast::<mpsc::Sender<thread::ThreadId>>());
            let _ = tx.send(thread::current().id());
        }
        unsafe extern "C" fn finished(result: ERResult, context: *mut c_void) {
            let tx = Box::from_raw(context.cast::<mpsc::Sender<u32>>());
            crate::er_runtime_string_free(result.data);
            let _ = tx.send(result.code);
        }
        unsafe {
            let pool = er_executor_create(1, STACK_BYTES);
            assert!(!pool.is_null());
            let (active, _) = start(pool);
            let requests = tickets(&active);
            let (release_tx, release_rx) = mpsc::channel::<thread::ThreadId>();
            let (finish_tx, finish_rx) = mpsc::channel::<u32>();
            let mut invocation = ERInvocation {
                adapter: c"fixture.echo".as_ptr(),
                package: RuntimePackage {
                    data: b"package".as_ptr(),
                    length: b"package".len(),
                    owner: Box::into_raw(Box::new(release_tx)).cast(),
                    release: Some(released),
                },
                request: RuntimeBuffer {
                    data: b"{}".as_ptr(),
                    length: 2,
                },
                ..Default::default()
            };
            {
                let expected = CString::new("0".repeat(64)).unwrap();
                invocation.expected = expected.as_ptr();
                er_executor_submit(
                    &*pool,
                    &mut invocation,
                    &Default::default(),
                    &Default::default(),
                    finished,
                    Box::into_raw(Box::new(finish_tx)).cast(),
                );
            }
            assert!(invocation.package.owner.is_null());
            let released_while_queued = release_rx.try_recv().ok();
            er_executor_destroy(pool);
            deliver(requests);
            expect_finish(&active, Status::Success);
            assert_eq!(
                finish_rx.recv_timeout(Duration::from_secs(2)).unwrap(),
                Status::IntegrityMismatch as u32
            );
            let released_on = released_while_queued
                .unwrap_or_else(|| release_rx.recv_timeout(Duration::from_secs(2)).unwrap());
            assert_ne!(released_on, thread::current().id());
            assert!(released_while_queued.is_none());
        }
    }

    #[test]
    fn direct_drivers_keep_integrity_failure_before_request_validation() {
        let expected = CString::new("0".repeat(64)).unwrap();
        let bytes = b"package";
        for manual in [false, true] {
            let mut invocation = ERInvocation {
                adapter: c"fixture.echo".as_ptr(),
                package: RuntimePackage {
                    data: bytes.as_ptr(),
                    length: bytes.len(),
                    owner: bytes.as_ptr().cast_mut().cast(),
                    release: Some(release),
                },
                request: RuntimeBuffer {
                    data: b"\xFF".as_ptr(), // Rejected if request validation runs first.
                    length: 1,
                },
                expected: expected.as_ptr(),
                ..Default::default()
            };
            let services = ERHostServices::default();
            let policy = ERExecutionPolicy::default();
            let result = unsafe {
                if manual {
                    let handle = er_execution_create(&mut invocation, &services, &policy);
                    let mut result = ERResult::default();
                    let step = er_execution_resume(&mut *handle, &mut result);
                    er_execution_destroy(handle);
                    assert_eq!(step, -1);
                    result
                } else {
                    er_runtime_execute(&mut invocation, &services, &policy)
                }
            };
            unsafe { crate::er_runtime_string_free(result.data) };
            assert!(invocation.package.owner.is_null());
            assert_eq!(result.code, Status::IntegrityMismatch as u32);
        }
    }

    #[test]
    fn saturation_does_not_copy_borrowed_libraries_or_lose_the_package_owner() {
        type Report = (Arc<AtomicUsize>, mpsc::Sender<(u32, usize)>);
        unsafe extern "C" fn released(owner: *mut c_void) {
            let count = Box::from_raw(owner.cast::<Arc<AtomicUsize>>());
            count.fetch_add(1, Ordering::SeqCst);
        }
        unsafe extern "C" fn report(result: ERResult, context: *mut c_void) {
            let state = Box::from_raw(context.cast::<Report>());
            crate::er_runtime_string_free(result.data);
            let _ = state.1.send((result.code, state.0.load(Ordering::SeqCst)));
        }
        unsafe {
            let pool = er_executor_create(1, STACK_BYTES);
            let (active, _) = start(pool);
            let requests = tickets(&active);
            let (pending, _) = start(pool);
            let released_count = Arc::new(AtomicUsize::new(0));
            let (tx, rx) = mpsc::channel::<(u32, usize)>();
            let library = include_bytes!("../../Tests/Fixtures/runtime-fixture.dex");
            let libraries = [RuntimeBuffer {
                data: library.as_ptr(),
                length: library.len(),
            }];
            let bytes = include_bytes!("../../Tests/Fixtures/catalog.cs3");
            let mut invocation = ERInvocation {
                adapter: c"fixture.echo".as_ptr(),
                package: RuntimePackage {
                    data: bytes.as_ptr(),
                    length: bytes.len(),
                    owner: Box::into_raw(Box::new(released_count.clone())).cast(),
                    release: Some(released),
                },
                libraries: libraries.as_ptr(),
                count: libraries.len(),
                request: RuntimeBuffer {
                    data: b"{}".as_ptr(),
                    length: 2,
                },
                ..Default::default()
            };
            let start = COPIED_LIBRARY_BYTES.with(std::cell::Cell::get);
            er_executor_submit(
                &*pool,
                &mut invocation,
                &Default::default(),
                &Default::default(),
                report,
                Box::into_raw(Box::new((released_count.clone(), tx))).cast(),
            );
            let copied_bytes = COPIED_LIBRARY_BYTES.with(std::cell::Cell::get) - start;
            er_executor_destroy(pool);
            deliver(requests);
            expect_finish(&active, Status::Success);
            deliver(tickets(&pending));
            expect_finish(&pending, Status::Success);
            assert_eq!(
                rx.recv_timeout(Duration::from_secs(2)).unwrap(),
                (Status::ResourceLimit as u32, 0)
            );
            assert!(invocation.package.owner.is_null());
            assert_eq!(released_count.load(Ordering::SeqCst), 1);
            assert_eq!(copied_bytes, 0);
        }
    }

    #[test]
    fn cancelled_queue_releases_capacity_while_all_lanes_are_parked() {
        unsafe {
            let pool = er_executor_create(2, 4 * STACK_BYTES);
            assert!(!pool.is_null());
            let mut active = Vec::new();
            for _ in 0..4 {
                let (rx, _) = start(pool);
                active.push((tickets(&rx), rx));
            }
            let pending: Vec<_> = (0..4).map(|_| start(pool)).collect();
            let (overflow, _) = start(pool);
            expect_finish(&overflow, Status::ResourceLimit);
            let started = Instant::now();
            for (_, flag) in &pending {
                flag.store(true, Ordering::Release);
            }
            for (rx, _) in pending {
                expect_finish(&rx, Status::Cancelled);
            }
            eprintln!("four queued cancellations: {:?}", started.elapsed());
            let replacements: Vec<_> = (0..4).map(|_| start(pool)).collect();
            er_executor_destroy(pool);
            for (requests, rx) in active {
                deliver(requests);
                expect_finish(&rx, Status::Success);
            }
            for (rx, _) in replacements {
                deliver(tickets(&rx));
                expect_finish(&rx, Status::Success);
            }
        }
    }

    fn expect_finish(rx: &mpsc::Receiver<Event>, expected: Status) {
        match rx.recv_timeout(Duration::from_secs(2)).unwrap() {
            Event::Finished(code) => assert_eq!(code, expected as u32),
            Event::Request(..) => panic!("unexpected guest HTTP request"),
        }
    }
}
