//! Repository preflight using the production adapter. Outbound transport is opt-in.

mod live;
mod replay;
use dexvm::vm::native::http::HttpResp;
use extension_runtime_core::HostCapabilities;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

const MAX_PACKAGE_BYTES: u64 = 64 * 1024 * 1024;

pub fn run(args: &[String], live: Option<(&str, &str)>) -> Result<(), Box<dyn std::error::Error>> {
    let (args, preflight_only) = match args.split_last() {
        Some((last, args)) if last == "--preflight-only" => (args, true),
        _ => (args, false),
    };
    let (args, fixture) = match args {
        [_, _, _, flag, path] if flag == "--replay" && !preflight_only => (&args[..3], Some(path)),
        _ => (args, None),
    };
    let [path, plugin_class, fingerprint] = args else {
        return Err(
            "Usage: runtime-probe --compatibility-offline PACKAGE PLUGIN_DESCRIPTOR SHA256 [--replay FIXTURE.json]".into(),
        );
    };
    if live.is_some() && (fixture.is_some() || preflight_only) {
        return Err("live transport cannot be combined with replay or static scan".into());
    }
    crate::tool_sdk::install()?;
    let mut package = Vec::new();
    std::fs::File::open(path)?
        .take(MAX_PACKAGE_BYTES + 1)
        .read_to_end(&mut package)?;
    if package.len() as u64 > MAX_PACKAGE_BYTES {
        return Err("package exceeds size limit".into());
    }
    if dexvm::vm::execution::package_fingerprint(&package) != *fingerprint {
        return Err("package integrity mismatch".into());
    }

    let preflight = cloudstream_adapter::dependency_preflight::scan(&package)
        .unwrap_or_else(|error| json!({"error": error.chars().take(500).collect::<String>()}));
    if preflight_only {
        println!("{}", json!({"dependency_preflight": preflight}));
        return Ok(());
    }

    let mut storage = ProbeStorage::new()?;
    if let Some(path) = fixture {
        storage.1 = Some(Arc::new(replay::Replay::load(path, fingerprint)?));
    }
    if let Some((python, worker)) = live {
        storage.2 = Some(Arc::new(live::Transport::new(python, worker)));
    }
    let directory = storage.private_files();
    let (discovery, descriptors) = probe(
        &package,
        plugin_class,
        "discover",
        &directory,
        0,
        None,
        &storage,
    );
    let providers = descriptors
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let settings =
        if discovery.get("error").is_none() || discovery["error"] == "plugin registered no providers" {
            probe(
                &package,
                plugin_class,
                "preferences",
                &directory,
                0,
                None,
                &storage,
            )
            .0
        } else {
            json!({"status": "not_run"})
        };
    let mut phases = vec![discovery];
    let mut playback = Vec::new();
    let mut inventory = Vec::new();
    for (index, provider) in providers.iter().enumerate() {
        inventory.push(json!({"index":index, "name":provider["name"],
            "supports_home":provider["supportsHome"], "supports_search":provider["supportsSearch"]}));
    }
    // Packages run concurrently in the scanner. Keep each provider's files and samples isolated.
    for batch in inventory.chunks(2) {
        let checks = std::thread::scope(|scope| {
            let jobs: Vec<_> = batch
                .iter()
                .map(|provider| {
                    std::thread::Builder::new()
                        .stack_size(8 * 1024 * 1024)
                        .spawn_scoped(scope, || {
                            inspect_provider(&package, plugin_class, provider, &storage)
                        })
                })
                .collect::<Result<_, _>>()?;
            jobs.into_iter()
                .map(|job| {
                    job.join()
                        .map_err(|_| std::io::Error::other("provider probe failed"))?
                })
                .collect::<std::io::Result<Vec<_>>>()
        })?;
        for (catalog, extraction) in checks {
            phases.extend(catalog);
            playback.extend(extraction);
        }
    }
    println!(
        "{}",
        json!({"dependency_preflight": preflight, "phases": phases, "settings": settings,
                          "transport": if live.is_some() {"headless_https"} else if fixture.is_some() {"fixture_replay"} else {"offline"}, "providers":inventory, "playback_probes":playback})
    );
    Ok(())
}

fn text(value: &Value) -> Option<&str> {
    value
        .as_str()
        .filter(|s| !s.trim().is_empty() && s.len() <= 65536)
}

