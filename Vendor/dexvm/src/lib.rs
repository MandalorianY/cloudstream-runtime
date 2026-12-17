//! dexvm: a minimal DEX (Dalvik bytecode) VM in Rust, embeddable as a library.
//!
//! The runtime loads a bare `.dex` file or an `.apk` (dex-in-zip) archive and
//! executes the bytecode directly — no Android runtime, no JVM, no subprocess.
//! Java standard-library entries are provided as host-backed shims, so any
//! dex that does not reach into platform internals can run unmodified.
//!
//! Ecosystem adapters register their native contracts per Context.
//! Java, Kotlin, Android, HTTP, JSON, protobuf and reactive compatibility are
//! selectable features. Host capabilities remain denied until explicitly granted.
//!
//! # Custom host libraries
//!
//! Register native tables per context via [`Context::register_native`] /
//! [`Context::register_natives`]. See [`vm::NativeEntry`]. Native registrations
//! are owned by their context and never affect another invocation.

mod archive;
pub mod context;
pub mod dex;
pub mod manifest;
pub mod permission;
pub mod vm;

pub use context::{Context, ContextError, PreparedProgram, SandboxOptions};
pub use archive::{archive_metadata, PackageSnapshot};
pub use manifest::{AppManifest, ManifestError};
pub use vm::value::JValue;
pub use vm::Vm;

#[cfg(test)]
pub(crate) fn test_fixture() -> Vec<u8> {
    include_bytes!("../../../Tests/Fixtures/runtime-fixture.dex").to_vec()
}
