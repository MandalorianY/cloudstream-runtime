//! Create fresh, bounded VM instances from bytes or a prepared program.

use crate::{AdapterFailure, Context, HeapLimits, HostCapabilities, PreparedProgram};
use dexvm::SandboxOptions;
use std::time::{Duration, Instant};

#[derive(Clone, Copy)]
pub struct ExecutionPolicy {
    pub deadline: Duration,
    pub instructions: i64,
    pub depth: usize,
    pub heap: HeapLimits,
}
impl Default for ExecutionPolicy {
    fn default() -> Self {
        Self {
            deadline: Duration::from_secs(60),
            instructions: 5_000_000,
            depth: 128,
            heap: HeapLimits {
                bytes: 256 * 1024 * 1024,
                objects: 400_000,
            },
        }
    }
}
impl ExecutionPolicy {
    pub fn evaluation() -> Self {
        Self {
            deadline: Duration::from_secs(5),
            instructions: 500_000,
            depth: 64,
            heap: HeapLimits::default(),
        }
    }

    /// Smaller native allocation budget for host-owned concurrent invocation groups.
    pub fn parallel_worker() -> Self {
        Self {
            heap: HeapLimits {
                bytes: 128 * 1024 * 1024,
                objects: 400_000,
            },
            ..Self::default()
        }
    }
}

/// A fresh context owns its VM on the calling thread. Persistence remains host-owned.
pub fn prepare(
    package: &[u8],
    libraries: &[&[u8]],
    policy: ExecutionPolicy,
) -> Result<Context, String> {
    let context = Context::new_with_libraries(package, libraries, SandboxOptions::default())
        .map_err(|error| error.to_string())?;
    Ok(configure(context, policy))
}

pub fn prepare_program(
    program: &PreparedProgram,
    policy: ExecutionPolicy,
) -> Result<Context, String> {
    let context = Context::from_prepared(program, SandboxOptions::default())
        .map_err(|error| error.to_string())?;
    Ok(configure(context, policy))
}

fn configure(mut context: Context, policy: ExecutionPolicy) -> Context {
    context.disable_shared_preferences_persistence();
    let vm = context.vm();
    vm.execution.deadline = Some(Instant::now() + policy.deadline);
    vm.arena.enforce_limits = true;
    vm.arena.limits = policy.heap;
    vm.budget = policy.instructions;
    vm.depth_limit = policy.depth;
    context
}

/// Install a host transport and its matching network permission together.
pub fn grant_http(
    context: &mut Context,
    callback: impl Fn(&crate::HttpData) -> crate::HttpResult + 'static,
) {
    context.grant(dexvm::permission::Permission::Network(
        dexvm::permission::NetworkPermission::Any,
    ));
    context.set_http(callback);
}

/// Bind one fresh guest. Workers share the original absolute deadline, never a new timeout.
pub fn bind_host(
    context: &mut Context,
    host: &HostCapabilities,
    stop: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    deadline: Option<Instant>,
) -> Result<Option<Instant>, AdapterFailure> {
    if let Some(directory) = &host.private_files {
        context
            .set_private_files_directory(directory)
            .map_err(|error| error.to_string())?;
    }
    if let Some(deadline) = deadline {
        context.vm().execution.deadline = Some(deadline);
    }
    if let (Some(slot), Some(limit)) = (&host.transport_deadline, context.vm().execution.deadline) {
        let _ = slot.set(limit);
    }
    if let Some(memory_pressure) = host.memory_pressure.clone() {
        context.vm().execution.memory_pressure =
            Some(std::rc::Rc::new(move |bytes| memory_pressure(bytes)));
    }
    if let Some(memory_pressure) = host.exact_memory_pressure.clone() {
        context.vm().execution.exact_memory_pressure =
            Some(std::rc::Rc::new(move |bytes| memory_pressure(bytes)));
    }
    let cancelled = host.cancelled.clone();
    context.vm().execution.cancelled = Some(std::rc::Rc::new(move || {
        stop.as_ref()
            .is_some_and(|stop| stop.load(std::sync::atomic::Ordering::Acquire))
            || cancelled.as_ref().is_some_and(|callback| callback())
    }));
    context
        .vm()
        .execution
        .check()
        .map_err(|e| vm_failure(context, e.to_string()))?;
    if let Some(http) = host.http.clone() {
        grant_http(context, move |request| http(request));
    }
    let vm = context.vm();
    vm.device = host.device;
    vm.submit = host.submit.clone();
    vm.suspend = host.suspend.clone();
    vm.environment = host.environment.clone();
    vm.websocket = host.websocket.clone();
    vm.guest_media = host.guest_media.clone();
    vm.timezone_offset = host.timezone_offset.clone();
    vm.user_agent = host.user_agent.clone();
    vm.event_sink = host.events.clone();
    if let Some(browser) = host.browser.clone() {
        context.vm().shared_browser = Some(browser.clone());
        context.vm().browser = Some(std::rc::Rc::new(move |request| browser(request)));
    }
    Ok(context.vm().execution.deadline)
}