fn card(value: &Value) -> Option<&Value> {
    let shelves = value["shelves"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|s| &s["items"]);
    std::iter::once(&value["items"])
        .chain(shelves)
        .filter_map(Value::as_array)
        .flatten()
        .find(|item| text(&item["url"]).is_some())
}

fn episodes(details: &Value) -> impl Iterator<Item = &Value> {
    let episodes = &details["episodes"];
    let variants = episodes
        .as_object()
        .into_iter()
        .flat_map(|map| map.values());
    std::iter::once(episodes)
        .chain(variants)
        .filter_map(Value::as_array)
        .flatten()
}

fn first_episode(details: &Value) -> Option<&Value> {
    let mut valid = episodes(details).filter(|episode| text(&episode["data"]).is_some());
    let first = valid.next()?;
    std::iter::once(first)
        .chain(valid)
        .find(|ep| ep["season"].as_i64().unwrap_or(1) == 1 && ep["episode"].as_i64() == Some(1))
        .or(Some(first))
}

fn payload(details: &Value) -> Option<(&str, &'static str)> {
    if details["episodes"].is_null() {
        return text(&details["dataUrl"]).map(|data| (data, "standalone"));
    }
    text(&first_episode(details)?["data"]).map(|data| (data, "episode"))
}

fn inspect_provider(
    package: &[u8],
    class: &str,
    provider: &Value,
    root: &ProbeStorage,
) -> std::io::Result<([Value; 2], [Value; 2])> {
    let index = provider["index"].as_u64().unwrap_or_default() as usize;
    let location = root.0.join(format!("provider-{index}"));
    std::fs::create_dir(&location)?;
    let directory = location.join("files").to_string_lossy().into_owned();
    let run = |operation: &str, query: Option<&str>| {
        let unsupported = match operation {
            "home" => provider["supports_home"] == false,
            "search" => provider["supports_search"] == false,
            _ => false,
        };
        if unsupported {
            return (
                json!({"phase":operation,"provider_index":index,"status":"unsupported",
                "http_attempts":0,"browser_content_attempts":0}),
                Value::Null,
            );
        }
        if root.2.is_some() && operation != "home" && query.is_none() {
            return (
                json!({"phase":operation,"provider_index":index,"status":"blocked_missing_input",
                "http_attempts":0,"browser_content_attempts":0}),
                Value::Null,
            );
        }
        probe(package, class, operation, &directory, index, query, root)
    };
    let (home, shelves) = run("home", None);
    let first = card(&shelves);
    let title = first.and_then(|item| text(&item["name"]));
    let live = root.2.is_some();
    let fallback = |value| if live { None } else { Some(value) };
    let seed = if live {
        std::env::var("CLOUDSTREAM_SCREEN_QUERIES")
            .ok()
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
    } else {
        None
    };
    let known = seed
        .as_ref()
        .and_then(|queries| text(&queries[provider["name"].as_str()?]));
    let query = known.or(title);
    let (mut search, items) = run(
        "search",
        query.or(fallback("Cloudstream compatibility probe")),
    );
    search["query_source"] = json!(if known.is_some() {
        "provided"
    } else if title.is_some() {
        "home"
    } else if live {
        "none"
    } else {
        "placeholder"
    });
    // Prefer the actual Home card over an unrelated first result from a fuzzy search.
    let matched = query.and_then(|name| {
        items["items"].as_array()?.iter().find(|item| {
            text(&item["url"]).is_some()
                && text(&item["name"]).is_some_and(|s| s.eq_ignore_ascii_case(name))
        })
    });
    let selected = if live {
        matched.or_else(|| first.filter(|_| known.is_none() || title == known))
    } else {
        card(&items).or(first)
    };
    let url = selected.and_then(|item| text(&item["url"]));
    const FALLBACK: &str = "https://example.invalid/offline-probe";
    let missing = if live { "none" } else { "placeholder" };
    let (mut details, response) = run("details", url.or(fallback(FALLBACK)));
    details["input"] = json!(if url.is_some() { "catalog" } else { missing });
    if live {
        search["title_matched"] = json!(matched.is_some());
        details["episodes"] = json!(episodes(&response).count());
        details["has_standalone_data"] = json!(text(&response["dataUrl"]).is_some());
        details["title"] = json!(selected
            .and_then(|card| text(&card["name"]))
            .map(|t| t.chars().take(200).collect::<String>()));
    }
    let data = payload(&response);
    if live {
        if let Some(ep) = first_episode(&response) {
            details["season"] = json!(ep["season"].as_i64());
            details["episode"] = json!(ep["episode"].as_i64());
        }
    }
    let (mut streams, links) = run("streams", data.map(|p| p.0).or(fallback(FALLBACK)));
    streams["input"] = json!(if url.is_some() {
        data.map(|p| p.1).unwrap_or(missing)
    } else {
        missing
    });
    if let (Some(transport), Some(sources)) = (&root.2, links["links"].as_array()) {
        // Keep source order even when later responses arrive first.
        let results = std::thread::scope(|scope| {
            let jobs: Vec<_> = sources
                .iter()
                .take(2)
                .map(|link| scope.spawn(move || transport.sample(link)))
                .collect();
            jobs.into_iter()
                .map(|job| job.join().unwrap_or_else(|_| json!("probe error")))
                .collect::<Vec<_>>()
        });
        if let Some(first) = results.first() {
            streams["first_source_prefix"] = first.clone();
            streams["source_prefixes"] = json!(results);
        }
    }
    Ok(([home, search], [details, streams]))
}

