//! Headless execution policy and host capabilities. No extension ecosystem or UI types.
mod program_cache;
pub mod status;

/// An adapter may supply a diagnostic envelope on failure, never on success.
#[derive(Debug)]
pub struct AdapterFailure {
    pub code: status::Status,
    pub message: String,
    pub missing: u32,
    pub diagnostics: Option<String>,
}
impl From<String> for AdapterFailure {
    fn from(message: String) -> Self {
        Self::new(status::Status::ProviderFailure, message)
    }
}
impl From<&str> for AdapterFailure {
    fn from(message: &str) -> Self {
        Self::from(message.to_owned())
    }
}
impl AdapterFailure {
    pub fn new(code: status::Status, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            missing: 0,
            diagnostics: None,
        }
    }
}
pub use dexvm::vm::native::http::{HttpData, HttpResp};
pub use dexvm::vm::object::HeapLimits;
pub use dexvm::vm::DeviceProfile;
use dexvm::SandboxOptions;
pub use dexvm::{Context, PreparedProgram};
pub use program_cache::ProgramCache;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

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

pub type HTTPTransport = Arc<dyn Fn(&HttpData) -> HttpResp + Send + Sync>;
pub type CommandTransport = dexvm::vm::browser::SharedBrowserCall;
pub type BrowserTransport = CommandTransport;
pub type MemoryPressure = Arc<dyn Fn(usize) -> bool + Send + Sync>;
pub type Cancellation = Arc<dyn Fn() -> bool + Send + Sync>;
pub type HTTPControl = Arc<dyn Fn() + Send + Sync>;

/// Host callbacks may be shared by workers; VM contexts are never shared.
#[derive(Clone, Default)]
pub struct HostCapabilities {
    pub programs: Arc<ProgramCache>,
    /// Optional invocation-local indication that the adapter returned a storage update.
    pub state_changed: Option<Arc<std::sync::atomic::AtomicBool>>,
    pub required_operation: Option<String>,
    pub package_snapshot: Option<dexvm::PackageSnapshot>,
    /// A package-private directory chosen by the trusted host.
    pub private_files: Option<String>,
    pub http: Option<HTTPTransport>,
    pub submit: Option<dexvm::vm::scheduler::Submit>,
    /// Invocation-local deadline shared with native frames outside guest scheduling.
    pub transport_deadline: Option<Arc<std::sync::OnceLock<Instant>>>,
    pub suspend: Option<dexvm::vm::scheduler::Suspend>,
    pub browser: Option<BrowserTransport>,
    /// Independent command brokers; none of these grants a browser.
    pub websocket: Option<CommandTransport>,
    pub environment: Option<CommandTransport>,
    pub guest_media: Option<dexvm::vm::browser::MediaCall>,
    pub device: DeviceProfile,
    pub user_agent: Option<String>,
    /// Epoch milliseconds to UTC offset in milliseconds at that instant. None is UTC.
    pub timezone_offset: Option<Arc<dyn Fn(i64) -> i32 + Send + Sync>>,
    /// Probe-only operations must be authorized by composition, never guest data.
    pub tooling: bool,
    /// Optional partial updates. The invocation return remains authoritative.
    pub events: Option<dexvm::vm::EventSink>,
    pub cancelled: Option<Cancellation>,
    pub memory_pressure: Option<MemoryPressure>,
    /// Optional admission check for allocations with a known upper bound on transient bytes.
    pub exact_memory_pressure: Option<MemoryPressure>,
    pub cancel_http: Option<HTTPControl>,
}

/// Ecosystem operations are implemented outside the interpreter and selected by the host.
pub trait ExtensionAdapter: Send + Sync {
    fn identifier(&self) -> &str;
    fn execute(
        &self,
        package: &[u8],
        libraries: &[&[u8]],
        request: &str,
        host: &HostCapabilities,
    ) -> Result<String, AdapterFailure>;
}

/// The composition root supplies the available adapters; no process-global registry is used.
pub fn invoke(
    adapters: &[&dyn ExtensionAdapter],
    identifier: &str,
    package: &[u8],
    libraries: &[&[u8]],
    request: &str,
    host: &HostCapabilities,
) -> Result<String, AdapterFailure> {
    let mut matches = adapters
        .iter()
        .filter(|adapter| adapter.identifier() == identifier);
    let adapter = matches.next().ok_or_else(|| {
        AdapterFailure::new(
            status::Status::UnsupportedOperation,
            "unsupported extension adapter",
        )
    })?;
    if matches.next().is_some() {
        return Err(AdapterFailure::new(
            status::Status::InternalFailure,
            "ambiguous extension adapter",
        ));
    }
    adapter.execute(package, libraries, request, host)
}