/// Consume the VM fault before falling back to invocation-wide limits.
pub fn vm_failure(context: &mut Context, message: String) -> AdapterFailure {
    use crate::status::*;
    use dexvm::vm::execution::Fault;
    let vm = context.vm();
    let (code, missing) = match vm.execution.failure.take() {
        Some(Fault::HttpUnavailable) => (Status::UnsupportedCapability, HTTP),
        Some(Fault::BrowserUnavailable) => (Status::UnsupportedCapability, BROWSER),
        Some(Fault::EnvironmentUnavailable) => (Status::UnsupportedCapability, ENVIRONMENT),
        Some(Fault::SocketUnavailable) => (Status::UnsupportedCapability, SOCKET),
        Some(Fault::Cancelled) => (Status::Cancelled, 0),
        Some(Fault::Host) => (Status::InternalFailure, 0),
        Some(Fault::Network) => (Status::NetworkFailure, 0),
        Some(Fault::Browser) => (Status::BrowserFailure, 0),
        Some(Fault::Limit) => (Status::ResourceLimit, 0),
        Some(Fault::Timeout) => (Status::Timeout, 0),
        None if vm.execution.cancelled.as_ref().is_some_and(|check| check()) => {
            (Status::Cancelled, 0)
        }
        None if vm
            .execution
            .deadline
            .is_some_and(|d| std::time::Instant::now() >= d) =>
        {
            (Status::Timeout, 0)
        }
        None if vm.budget <= 0 || vm.execution.denied_http_bodies > 0 => (Status::ResourceLimit, 0),
        None => (Status::ProviderFailure, 0),
    };
    let mut failure = AdapterFailure::new(code, message);
    failure.missing = missing;
    failure
}

pub fn is_heap_limit(payload: &(dyn std::any::Any + Send)) -> bool {
    payload.is::<dexvm::vm::object::HeapLimit>()
}

#[test]
fn worker_inherits_deadline_and_observes_group_cancellation() {
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        Arc, OnceLock,
    };
    let mut context = prepare(
        include_bytes!("../../Tests/Fixtures/runtime-fixture.dex"),
        &[],
        ExecutionPolicy::parallel_worker(),
    )
    .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let slot = Arc::new(OnceLock::new());
    let host = crate::HostCapabilities {
        transport_deadline: Some(slot.clone()),
        ..Default::default()
    };
    let stop = Arc::new(AtomicBool::new(false));
    bind_host(&mut context, &host, Some(stop.clone()), Some(deadline)).unwrap();
    assert_eq!(slot.get(), Some(&deadline));
    assert_eq!(context.vm().execution.deadline, Some(deadline));
    stop.store(true, Ordering::Release);
    assert!(context.vm().execution.check().is_err());
    assert_eq!(
        vm_failure(&mut context, "stopped".into()).code,
        crate::status::Status::Cancelled
    );
}
