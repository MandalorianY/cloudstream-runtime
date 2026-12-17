//! Native host API. Runs synchronously on the caller's worker, never a UI thread.
//! Each invocation borrows immutable inputs and receives its own capability set.
pub use crate::{
    failure::Failure,
    profile::{admit, negotiate, profile},
    status::Status,
};
pub use dexvm::vm::{execution::package_fingerprint, EventSink};
pub use extension_runtime_core::{
    BrowserTransport, Cancellation, CommandTransport, DeviceProfile, HTTPControl, HTTPTransport,
    HostCapabilities, HttpData, HttpResp, MemoryPressure,
};
use serde_json::value::RawValue;

/// None means the compiled backend cannot supply the system zone.
pub fn system_timezone() -> Option<std::sync::Arc<dyn Fn(i64) -> i32 + Send + Sync>> {
    if dexvm::vm::SYSTEM_TIMEZONE {
        Some(std::sync::Arc::new(dexvm::vm::system_offset_millis))
    } else {
        None
    }
}

pub const MAX_RESPONSE_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_PACKAGE_BYTES: usize = 64 * 1024 * 1024;
pub const MAX_REQUEST_BYTES: usize = 1024 * 1024;
pub const MAX_LIBRARIES: usize = 16;
pub const MAX_LIBRARY_BYTES: usize = 32 * 1024 * 1024;
pub const MAX_LIBRARIES_BYTES: usize = 64 * 1024 * 1024;
pub const MAX_PATH_BYTES: usize = 4096;

/// Inspect the compiled contract without loading an extension or granting capabilities.
pub fn contract() -> serde_json::Value {
    serde_json::json!({
        "abiVersion": crate::er_runtime_abi_version(),
        "backend": crate::profile::backend(),
        "native": serde_json::from_str::<serde_json::Value>(include_str!("../../Contracts/v1/native.json")).expect("native contract"),
        "errorSchema": serde_json::from_str::<serde_json::Value>(include_str!("../../Contracts/v1/error.schema.json")).expect("error schema"),
        "brokerSchema": serde_json::from_str::<serde_json::Value>(
            include_str!("../../Contracts/v1/broker.schema.json")
        ).expect("checked broker schema"),
        "limits": {
            "packageBytes": MAX_PACKAGE_BYTES,
            "requestBytes": MAX_REQUEST_BYTES,
            "responseBytes":MAX_RESPONSE_BYTES,
            "libraries": MAX_LIBRARIES,
            "libraryBytes": MAX_LIBRARY_BYTES,
            "totalLibraryBytes": MAX_LIBRARIES_BYTES,
            "privatePathBytes": MAX_PATH_BYTES
        },
        "capabilities": serde_json::from_str::<serde_json::Value>(
            include_str!("../../Contracts/v1/capabilities.json")
        ).expect("checked capability contract"),
        "adapters": crate::adapters::contracts()
    })
}

/// The adapter defines the JSON vocabulary. SDK libraries are in lookup order.
#[derive(Clone, Copy)]
pub struct Invocation<'a> {
    pub adapter: &'a str,
    pub package: &'a [u8],
    pub libraries: &'a [&'a [u8]],
    pub request: &'a str,
}

impl Invocation<'_> {
    /// Returns the adapter's JSON envelope. Transport and dispatch failures are errors.
    /// Hosts must verify package provenance before calling this method.
    pub fn execute(&self, host: &HostCapabilities) -> Result<String, Failure> {
        if self.package.len() > MAX_PACKAGE_BYTES {
            return Err(Failure::new(Status::ResourceLimit, "runtime buffer limit"));
        }
        if self.request.len() > MAX_REQUEST_BYTES {
            return Err(Failure::new(Status::ResourceLimit, "runtime request limit"));
        }
        if self.libraries.len() > MAX_LIBRARIES {
            return Err(Failure::new(Status::ResourceLimit, "runtime library limit"));
        }
        let mut remaining = MAX_LIBRARIES_BYTES;
        for library in self.libraries {
            remaining = remaining
                .checked_sub(library.len())
                .ok_or_else(|| Failure::new(Status::ResourceLimit, "runtime library limit"))?;
            if library.len() > MAX_LIBRARY_BYTES {
                return Err(Failure::new(Status::ResourceLimit, "runtime buffer limit"));
            }
        }
        if host
            .private_files
            .as_ref()
            .is_some_and(|path| path.len() > MAX_PATH_BYTES)
        {
            return Err(Failure::new(
                Status::ResourceLimit,
                "extension private files path limit",
            ));
        }
        if host.cancelled.as_ref().is_some_and(|check| check()) {
            return Err(Failure::new(Status::Cancelled, "cancelled"));
        }
        let output = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            crate::adapters::execute(
                self.adapter,
                self.package,
                self.libraries,
                self.request,
                host,
            )
        }))
        .map_err(|payload| {
            if payload.is::<dexvm::vm::object::HeapLimit>() {
                Failure::new(Status::ResourceLimit, "guest heap limit")
            } else {
                Failure::new(Status::InternalFailure, "adapter failure")
            }
        })?
        .map_err(|message| {
            if host.cancelled.as_ref().is_some_and(|check| check()) {
                Failure::new(Status::Cancelled, "cancelled")
            } else {
                Failure::from(message)
            }
        })?;
        if output.len() > MAX_RESPONSE_BYTES {
            return Err(Failure::new(
                Status::ResourceLimit,
                "runtime response limit",
            ));
        }
        serde_json::from_str::<&RawValue>(&output)
            .map_err(|_| Failure::new(Status::InternalFailure, "invalid adapter response"))?;
        Ok(output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reject_oversized_inputs_before_dispatch() {
        let host = HostCapabilities::default();
        let invocation = Invocation {
            adapter: "missing",
            package: &[],
            libraries: &[],
            request: "{}",
        };
        assert_eq!(
            invocation.execute(&host).unwrap_err().message,
            "unsupported extension adapter"
        );
        let libraries: [&[u8]; MAX_LIBRARIES + 1] = [&[]; MAX_LIBRARIES + 1];
        assert_eq!(
            Invocation {
                libraries: &libraries,
                ..invocation
            }
            .execute(&host)
            .unwrap_err()
            .message,
            "runtime library limit"
        );
        let input = " ".repeat(MAX_REQUEST_BYTES + 1);
        assert_eq!(
            Invocation {
                request: &input,
                ..invocation
            }
            .execute(&host)
            .unwrap_err()
            .message,
            "runtime request limit"
        );
    }
}
