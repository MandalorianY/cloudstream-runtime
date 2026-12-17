//! Cooperative guest jobs. Only owned HTTP messages leave the interpreter thread.
//! At each switch the running stack transfers exclusive ownership of the VM back
//! to the dispatcher. Native call frames never share a mutable VM reference.
use super::error::JvmError;
use super::native::http::{HttpData, HttpResp};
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
    Http(HttpResp),
    Command(Result<serde_json::Value, String>),
}
type ResultValue = Result<JValue, JvmError>;
pub type Transport = Arc<dyn Fn(&HttpData) -> HttpResp + Send + Sync>;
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
        Some(Reply::Http(response)) => Ok(response),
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
pub fn finish(vm: &mut Vm) -> Result<(), NatErr> {
    suspend(vm, Event::Finish).map(|_| ())
}

struct Job {
    stack: Option<Task>,
    make_stack: Option<Box<dyn FnOnce() -> Task>>,
    deferred: Option<u32>,
    is_completion_handler: bool,
    is_java_thread: bool,
    protected: usize,
    captures: Vec<u32>,
    saved_roots: Vec<u32>,
    waiting_on: Option<u32>,
    joining_scope: Option<u32>,
    owner: Option<u32>,
    ancestors: Vec<u32>,
    stopping: bool,
}
impl Job {
    fn started(&self) -> bool {
        self.stack.is_some()
    }
    fn resume(&mut self, resume: Resume) -> CoroutineResult<Suspended, (Box<Vm>, ResultValue)> {
        let stack = self
            .stack
            .get_or_insert_with(|| self.make_stack.take().expect("each task starts once")());
        let mut input = resume;
        loop {
            let stopping = input.stopping;
            match stack.resume(input) {
                CoroutineResult::Yield(s) if matches!(s.event, Event::Quantum) => {
                    if !stopping {
                        yield_quantum(&s.vm);
                    }
                    input = Resume {
                        vm: s.vm,
                        response: None,
                        stopping,
                    };
                }
                other => return other,
            }
        }
    }
    fn cancel_if_descendant(&mut self, id: u32) {
        self.stopping |= self.deferred == Some(id) || self.ancestors.contains(&id);
    }
}
fn job(
    deferred: Option<u32>,
    context: Option<JValue>,
    deadline: Option<Instant>,
    body: impl FnOnce(&mut Vm) -> ResultValue + 'static,
) -> Job {
    let make_stack = move || {
        Coroutine::new(move |pause, resume: Resume| {
            let mut vm = resume.vm;
            vm.fiber = Some(FiberHandle(NonNull::from(pause)));
            vm.execution.coroutine_context = context;
            vm.execution.coroutine_deadline = deadline;
            let result = body(&mut vm);
            vm.gc_stack.permit = None;
            vm.fiber = None;
            vm.execution.coroutine_context = None;
            vm.execution.coroutine_deadline = None;
            (vm, result)
        })
    };
    Job {
        stack: None,
        make_stack: Some(Box::new(make_stack)),
        deferred,
        is_completion_handler: false,
        is_java_thread: false,
        protected: 0,
        captures: vec![],
        saved_roots: vec![],
        waiting_on: None,
        joining_scope: None,
        owner: None,
        ancestors: vec![],
        stopping: false,
    }
}

struct Jobs {
    ready: VecDeque<(Job, Option<Reply>)>,
    waiting: Vec<Job>,
    cold: VecDeque<Job>,
    entries: VecDeque<Job>,
    sleeping: Vec<(Instant, Job)>,
    pending_requests: VecDeque<(Job, Operation)>,
    in_flight: std::collections::HashMap<usize, Job>,
}
impl Jobs {
    fn children(&self, owner: u32) -> Vec<u32> {
        self.iter()
            .filter(|child| child.owner == Some(owner))
            .filter_map(|child| child.deferred)
            .collect()
    }

    fn wake_joined_scopes(&mut self) {
        let mut index = 0;
        while index < self.waiting.len() {
            if self.waiting[index]
                .joining_scope
                .is_some_and(|scope| !self.iter().any(|child| child.owner == Some(scope)))
            {
                let mut task = self.waiting.swap_remove(index);
                task.joining_scope = None;
                self.ready.push_back((task, None));
            } else {
                index += 1;
            }
        }
    }

    fn fail_scope(&mut self, vm: &mut Vm, owner: u32, error: JValue) -> Result<(), JvmError> {
        let Some(scope) = vm.arena.get(owner) else {
            return Ok(());
        };
        if vm.class_desc_str(scope.class) != "kotlinx.coroutines.CompletableJob"
            || !matches!(&scope.native, Some(Native::Deferred { error, completed: false, .. }) if error.is_null_ref())
        {
            return Ok(());
        }
        let Some(error_class) = vm.object_class(error) else {
            return Ok(());
        };
        let cancellation =
            vm.ensure_class_by_desc("Ljava/util/concurrent/CancellationException;")?;
        if vm.is_assignable(error_class, cancellation)? {
            return Ok(());
        }
        if let Some(Native::Deferred { error: failure, .. }) =
            &mut vm.arena.objects[owner as usize].native
        {
            *failure = error;
        }
        for child in self.children(owner) {
            let cause = cancellation_cause(vm);
            self.cancel(vm, child, cause);
        }
        Ok(())
    }

    fn cancel(&mut self, vm: &mut Vm, id: u32, cause: JValue) {
        for job in self
            .ready
            .iter_mut()
            .map(|(job, _)| job)
            .chain(&mut self.cold)
            .chain(&mut self.entries)
            .chain(&mut self.waiting)
            .chain(self.sleeping.iter_mut().map(|(_, job)| job))
            .chain(self.pending_requests.iter_mut().map(|(job, _)| job))
            .chain(self.in_flight.values_mut())
        {
            job.cancel_if_descendant(id);
        }
        self.finish_job(vm, id, JValue::Null, cause, true);
        let mut i = 0;
        while i < self.sleeping.len() {
            let sleeper = &self.sleeping[i].1;
            if sleeper.deferred == Some(id) || sleeper.ancestors.contains(&id) {
                let (_, child) = self.sleeping.swap_remove(i);
                self.ready.push_back((child, None));
            } else {
                i += 1;
            }
        }
    }

