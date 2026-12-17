//! Cloudstream SDK operations; no C pointers or platform services cross this boundary.
use super::*;

mod lookup_audit;
use dexvm::dex::DexFile;
use extension_runtime_core::{HostCapabilities, PreparedProgram};
use std::sync::{Arc, OnceLock};

include!("bundled_sdk.rs");

static HOST_SDK: OnceLock<Vec<&'static [u8]>> = OnceLock::new();
static SDK_MAIN: OnceLock<Result<Arc<DexFile>, String>> = OnceLock::new();

pub fn install_sdk(files: Vec<&'static [u8]>) -> bool {
    if files.len() != SDK_HASHES.len() || HOST_SDK.get().is_some() {
        return false;
    }
    let matches =
        |bytes: &[u8], expected: &str| dexvm::vm::execution::package_fingerprint(bytes) == expected;
    // Balance the main DEX against all support files. No bytes are published
    // until both halves pass, even when thread creation is unavailable.
    let support = || {
        files[1..]
            .iter()
            .zip(&SDK_HASHES[1..])
            .all(|(bytes, hash)| matches(bytes, hash))
    };
    let valid = std::thread::scope(|scope| {
        let worker = std::thread::Builder::new().spawn_scoped(scope, support);
        let primary = matches(files[0], SDK_HASHES[0]);
        let rest = match worker {
            Ok(worker) => worker.join().unwrap_or(false),
            Err(_) => support(),
        };
        primary && rest
    });
    valid && HOST_SDK.set(files).is_ok()
}

pub fn sdk_libraries() -> Result<&'static [&'static [u8]], &'static str> {
    #[cfg(not(test))]
    return HOST_SDK
        .get()
        .map(Vec::as_slice)
        .ok_or("SDK resources not installed");
    #[cfg(test)]
    Ok(BUNDLED_SDK)
}

fn parsed_main_sdk(bytes: &'static [u8]) -> Result<Arc<DexFile>, String> {
    SDK_MAIN
        .get_or_init(|| {
            DexFile::parse_static(bytes)
                .map(Arc::new)
                .map_err(|error| error.to_string())
        })
        .clone()
}

/// Reuse only the verified main DEX when a single-SDK consumer supplies those
/// exact bytes. Do not initialize support libraries or retain an explicit SDK.
pub fn matching_bundled_main_sdk(supplied: &[u8]) -> Option<Arc<DexFile>> {
    let main = sdk_libraries().ok()?.first().copied()?;
    if std::ptr::eq(main, supplied) || main == supplied {
        parsed_main_sdk(main).ok()
    } else {
        None
    }
}

fn prepared_sdk_libraries(overlap: bool) -> Result<&'static [Arc<DexFile>], String> {
    static LIBRARIES: OnceLock<Result<Vec<Arc<DexFile>>, String>> = OnceLock::new();
    let sdk = sdk_libraries()?;
    LIBRARIES
        .get_or_init(|| {
            let (&main, support) = sdk.split_first().ok_or("SDK resources not installed")?;
            let parse_support = move || {
                PreparedProgram::parse_static_libraries(support).map_err(|error| error.to_string())
            };
            // When allowed, overlap both cold parses without changing lookup
            // order. If inspection warmed the main DEX, no worker is needed.
            if overlap && SDK_MAIN.get().is_none() {
                if let Ok(worker) = std::thread::Builder::new().spawn(parse_support) {
                    let primary = parsed_main_sdk(main);
                    let rest = worker.join().map_err(|_| "SDK parser stopped".to_owned())?;
                    return Ok(std::iter::once(primary?).chain(rest?).collect());
                }
            }
            Ok(std::iter::once(parsed_main_sdk(main)?)
                .chain(parse_support()?)
                .collect())
        })
        .as_ref()
        .map(Vec::as_slice)
        .map_err(String::clone)
}

