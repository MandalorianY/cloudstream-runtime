//! Cloudstream SDK operations; no C pointers or platform services cross this boundary.
use super::*;
pub use crate::operation::Operation;

mod invocation;
mod lookup_audit;
mod sdk;
use extension_runtime_core::{HostCapabilities, PreparedProgram};
use invocation::{execute_operation, Invocation};
use sdk::bundled_program;
#[cfg(test)]
use sdk::prepared_sdk_libraries;
#[cfg(test)]
pub use sdk::BUNDLED_SDK;
pub use sdk::{install_sdk, matching_bundled_main_sdk, sdk_libraries, SDK_HASHES};
use std::sync::Arc;

fn package_failure(error: dexvm::ContextError) -> AdapterFailure {
    let code = match error {
        dexvm::ContextError::Jvm(
            JvmError::BudgetExceeded | JvmError::StackOverflow | JvmError::Fatal(_),
        ) => Status::ResourceLimit,
        _ => Status::InvalidPackage,
    };
    AdapterFailure::new(code, error.to_string())
}

fn reserve_package(host: &HostCapabilities, size: usize) -> Result<(), dexvm::ContextError> {
    if host
        .memory_pressure
        .as_ref()
        .is_some_and(|check| check(size))
    {
        return Err(dexvm::ContextError::Jvm(dexvm::vm::error::JvmError::Fatal(
            "runtime memory budget exceeded".into(),
        )));
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn bundled_sdk_matches_the_supplied_libraries() {
    let package = include_bytes!("../../../Tests/Fixtures/catalog.cs3");
    let mut request = json!({
        "operation": "describe",
        "pluginClass": "Lapp/cloudstream/CatalogFixture;"
    });
    let host = HostCapabilities::default();
    let supplied = execute(package, BUNDLED_SDK, &request, &host).unwrap();
    request["useBundledSDK"] = json!(true);
    assert_eq!(execute(package, &[], &request, &host).unwrap(), supplied);
    assert!(execute(package, BUNDLED_SDK, &request, &host).is_err());
}

#[cfg(test)]
#[test]
fn inspection_shares_exactly_the_bundled_main_mapping() {
    let sdk = sdk_libraries().unwrap();
    let main = matching_bundled_main_sdk(sdk[0]).unwrap();
    let mut supplied = sdk[0].to_vec();
    assert!(Arc::ptr_eq(
        &main,
        &matching_bundled_main_sdk(&supplied).unwrap()
    ));
    supplied[0] ^= 1;
    assert!(matching_bundled_main_sdk(&supplied).is_none());
    assert!(matching_bundled_main_sdk(sdk[1]).is_none());

    let bundle = prepared_sdk_libraries(true).unwrap();
    assert!(Arc::ptr_eq(&main, &bundle[0]));
    assert_eq!(bundle.len(), sdk.len());
    assert!(bundle
        .iter()
        .zip(sdk)
        .all(|(dex, expected)| std::ptr::eq(&dex.data[..], *expected)));
}

#[cfg(test)]
#[test]
fn overlapping_calls_share_only_matching_prepared_packages() {
    let package = include_bytes!("../../../Tests/Fixtures/catalog.cs3");
    let fingerprint = dexvm::vm::execution::package_fingerprint(package);
    let host = HostCapabilities::default();
    let first = bundled_program(package, fingerprint.clone(), &host).unwrap();
    let other = include_bytes!("../../../Tests/Fixtures/runtime-fixture.dex");
    let other = bundled_program(
        other,
        dexvm::vm::execution::package_fingerprint(other),
        &host,
    )
    .unwrap();
    assert!(!Arc::ptr_eq(&first, &other));
    let independent =
        bundled_program(package, fingerprint.clone(), &HostCapabilities::default()).unwrap();
    assert!(!Arc::ptr_eq(&first, &independent));
    let second = bundled_program(package, fingerprint.clone(), &host).unwrap();
    assert!(Arc::ptr_eq(&first, &second));
    let prepared = Arc::downgrade(&first);
    drop((first, second));
    let next = bundled_program(package, fingerprint, &host).unwrap();
    assert!(prepared.ptr_eq(&Arc::downgrade(&next)));
}

#[cfg(test)]
#[test]
fn cold_preparation_is_shared_but_pressure_limited_hosts_do_not_retain_it() {
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        Barrier,
    };
    let bytes = include_bytes!("../../../Tests/Fixtures/runtime-multidex.apk");
    let gate = Barrier::new(4);
    let programs = Arc::new(extension_runtime_core::ProgramCache::default());
    let load = || {
        let prepared = Arc::new(AtomicBool::new(false));
        let flag = prepared.clone();
        let host = HostCapabilities {
            programs: programs.clone(),
            memory_pressure: Some(Arc::new(move |_| {
                flag.store(true, Ordering::Relaxed);
                false
            })),
            ..HostCapabilities::default()
        };
        gate.wait();
        let program = bundled_program(bytes, "test:concurrent-multidex".into(), &host).unwrap();
        (program, prepared.load(Ordering::Relaxed))
    };
    let programs = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..4).map(|_| scope.spawn(load)).collect();
        workers
            .into_iter()
            .map(|worker| worker.join().unwrap())
            .collect::<Vec<_>>()
    });
    assert_eq!(programs.iter().filter(|(_, loaded)| *loaded).count(), 1);
    let weak = Arc::downgrade(&programs[0].0);
    assert!(programs.iter().all(|(p, _)| Arc::ptr_eq(&programs[0].0, p)));
    drop(programs);
    assert!(weak.upgrade().is_none());
}