    fn finish_job(&mut self, vm: &mut Vm, id: u32, value: JValue, cause: JValue, cancelling: bool) {
        if let Some(handles) = publish_job_completion(vm, JValue::Obj(id), value, cause) {
            if !handles.is_empty() {
                let captures = handles
                    .iter()
                    .chain([&cause])
                    .filter_map(|value| match value {
                        JValue::Obj(id) => Some(*id),
                        _ => None,
                    })
                    .collect();
                // This is guest code. Run it on a VM stack so native calls can wake waiters.
                let mut callback = job(None, None, None, move |vm| {
                    invoke_job_completion(vm, &handles, cause).map_err(|error| match error {
                        NatErr::Throw(id) => JvmError::Uncaught(id),
                        NatErr::Fatal(error) => error,
                    })
                });
                callback.is_completion_handler = true;
                callback.captures = captures;
                self.ready.push_front((callback, None));
            }
        }
        self.wake_waiters(Some(id), cancelling);
    }

    fn count(&self) -> usize {
        self.queued_count() + self.running_count()
    }
    fn queued_count(&self) -> usize {
        self.cold.len() + self.entries.len()
    }
    fn running_count(&self) -> usize {
        self.ready.len()
            + self.waiting.len()
            + self.sleeping.len()
            + self.pending_requests.len()
            + self.in_flight.len()
    }
    fn take_awaited_job(&mut self) -> Option<Job> {
        if self.cold.is_empty() || self.waiting.is_empty() {
            return None;
        }
        let awaited: HashSet<_> = self
            .waiting
            .iter()
            .filter_map(|task| task.waiting_on)
            .collect();
        let index = self
            .cold
            .iter()
            .position(|task| task.deferred.is_some_and(|id| awaited.contains(&id)))?;
        self.cold.remove(index)
    }
    fn iter(&self) -> impl Iterator<Item = &Job> {
        self.ready
            .iter()
            .map(|(j, _)| j)
            .chain(&self.cold)
            .chain(&self.entries)
            .chain(&self.waiting)
            .chain(self.sleeping.iter().map(|(_, j)| j))
            .chain(self.pending_requests.iter().map(|(j, _)| j))
            .chain(self.in_flight.values())
    }

    fn publish_roots(
        &self,
        vm: &mut Vm,
        host_floor: usize,
        running: Option<&Job>,
        result: Option<JValue>,
    ) {
        vm.parked_generation = self
            .iter()
            .map(|job| job.protected)
            .max()
            .unwrap_or(0)
            .max(host_floor);
        let word_bits = u64::BITS as usize;
        vm.job_roots
            .resize(vm.arena.objects.len().div_ceil(word_bits), 0);
        vm.job_roots.fill(0);
        let mut mark = |id: u32| {
            let slot = id as usize;
            if let Some(word) = vm.job_roots.get_mut(slot / word_bits) {
                *word |= 1 << (slot % word_bits);
            }
        };
        for job in self.iter().chain(running) {
            job.saved_roots
                .iter()
                .chain(&job.captures)
                .chain(&job.ancestors)
                .copied()
                .chain(job.waiting_on)
                .chain(job.joining_scope)
                .chain(job.deferred)
                .chain(job.owner)
                .for_each(&mut mark);
        }
        if let Some(JValue::Obj(id)) = result {
            mark(id);
        }
    }

    fn drain(&mut self) -> Vec<Job> {
        self.ready
            .drain(..)
            .map(|(job, _)| job)
            .chain(self.cold.drain(..))
            .chain(self.entries.drain(..))
            .chain(self.waiting.drain(..))
            .chain(self.sleeping.drain(..).map(|(_, job)| job))
            .chain(self.pending_requests.drain(..).map(|(job, _)| job))
            .chain(self.in_flight.drain().map(|(_, job)| job))
            .collect()
    }
    fn wake_waiters(&mut self, completed: Option<u32>, cancelling: bool) {
        let mut i = 0;
        while i < self.waiting.len() {
            let key = self.waiting[i].waiting_on;
            let cancelled = cancelling
                && completed.is_some_and(|id| {
                    self.waiting[i].deferred == Some(id) || self.waiting[i].ancestors.contains(&id)
                });
            if cancelled
                || (self.waiting[i].joining_scope.is_none() && (key.is_none() || key == completed))
            {
                let mut task = self.waiting.swap_remove(i);
                task.waiting_on = None;
                task.joining_scope = None;
                self.ready.push_back((task, None));
            } else {
                i += 1;
            }
        }
        if completed.is_some() {
            let mut index = 0;
            while index < self.sleeping.len() {
                if self.sleeping[index].1.waiting_on == completed {
                    let (_, mut task) = self.sleeping.swap_remove(index);
                    task.waiting_on = None;
                    self.ready.push_back((task, None));
                } else {
                    index += 1;
                }
            }
        }
    }
}

/// Invoke one guest entry point, including its nested Kotlin jobs, on a single heap.
pub fn run(
    vm: &mut Vm,
    transport: Transport,
    cancel_http: impl Fn(),
    body: impl FnOnce(&mut Vm) -> ResultValue + 'static,
) -> ResultValue {
    run_jobs(
        vm,
        transport,
        cancel_http,
        vec![job(None, None, None, body)],
    )
}

