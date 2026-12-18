//! Apply the requested host policy and execute one operation on a fresh VM.
use super::{lookup_audit, vm_failure};
use crate::operation::Operation;
use crate::{
    custom_settings, guest_playlists, parallel_sources, plugin_settings, source_settings,
    stream_callbacks, Runtime,
};
use extension_runtime_core::{
    status::Status, AdapterFailure, ExecutionPolicy, HostCapabilities, PreparedProgram,
};
use serde_json::{json, Value};

pub(super) fn execute_operation(
    program: &PreparedProgram,
    operation: Operation,
    request: &Value,
    host: &HostCapabilities,
    stop: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    deadline: Option<std::time::Instant>,
) -> Result<Value, AdapterFailure> {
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
                        execute_operation(program, operation, &request, host, Some(stop), deadline)
                    },
                    |request| execute_operation(program, operation, &request, host, None, deadline),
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