fn bundled_program(
    bytes: &[u8],
    fingerprint: String,
    host: &HostCapabilities,
) -> Result<Arc<PreparedProgram>, AdapterFailure> {
    let retain = host.memory_pressure.is_none() && host.exact_memory_pressure.is_none();
    let libraries = prepared_sdk_libraries(retain && host.suspend.is_none())
        .map_err(|error| AdapterFailure::new(Status::InternalFailure, error))?;
    host.programs.prepare(fingerprint, retain, || {
        let expanded = std::cell::Cell::new(0usize);
        let program = PreparedProgram::load_checked_with_snapshot(
            bytes,
            host.package_snapshot.clone(),
            &[],
            libraries,
            |size| {
                expanded.set(expanded.get().saturating_add(size));
                reserve_package(host, size)
            },
        )
        .map_err(package_failure)?;
        Ok((program, bytes.len().saturating_add(expanded.get())))
    })
}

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
include!("operation.rs");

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
        if request
            .get("schemaVersion")
            .is_some_and(|version| version != 1)
        {
            return Err(AdapterFailure::new(
                Status::UnsupportedOperation,
                "unsupported adapter schema version",
            ));
        }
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
        if response.get("error").is_some() {
            return Err(rejected(response, Status::InvalidPackage));
        }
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
pub fn execute(
    bytes: &[u8],
    libraries: &[&[u8]],
    request: &Value,
    host: &HostCapabilities,
) -> Result<Value, String> {
    match dispatch(bytes, libraries, request, host) {
        Ok(value) => Ok(value),
        Err(failure) => match failure.diagnostics {
            Some(data) => serde_json::from_str(&data).map_err(|_| failure.message),
            None => Err(failure.message),
        },
    }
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
            return Ok(json!({"error":"package metadata mismatch","failure":"invalidManifest"}));
        }
    }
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
    let mut output = execute_operation(&program, request, host, None, None)?;
    if let Some(value) = output.get_mut("value") {
        canonical::normalize(operation, value);
        if operation == Operation::Streams {
            catalog.enrich(value);
        }
    }
    Ok(output)
}
fn execute_operation(
    program: &extension_runtime_core::PreparedProgram,
    request: &Value,
    host: &HostCapabilities,
    stop: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    deadline: Option<std::time::Instant>,
) -> Result<Value, AdapterFailure> {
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
    let class = request["pluginClass"]
        .as_str()
        .ok_or_else(|| AdapterFailure::new(Status::InvalidRequest, "missing plugin class"))?;
    let mut policy = if stop.is_some() {
        ExecutionPolicy::parallel_worker()
    } else {
        ExecutionPolicy::default()
    };
    if let Some(budget) = request.get("executionTimeoutMillis") {
        let millis = budget
            .as_u64()
            .filter(|value| (1000..=180_000).contains(value))
            .ok_or_else(|| {
                AdapterFailure::new(Status::InvalidRequest, "invalid execution timeout")
            })?;
        policy.deadline = std::time::Duration::from_millis(millis);
    }
    let mut runtime = Runtime::prepare_program_with_policy(program, policy)?;
    if let Some(directory) = &host.private_files {
        runtime
            .context
            .set_private_files_directory(directory)
            .map_err(|error| error.to_string())?;
    }
    let capture_diagnostics = request["diagnostics"] == true;
    if capture_diagnostics {
        runtime.enable_diagnostics()?;
    }
    if let Some(deadline) = deadline {
        runtime.context.vm().execution.deadline = Some(deadline);
    }
    if let (Some(slot), Some(limit)) = (
        &host.transport_deadline,
        runtime.context.vm().execution.deadline,
    ) {
        let _ = slot.set(limit);
    }
    if let Some(memory_pressure) = host.memory_pressure.clone() {
        runtime.context.vm().execution.memory_pressure =
            Some(std::rc::Rc::new(move |bytes| memory_pressure(bytes)));
    }
    if let Some(memory_pressure) = host.exact_memory_pressure.clone() {
        runtime.context.vm().execution.exact_memory_pressure =
            Some(std::rc::Rc::new(move |bytes| memory_pressure(bytes)));
    }
    let cancelled = host.cancelled.clone();
    runtime.context.vm().execution.cancelled = Some(std::rc::Rc::new(move || {
        stop.as_ref()
            .is_some_and(|stop| stop.load(std::sync::atomic::Ordering::Acquire))
            || cancelled.as_ref().is_some_and(|callback| callback())
    }));
    runtime
        .context
        .vm()
        .execution
        .check()
        .map_err(|e| vm_failure(runtime.context.vm(), e.to_string()))?;
    if let Some(http) = host.http.clone() {
        runtime.set_http(move |request| http(request));
    }
    let vm = runtime.context.vm();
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
        runtime.context.vm().shared_browser = Some(browser.clone());
        runtime.context.vm().browser = Some(std::rc::Rc::new(move |request| browser(request)));
    }
    let settings_query: Option<Value> = if operation == Operation::Preferences {
        custom_settings::install(runtime.context.vm())?;
        request["query"]
            .as_str()
            .map(serde_json::from_str)
            .transpose()
            .map_err(|_| AdapterFailure::new(Status::InvalidRequest, "invalid settings request"))?
    } else {
        custom_settings::install_prompt_styles(runtime.context.vm())?;
        None
    };
    let replay = settings_query
        .as_ref()
        .and_then(|query| query.get("interaction"));
    runtime.seed_plugin_preferences(
        replay
            .map(|interaction| &interaction["preferences"])
            .unwrap_or(&request["preferences"]),
    )?;
    let audit = host.tooling && capture_diagnostics && request["traceDependencyLookups"] == true;
    let activation = runtime.initialize_plugin_with_transport(class, host.http.clone(), || {
        if let Some(cancel) = &host.cancel_http {
            cancel();
        }
    });
    if let Err(error) = activation {
        let mut failure = vm_failure(runtime.context.vm(), error);
        if capture_diagnostics {
            let mut response = json!({"diagnostics": runtime.diagnostics()?});
            response["error"] = json!(failure.message);
            if audit {
                response["activationFailed"] = json!(true);
                response["lookups"] = lookup_audit::report(runtime.context.vm());
            }
            failure.diagnostics = Some(response.to_string());
        }
        return Err(failure);
    }
    let provider = request["provider"].as_u64().unwrap_or(0) as usize;
    let overlays = if let Some(settings) = request
        .get("sourceOverrides")
        .filter(|s| s.as_array().is_none_or(|a| !a.is_empty()))
    {
        let before = runtime.plugin_preferences();
        runtime.configure_extension_sources(provider, settings)?;
        Some((before, runtime.plugin_preferences()))
    } else {
        None
    };
    if !matches!(
        operation,
        Operation::Sources | Operation::Describe | Operation::Discover
    ) && runtime.disabled_providers.contains(&provider)
    {
        return Err("source disabled".into());
    }
    let mut concurrent_http = None;
    if operation == Operation::Streams && request["parallelSources"] != false {
        if let Some(http) = &host.http {
            // Registered providers can launch their own Kotlin jobs without exposing
            // per-source settings. Let the guest decide which checks to schedule.
            concurrent_http = Some(http.clone());
        } else if host.suspend.is_none() {
            let sources = runtime.extension_sources(provider)?;
            if let Some(sources) = parallel_sources::independent_sources(&sources) {
                let deadline = runtime.context.vm().execution.deadline;
                drop(runtime);
                return parallel_sources::resolve_with_headroom(
                    request,
                    sources,
                    |request, stop| {
                        execute_operation(program, &request, host, Some(stop), deadline)
                    },
                    |request| execute_operation(program, &request, host, None, deadline),
                    || {
                        if let Some(cancel) = &host.cancel_http {
                            cancel();
                        }
                    },
                );
            }
        }
    }
    if audit && operation != Operation::Discover {
        lookup_audit::begin(runtime.context.vm());
    }
    let value = match operation {
        Operation::Discover => runtime.discover_providers(),
        Operation::Describe => runtime.descriptors(),
        Operation::Sources => runtime.extension_sources(provider).and_then(|sources| {
            source_settings::confirm_overrides(sources, &request["sourceOverrides"])
        }),
        Operation::Home => runtime.home_with_transport(
            provider,
            request["page"]
                .as_i64()
                .and_then(|v| i32::try_from(v).ok())
                .ok_or("invalid page")?,
            host.http.clone(),
            request["reportHome"] == true,
            || {
                if let Some(cancel) = &host.cancel_http {
                    cancel();
                }
            },
        ),
        Operation::Streams => runtime.streams_with_transport(
            provider,
            request["query"].as_str().ok_or("missing playback data")?,
            concurrent_http,
            stream_callbacks::LinkOptions {
                first_link: request["firstLink"] == true,
                report_links: request["reportLinks"] == true,
                guest_mode: match request["guestMedia"].as_str() {
                    Some("serve") => {
                        let plan = &request["guestPlan"];
                        let token = plan["token"]
                            .as_str()
                            .filter(|s| s.bytes().all(|b| b.is_ascii_hexdigit()))
                            .and_then(|s| s.as_bytes().try_into().ok())
                            .ok_or("invalid guest timeline")?;
                        let count = plan["count"]
                            .as_u64()
                            .filter(|n| (1..=4096).contains(n))
                            .ok_or("invalid guest segment count")?
                            as usize;
                        guest_playlists::Mode::Serve { token, count }
                    }
                    Some("plan") => guest_playlists::Mode::Plan,
                    _ if host.tooling && request["probeGuestSegments"] == true => {
                        guest_playlists::Mode::Probe
                    }
                    _ => guest_playlists::Mode::Finite,
                },
            },
            || {
                if let Some(cancel) = &host.cancel_http {
                    cancel();
                }
            },
        ),
        Operation::Details | Operation::SeasonDetails => runtime.details_with_transport(
            provider,
            request["query"].as_str().ok_or("missing content URL")?,
            host.http.clone(),
            request["reportDetails"] == true,
            request["preferredSeason"]
                .as_u64()
                .and_then(|season| i32::try_from(season).ok()),
            if operation == Operation::SeasonDetails {
                Some(
                    request["page"]
                        .as_i64()
                        .and_then(|value| i32::try_from(value).ok())
                        .filter(|value| *value >= -2)
                        .ok_or("invalid season")?,
                )
            } else {
                None
            },
            || {
                if let Some(cancel) = &host.cancel_http {
                    cancel();
                }
            },
        ),
        Operation::Search => runtime.search_with_transport(
            provider,
            request["query"].as_str().ok_or("missing query")?,
            request["page"]
                .as_i64()
                .and_then(|v| i32::try_from(v).ok())
                .ok_or("invalid page")?,
            host.http.clone(),
            || {
                if let Some(cancel) = &host.cancel_http {
                    cancel();
                }
            },
        ),
        Operation::Preferences => {
            runtime.plugin_settings(request["query"].as_str(), host.http.clone(), || {
                if let Some(cancel) = &host.cancel_http {
                    cancel();
                }
            })
        }
    };
    let mut response = json!({});
    if capture_diagnostics {
        response["diagnostics"] = runtime.diagnostics()?.into();
        if audit {
            response["lookups"] = lookup_audit::report(runtime.context.vm());
        }
    }
    match value {
        Err(error) => {
            let mut failure = vm_failure(runtime.context.vm(), error);
            if capture_diagnostics {
                response["error"] = json!(failure.message);
                failure.diagnostics = Some(response.to_string());
            }
            return Err(failure);
        }
        Ok(value) => {
            if runtime.context.vm().preferences_dirty || operation == Operation::Preferences {
                let preferences = runtime.settings_result_preferences(&request["preferences"]);
                response["preferences"] = match overlays {
                    Some((before, after)) => {
                        plugin_settings::without_source_overrides(before, after, preferences)
                    }
                    None => preferences,
                };
            }
            response["value"] = value;
        }
    }
    Ok(response)
}

#[cfg(test)]
mod home_latency;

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
