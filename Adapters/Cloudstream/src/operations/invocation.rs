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

pub(super) struct Invocation<'a> {
    class: &'a str,
    provider: usize,
    timeout: Option<std::time::Duration>,
    inputs: Inputs<'a>,
    settings: Value,
}

#[derive(Clone, Copy)]
enum Inputs<'a> {
    Discover,
    Describe,
    Sources,
    Home(i32),
    Search(&'a str, i32),
    Details(&'a str, Option<i32>),
    Streams(&'a str),
    Preferences,
}

impl<'a> Invocation<'a> {
    pub(super) fn parse(operation: Operation, request: &'a Value) -> Result<Self, AdapterFailure> {
        let invalid = |message| AdapterFailure::new(Status::InvalidRequest, message);
        let class = request["pluginClass"]
            .as_str()
            .ok_or_else(|| invalid("missing plugin class"))?;
        let provider = match request.get("provider") {
            None => 0,
            Some(value) => value
                .as_u64()
                .and_then(|index| usize::try_from(index).ok())
                .ok_or_else(|| invalid("invalid provider"))?,
        };
        let timeout = request
            .get("executionTimeoutMillis")
            .map(|budget| {
                budget
                    .as_u64()
                    .filter(|value| (1000..=180_000).contains(value))
                    .map(std::time::Duration::from_millis)
                    .ok_or_else(|| invalid("invalid execution timeout"))
            })
            .transpose()?;
        let query = |message| request["query"].as_str().ok_or_else(|| invalid(message));
        let page = request["page"].as_i64().and_then(|n| i32::try_from(n).ok());
        let inputs = match operation {
            Operation::Discover => Inputs::Discover,
            Operation::Describe => Inputs::Describe,
            Operation::Sources => Inputs::Sources,
            Operation::Home => Inputs::Home(page.ok_or_else(|| invalid("invalid page"))?),
            Operation::Search => Inputs::Search(
                query("missing query")?,
                page.ok_or_else(|| invalid("invalid page"))?,
            ),
            Operation::Details => Inputs::Details(query("missing content URL")?, None),
            Operation::SeasonDetails => Inputs::Details(
                query("missing content URL")?,
                Some(
                    page.filter(|value| *value >= -2)
                        .ok_or_else(|| invalid("invalid season"))?,
                ),
            ),
            Operation::Streams => Inputs::Streams(query("missing playback data")?),
            Operation::Preferences => Inputs::Preferences,
        };
        let settings = match (inputs, &request["query"]) {
            (Inputs::Preferences, Value::String(query)) => {
                serde_json::from_str(query).map_err(|_| invalid("invalid settings request"))?
            }
            (Inputs::Preferences, value) if !value.is_null() => {
                return Err(invalid("invalid settings request"));
            }
            _ => Value::Null,
        };
        Ok(Self {
            class,
            provider,
            timeout,
            inputs,
            settings,
        })
    }
}

pub(super) fn execute_operation(
    program: &PreparedProgram,
    invocation: &Invocation<'_>,
    request: &Value,
    host: &HostCapabilities,
    stop: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    deadline: Option<std::time::Instant>,
) -> Result<Value, AdapterFailure> {
    let Invocation {
        class,
        provider,
        timeout,
        inputs,
        ref settings,
    } = *invocation;
    let mut policy = if stop.is_some() {
        ExecutionPolicy::parallel_worker()
    } else {
        ExecutionPolicy::default()
    };
    if let Some(timeout) = timeout {
        policy.deadline = timeout;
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
    if matches!(inputs, Inputs::Preferences) {
        custom_settings::install(runtime.context.vm())?;
    } else {
        custom_settings::install_prompt_styles(runtime.context.vm())?;
    }
    let replay = settings.get("interaction");
    runtime.seed_plugin_preferences(
        replay
            .map(|interaction| &interaction["preferences"])
            .unwrap_or(&request["preferences"]),
    )?;
    let audit = host.tooling && capture_diagnostics && request["traceDependencyLookups"] == true;
    let cancel_http = || {
        if let Some(cancel) = &host.cancel_http {
            cancel();
        }
    };
    let activation =
        runtime.initialize_plugin_with_transport(class, host.http.clone(), cancel_http);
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
        inputs,
        Inputs::Sources | Inputs::Describe | Inputs::Discover
    ) && runtime.disabled_providers.contains(&provider)
    {
        return Err("source disabled".into());
    }
    let first_link = request["firstLink"] == true;
    let mut concurrent_http = None;
    if matches!(inputs, Inputs::Streams(_)) && request["parallelSources"] != false {
        if let Some(http) = &host.http {
            // Registered providers can launch their own Kotlin jobs without exposing
            // per-source settings. Let the guest decide which checks to schedule.
            concurrent_http = Some(http.clone());
        } else if first_link && host.suspend.is_none() {
            // Separate workers return only the winner. A full lookup must collect all
            // callbacks in the guest, even without a host transport.
            let sources = runtime.extension_sources(provider)?;
            if let Some(sources) = parallel_sources::independent_sources(&sources) {
                let deadline = runtime.context.vm().execution.deadline;
                drop(runtime);
                return parallel_sources::resolve_with_headroom(
                    request,
                    sources,
                    |request, stop| {
                        execute_operation(program, invocation, &request, host, Some(stop), deadline)
                    },
                    |request| {
                        execute_operation(program, invocation, &request, host, None, deadline)
                    },
                    cancel_http,
                );
            }
        }
    }
    if audit && !matches!(inputs, Inputs::Discover) {
        lookup_audit::begin(runtime.context.vm());
    }
    let value = match inputs {
        Inputs::Discover => runtime.discover_providers(),
        Inputs::Describe => runtime.descriptors(),
        Inputs::Sources => runtime.extension_sources(provider).and_then(|sources| {
            source_settings::confirm_overrides(sources, &request["sourceOverrides"])
        }),
        Inputs::Home(page) => runtime.home_with_transport(
            provider,
            page,
            host.http.clone(),
            request["reportHome"] == true,
            cancel_http,
        ),
        Inputs::Streams(data) => runtime.streams_with_transport(
            provider,
            data,
            concurrent_http,
            stream_callbacks::LinkOptions {
                first_link,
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
            cancel_http,
        ),
        Inputs::Details(url, season) => runtime.details_with_transport(
            provider,
            url,
            host.http.clone(),
            request["reportDetails"] == true,
            request["preferredSeason"]
                .as_u64()
                .and_then(|season| i32::try_from(season).ok()),
            season,
            cancel_http,
        ),
        Inputs::Search(query, page) => {
            runtime.search_with_transport(provider, query, page, host.http.clone(), cancel_http)
        }
        Inputs::Preferences => {
            runtime.plugin_settings_parsed(settings, host.http.clone(), cancel_http)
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
            if runtime.context.vm().preferences_dirty || matches!(inputs, Inputs::Preferences) {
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