#[cfg(test)]
#[test]
fn pinned_rhino_evaluates_javascript_in_the_guest() {
    let mut guest = extension_runtime_core::Context::new(include_bytes!(
        "../../../Resources/Cloudstream/rhino.dex"
    ))
    .unwrap();
    let vm = guest.vm();
    let context = vm
        .invoke_static(
            "Lorg/mozilla/javascript/Context;",
            "enter",
            "()Lorg/mozilla/javascript/Context;",
            vec![],
        )
        .unwrap();
    vm.invoke_virtual_args(context, "setInterpretedMode", "(Z)V", vec![JValue::Int(1)])
        .unwrap();
    vm.invoke_virtual_args(
        context,
        "setLanguageVersion",
        "(I)V",
        vec![JValue::Int(200)],
    )
    .unwrap();
    let scope = vm
        .invoke_virtual_args(
            context,
            "initSafeStandardObjects",
            "()Lorg/mozilla/javascript/ScriptableObject;",
            vec![],
        )
        .unwrap();
    let source = vm.alloc_string("var data = { value: 6 }; data && data.value * 7");
    let name = vm.alloc_string("smoke");
    let answer = vm.invoke_virtual_args(context, "evaluateString",
        "(Lorg/mozilla/javascript/Scriptable;Ljava/lang/String;Ljava/lang/String;ILjava/lang/Object;)Ljava/lang/Object;",
        vec![scope, source, name, JValue::Int(1), JValue::Null]).unwrap();
    let number = vm
        .invoke_static(
            "Lorg/mozilla/javascript/Context;",
            "toNumber",
            "(Ljava/lang/Object;)D",
            vec![answer],
        )
        .unwrap();
    assert_eq!(number, JValue::Double(42.0));
}

pub const REQUEST_SCHEMA: &str = include_str!("../Contracts/v1/request.schema.json");
pub const RESPONSE_SCHEMA: &str = include_str!("../Contracts/v1/response.schema.json");

use extension_runtime_core::{status::Status, AdapterFailure};

fn rejected(response: Value, code: Status) -> AdapterFailure {
    let mut failure = AdapterFailure::new(
        code,
        response["error"].as_str().unwrap_or("adapter failure"),
    );
    failure.diagnostics = Some(response.to_string());
    failure
}

