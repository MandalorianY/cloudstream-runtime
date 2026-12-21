//! Headless execution policy and host capabilities. No extension ecosystem or UI types.

mod adapter;
mod execution;
mod program_cache;
pub mod resumable;
mod scheduled;
pub mod status;
pub mod transport_policy;

pub use adapter::{
    invoke, AdapterFailure, BrowserTransport, Cancellation, CommandTransport, ExtensionAdapter,
    HTTPControl, HTTPTransport, HostCapabilities, MemoryPressure,
};
pub use dexvm::vm::native::http::{HttpData, HttpResp, HttpResult, TransportFailure};
pub use dexvm::vm::object::HeapLimits;
pub use dexvm::vm::{execution::package_fingerprint, DeviceProfile, EventSink};
pub use dexvm::{Context, PreparedProgram};
pub use execution::{
    bind_host, grant_http, is_heap_limit, prepare, prepare_program, vm_failure, ExecutionPolicy,
};
pub use program_cache::ProgramCache;
pub use scheduled::install_scheduled;

/// None means the compiled backend cannot supply the system zone.
pub fn system_timezone() -> Option<std::sync::Arc<dyn Fn(i64) -> i32 + Send + Sync>> {
    if dexvm::vm::SYSTEM_TIMEZONE {
        Some(std::sync::Arc::new(dexvm::vm::system_offset_millis))
    } else {
        None
    }
}

#[cfg(test)]
mod compatibility_tests;
#[cfg(test)]
mod heap_headroom_tests;
#[cfg(test)]
mod nullable_collection_tests;
#[cfg(test)]
mod scheduled_tests;
#[cfg(test)]
mod timeout_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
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