#[cfg(test)]
mod compatibility_tests;
#[cfg(test)]
mod heap_headroom_tests;
#[cfg(test)]
mod nullable_collection_tests;
#[cfg(test)]
mod timeout_tests;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn prepared_code_is_shared_but_guest_state_is_owned_by_each_worker() {
        let package = include_bytes!("../../Tests/Fixtures/runtime-fixture.dex");
        let program = PreparedProgram::load(package, &[]).expect("parsed code");
        let mut first = prepare_program(&program, ExecutionPolicy::evaluation()).unwrap();
        let mut second = prepare_program(&program, ExecutionPolicy::evaluation()).unwrap();
        assert!(Arc::ptr_eq(&first.vm().dexes[0], &second.vm().dexes[0]));
        first.grant(dexvm::permission::Permission::Env);
        first
            .vm()
            .shared_preferences
            .insert("worker".into(), Default::default());
        first.vm().classes[0].statics.push(dexvm::JValue::Int(42));
        assert!(!second.has_permission(&dexvm::permission::Permission::Env));
        assert!(!second.vm().shared_preferences.contains_key("worker"));
        assert!(second.vm().classes[0].statics.is_empty());
        assert_eq!(
            second
                .call("Lapp/cloudstream/RuntimeFixture;", "fields", &[])
                .unwrap(),
            dexvm::JValue::Int(1129)
        );
        std::thread::scope(|scope| {
            let worker = scope.spawn(|| {
                let mut context = prepare_program(&program, ExecutionPolicy::evaluation()).unwrap();
                context
                    .call("Lapp/cloudstream/RuntimeFixture;", "fields", &[])
                    .unwrap()
            });
            assert_eq!(worker.join().unwrap(), dexvm::JValue::Int(1129));
        });
    }

    #[test]
    fn primitive_fixture_runs_without_any_ecosystem_adapter() {
        let package = include_bytes!("../../Tests/Fixtures/runtime-fixture.dex");
        let mut defaults = prepare(package, &[], ExecutionPolicy::evaluation()).unwrap();
        assert_eq!(
            defaults
                .call("Lapp/cloudstream/RuntimeFixture;", "staticDefaults", &[])
                .unwrap(),
            dexvm::JValue::Int(1)
        );
        assert_eq!(
            defaults
                .call("Lapp/cloudstream/RuntimeFixture;", "missingMetadata", &[])
                .unwrap(),
            dexvm::JValue::Null,
        );
        let mut context =
            prepare(package, &[], ExecutionPolicy::evaluation()).expect("headless context");
        assert!(!context.has_permission(&dexvm::permission::Permission::Env));
        assert!(context.vm().arena.enforce_limits);
        assert_eq!(context.vm().budget, 500_000);
        assert_eq!(context.vm().depth_limit, 64);
        assert!(context.vm().execution.deadline.is_some());
        let value = context
            .call("Lapp/cloudstream/RuntimeFixture;", "fields", &[])
            .expect("guest entry point");
        assert_eq!(value, dexvm::JValue::Int(1129));
    }

    #[test]
    fn adapter_dispatch_rejects_unknown_and_ambiguous_adapters_before_execution() {
        struct FixtureAdapter;
        impl ExtensionAdapter for FixtureAdapter {
            fn identifier(&self) -> &str {
                "fixture"
            }
            fn execute(
                &self,
                _: &[u8],
                _: &[&[u8]],
                request: &str,
                _: &HostCapabilities,
            ) -> Result<String, AdapterFailure> {
                Ok(request.to_owned())
            }
        }
        let adapter = FixtureAdapter;
        let host = HostCapabilities::default();
        assert_eq!(
            invoke(&[&adapter], "fixture", &[], &[], "headless", &host).unwrap(),
            "headless"
        );
        assert!(
            invoke(&[&adapter], "unknown", &[], &[], "", &host)
                .unwrap_err()
                .code
                == status::Status::UnsupportedOperation
        );
        assert!(
            invoke(&[&adapter, &adapter], "fixture", &[], &[], "", &host)
                .unwrap_err()
                .code
                == status::Status::InternalFailure
        );
    }
}

/// Portable request policy. A host may impose tighter resource or destination limits.
pub mod transport_policy {
    include!("../../Contracts/v1/transport.rs");
    pub fn admits(concurrent: bool, total: usize, origin: usize) -> bool {
        let maximum = if concurrent {
            CONCURRENT_REQUESTS
        } else {
            REQUESTS
        };
        total < maximum && origin < PER_ORIGIN
    }

    pub fn retry(
        read_only: bool,
        transient: bool,
        status: i32,
        redirected: bool,
        retry_after: bool,
    ) -> bool {
        read_only
            && !redirected
            && !retry_after
            && (transient || matches!(status, BAD_GATEWAY | GATEWAY_TIMEOUT))
    }

    #[test]
    fn bounded_and_replay_safe() {
        assert!(admits(true, 255, 63));
        assert!(!admits(true, 256, 1));
        assert!(!admits(false, 64, 1));
        assert!(!admits(true, 65, 64));
        assert!(retry(true, false, 502, false, false));
        assert!(!retry(false, true, 0, false, false));
        assert!(!retry(true, false, 504, false, true));
        assert!(!retry(true, true, 0, true, false));
    }
}
