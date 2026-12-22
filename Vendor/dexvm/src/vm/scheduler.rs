//! Cooperative guest jobs. Only owned HTTP messages leave the interpreter thread.
//! At each switch the running stack transfers exclusive ownership of the VM back
//! to the dispatcher. Native call frames never share a mutable VM reference.
use super::error::JvmError;
use super::native::http::{HttpData, HttpResp, HttpResult};
use super::native::kotlinx::coroutines::{
    context_job_or_null, invoke_job_completion, publish_job_completion,
};
use super::object::Native;
use super::value::JValue;
use super::{NatErr, Vm};
// Shared by the native invocation driver and guest jobs.
pub use corosensei::{stack::DefaultStack, Coroutine, CoroutineResult, Yielder};
use std::collections::{HashSet, VecDeque};
use std::ptr::NonNull;
use std::sync::Arc;
#[cfg(test)]
use std::time::Duration;
use std::time::Instant;

enum Operation {
    Http(HttpData),
    Command(super::browser::SharedBrowserCall, serde_json::Value),
}
impl Operation {
    fn execute(self, transport: &Transport) -> Reply {
        match self {
            Self::Http(data) => Reply::Http(transport(&data)),
            Self::Command(callback, data) => Reply::Command(callback(&data)),
        }
    }
}

#[path = "native_transport.rs"]
mod native_transport;
use native_transport::with_transport;

/// An invocation-local stack-suspension hook. Drive the borrowed readiness
/// future until completion or timeout, then resume on the same thread.
/// Never retain the future or re-enter this VM while suspended.
pub type Suspend = Arc<
    dyn Fn(std::pin::Pin<&mut dyn std::future::Future<Output = ()>>, Option<std::time::Duration>)
        + Send
        + Sync,
>;