fn vm_failure(vm: &mut Vm, message: String) -> AdapterFailure {
    use dexvm::vm::execution::Fault;
    use extension_runtime_core::status::*;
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

pub struct CloudstreamAdapter;
impl extension_runtime_core::ExtensionAdapter for CloudstreamAdapter {
    fn identifier(&self) -> &str {
        "cloudstream"
    }
    fn execute(
        &self,
        package: &[u8],
        libraries: &[&[u8]],
        request: &str,
        host: &HostCapabilities,
    ) -> Result<String, AdapterFailure> {
        let request: Value = serde_json::from_str(request)
            .map_err(|_| AdapterFailure::new(Status::InvalidRequest, "invalid adapter request"))?;
        check_schema_version(&request)?;
        if let Some(required) = &host.required_operation {
            if request["operation"].as_str() != Some(required)
                || (required == "discover" && request["discoveryManifest"].is_null())
            {
                return Err(rejected(
                    json!({"error":"invalid discovery request","failure":"invalidManifest"}),
                    Status::InvalidPackage,
                ));
            }
        }
        let mut response = dispatch(package, libraries, &request, host)?;
        // An omitted snapshot means unchanged, not empty.
        if response["preferences"] == request["preferences"] {
            if let Some(fields) = response.as_object_mut() {
                fields.remove("preferences");
            }
        }
        if let Some(changed) = &host.state_changed {
            changed.store(
                response["preferences"].is_object(),
                std::sync::atomic::Ordering::Relaxed,
            );
        }
        Ok(response.to_string())
    }
}
fn check_schema_version(request: &Value) -> Result<(), AdapterFailure> {
    if request
        .get("schemaVersion")
        .is_some_and(|version| version != 1)
    {
        return Err(AdapterFailure::new(
            Status::UnsupportedOperation,
            "unsupported adapter schema version",
        ));
    }
    Ok(())
}

#[cfg(test)]
pub(crate) fn execute(
    bytes: &[u8],
    libraries: &[&[u8]],
    request: &Value,
    host: &HostCapabilities,
) -> Result<Value, AdapterFailure> {
    use extension_runtime_core::ExtensionAdapter;
    CloudstreamAdapter
        .execute(bytes, libraries, &request.to_string(), host)
        .map(|wire| serde_json::from_str(&wire).expect("adapter response"))
}

fn dispatch(
    bytes: &[u8],
    libraries: &[&[u8]],
    request: &Value,
    host: &HostCapabilities,
) -> Result<Value, AdapterFailure> {
    let digest = || match host.package_snapshot.as_ref() {
        Some(snapshot) if std::ptr::eq(snapshot.as_ref(), bytes) => {
            snapshot.fingerprint().to_owned()
        }
        _ => dexvm::vm::execution::package_fingerprint(bytes),
    };
    if let Some(expected) = request.get("expectedFingerprint").and_then(Value::as_str) {
        if digest() != expected {
            return Err(AdapterFailure::new(
                Status::IntegrityMismatch,
                "package integrity mismatch",
            ));
        }
    }
    let operation = Operation::parse(request).map_err(|message| {
        AdapterFailure::new(
            if request["operation"].is_string() {
                Status::UnsupportedOperation
            } else {
                Status::InvalidRequest
            },
            message,
        )
    })?;
    if let Some(expected) = request
        .get("discoveryManifest")
        .filter(|item| !item.is_null())
    {
        let valid = operation == Operation::Discover
            && request["expectedFingerprint"].is_string()
            && package::manifest(bytes).is_ok_and(|manifest| {
                &manifest == expected
                    && package::descriptor(&manifest).ok().as_deref()
                        == request["pluginClass"].as_str()
            });
        if !valid {
            return Err(rejected(
                json!({"error":"package metadata mismatch","failure":"invalidManifest"}),
                Status::InvalidPackage,
            ));
        }
    }
    let invocation = Invocation::parse(operation, request)?;
    let program = if request["useBundledSDK"] == true {
        if !libraries.is_empty() {
            return Err(AdapterFailure::new(
                Status::InvalidRequest,
                "conflicting SDK inputs",
            ));
        }
        let fingerprint = request["expectedFingerprint"]
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(digest);
        bundled_program(bytes, fingerprint, host)
    } else {
        PreparedProgram::load_checked_with_snapshot(
            bytes,
            host.package_snapshot.clone(),
            libraries,
            &[],
            |size| reserve_package(host, size),
        )
        .map(Arc::new)
        .map_err(package_failure)
    }?;
    let catalog = crate::presentations::Catalog::default();
    let bound;
    let host = if operation == Operation::Streams {
        bound = catalog.bind(host);
        &bound
    } else {
        host
    };
    let mut output = execute_operation(&program, &invocation, request, host, None, None)?;
    if let Some(value) = output.get_mut("value") {
        match operation {
            // Catalog operations shape the result together with guest observations.
            Operation::Home | Operation::Search | Operation::Details | Operation::SeasonDetails => {}
            Operation::Streams => {
                canonical::normalize(operation, value);
                catalog.enrich(value);
            }
            _ => canonical::normalize(operation, value),
        }
    }
    Ok(output)
}

#[cfg(test)]
mod home_latency;
#[cfg(test)]
mod request_tests;

#[cfg(test)]
#[test]
#[ignore = "manual timing, excludes DEX parsing, guest execution and network"]
fn prepared_vm_startup() {
    let host = HostCapabilities::default();
    for (name, bytes) in [
        (
            "settings",
            &include_bytes!("../../../Tests/Fixtures/extension-settings-fixture.dex")[..],
        ),
        (
            "catalog",
            &include_bytes!("../../../Tests/Fixtures/catalog.cs3")[..],
        ),
    ] {
        let fingerprint = dexvm::vm::execution::package_fingerprint(bytes);
        let program = bundled_program(bytes, fingerprint, &host).unwrap();
        let mut times = Vec::new();
        for i in 0..105 {
            let start = std::time::Instant::now();
            let runtime = Runtime::prepare_program(&program).unwrap();
            let elapsed = start.elapsed();
            std::hint::black_box(runtime);
            if i >= 5 {
                times.push(elapsed);
            }
        }
        times.sort_unstable();
        eprintln!("{name}: median {:?}, p95 {:?}", times[49], times[94]);
    }
}
