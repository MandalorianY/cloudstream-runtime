//! Thread-affine execution handle and synchronous/manual driving.

use super::{capture, failure, internal, materialize, signal, Input, PackageCheck, Prepared};
use super::{
    Arc, AtomicBool, ERExecutionPolicy, ERHostServices, ERInvocation, ERResult, Failure, Status,
};
use crate::pending::{Execution, Step};
use std::{
    panic::{catch_unwind, AssertUnwindSafe},
    sync::atomic::Ordering,
    task::Waker,
    thread,
    time::{Duration, Instant},
};

pub struct ERExecution {
    run: Result<Execution, Failure>,
    changed: Arc<AtomicBool>,
}
impl ERExecution {
    pub(super) fn new(input: Input) -> Self {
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
    pub(super) fn poll(&mut self, waker: &Waker) -> Result<ERResult, Instant> {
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
