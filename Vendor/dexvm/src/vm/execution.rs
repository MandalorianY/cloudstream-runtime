//! Limits shared by interpreted instructions and native execution engines.
use super::value::JValue;
use super::{error::JvmError, NatErr};
use std::rc::Rc;
use std::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    Cancelled,
    Host,
    Limit,
    Timeout,
    Network,
    Browser,
    HttpUnavailable,
    BrowserUnavailable,
    EnvironmentUnavailable,
    SocketUnavailable,
}

#[derive(Clone, Default)]
pub struct ExecutionControl {
    pub failure: std::cell::Cell<Option<Fault>>,
    pub(crate) host_throw: Option<(u32, usize, Fault)>,
    pub deadline: Option<Instant>,
    /// A catchable Kotlin timeout, distinct from the host execution limit.
    pub coroutine_deadline: Option<Instant>,
    pub(crate) coroutine_context: Option<JValue>,
    pub cancelled: Option<Rc<dyn Fn() -> bool>>,
    pub memory_pressure: Option<Rc<dyn Fn(usize) -> bool>>,
    pub exact_memory_pressure: Option<Rc<dyn Fn(usize) -> bool>>,
    pub denied_http_bodies: usize,
    pub(crate) checkpoints: u8,
}

impl ExecutionControl {
    pub fn interrupted(&self) -> bool {
        self.deadline_or_cancelled() || self.check_allocation(0).is_err()
    }

    fn deadline_or_cancelled(&self) -> bool {
        self.deadline
            .is_some_and(|deadline| Instant::now() >= deadline)
            || self.cancelled.as_ref().is_some_and(|cancelled| cancelled())
    }

    pub fn check(&self) -> Result<(), JvmError> {
        self.check_allocation(0)?;
        self.check_cancellation()
    }

    pub(crate) fn check_cancellation(&self) -> Result<(), JvmError> {
        if self.deadline_or_cancelled() {
            Err(JvmError::Fatal(
                "runtime cancelled or execution deadline exceeded".into(),
            ))
        } else {
            Ok(())
        }
    }
    /// Advisory: declining extra work doesn't record a terminal failure.
    pub(super) fn has_allocation_headroom(&self, bytes: usize) -> bool {
        !self
            .memory_pressure
            .as_ref()
            .is_some_and(|check| check(bytes))
    }

    #[track_caller]
    pub fn check_allocation(&self, bytes: usize) -> Result<(), JvmError> {
        if self.has_allocation_headroom(bytes) {
            Ok(())
        } else {
            Err(self.allocation_denied(bytes))
        }
    }

    #[track_caller]
    pub fn check_exact_allocation(&self, bytes: usize) -> Result<(), JvmError> {
        if self.permits_exact_allocation(bytes) {
            Ok(())
        } else {
            Err(self.allocation_denied(bytes))
        }
    }

    #[track_caller]
    pub(super) fn allocation_denied(&self, bytes: usize) -> JvmError {
        self.failure.set(Some(Fault::Limit));
        allocation_error(bytes, std::panic::Location::caller())
    }

    pub fn permits_exact_allocation(&self, bytes: usize) -> bool {
        self.exact_memory_pressure.as_ref().map_or_else(
            || self.check_allocation(bytes).is_ok(),
            |check| !check(bytes),
        )
    }
}

fn allocation_error(bytes: usize, caller: &std::panic::Location<'_>) -> JvmError {
    let file = caller.file().rsplit('/').next().unwrap_or("runtime");
    JvmError::Fatal(format!(
        "runtime memory budget exceeded while reserving {bytes} bytes at {file}:{}",
        caller.line()
    ))
}

impl super::Vm {
    pub(crate) fn host_exception(&mut self, error: NatErr, fault: Fault) -> NatErr {
        if let NatErr::Throw(id) = error {
            self.execution.host_throw = Some((id, self.arena.slot_generation(id), fault));
        }
        error
    }
    pub fn record_failure(&mut self, error: &JvmError) {
        let fault = match error {
            JvmError::BudgetExceeded | JvmError::StackOverflow => Fault::Limit,
            JvmError::Uncaught(id) => {
                if let Some((source, generation, fault)) = self.execution.host_throw {
                    if *id == source && self.arena.slot_generation(*id) == generation {
                        self.execution.failure.set(Some(fault));
                        return;
                    }
                }
                let Some(object) = self.arena.get(*id) else {
                    return;
                };
                match self.class_desc_str(object.class).as_str() {
                    "Ljava/io/IOException;" => Fault::Network,
                    "Ljava/net/SocketTimeoutException;"
                    | "Lkotlinx/coroutines/TimeoutCancellationException;" => Fault::Timeout,
                    "Ljava/lang/OutOfMemoryError;" => Fault::Limit,
                    _ => return,
                }
            }
            _ => return,
        };
        self.execution.failure.set(Some(fault));
    }

    pub(crate) fn check_array_allocation(
        &self,
        descriptor: &str,
        count: usize,
    ) -> Result<(), JvmError> {
        self.execution
            .check_allocation(array_size(descriptor, count)?)
    }

    pub(crate) fn check_coroutine_deadlines(&mut self) -> Result<(), NatErr> {
        self.execution.check().map_err(NatErr::Fatal)?;
        if self
            .execution
            .coroutine_deadline
            .is_some_and(|d| Instant::now() >= d)
        {
            return Err(NatErr::Throw(self.throwable_of(
                "Lkotlinx/coroutines/TimeoutCancellationException;",
                "coroutine timeout",
            )));
        }
        Ok(())
    }
}

fn array_size(descriptor: &str, count: usize) -> Result<usize, JvmError> {
    let width = match descriptor {
        "B" | "Z" => 1,
        "C" | "S" => 2,
        "I" | "F" => 4,
        "J" | "D" => 8,
        _ => std::mem::size_of::<super::value::JValue>(),
    };
    count
        .checked_mul(width)
        .filter(|&size| size <= 8 * 1024 * 1024)
        .ok_or_else(|| JvmError::Fatal("guest array allocation limit exceeded".into()))
}

/// Uses the already vendored SHA-256 implementation; never hashes a different read.
pub fn package_fingerprint(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut result = String::with_capacity(64);
    for byte in Sha256::digest(bytes) {
        result.push(HEX[usize::from(byte >> 4)] as char);
        result.push(HEX[usize::from(byte & 15)] as char);
    }
    result
}