/// Independent entry points share one interpreter and the same HTTP backpressure.
/// Each entry must publish every captured guest handle; host results can be moved
/// out inside its body so completed guest graphs need not remain live.
pub struct EntryPoint {
    pub roots: Vec<u32>,
    pub body: Box<dyn FnOnce(&mut Vm) -> ResultValue>,
}
pub fn run_all(
    vm: &mut Vm,
    transport: Transport,
    cancel_http: impl Fn(),
    entries: Vec<EntryPoint>,
) -> Result<(), JvmError> {
    if entries.len() > TASK_LIMIT {
        return Err(JvmError::Fatal("guest task limit".into()));
    }
    let jobs = entries
        .into_iter()
        .map(|entry| {
            let mut task = job(None, None, None, entry.body);
            task.captures = entry.roots;
            task
        })
        .collect();
    run_jobs(vm, transport, cancel_http, jobs).map(|_| ())
}
fn run_jobs(
    vm: &mut Vm,
    transport: Transport,
    cancel_http: impl Fn(),
    entries: Vec<Job>,
) -> ResultValue {
    let mut entries: VecDeque<_> = entries.into();
    let Some(root) = entries.pop_front() else {
        return Ok(JValue::Null);
    };
    let submit = vm.submit.clone();
    let suspend = vm.suspend.clone();
    let host_floor = vm.arena.generation;
    let registration = vm.registration_daemons.is_some();
    // Keep source checks concurrent while limiting overlapping response bodies in the helper.
    let response_collection_interval = if vm.execution.memory_pressure.is_some() {
        64 * 1024
    } else {
        HTTP_BYTES_BETWEEN_COLLECTIONS
    };
    let mut state = Some(Box::new(std::mem::replace(
        vm,
        Vm::shell(vec![], Box::new(std::io::sink())),
    )));
    let mut jobs = Jobs {
        ready: [(root, None)].into(),
        waiting: vec![],
        cold: VecDeque::new(),
        entries,
        sleeping: vec![],
        pending_requests: VecDeque::new(),
        in_flight: Default::default(),
    };
    let mut ticket = 0;
    let mut root_result = None;
    let mut delivered_http_bytes = 0usize;
    let mut completed_task = false;
    let mut was_constrained = false;
    let result = with_transport(suspend, |dispatch| {
        let outcome = (|| loop {
            // Timer callbacks are operation-scoped cooperative jobs, not host threads.
            if !registration
                && root_result.is_none()
                && state.as_ref().is_some_and(|vm| !vm.alarms.is_empty())
                && jobs.running_count() < RUNNING_TASK_LIMIT
            {
                if let Some(alarm) =
                    super::native::timer::ready(state.as_mut().expect("dispatcher owns VM"))
                {
                    let mut child = job(None, None, None, move |vm| {
                        super::native::timer::fire(vm, alarm)
                    });
                    child.is_java_thread = true;
                    child
                        .captures
                        .extend([alarm.timer.as_obj(), alarm.task.as_obj()]);
                    jobs.ready.push_back((child, None));
                }
            }
            let current = state.as_ref().expect("dispatcher owns VM");
            current.execution.check_cancellation()?;
            // Reserve room for a response before increasing overlap. While
            // pressure is high, let active jobs advance and release their
            // state while keeping independent request progress possible.
            let constrained = current
                .execution
                .check_allocation(RESPONSE_HEADROOM)
                .is_err();
            let available_requests = if constrained {
                CONSTRAINED_HTTP_CONCURRENCY
            } else {
                MAX_CONCURRENT_REQUESTS
            };
            for (id, response) in dispatch.poll() {
                if let Some(task) = jobs.in_flight.remove(&id) {
                    jobs.ready.push_front((task, Some(response)));
                }
            }
            // Defer detached initializer I/O until load actually suspends. Otherwise
            // cancelling it at registration exit can close the next operation's broker.
            let load_ready = registration
                && jobs.ready.iter().any(|(job, _)| {
                    job.deferred.is_none() && !job.is_java_thread && !job.is_completion_handler
                });
            while !load_ready && jobs.in_flight.len() < available_requests {
                let Some((task, request)) = jobs.pending_requests.pop_front() else {
                    break;
                };
                ticket += 1;
                let id = ticket;
                jobs.in_flight.insert(id, task);
                dispatch.start(id, request, transport.clone(), submit.as_ref());
            }
            let now = Instant::now();
            let mut i = 0;
            while i < jobs.sleeping.len() {
                if jobs.sleeping[i].0 <= now {
                    let (_, mut task) = jobs.sleeping.swap_remove(i);
                    task.waiting_on = None;
                    jobs.ready.push_back((task, None));
                } else {
                    i += 1;
                }
            }
            jobs.wake_joined_scopes();
            let idle_transport = jobs.in_flight.is_empty() && jobs.pending_requests.is_empty();
            if jobs.ready.is_empty()
                && jobs.in_flight.len() + jobs.pending_requests.len() < available_requests
            {
                let running = jobs.running_count();
                let next = if running < RUNNING_TASK_LIMIT {
                    jobs.take_awaited_job()
                        .or_else(|| jobs.cold.pop_front())
                        .or_else(|| jobs.entries.pop_front())
                } else if current.execution.check_allocation(STACK_HEADROOM).is_ok() {
                    // Awaited children can release wave after wave of parked parents.
                    // If the broker has no work, allow a queued producer to wake them too.
                    jobs.take_awaited_job()
                        .or_else(|| idle_transport.then(|| jobs.cold.pop_front()).flatten())
                } else {
                    None
                };
                if let Some(task) = next {
                    jobs.ready.push_back((task, None));
                }
            }
            let Some((mut task, response)) = jobs.ready.pop_front() else {
                if jobs.count() == 0 {
                    return root_result.take().unwrap_or(Ok(JValue::Null));
                }
                if jobs.in_flight.is_empty()
                    && jobs.sleeping.is_empty()
                    && jobs.pending_requests.is_empty()
                {
                    // Once all entry points have returned, passive hot-flow
                    // observers cannot receive further emissions on this VM.
                    // Unwind them through the ordinary cancellation path below.
                    if root_result.is_some()
                        && jobs.iter().all(|job| {
                            job.is_java_thread
                                || (job.deferred.is_some()
                                    && job
                                        .waiting_on
                                        .and_then(|id| current.arena.get(id))
                                        .is_some_and(|o| {
                                            matches!(o.native, Some(Native::SharedFlow(_)))
                                        }))
                        })
                    {
                        return root_result.take().expect("root has returned");
                    }
                    return Err(JvmError::Fatal(format!(
                        "guest coroutines cannot make progress ({} waiting, {} queued)",
                        jobs.waiting.len(),
                        jobs.queued_count(),
                    )));
                }
                if constrained && (!was_constrained || completed_task || delivered_http_bytes > 0) {
                    // This VM may sit on its caches throughout slow HTTP while a sibling needs the pages.
                    let owned = state.as_mut().expect("dispatcher owns VM");
                    jobs.publish_roots(
                        owned,
                        host_floor,
                        None,
                        root_result
                            .as_ref()
                            .and_then(|result| result.as_ref().ok())
                            .copied(),
                    );
                    owned.decoded_cache.trim(192 * 1024);
                    #[cfg(feature = "jsoup")]
                    owned.document_cache.evict();
                    owned.collect_since(host_floor, &[]);
                    was_constrained = true;
                    completed_task = false;
                    delivered_http_bytes = 0;
                }
                let vm = state.as_ref().expect("dispatcher owns VM");
                let now = Instant::now();
                let deadline = jobs
                    .sleeping
                    .iter()
                    .map(|(at, _)| *at)
                    .chain(vm.execution.deadline)
                    .min()
                    .map(|at| at.saturating_duration_since(now));
                let alarm = if !registration
                    && root_result.is_none()
                    && jobs.running_count() < RUNNING_TASK_LIMIT
                {
                    super::native::timer::next_delay(vm)
                } else {
                    None
                };
                // Completion (including transport cancellation) wakes recv immediately.
                // A poll-only host can cancel an idle guest without sending a reply.
                let poll = vm
                    .execution
                    .cancelled
                    .as_ref()
                    .map(|_| std::time::Duration::from_millis(50));
                dispatch.wait(deadline.into_iter().chain(alarm).chain(poll).min());
                continue;
            };
            let owned = state.as_mut().expect("dispatcher owns VM");
            jobs.publish_roots(
                owned,
                host_floor,
                Some(&task),
                root_result
                    .as_ref()
                    .and_then(|result| result.as_ref().ok())
                    .copied(),
            );
            if !task.started() {
                // Guest jobs expose captures. Host entries also retain the
                // handles that existed when this batch began.
                owned.gc_stack.permit = Some(if task.deferred.is_some() || task.is_java_thread {
                    0
                } else {
                    host_floor
                });
            }
            let incoming_bytes = match &response {
                Some(Reply::Http(reply)) => reply.body.as_ref().map_or(0, Vec::len),
                _ => 0,
            };
            // Reclaim at a safepoint before materializing a
            // large reply, while all parked stacks have their roots published.
            let memory_pressure = owned.execution.check_allocation(0).is_err();
            let entered_pressure = constrained && !was_constrained;
            was_constrained = constrained;
            if completed_task
                || memory_pressure
                || entered_pressure
                || delivered_http_bytes.saturating_add(incoming_bytes)
                    >= response_collection_interval
            {
                if constrained {
                    // Executing frames own their decoded instructions independently.
                    owned.decoded_cache.trim(192 * 1024);
                }
                #[cfg(feature = "jsoup")]
                if memory_pressure
                    || entered_pressure
                    || (incoming_bytes >= response_collection_interval
                        && owned.execution.memory_pressure.is_some())
                {
                    owned.document_cache.evict();
                }
                owned.collect_since(host_floor.max(task.protected), &[]);
                delivered_http_bytes = 0;
                completed_task = false;
            }
            owned.execution.check_allocation(0)?;
            delivered_http_bytes += incoming_bytes.min(response_collection_interval);
            let stopping = task.stopping;
            if stopping && !task.started() {
                if let Some(id) = task.deferred {
                    let cause = cancellation_cause(owned);
                    jobs.finish_job(owned, id, JValue::Null, cause, true);
                }
                continue;
            }
            match task.resume(Resume {
                vm: state.take().expect("dispatcher owns VM"),
                response,
                stopping,
            }) {
                CoroutineResult::Return((vm, result)) => {
                    state = Some(vm);
                    completed_task = true;
                    if let Some(id) = task.deferred {
                        let vm = state.as_mut().unwrap();
                        if !stopping {
                            if let Err(error) = &result {
                                record_child_failure(vm, error);
                            }
                        }
                        let (value, error) = if stopping {
                            (JValue::Null, cancellation_cause(vm))
                        } else {
                            match result {
                                Ok(value) => (value, JValue::Null),
                                Err(JvmError::Uncaught(id)) => (JValue::Null, JValue::Obj(id)),
                                Err(JvmError::MissingMethod(name)) => (
                                    JValue::Null,
                                    JValue::Obj(
                                        vm.throwable_of("Ljava/lang/NoSuchMethodError;", &name),
                                    ),
                                ),
                                Err(JvmError::MissingClass(name)) => (
                                    JValue::Null,
                                    JValue::Obj(
                                        vm.throwable_of("Ljava/lang/NoClassDefFoundError;", &name),
                                    ),
                                ),
                                Err(e) => return Err(e),
                            }
                        };
                        jobs.finish_job(vm, id, value, error, stopping);
                        if !stopping {
                            if let Some(owner) = task.owner {
                                jobs.fail_scope(vm, owner, error)?;
                            }
                        }
                    } else if task.is_java_thread {
                        if let Err(error) = &result {
                            match error {
                                JvmError::Uncaught(_) => {
                                    record_child_failure(state.as_mut().unwrap(), error)
                                }
                                _ if !stopping => return result,
                                _ => {}
                            }
                        }
                        jobs.wake_waiters(None, false);
                    } else {
                        let value = result?;
                        if !task.is_completion_handler {
                            if registration {
                                // The plug-in has returned from load. Only work
                                // it awaited belongs to this registration.
                                return Ok(value);
                            }
                            root_result = Some(Ok(value));
                        }
                        jobs.wake_waiters(None, false);
                    }
                }
                CoroutineResult::Yield(suspended) => {
                    task.protected = suspended.protected;
                    task.saved_roots = suspended.roots;
                    state = Some(suspended.vm);
                    match suspended.event {
                        Event::Quantum => unreachable!("handled by job"),
                        Event::Cancel(id, cause) | Event::CancelChildren(id, cause) => {
                            let targets = match suspended.event {
                                Event::CancelChildren(..) => jobs.children(id),
                                _ => vec![id],
                            };
                            let vm = state.as_mut().unwrap();
                            for target in targets {
                                task.cancel_if_descendant(target);
                                jobs.cancel(vm, target, cause);
                            }
                            jobs.ready.push_back((task, None));
                        }
                        Event::Request(request) => {
                            #[cfg(feature = "jsoup")]
                            if state.as_ref().unwrap().execution.memory_pressure.is_some()
                                && matches!(request, Operation::Command(..))
                            {
                                // The browser can stay active for seconds. A read-only
                                // guest HTML tree can be rebuilt if extraction resumes.
                                state.as_ref().unwrap().document_cache.evict();
                            }
                            jobs.pending_requests.push_back((task, request));
                        }
                        Event::Sleep(until) => jobs.sleeping.push((until, task)),
                        Event::Wait(key) => {
                            task.waiting_on = key;
                            jobs.waiting.push(task);
                        }
                        Event::JoinScope(scope) => {
                            task.joining_scope = Some(scope);
                            jobs.waiting.push(task);
                        }
                        Event::WaitUntil(key, until) => {
                            task.waiting_on = Some(key);
                            jobs.sleeping.push((until, task));
                        }
                        Event::Notify(key) => {
                            jobs.wake_waiters(key, false);
                            jobs.ready.push_back((task, None));
                        }
                        Event::Finish => {
                            jobs.waiting.push(task);
                            return Ok(JValue::Null);
                        }
                        Event::RunJavaThread(thread) => {
                            if jobs.running_count() + 2 > RUNNING_TASK_LIMIT {
                                jobs.waiting.push(task);
                                return Err(JvmError::Fatal("guest task limit".into()));
                            }
                            let mut child = job(None, None, None, move |vm| {
                                super::native::run_started_thread(vm, thread).map_err(|error| {
                                    match error {
                                        NatErr::Throw(id) => JvmError::Uncaught(id),
                                        NatErr::Fatal(error) => error,
                                    }
                                })
                            });
                            child.is_java_thread = true;
                            child.captures.push(thread.as_obj());
                            jobs.ready.push_back((task, None));
                            jobs.ready.push_back((child, None));
                        }
                        Event::Spawn {
                            job: id,
                            block,
                            scope: receiver,
                            owner,
                            context,
                            deadline,
                        } => {
                            // Cold jobs only retain their captures. Allocate a coroutine stack
                            // when a job is dispatched, independently of the HTTP limit.
                            if jobs.count() + 2 > TASK_LIMIT {
                                jobs.waiting.push(task);
                                return Err(JvmError::Fatal("guest task limit".into()));
                            }
                            let mut child = job(Some(id), context, deadline, move |vm| {
                                vm.invoke_virtual_args(
                                    block,
                                    "invoke",
                                    "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
                                    vec![receiver, JValue::Null],
                                )
                            });
                            child.ancestors = task.ancestors.clone();
                            child.ancestors.extend(task.deferred);
                            if owner != task.deferred {
                                child.ancestors.extend(owner);
                            }
                            child.owner = owner;
                            child.captures = [Some(block), Some(receiver), context]
                                .into_iter()
                                .flatten()
                                .filter_map(|v| {
                                    if let JValue::Obj(id) = v {
                                        Some(id)
                                    } else {
                                        None
                                    }
                                })
                                .collect();
                            // Let running guest tasks start their dependencies
                            // before opening another independent task. HTTP
                            // still uses the shared concurrent request limit.
                            // Registration ends when load returns. Give each direct initializer
                            // a turn before the parent resumes, but never drain detached
                            // jobs or wait for their HTTP, timers or descendants.
                            if registration
                                && task.deferred.is_none()
                                && !task.is_java_thread
                                && !task.is_completion_handler
                                && jobs.running_count() + 2 <= RUNNING_TASK_LIMIT
                            {
                                jobs.ready.push_back((child, None));
                            } else if task.deferred.is_some() {
                                jobs.cold.push_front(child);
                            } else {
                                jobs.cold.push_back(child);
                            }
                            jobs.ready.push_back((task, None));
                        }
                    }
                }
            }
        })();
        // A provider can invoke several scheduled entry points on one transport
        // (for example, one per home shelf). Successful, fully drained work must
        // leave that transport open for the next entry point.
        if outcome.is_err() || !jobs.in_flight.is_empty() {
            cancel_http();
        }
        // Resume parked calls with cancellation so all native scopes can exit on their
        // own stack, including targets built with abort-on-panic.
        for mut task in jobs.drain() {
            if !task.started() {
                continue;
            }
            loop {
                let mut vm = state.take().expect("dispatcher owns VM");
                // Unwinding may reenter the guest while other stacks still hold native handles.
                vm.parked_generation = vm.arena.generation;
                match task.resume(Resume {
                    vm,
                    response: None,
                    stopping: true,
                }) {
                    CoroutineResult::Return((vm, _)) => {
                        state = Some(vm);
                        break;
                    }
                    CoroutineResult::Yield(suspended) => state = Some(suspended.vm),
                }
            }
        }
        outcome
    });
    *vm = *state.expect("all switches return the VM");
    vm.parked_generation = 0;
    vm.job_roots.clear();
    result
}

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
mod tests {
    use super::*;
    use crate::vm::{NatErr, NativeEntry};
    use std::sync::{Condvar, Mutex};

