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
    pub start: Box<dyn FnOnce() -> Result<Execution, Failure> + Send>,
}
type Input = Result<Prepared, Failure>;
unsafe fn capture(
    i: *mut ERInvocation,
    s: *const ERHostServices,
    p: *const ERExecutionPolicy,
) -> Input {
    catch_unwind(AssertUnwindSafe(|| {
        let i = i.as_mut().ok_or("missing invocation")?;
        let owner = PackageOwner(std::mem::take(&mut i.package));
        prepare(
            i,
            owner,
            s.as_ref().ok_or("missing services")?,
            p.as_ref().ok_or("missing policy")?,
        )
    }))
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
            Ok(p) => Self {
                run: (p.start)(),
                changed: p.changed,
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
    Box::into_raw(Box::new(ERExecution::new(capture(i, s, p))))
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
    let mut handle = ERExecution::new(capture(i, s, p));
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
struct Lane {
    send: mpsc::SyncSender<Job>,
    slots: Arc<AtomicUsize>,
    thread: thread::Thread,
}
pub struct ERExecutor {
    lanes: Vec<Lane>,
    next: AtomicUsize,
}

fn worker(rx: mpsc::Receiver<Job>, limit: usize, slots: Arc<AtomicUsize>) {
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
            let (input, done) = pending.pop_front().unwrap();
            let cancelled = input
                .as_ref()
                .is_ok_and(|p| p.cancelled.as_ref().is_some_and(|check| check()));
            if !cancelled && active.len() == limit {
                pending.push_back((input, done));
                continue;
            }
            slots.fetch_add(1, Ordering::Relaxed);
            if cancelled {
                drop(input);
                done.finish(failure(Failure::new(Status::Cancelled, "cancelled")));
            } else {
                active.push((ERExecution::new(input), done));
            }
        }
        let mut next = Instant::now() + Duration::from_millis(50);
        let mut i = 0;
        while i < active.len() {
            match active[i].0.poll(&wake) {
                Ok(result) => {
                    let (run, done) = active.swap_remove(i);
                    drop(run);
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
        let slots = Arc::new(AtomicUsize::new(limit));
        let worker_slots = slots.clone();
        let Ok(worker) = thread::Builder::new()
            .name("runtime".into())
            .spawn(move || worker(rx, limit, worker_slots))
        else {
            return std::ptr::null_mut();
        };
        lanes.push(Lane {
            send,
            slots,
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
    let mut job = (capture(i, s, p), Callback(finish, context as usize));
    let count = pool.lanes.len();
    let first = pool.next.fetch_add(1, Ordering::Relaxed) % count;
    for offset in 0..count {
        let lane = &pool.lanes[(first + offset) % count];
        if lane
            .slots
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
            .is_err()
        {
            continue;
        }
        match lane.send.try_send(job) {
            Ok(()) => {
                lane.thread.unpark();
                return;
            }
            Err(mpsc::TrySendError::Full(j) | mpsc::TrySendError::Disconnected(j)) => {
                lane.slots.fetch_add(1, Ordering::Relaxed);
                job = j;
            }
        }
    }
    job.1.finish(failure(Failure::new(
        Status::ResourceLimit,
        "executor saturated",
    )))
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
        let (tx, rx) = mpsc::channel();
        let flag = Arc::new(AtomicBool::new(false));
        let client = Box::into_raw(Box::new(Client {
            tx,
            stop: flag.clone(),
        }));
        let data = include_bytes!("../../Tests/Fixtures/concurrent-lookup.cs3");
        let text=CString::new(r#"{"schemaVersion":1,"operation":"streams","provider":0,"pluginClass":"Lapp/cloudstream/ConcurrentLookupFixture;","useBundledSDK":true,"preferences":{},"page":1,"query":"fixture"}"#).unwrap();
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