/// Borrowed only for submission; a completion may outlive the invocation.
pub enum Submission<'a> {
    Http(&'a HttpData),
    Command(&'a serde_json::Value),
}
pub type Completion = Box<dyn FnOnce(Reply) + Send>;
pub type Submit = Arc<dyn Fn(Submission<'_>, Completion) + Send + Sync>;

pub enum Reply {
    Http(HttpResult),
    Command(Result<serde_json::Value, String>),
}
type ResultValue = Result<JValue, JvmError>;
pub type Transport = Arc<dyn Fn(&HttpData) -> HttpResult + Send + Sync>;
type Task = Coroutine<Resume, Suspended, (Box<Vm>, ResultValue)>;
type Pause = Yielder<Resume, Suspended>;
pub(crate) const MAX_CONCURRENT_REQUESTS: usize = 8;
const RUNNING_TASK_LIMIT: usize = 128;
const TASK_LIMIT: usize = 1024;
const STACK_HEADROOM: usize = 32 * 1024;
const CONSTRAINED_HTTP_CONCURRENCY: usize = 2;
// Account for response decoding and guest expansion before opening more work.
const RESPONSE_HEADROOM: usize = 4 * 1024 * 1024;
const HTTP_BYTES_BETWEEN_COLLECTIONS: usize = 512 * 1024;

#[derive(Clone, Copy)]
pub(super) struct FiberHandle(NonNull<Pause>);
impl FiberHandle {
    /// Address of this coroutine's yielder: stable for the job's lifetime and
    /// distinct between concurrently running jobs.
    pub(crate) fn token(self) -> usize {
        self.0.as_ptr() as usize
    }
}
struct Resume {
    vm: Box<Vm>,
    response: Option<Reply>,
    stopping: bool,
}
struct Suspended {
    vm: Box<Vm>,
    event: Event,
    protected: usize,
    roots: Vec<u32>,
}
enum Event {
    Quantum,
    Spawn {
        job: u32,
        block: JValue,
        scope: JValue,
        owner: Option<u32>,
        context: Option<JValue>,
        deadline: Option<Instant>,
    },
    RunJavaThread(JValue),
    Request(Operation),
    Wait(Option<u32>),
    JoinScope(u32),
    WaitUntil(u32, Instant),
    Notify(Option<u32>),
    Sleep(Instant),
    Finish,
    StartPending(u32),
    Cancel(u32, JValue),
    CancelChildren(u32, JValue),
}

pub fn active(vm: &Vm) -> bool {
    vm.fiber.is_some()
}

fn suspend(vm: &mut Vm, event: Event) -> Result<Option<Reply>, NatErr> {
    let quantum = matches!(event, Event::Quantum);
    let handle = vm
        .fiber
        .take()
        .ok_or_else(|| failure("no active coroutine"))?;
    let gc_stack = std::mem::take(&mut vm.gc_stack);
    let native_roots = std::mem::take(&mut vm.arena.native_roots);
    let tracking = std::mem::take(&mut vm.arena.root_allocations);
    let java_threads = std::mem::take(&mut vm.java_threads);
    let protected = gc_stack.permit.unwrap_or(vm.arena.generation);
    let mut roots = Vec::new();
    if gc_stack.permit.is_some() {
        gc_stack.append_roots(&mut roots);
        for frame in &vm.frames {
            frame.append_roots(&mut roots);
        }
        roots.extend_from_slice(&native_roots);
        for thread in &java_threads {
            thread.append_roots(&mut roots);
        }
        if let Some(JValue::Obj(id)) = vm.execution.coroutine_context {
            roots.push(id);
        }
    }
    let frames = std::mem::take(&mut vm.frames);
    let depth = std::mem::take(&mut vm.recursion_depth);
    let context = vm.execution.coroutine_context.take();
    let deadline = vm.execution.coroutine_deadline.take();
    let loading = std::mem::take(&mut vm.loading);
    let state = Box::new(std::mem::replace(
        vm,
        Vm::shell(Vec::new(), Box::new(std::io::sink())),
    ));
    // The handle is installed by this coroutine's entry function. It is absent
    // from the transferred VM and lives until the entry function returns.
    let resume = unsafe { handle.0.as_ref() }.suspend(Suspended {
        vm: state,
        event,
        protected,
        roots,
    });
    *vm = *resume.vm;
    vm.fiber = Some(handle);
    vm.frames = frames;
    vm.gc_stack = gc_stack;
    vm.arena.native_roots = native_roots;
    vm.arena.root_allocations = tracking;
    vm.java_threads = java_threads;
    vm.recursion_depth = depth;
    vm.execution.coroutine_context = context;
    vm.execution.coroutine_deadline = deadline;
    vm.loading = loading;
    if resume.stopping {
        return Err(failure("guest task cancelled"));
    }
    if !quantum {
        vm.check_coroutine_deadlines()?;
    }
    Ok(resume.response)
}
// A checkpoint occurs every 1024 instructions. Return to the host without
// scheduling another guest: the current interpreter still owns native roots.
pub(super) fn checkpoint(vm: &mut Vm) -> Result<(), JvmError> {
    vm.execution.checkpoints += 1;
    if vm.execution.checkpoints < 64 {
        return Ok(());
    }
    vm.execution.checkpoints = 0;
    if active(vm) {
        if let Err(failure) = suspend(vm, Event::Quantum) {
            return Err(match failure {
                NatErr::Fatal(e) => e,
                _ => JvmError::Fatal("interrupted guest quantum".into()),
            });
        }
    } else {
        yield_quantum(vm);
    }
    vm.execution.check_cancellation()
}

fn yield_quantum(vm: &Vm) {
    if let Some(hook) = &vm.suspend {
        let mut pending = std::pin::pin!(std::future::pending());
        hook(pending.as_mut(), Some(std::time::Duration::ZERO));
    }
}

fn failure(reason: &str) -> NatErr {
    NatErr::Fatal(JvmError::Fatal(reason.into()))
}
pub(crate) fn http(vm: &mut Vm, request: HttpData) -> Result<HttpResp, NatErr> {
    match suspend(vm, Event::Request(Operation::Http(request)))? {
        Some(Reply::Http(response)) => response.map_err(|error| error.exception(vm)),
        _ => Err(failure("missing HTTP reply")),
    }
}
pub(crate) fn command(
    vm: &mut Vm,
    callback: super::browser::SharedBrowserCall,
    request: serde_json::Value,
) -> Result<Result<serde_json::Value, String>, NatErr> {
    match suspend(vm, Event::Request(Operation::Command(callback, request)))? {
        Some(Reply::Command(response)) => Ok(response),
        _ => Err(failure("missing command reply")),
    }
}
pub(crate) fn spawn(vm: &mut Vm, job: u32, block: JValue, scope: JValue) -> Result<(), NatErr> {
    let owner = match scope {
        JValue::Obj(id) => match &vm.arena.objects[id as usize].native {
            Some(Native::CoroutineScope { context }) => Some(*context),
            _ => None,
        },
        _ => None,
    };
    let owner = match owner.or(vm.execution.coroutine_context) {
        Some(context) => match context_job_or_null(vm, context)? {
            JValue::Obj(id) => Some(id),
            _ => None,
        },
        None => None,
    };
    suspend(
        vm,
        Event::Spawn {
            job,
            block,
            scope,
            owner,
            context: vm.execution.coroutine_context,
            deadline: vm.execution.coroutine_deadline,
        },
    )
    .map(|_| ())
}
pub(crate) fn start_java_thread(vm: &mut Vm, thread: JValue) -> Result<(), NatErr> {
    suspend(vm, Event::RunJavaThread(thread)).map(|_| ())
}
pub(crate) fn notify(vm: &mut Vm) -> Result<(), NatErr> {
    if active(vm) {
        suspend(vm, Event::Notify(None))?;
    }
    Ok(())
}
pub(crate) fn wait(vm: &mut Vm) -> Result<(), NatErr> {
    suspend(vm, Event::Wait(None)).map(|_| ())
}
pub(crate) fn wait_on(vm: &mut Vm, id: u32) -> Result<(), NatErr> {
    let event = vm
        .execution
        .coroutine_deadline
        .map_or(Event::Wait(Some(id)), |deadline| {
            Event::WaitUntil(id, deadline)
        });
    suspend(vm, event).map(|_| ())
}
pub(crate) fn join_scope(vm: &mut Vm, id: u32) -> Result<(), NatErr> {
    suspend(vm, Event::JoinScope(id)).map(|_| ())
}
pub(crate) fn wait_on_until(vm: &mut Vm, id: u32, until: Instant) -> Result<(), NatErr> {
    suspend(vm, Event::WaitUntil(id, until)).map(|_| ())
}
pub(crate) fn notify_for(vm: &mut Vm, id: u32) -> Result<(), NatErr> {
    if active(vm) {
        suspend(vm, Event::Notify(Some(id)))?;
    }
    Ok(())
}
pub(crate) fn sleep(vm: &mut Vm, until: Instant) -> Result<(), NatErr> {
    suspend(vm, Event::Sleep(until)).map(|_| ())
}
pub(crate) fn cancel_job(vm: &mut Vm, id: u32, cause: JValue) -> Result<(), NatErr> {
    suspend(vm, Event::Cancel(id, cause)).map(|_| ())
}
pub(crate) fn cancel_children(vm: &mut Vm, id: u32, cause: JValue) -> Result<(), NatErr> {
    suspend(vm, Event::CancelChildren(id, cause)).map(|_| ())
}
/// Give a queued child one turn without joining it or waiting for timers.
pub fn start_pending(vm: &mut Vm, job: u32) -> Result<(), NatErr> {
    suspend(vm, Event::StartPending(job)).map(|_| ())
}
pub fn finish(vm: &mut Vm) -> Result<(), NatErr> {
    suspend(vm, Event::Finish).map(|_| ())
}

mod driver;
mod jobs;
pub use driver::{run, run_all, EntryPoint};
use jobs::*;

pub(crate) fn cancellation_cause(vm: &mut Vm) -> JValue {
    JValue::Obj(vm.throwable_of(
        "Ljava/util/concurrent/CancellationException;",
        "job cancelled",
    ))
}

fn record_child_failure(vm: &mut Vm, error: &JvmError) {
    if vm
        .child_failures
        .as_ref()
        .is_none_or(|failures| failures.len() >= 16)
    {
        return;
    }
    let detail = match error {
        JvmError::Uncaught(id) => match vm.arena.get(*id) {
            Some(object) => {
                let class = vm.class_desc_str(object.class);
                let message = match &object.native {
                    Some(Native::Throwable { message, .. }) => message.as_deref().unwrap_or(""),
                    _ => "",
                };
                format!("{class}: {message}")
            }
            None => error.to_string(),
        },
        _ => error.to_string(),
    };
    if let Some(failures) = &mut vm.child_failures {
        failures.push(detail.chars().take(512).collect());
    }
}

#[cfg(test)]
mod tests;
