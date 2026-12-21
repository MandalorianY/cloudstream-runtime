//! Adapter contract and the capabilities of one invocation.

use crate::{status, DeviceProfile, ProgramCache};
use std::sync::Arc;
use std::time::Instant;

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
pub use dexvm::vm::scheduler::Transport as HTTPTransport;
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

impl HostCapabilities {
    pub fn cancel_transport(&self) {
        if let Some(cancel) = &self.cancel_http {
            cancel();
        }
    }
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