    static RECLAIMED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

    #[test]
    fn cpu_quantum_returns_to_dispatcher_before_continuing() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let count = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let seen = count.clone();
        vm.suspend = Some(Arc::new(move |_, delay| {
            assert_eq!(delay, Some(Duration::ZERO));
            seen.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }));
        let value = run(
            &mut vm,
            Arc::new(|_| panic!()),
            || {},
            |vm| {
                for _ in 0..129 {
                    checkpoint(vm)?;
                }
                Ok(JValue::Int(7))
            },
        )
        .unwrap();
        assert!(matches!(value, JValue::Int(7)));
        assert_eq!(count.load(std::sync::atomic::Ordering::Relaxed), 2);
    }

    #[test]
    fn parked_job_join_is_resumed_at_its_coroutine_deadline() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let result = run(
            &mut vm,
            Arc::new(|_| panic!("unexpected request")),
            || {},
            |vm| {
                let awaited = vm.alloc_string("unfinished job").as_obj();
                vm.execution.coroutine_deadline =
                    Some(Instant::now() + std::time::Duration::from_millis(20));
                let Err(NatErr::Throw(timeout)) = wait_on(vm, awaited) else {
                    panic!("a parked timed join must wake with a guest timeout");
                };
                let class = vm.object_class(JValue::Obj(timeout)).unwrap();
                assert_eq!(
                    vm.class_desc_str(class),
                    "kotlinx.coroutines.TimeoutCancellationException"
                );
                Ok(JValue::Null)
            },
        )
        .unwrap();
        assert_eq!(result, JValue::Null);
    }

    #[test]
    fn asynchronous_replies_resume_their_own_jobs_without_transport_threads() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let caller = std::thread::current().id();
        let pending = std::sync::Mutex::new(Vec::new());
        vm.submit = Some(Arc::new(move |input, finish| {
            assert_eq!(std::thread::current().id(), caller);
            let Submission::Http(http) = input else {
                panic!("unexpected command")
            };
            let mut queue = pending.lock().unwrap();
            queue.push((http.url.clone(), finish));
            if queue.len() == 2 {
                while let Some((url, reply)) = queue.pop() {
                    reply(Reply::Http(HttpResp::ok(&url)));
                }
            }
        }));
        let entries = (0..2)
            .map(|id| EntryPoint {
                roots: vec![],
                body: Box::new(move |vm| {
                    let url = format!("https://fixture.invalid/{id}");
                    let reply = http(
                        vm,
                        HttpData {
                            url: url.clone(),
                            method: "GET".into(),
                            headers: vec![],
                            body: None,
                            connect_timeout_ms: None,
                            read_timeout_ms: None,
                            proxy: None,
                            follow_redirects: None,
                            use_caches: None,
                        },
                    )?;
                    assert_eq!(reply.body.as_deref(), Some(url.as_bytes()));
                    Ok(JValue::Null)
                }),
            })
            .collect();
        run_all(
            &mut vm,
            Arc::new(|_| panic!("synchronous fallback")),
            || {},
            entries,
        )
        .unwrap();
    }

    #[test]
    fn cold_entries_can_outnumber_running_stacks() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let count = RUNNING_TASK_LIMIT + 32;
        let completed = std::rc::Rc::new(std::cell::Cell::new(0));
        let entries = (0..count)
            .map(|_| {
                let completed = completed.clone();
                EntryPoint {
                    roots: vec![],
                    body: Box::new(move |_| {
                        completed.set(completed.get() + 1);
                        Ok(JValue::Null)
                    }),
                }
            })
            .collect();
        run_all(
            &mut vm,
            Arc::new(|_| panic!("unexpected request")),
            || {},
            entries,
        )
        .unwrap();
        assert_eq!(completed.get(), count);
    }

    fn start_check(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
        // These allocations model a guest parser whose only surviving value enters the HTTP bridge.
        for _ in 0..256 {
            vm.alloc_instance(vm.object_class(args[0]).unwrap())
                .unwrap();
        }
        vm.with_native_roots(args, check)
    }

    fn check(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
        let id = args[0].as_obj();
        let marker = format!("parked native temporary {id}");
        let held = vm.alloc_string(&marker);
        let reply = http(
            vm,
            HttpData {
                url: format!("https://fixture.invalid/{id}"),
                method: "GET".into(),
                headers: vec![],
                body: None,
                connect_timeout_ms: None,
                read_timeout_ms: None,
                proxy: None,
                follow_redirects: None,
                use_caches: None,
            },
        )?;
        RECLAIMED.fetch_add(
            vm.collect_since(0, &[]),
            std::sync::atomic::Ordering::Relaxed,
        );
        assert_eq!(vm.str_of_jvalue(held).as_deref(), Some(marker.as_str()));
        assert_eq!(reply.body.unwrap(), id.to_string().as_bytes());
        Ok(JValue::Obj(id))
    }

    #[test]
    fn independent_entries_overlap_and_keep_parked_native_roots() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        vm.register_native(NativeEntry {
            class: "Lfixture/Source;",
            name: "invoke",
            sig: "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
            instance: true,
            f: start_check,
        })
        .unwrap();
        let source = vm.ensure_class_by_desc("Lfixture/Source;").unwrap();
        let entries = (0..8)
            .map(|_| {
                let id = vm.alloc_instance(source).unwrap();
                EntryPoint {
                    roots: vec![id],
                    body: Box::new(move |vm| {
                        let result = vm.invoke_virtual_args(
                            JValue::Obj(id),
                            "invoke",
                            "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
                            vec![JValue::Null, JValue::Null],
                        )?;
                        assert_eq!(result, JValue::Obj(id));
                        Ok(JValue::Null)
                    }),
                }
            })
            .collect();
        let gate = Arc::new((Mutex::new(0), Condvar::new()));
        let observed = gate.clone();
        let transport: Transport = Arc::new(move |request| {
            let mut count = observed.0.lock().unwrap();
            *count += 1;
            observed.1.notify_all();
            let (_count, timeout) = observed
                .1
                .wait_timeout_while(count, Duration::from_secs(3), |n| *n < 8)
                .unwrap();
            if timeout.timed_out() {
                return HttpResp::ok("timeout");
            }
            HttpResp::ok(request.url.rsplit('/').next().unwrap())
        });
        run_all(&mut vm, transport, || {}, entries).unwrap();
        assert_eq!(*gate.0.lock().unwrap(), 8);
        assert!(vm.frames.is_empty());
    }

    #[test]
    fn completed_entries_release_temporary_graphs_before_starting_siblings() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let class = vm.ensure_class_by_desc("Ljava/lang/String;").unwrap();
        let previous = std::rc::Rc::new(std::cell::Cell::new(None));
        let entries = (0..32)
            .map(|_| {
                let previous = previous.clone();
                EntryPoint {
                    roots: vec![],
                    body: Box::new(move |vm| {
                        if let Some(id) = previous.get() {
                            assert!(!vm.arena.is_allocated(id));
                        }
                        let id = vm.arena.alloc(
                            class,
                            vec![],
                            Some(Native::Str("x".repeat(128 * 1024))),
                        );
                        previous.set(Some(id));
                        Ok(JValue::Null)
                    }),
                }
            })
            .collect();
        run_all(
            &mut vm,
            Arc::new(|_| panic!("no HTTP expected")),
            || {},
            entries,
        )
        .unwrap();
    }

    #[test]
    fn completed_job_is_collected_before_memory_pressure_aborts_the_next_job() {
        use std::{cell::Cell, rc::Rc};

        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let class = vm
            .ensure_class_by_desc("Ljava/io/ByteArrayInputStream;")
            .unwrap();
        let bytes = Rc::new(vec![0]);
        let tracked_bytes = Rc::downgrade(&bytes);
        let allocated = Rc::new(Cell::new(false));
        vm.execution.memory_pressure = Some(Rc::new({
            let tracked_bytes = tracked_bytes.clone();
            let allocated = allocated.clone();
            move |_| allocated.get() && tracked_bytes.strong_count() != 0
        }));
        let entries = vec![
            EntryPoint {
                roots: vec![],
                body: Box::new(move |vm| {
                    vm.arena.alloc(
                        class,
                        vec![],
                        Some(Native::ByteArrayInputStream { bytes, pos: 0 }),
                    );
                    allocated.set(true);
                    Ok(JValue::Null)
                }),
            },
            EntryPoint {
                roots: vec![],
                body: Box::new(move |_| {
                    assert_eq!(tracked_bytes.strong_count(), 0);
                    Ok(JValue::Null)
                }),
            },
        ];
        run_all(
            &mut vm,
            Arc::new(|_| panic!("no HTTP expected")),
            || {},
            entries,
        )
        .unwrap();
    }

    #[test]
    #[cfg(feature = "android")]
    fn suspended_browser_call_does_not_pin_unrelated_guest_objects() {
        use std::{cell::Cell, rc::Rc};

        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let class = vm
            .ensure_class_by_desc("Landroid/webkit/CookieManager;")
            .unwrap();
        let manager = vm.alloc_instance(class).unwrap();
        let garbage = Rc::new(Cell::new(None));
        let gate = Arc::new((Mutex::new(false), Condvar::new()));
        let browser_gate = gate.clone();
        vm.browser = Some(Rc::new(|_| panic!("browser call must suspend")));
        vm.shared_browser = Some(Arc::new(move |_| {
            let (lock, signal) = &*browser_gate;
            let (released, _) = signal
                .wait_timeout_while(lock.lock().unwrap(), Duration::from_secs(3), |ready| {
                    !*ready
                })
                .unwrap();
            if !*released {
                return Err("browser did not overlap another guest job".into());
            }
            Ok(serde_json::json!({"value": "fixture"}))
        }));
        let observing = garbage.clone();
        let entries = vec![
            EntryPoint {
                roots: vec![manager],
                body: Box::new(move |vm| {
                    garbage.set(Some(
                        vm.alloc_owned_string("temporary".repeat(1024)).as_obj(),
                    ));
                    let url = vm.alloc_string("https://fixture.invalid");
                    let result = vm.invoke_virtual_args(
                        JValue::Obj(manager),
                        "getCookie",
                        "(Ljava/lang/String;)Ljava/lang/String;",
                        vec![url],
                    )?;
                    assert_eq!(vm.str_of_jvalue(result).as_deref(), Some("fixture"));
                    Ok(JValue::Null)
                }),
            },
            EntryPoint {
                roots: vec![],
                body: Box::new(|_| Ok(JValue::Null)),
            },
            EntryPoint {
                roots: vec![],
                body: Box::new(move |vm| {
                    let collected = !vm.arena.is_allocated(observing.get().unwrap());
                    *gate.0.lock().unwrap() = true;
                    gate.1.notify_all();
                    assert!(collected);
                    Ok(JValue::Null)
                }),
            },
        ];
        run_all(
            &mut vm,
            Arc::new(|_| panic!("no HTTP expected")),
            || {},
            entries,
        )
        .unwrap();
    }

    #[test]
    fn failed_entry_cancels_pending_siblings_and_restores_vm() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let gate = Arc::new((Mutex::new((0usize, false)), Condvar::new()));
        let network = gate.clone();
        let transport: Transport = Arc::new(move |request| {
            let mut state = network.0.lock().unwrap();
            state.0 += 1;
            network.1.notify_all();
            let (mut state, timeout) = network
                .1
                .wait_timeout_while(state, Duration::from_secs(3), |s| s.0 < 8)
                .unwrap();
            assert!(!timeout.timed_out());
            if !request.url.ends_with("/0") {
                let (next, timeout) = network
                    .1
                    .wait_timeout_while(state, Duration::from_secs(3), |s| !s.1)
                    .unwrap();
                assert!(!timeout.timed_out());
                state = next;
            }
            drop(state);
            HttpResp::ok("")
        });
        let entries = (0..10)
            .map(|index| EntryPoint {
                roots: vec![],
                body: Box::new(move |vm| {
                    http(
                        vm,
                        HttpData {
                            url: format!("https://fixture.invalid/{index}"),
                            method: "GET".into(),
                            headers: vec![],
                            body: None,
                            connect_timeout_ms: None,
                            read_timeout_ms: None,
                            proxy: None,
                            follow_redirects: None,
                            use_caches: None,
                        },
                    )?;
                    if index == 0 {
                        return Err(JvmError::Fatal("failed section".into()));
                    }
                    Ok(JValue::Null)
                }),
            })
            .collect();
        let cancel = gate.clone();
        let error = run_all(
            &mut vm,
            transport,
            move || {
                cancel.0.lock().unwrap().1 = true;
                cancel.1.notify_all();
            },
            entries,
        )
        .unwrap_err();
        assert!(error.to_string().contains("failed section"));
        assert_eq!(*gate.0.lock().unwrap(), (8, true));
        assert!(!active(&vm));
        assert!(vm.frames.is_empty());
        assert!(vm.job_roots.is_empty());
    }

    #[test]
    fn a_waiting_browser_does_not_block_an_independent_http_job() {
        use super::super::browser;
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        vm.register_native(NativeEntry {
            class: "Lfixture/Source;",
            name: "invoke",
            sig: "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
            instance: true,
            f: |vm, _| {
                let _ = http(
                    vm,
                    HttpData {
                        url: "https://fixture.invalid/".into(),
                        method: "GET".into(),
                        headers: vec![],
                        body: None,
                        connect_timeout_ms: None,
                        read_timeout_ms: None,
                        proxy: None,
                        follow_redirects: None,
                        use_caches: None,
                    },
                )?;
                Ok(JValue::Null)
            },
        })
        .unwrap();
        let source_class = vm.ensure_class_by_desc("Lfixture/Source;").unwrap();
        let source = vm.alloc_instance(source_class).unwrap();
        let job_class = vm
            .ensure_class_by_desc("Lkotlinx/coroutines/Deferred;")
            .unwrap();
        let job = vm
            .arena
            .alloc(job_class, vec![], Some(Native::pending_job(None)));
        let gate = Arc::new((Mutex::new(false), Condvar::new()));
        let browser_gate = gate.clone();
        vm.browser = Some(std::rc::Rc::new(|_| {
            Err("unexpected synchronous call".into())
        }));
        vm.shared_browser = Some(Arc::new(move |_| {
            let (lock, signal) = &*browser_gate;
            let (arrived, _) = signal
                .wait_timeout_while(lock.lock().unwrap(), Duration::from_secs(3), |ready| {
                    !*ready
                })
                .unwrap();
            Ok(serde_json::json!({"available": *arrived}))
        }));
        let transport = Arc::new(move |_: &HttpData| {
            *gate.0.lock().unwrap() = true;
            gate.1.notify_all();
            HttpResp::ok("")
        });
        let result = run(
            &mut vm,
            transport,
            || {},
            move |vm| {
                spawn(vm, job, JValue::Obj(source), JValue::Null)?;
                Ok(JValue::Int(i32::from(browser::available(vm)?)))
            },
        );
        assert_eq!(result.unwrap(), JValue::Int(1));
    }

    #[test]
    fn eight_outstanding_requests_resume_their_own_guest_stacks_in_one_vm() {
        assert_parallel_guest_requests(MAX_CONCURRENT_REQUESTS, None);
    }

    #[test]
    fn isolated_jobs_still_fetch_concurrently() {
        assert_parallel_guest_requests(MAX_CONCURRENT_REQUESTS, Some(|_| false));
    }

    #[test]
    fn constrained_jobs_keep_two_requests_in_flight() {
        assert_parallel_guest_requests(
            CONSTRAINED_HTTP_CONCURRENCY,
            Some(|size| size == RESPONSE_HEADROOM),
        );
    }

    #[test]
    fn cancel_children_keeps_the_parent_and_other_scopes_active() {
        use super::super::native::alloc;
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        vm.register_native(NativeEntry {
            class: "Lfixture/Child;",
            name: "invoke",
            sig: "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
            instance: true,
            f: |_, args| Ok(args[0]),
        })
        .unwrap();
        let result = run(
            &mut vm,
            Arc::new(|_| panic!("unexpected HTTP request")),
            || {},
            |vm| {
                vm.with_native_roots(&[], |vm, _| {
            let block = alloc(vm, "Lfixture/Child;", Native::Opaque)?;
            let deferred = "Lkotlinx/coroutines/Deferred;";
            let mut scopes = Vec::new();
            for _ in 0..2 {
                let context = alloc(vm, "Lkotlinx/coroutines/CompletableJob;", Native::Opaque)?;
                let scope = alloc(vm, "Lkotlinx/coroutines/CoroutineScope;", Native::CoroutineScope { context })?;
                let child = alloc(vm, deferred, Native::pending_job(None))?.as_obj();
                scopes.push((context, scope, child));
                spawn(vm, child, block, scope)?;
            }
            let (parent, scope, cancelled) = scopes[0];
            let cause = cancellation_cause(vm);
            cancel_children(vm, parent.as_obj(), cause)?;
            assert!(matches!(vm.arena.objects[cancelled as usize].native, Some(Native::Deferred {
                completed: true, error: JValue::Obj(_), ..
            })));
            let next_child = alloc(vm, deferred, Native::pending_job(None))?.as_obj();
            spawn(vm, next_child, block, scope)?;
            for child in [scopes[1].2, next_child] {
                while matches!(vm.arena.objects[child as usize].native, Some(Native::Deferred { completed: false, .. })) {
                    wait_on(vm, child)?;
                }
                assert!(matches!(vm.arena.objects[child as usize].native, Some(Native::Deferred {
                    completed: true, value, error: JValue::Null, ..
                }) if value == block));
            }
            Ok(JValue::Null)
          }).map_err(JvmError::from)
            },
        );
        result.unwrap();
    }

    fn assert_parallel_guest_requests(count: usize, pressure: Option<fn(usize) -> bool>) {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        if let Some(pressure) = pressure {
            vm.execution.memory_pressure = Some(std::rc::Rc::new(pressure));
        }
        vm.register_native(NativeEntry {
            class: "Lfixture/Source;",
            name: "invoke",
            sig: "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
            instance: true,
            f: start_check,
        })
        .unwrap();
        let source = vm.ensure_class_by_desc("Lfixture/Source;").unwrap();
        let deferred = vm
            .ensure_class_by_desc("Lkotlinx/coroutines/Deferred;")
            .unwrap();
        let mut tasks = Vec::new();
        for _ in 0..count {
            tasks.push((
                vm.alloc_instance(source).unwrap(),
                vm.arena
                    .alloc(deferred, vec![], Some(Native::pending_job(None))),
            ));
        }
        let arrivals = Arc::new((Mutex::new(0), Condvar::new()));
        let gate = arrivals.clone();
        let transport: Transport = Arc::new(move |request| {
            let (lock, signal) = &*gate;
            let mut arrived = lock.lock().unwrap();
            *arrived += 1;
            signal.notify_all();
            let (_arrivals, timeout) = signal
                .wait_timeout_while(arrived, Duration::from_secs(3), |n| *n < count)
                .unwrap();
            if timeout.timed_out() {
                return HttpResp::ok("timeout");
            }
            HttpResp::ok(request.url.rsplit('/').next().unwrap())
        });
        let result = run(
            &mut vm,
            transport,
            || {},
            move |vm| {
                for &(source, deferred) in &tasks {
                    spawn(vm, deferred, JValue::Obj(source), JValue::Null).unwrap();
                }
                for (source, id) in tasks {
                    loop {
                        if let Some(Native::Deferred {
                            completed: true,
                            value,
                            ..
                        }) = &vm.arena.objects[id as usize].native
                        {
                            assert_eq!(*value, JValue::Obj(source));
                            break;
                        }
                        wait(vm).unwrap();
                    }
                }
                Ok(JValue::Int(count as i32))
            },
        );
        assert_eq!(result.unwrap(), JValue::Int(count as i32));
        assert_eq!(*arrivals.0.lock().unwrap(), count);
        if pressure.is_none_or(|pressure| !pressure(RESPONSE_HEADROOM)) {
            assert!(RECLAIMED.load(std::sync::atomic::Ordering::Relaxed) >= count * 256);
        }
    }
}
