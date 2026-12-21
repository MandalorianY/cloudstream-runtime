//! Native host API. Runs synchronously on the caller's worker, never a UI thread.
//! Each invocation borrows immutable inputs and receives its own capability set.
pub use crate::status::{
    MAX_LIBRARIES, MAX_LIBRARIES_BYTES, MAX_LIBRARY_BYTES, MAX_PACKAGE_BYTES, MAX_PATH_BYTES,
    MAX_REQUEST_BYTES, MAX_RESPONSE_BYTES,
};
pub use crate::{
    failure::Failure,
    profile::{admit, negotiate, profile},
    status::Status,
};
pub use extension_runtime_core::{
    package_fingerprint, system_timezone, BrowserTransport, Cancellation, CommandTransport,
    DeviceProfile, EventSink, HTTPControl, HTTPTransport, HostCapabilities, HttpData, HttpResp,
    HttpResult, MemoryPressure, TransportFailure,
};
use serde_json::value::RawValue;

fn check_size(size: usize, maximum: usize, message: &'static str) -> Result<(), Failure> {
    if size > maximum {
        Err(Failure::new(Status::ResourceLimit, message))
    } else {
        Ok(())
    }
}

pub(super) fn check_package_size(size: usize) -> Result<(), Failure> {
    check_size(size, MAX_PACKAGE_BYTES, "runtime buffer limit")
}

pub(super) fn check_request_size(size: usize) -> Result<(), Failure> {
    check_size(size, MAX_REQUEST_BYTES, "runtime request limit")
}

pub(super) fn check_library_count(count: usize) -> Result<(), Failure> {
    check_size(count, MAX_LIBRARIES, "runtime library limit")
}

pub(super) fn charge_library(size: usize, remaining: &mut usize) -> Result<(), Failure> {
    *remaining = remaining
        .checked_sub(size)
        .ok_or_else(|| Failure::new(Status::ResourceLimit, "runtime library limit"))?;
    check_size(size, MAX_LIBRARY_BYTES, "runtime buffer limit")
}

pub(super) fn check_private_path_size(size: usize) -> Result<(), Failure> {
    check_size(size, MAX_PATH_BYTES, "extension private files path limit")
}

/// Inspect the compiled contract without loading an extension or granting capabilities.
pub fn contract() -> serde_json::Value {
    let native: serde_json::Value =
        serde_json::from_str(include_str!("../../Contracts/v1/native.json"))
            .expect("native contract");
    serde_json::json!({
        "abiVersion": crate::status::ABI,
        "backend": crate::profile::backend(),
        "native": native,
        "errorSchema": serde_json::from_str::<serde_json::Value>(include_str!("../../Contracts/v1/error.schema.json")).expect("error schema"),
        "brokerSchema": serde_json::from_str::<serde_json::Value>(
            include_str!("../../Contracts/v1/broker.schema.json")
        ).expect("checked broker schema"),
        "limits": native["invocationLimits"],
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
        check_package_size(self.package.len())?;
        check_request_size(self.request.len())?;
        check_library_count(self.libraries.len())?;
        let mut remaining = MAX_LIBRARIES_BYTES;
        for library in self.libraries {
            charge_library(library.len(), &mut remaining)?;
        }
        if let Some(path) = &host.private_files {
            check_private_path_size(path.len())?;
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
            if extension_runtime_core::is_heap_limit(payload.as_ref()) {
                Failure::new(Status::ResourceLimit, "guest heap limit")
            } else {
                Failure::new(Status::InternalFailure, "adapter failure")
            }
        })?
        .map_err(|error| {
            if host.cancelled.as_ref().is_some_and(|check| check()) {
                // Trusted probes cancel on external input and still need the observations
                // recorded before the cutoff. Ship only a plain cancellation to other hosts.
                let mut cancelled = Failure::new(Status::Cancelled, "cancelled");
                if host.tooling {
                    cancelled.retain_diagnostics(error);
                }
                cancelled
            } else {
                Failure::from(error)
            }
        })?;
        check_size(output.len(), MAX_RESPONSE_BYTES, "runtime response limit")?;
        serde_json::from_str::<&RawValue>(&output)
            .map_err(|_| Failure::new(Status::InternalFailure, "invalid adapter response"))?;
        Ok(output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profiles_report_only_injected_capabilities() {
        let host = HostCapabilities {
            timezone_offset: Some(std::sync::Arc::new(|_| 0)),
            ..Default::default()
        };
        let report = profile(&host);
        assert_eq!(report["services"]["timezoneOffset"], true);
        assert_eq!(report["services"]["browser"], false);
        assert_eq!(report["services"]["http"], false);
        assert_eq!(report["backend"], contract()["backend"]);
    }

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
