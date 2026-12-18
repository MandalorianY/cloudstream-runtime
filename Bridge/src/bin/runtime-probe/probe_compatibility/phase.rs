//! Run one adapter operation with the probe's host services and collect its evidence.

use super::{live, replay, ProbeStorage};
use dexvm::vm::native::http::HttpResp;
use extension_runtime_core::HostCapabilities;
use serde_json::{json, Value};
use std::{
    collections::BTreeSet,
    io::Write,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
};

#[derive(Default)]
pub(super) struct Attempts {
    http: AtomicUsize,
    requests: AtomicUsize,
    transport: live::TransportMetrics,
    outcomes: std::sync::Mutex<std::collections::BTreeMap<String, usize>>,
    matched: AtomicUsize,
    missing: std::sync::Mutex<BTreeSet<String>>,
    browser_ops: std::sync::Mutex<BTreeSet<String>>,
    browser_session: AtomicUsize,
    pub(super) browser_content: AtomicUsize,
}

pub(super) fn probe(
    package: &[u8],
    plugin_class: &str,
    operation: &str,
    directory: &str,
    provider: usize,
    query: Option<&str>,
    root: &ProbeStorage,
) -> (Value, Value) {
    let started = std::time::Instant::now();
    let fixtures = root.replay.clone();
    let live = root.live.clone();
    let connected = live.is_some();
    let phase = operation.to_owned();
    let attempts = Arc::new(Attempts::default());
    // Only the opt-in live stream probe may expand the mirror fan-out budget.
    let request_limit = if operation == "streams" && live.is_some() {
        std::env::var("CLOUDSTREAM_PROBE_STREAM_REQUESTS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(32)
            .clamp(1, 128)
    } else {
        32
    };
    let browser_limit = if operation == "streams" && live.is_some() {
        std::env::var("CLOUDSTREAM_PROBE_STREAM_BROWSER_EVENTS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(8)
            .clamp(1, 32)
    } else {
        8
    };
    let http_attempts = attempts.clone();
    let browser_attempts = attempts.clone();
    let environment_attempts = attempts.clone();
    let cancellation = attempts.clone();
    let host = HostCapabilities {
        tooling: true,
        programs: root.programs.clone(),
        package_snapshot: root.package_snapshot.clone(),
        private_files: Some(directory.into()),
        http: Some(Arc::new(move |request| {
            if let Some(transport) = &live {
                let call = http_attempts.requests.fetch_add(1, Ordering::Relaxed);
                let result = if call < request_limit {
                    transport.fetch(request, &http_attempts.transport)
                } else {
                    Err("request limit")
                };
                let status = match &result {
                    Ok(response) => response.code.to_string(),
                    Err(reason) => reason.to_string(),
                };
                if let Ok(mut outcomes) = http_attempts.outcomes.lock() {
                    *outcomes.entry(status).or_default() += 1;
                }
                if let Ok(response) = result {
                    return response;
                }
            }
            if let Some(fixtures) = &fixtures {
                let key = replay::key(&phase, provider, request);
                if let Some(response) = fixtures.response(&key) {
                    http_attempts.matched.fetch_add(1, Ordering::Relaxed);
                    return response;
                }
                if let Ok(mut missing) = http_attempts.missing.lock() {
                    if missing.len() < 32 {
                        missing.insert(key);
                    }
                }
            }
            http_attempts.http.fetch_add(1, Ordering::Relaxed);
            HttpResp {
                media_prefix: None,
                redirect: None,
                code: 503,
                message: "Offline compatibility probe".into(),
                headers: Vec::new(),
                body: None,
            }
        })),
        browser: Some(Arc::new(move |request| browser(&browser_attempts, request))),
        environment: Some(Arc::new(move |request| {
            browser(&environment_attempts, request)
        })),
        cancelled: Some(Arc::new(move || {
            // A live extension may recover from a failed mirror. Preserve the
            // offline cutoff and enforce the per-phase budget in both modes.
            if connected {
                cancellation.requests.load(Ordering::Relaxed) > request_limit
                    || cancellation.browser_content.load(Ordering::Relaxed) > browser_limit
            } else {
                cancellation.http.load(Ordering::Relaxed) != 0
                    || cancellation.browser_content.load(Ordering::Relaxed) != 0
            }
        })),
        ..HostCapabilities::default()
    };
    let is_settings = operation == "preferences";
    let diagnostic_path = std::env::var_os("CLOUDSTREAM_PROBE_LOG");
    let mut request = json!({
        "operation": operation,
        "useBundledSDK": true,
        "probeGuestSegments": operation == "streams" && root.live.is_some() && !root.resolve_only,
        "pluginClass": plugin_class,
        "page": 1,
        "query": query, "provider":provider,
        "executionTimeoutMillis": if root.live.is_some() { 20000 } else { 3000 },
        "diagnostics": true, "traceDependencyLookups":true,
    });
    // The verified archive and SDK can be shared; execution state and callbacks are phase-local.
    if let Some(snapshot) = &root.package_snapshot {
        request["expectedFingerprint"] = json!(snapshot.fingerprint());
    }
    let outcome = cloudstream_adapter::operations::execute(package, &[], &request, &host);
    let mut result = json!({
        "phase": if is_settings { "settings" } else { operation },
        "http_attempts": attempts.http.load(Ordering::Relaxed),
        "browser_sessions": attempts.browser_session.load(Ordering::Relaxed),
        "browser_content_attempts": attempts.browser_content.load(Ordering::Relaxed),
    });
    if connected {
        result["request_limit"] = json!(request_limit);
        result["browser_content_limit"] = json!(browser_limit);
        if attempts.requests.load(Ordering::Relaxed) > request_limit {
            result["probe_cutoff"] = json!("request_limit");
        } else if attempts.browser_content.load(Ordering::Relaxed) > browser_limit {
            result["probe_cutoff"] = json!("browser_content_limit");
        }
        result["phase_elapsed_ms"] = json!(started.elapsed().as_millis());
        result["http_metrics"] = attempts
            .transport
            .summary(attempts.requests.load(Ordering::Relaxed));
        result["https"] = json!(*attempts.outcomes.lock().unwrap());
        result["browser_ops"] = json!(*attempts.browser_ops.lock().unwrap());
    }
    if root.replay.is_some() {
        result["replayed_responses"] = json!(attempts.matched.load(Ordering::Relaxed));
        if let Ok(missing) = attempts.missing.lock() {
            result["missing_request_hashes"] = json!(*missing);
        }
    }
    if result["http_attempts"].as_u64().unwrap_or(0) > 0
        || result["browser_content_attempts"].as_u64().unwrap_or(0) > 0
    {
        result["stopped_at_external_input"] = json!(true);
    }
    if !matches!(operation, "discover" | "preferences") {
        result["provider_index"] = json!(provider);
    }
    let mut output = Value::Null;
    match outcome {
        Ok(mut value) => {
            if let Some(lookups) = value.get_mut("lookups") {
                result["lookups"] = lookups.take();
            }
            if value["activationFailed"] == true {
                result["activation_failed"] = json!(true);
            }
            if value["value"]["partial"] == true {
                result["partial"] = json!(true);
            }
            let warnings: Vec<_> = value["diagnostics"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .filter(|s| {
                    s.starts_with("Guest compatibility failure: ")
                        || s.starts_with("Guest child failed: ")
                        || (value["value"]["partial"] == true
                            && s.starts_with("Execution failed: "))
                })
                .take(32)
                .map(|s| {
                    s.split("; recent methods:")
                        .next()
                        .unwrap_or(s)
                        .chars()
                        .take(1024)
                        .collect::<String>()
                })
                .collect();
            if !warnings.is_empty() {
                result["diagnostic_candidates"] = json!(warnings);
            }
            if let Some(path) = diagnostic_path {
                if let Ok(mut log) = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(path)
                {
                    let _ = writeln!(log, "{operation}: {}", value["diagnostics"]);
                }
            }
            if let Some(error) = value.get("error") {
                let diagnostic = value["diagnostics"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .find_map(|line| line.strip_prefix("Execution failed: "));
                let message = error.as_str().unwrap_or_default();
                result["error"] =
                    match diagnostic.filter(|_| message.starts_with("uncaught java exception")) {
                        Some(diagnostic) => json!(diagnostic
                            .split("; recent methods:")
                            .next()
                            .unwrap_or(diagnostic)),
                        None => json!(message.split("; recent methods:").next().unwrap_or(message)),
                    };
            } else if is_settings {
                let settings = &value["value"];
                result["status"] = json!(if settings["interface"].is_object()
                    || settings["settings"]
                        .as_array()
                        .is_some_and(|values| !values.is_empty())
                {
                    "opened"
                } else if result["stopped_at_external_input"] == true {
                    "external_input_required"
                } else if settings["requiresAndroidInterface"] == true {
                    "unsupported"
                } else {
                    "not_advertised"
                });
            } else {
                output = value["value"].take();
                let count = match operation {
                    "home" => output["shelves"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|s| s["items"].as_array())
                        .map(Vec::len)
                        .sum(),
                    "search" => output["items"].as_array().map_or(0, Vec::len),
                    "details" => usize::from(output.is_object()),
                    "streams" => output["links"].as_array().map_or(0, Vec::len),
                    _ => output.as_array().map_or(0, Vec::len),
                };
                result["output_count"] = json!(count);
            }
        }
        Err(message) => result["error"] = json!(message.chars().take(500).collect::<String>()),
    }
    if is_settings && result["status"].is_null() {
        result["status"] = json!(if result["stopped_at_external_input"] == true {
            "external_input_required"
        } else {
            "failed"
        });
    }
    (result, output)
}

pub(super) fn browser(attempts: &Attempts, request: &Value) -> Result<Value, String> {
    if let Some(op) = request["command"]["op"].as_str() {
        attempts.browser_ops.lock().unwrap().insert(op.to_owned());
    }
    match request["command"]["op"].as_str() {
        // Reading device metrics does not navigate a WebView. Use a deterministic
        // mdpi viewport, consistent with the headless settings host.
        Some("networkPaths") => Ok(json!({"active": -1, "available": []})),
        Some("displayMetrics") => Ok(json!({
            "widthPixels": 390, "heightPixels": 844, "densityDpi":160,
            "density":1.0, "scaledDensity":1.0, "xdpi":160.0, "ydpi":160.0
        })),
        Some("available") => Ok(json!({"available": true})),
        Some("create") => {
            let session = attempts.browser_session.fetch_add(1, Ordering::Relaxed);
            Ok(
                json!({"networkOnly":true, "session": format!("offline-{session}"), "userAgent": "Cloudstream compatibility probe"}),
            )
        }
        Some("defaultUserAgent") => Ok(json!({"value": "Cloudstream compatibility probe"})),
        // Configuration is not navigation. Let the guest finish wiring its
        // callbacks so linkage failures aren't mistaken for missing WebKit.
        Some(
            "settings" | "userAgent" | "javascript" | "interface" | "removeInterface"
            | "interception" | "destroy" | "stop",
        ) => Ok(json!({})),
        _ => {
            attempts.browser_content.fetch_add(1, Ordering::Relaxed);
            Err("Browser content is unavailable in the offline probe".into())
        }
    }
}