pub(super) struct ProbeStorage(
    std::path::PathBuf,
    Option<Arc<replay::Replay>>,
    Option<Arc<live::Transport>>,
);

impl ProbeStorage {
    pub(super) fn new() -> std::io::Result<Self> {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |time| time.as_nanos());
        let path =
            std::env::temp_dir().join(format!("cloudstream-probe-{}-{nonce}", std::process::id()));
        std::fs::create_dir(&path)?;
        Ok(Self(path, None, None))
    }

    pub(super) fn private_files(&self) -> String {
        self.0.join("files").to_string_lossy().into_owned()
    }
}

impl Drop for ProbeStorage {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[derive(Default)]
struct Attempts {
    http: AtomicUsize,
    requests: AtomicUsize,
    outcomes: std::sync::Mutex<std::collections::BTreeMap<String, usize>>,
    matched: AtomicUsize,
    missing: std::sync::Mutex<BTreeSet<String>>,
    browser_ops: std::sync::Mutex<BTreeSet<String>>,
    browser_session: AtomicUsize,
    browser_content: AtomicUsize,
}

fn probe(
    package: &[u8],
    plugin_class: &str,
    operation: &str,
    directory: &str,
    provider: usize,
    query: Option<&str>,
    root: &ProbeStorage,
) -> (Value, Value) {
    let fixtures = root.1.clone();
    let live = root.2.clone();
    let connected = live.is_some();
    let phase = operation.to_owned();
    let attempts = Arc::new(Attempts::default());
    // Only the opt-in live stream probe may expand the mirror fan-out budget.
    let request_limit = if operation == "streams" && live.is_some() {
        std::env::var("CLOUDSTREAM_PROBE_STREAM_REQUESTS")
            .ok().and_then(|v| v.parse().ok()).unwrap_or(32).clamp(1, 128)
    } else { 32 };
    let browser_limit = if operation == "streams" && live.is_some() {
        std::env::var("CLOUDSTREAM_PROBE_STREAM_BROWSER_EVENTS")
            .ok().and_then(|v| v.parse().ok()).unwrap_or(8).clamp(1, 32)
    } else { 8 };
    let http_attempts = attempts.clone();
    let browser_attempts = attempts.clone();
    let environment_attempts = attempts.clone();
    let cancellation = attempts.clone();
    let host = HostCapabilities {
        tooling: true,
        private_files: Some(directory.into()),
        http: Some(Arc::new(move |request| {
            if let Some(transport) = &live {
                let call = http_attempts.requests.fetch_add(1, Ordering::Relaxed);
                let result = if call < request_limit {
                    transport.fetch(request)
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
        environment: Some(Arc::new(move |request| browser(&environment_attempts, request))),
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
    let request = json!({
        "operation": operation,
        "probeGuestSegments": operation == "streams" && root.2.is_some(),
        "pluginClass": plugin_class,
        "page": 1,
        "query": query, "provider":provider,
        "executionTimeoutMillis": if root.2.is_some() { 20000 } else { 3000 },
        "diagnostics": true, "traceDependencyLookups":true,
    });
    let outcome = cloudstream_adapter::operations::execute(
        package,
        cloudstream_adapter::operations::sdk_libraries().expect("preflight verified SDK availability"),
        &request,
        &host,
    );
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
        result["https"] = json!(*attempts.outcomes.lock().unwrap());
        result["browser_ops"] = json!(*attempts.browser_ops.lock().unwrap());
    }
    if root.1.is_some() {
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

fn browser(attempts: &Attempts, request: &Value) -> Result<Value, String> {
    if let Some(op) = request["command"]["op"].as_str() {
        attempts.browser_ops.lock().unwrap().insert(op.to_owned());
    }
    match request["command"]["op"].as_str() {
        // Reading device metrics does not navigate a WebView. Use a deterministic
        // mdpi viewport, consistent with the headless settings host.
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
        Some("settings" | "userAgent" | "javascript" | "interface" | "removeInterface"
            | "interception" | "destroy" | "stop") => Ok(json!({})),
        _ => {
            attempts.browser_content.fetch_add(1, Ordering::Relaxed);
            Err("Browser content is unavailable in the offline probe".into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metrics_do_not_consume_the_browser_content_budget() {
        let attempts = Attempts::default();
        let metrics = browser(&attempts, &json!({"command":{"op":"displayMetrics"}})).unwrap();
        assert_eq!(metrics["densityDpi"], 160);
        assert!(metrics["widthPixels"].as_i64().unwrap() > 0);
        assert_eq!(attempts.browser_content.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn offline_browser_allows_setup_but_never_executes_page_code() {
        let attempts = Attempts::default();
        for op in ["javascript", "interface", "interception", "removeInterface"] {
            browser(&attempts, &json!({"command":{"op":op}})).unwrap();
        }
        assert_eq!(attempts.browser_content.load(Ordering::Relaxed), 0);
        for op in ["load", "evaluate", "cookies"] {
            assert!(browser(&attempts, &json!({"command":{"op":op}})).is_err());
        }
        assert_eq!(attempts.browser_content.load(Ordering::Relaxed), 3);
    }

    #[test]
    fn playback_uses_the_first_episode_even_when_newer_seasons_come_first() {
        let data = json!({"episodes":[{"season":3,"episode":5,"data":"recent"},
            {"season":1,"episode":1,"data":"pilot"}]});
        assert_eq!(payload(&data), Some(("pilot", "episode")));
    }

    #[test]
    fn catalog_and_payload_use_opaque_provider_values() {
        let home = json!({"shelves":[{"items":[]},{"items":[{},{"url":"opaque-id"}]}]});
        assert_eq!(card(&home).unwrap()["url"], "opaque-id");
        let series =
            json!({"episodes":{"Dubbed":[],"Subbed":[{"data":"episode-1"}]}, "dataUrl":"wrong"});
        assert_eq!(payload(&series), Some(("episode-1", "episode")));
        assert_eq!(payload(&json!({"episodes":[], "dataUrl":"wrong"})), None);
        assert_eq!(
            payload(&json!({"dataUrl":"movie"})),
            Some(("movie", "standalone"))
        );
    }

    #[test]
    fn independent_providers_use_isolated_paths_and_never_report_the_placeholder_as_a_sample() {
        let storage = ProbeStorage::new().unwrap();
        crate::tool_sdk::install().unwrap();
        let package = include_bytes!("../../Tests/Fixtures/concurrent-lookup.cs3");
        std::thread::scope(|scope| {
            for index in 0..2 {
                let storage = &storage;
                scope.spawn(move || {
                    let descriptor =
                        json!({"index":index, "supports_home":false, "supports_search":false});
                    let (catalog, extraction) = inspect_provider(
                        package,
                        "Lapp/cloudstream/ConcurrentLookupFixture;",
                        &descriptor,
                        storage,
                    )
                    .unwrap();
                    assert!(catalog.iter().all(|phase| phase["status"] == "unsupported"));
                    assert!(extraction
                        .iter()
                        .all(|phase| phase["input"] == "placeholder"
                            && phase["provider_index"] == index));
                    if index == 0 {
                        assert!(extraction.iter().any(|phase| phase["lookups"]["symbols"]
                            .as_array()
                            .is_some_and(|s| !s.is_empty())));
                    }
                });
            }
        });
    }

    #[test]
    fn offline_browser_never_returns_page_content() {
        let attempts = Attempts::default();
        assert!(
            browser(&attempts, &json!({"command":{"op":"create"}})).unwrap()["session"].is_string()
        );
        assert!(browser(&attempts, &json!({"command":{"op":"load"}})).is_err());
        assert_eq!(attempts.browser_content.load(Ordering::Relaxed), 1);
    }
}
