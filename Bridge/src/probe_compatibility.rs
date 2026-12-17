//! Repository preflight using the production adapter. Outbound transport is opt-in.

mod live;
mod replay;
use cloudstream_runtime::host::MAX_PACKAGE_BYTES;
use dexvm::vm::native::http::HttpResp;
use extension_runtime_core::HostCapabilities;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

pub fn run(
    args: &[String],
    live: Option<(&str, &str)>,
    observations_only: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let (args, resolve_only) = match args.split_last() {
        Some((last, args)) if last == "--resolve-only" => (args, true),
        _ => (args, false),
    };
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
    if observations_only && (live.is_some() || fixture.is_some() || preflight_only || resolve_only)
    {
        return Err("public observations require a fresh offline probe".into());
    }
    let targets: Option<serde_json::Map<String, Value>> = if resolve_only {
        if live.is_some() == fixture.is_some() || preflight_only {
            return Err("resolution requires exactly one transport or replay fixture".into());
        }
        if live.is_some()
            && !std::env::var("CLOUDSTREAM_SCREEN_ALLOWED_HOSTS")
                .ok()
                .and_then(|value| serde_json::from_str::<Vec<String>>(&value).ok())
                .is_some_and(|hosts| !hosts.is_empty())
        {
            return Err("resolution requires an explicit HTTPS host allowlist".into());
        }
        let targets: serde_json::Map<String, Value> =
            serde_json::from_str(&std::env::var("CLOUDSTREAM_SCREEN_QUERIES")?)?;
        if targets.is_empty()
            || targets.iter().any(|(name, sample)| {
                name.trim().is_empty()
                    || (!sample.is_null()
                        && text(sample).is_none()
                        && target_episode(sample).is_none())
            })
        {
            return Err("resolution requires explicit provider samples".into());
        }
        Some(targets)
    } else {
        None
    };
    crate::tool_sdk::install()?;
    let mut package = Vec::new();
    std::fs::File::open(path)?
        .take(MAX_PACKAGE_BYTES as u64 + 1)
        .read_to_end(&mut package)?;
    if package.len() > MAX_PACKAGE_BYTES {
        return Err("package exceeds size limit".into());
    }
    let snapshot = dexvm::PackageSnapshot::new(package)
        .verified(fingerprint)
        .ok_or("package integrity mismatch")?;
    let package = snapshot.as_ref();
    // The dependency audit is a separate pass; source resolution only uses observed operations.
    let preflight = (!resolve_only).then(|| {
        if observations_only {
            // The public gate uses actual VM observations, not static candidates.
            return json!({});
        }
        cloudstream_adapter::dependency_preflight::scan(package)
            .unwrap_or_else(|error| json!({"error": error.chars().take(500).collect::<String>()}))
    });
    if preflight_only {
        println!("{}", json!({"dependency_preflight": preflight}));
        return Ok(());
    }

    let mut storage = ProbeStorage::new()?;
    storage.package_snapshot = Some(snapshot.clone());
    storage.resolve_only = resolve_only;
    if let Some(path) = fixture {
        storage.replay = Some(Arc::new(replay::Replay::load(path, fingerprint)?));
    }
    if let Some((python, worker)) = live {
        storage.live = Some(Arc::new(live::Transport::new(python, worker)));
    }
    let directory = storage.private_files();
    let (discovery, descriptors) = probe(
        package,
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
    let settings = if !resolve_only
        && (discovery.get("error").is_none()
            || discovery["error"] == "plugin registered no providers")
    {
        probe(
            package,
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
    let targets_valid = targets.as_ref().is_none_or(|targets| {
        targets.keys().all(|name| {
            inventory
                .iter()
                .filter(|row| row["name"].as_str() == Some(name.as_str()))
                .count()
                == 1
        })
    });
    let empty_targets = serde_json::Map::new();
    let targets = if targets_valid {
        targets.as_ref()
    } else {
        Some(&empty_targets)
    };
    // Packages run concurrently in the scanner. Keep each provider's files and samples isolated.
    for (catalog, extraction) in inspect_providers(inventory.len(), |index| {
        inspect_provider(package, plugin_class, &inventory[index], &storage, targets)
    })? {
        phases.extend(catalog);
        playback.extend(extraction);
    }
    let mut report = json!({"dependency_preflight": preflight, "phases": phases, "settings": settings,
        "transport": if live.is_some() {"headless_https"} else if fixture.is_some() {"fixture_replay"} else {"offline"},
        "providers":inventory, "playback_probes":playback});
    if resolve_only {
        report
            .as_object_mut()
            .unwrap()
            .remove("dependency_preflight");
        report["resolve_only"] = json!(true);
        report["targets_valid"] = json!(targets_valid);
    }
    println!("{report}");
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

pub(super) fn episodes(details: &Value) -> impl Iterator<Item = &Value> {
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

pub(super) fn first_episode<'a>(
    mut candidates: impl Iterator<Item = &'a Value>,
    default_season: Option<i64>,
) -> Option<&'a Value> {
    let first = candidates.next()?;
    std::iter::once(first)
        .chain(candidates)
        .find(|ep| {
            ep["season"].as_i64().or(default_season) == Some(1) && ep["episode"].as_i64() == Some(1)
        })
        .or(Some(first))
}

struct TargetEpisode<'a> {
    season: i64,
    number: i64,
    variant: Option<&'a str>,
}

fn episode_variant(value: &Value) -> Option<&str> {
    value.as_str().filter(|v| matches!(*v, "Subbed" | "Dubbed"))
}

fn target_episode(sample: &Value) -> Option<TargetEpisode<'_>> {
    if sample.as_object()?.len() != 2 || text(&sample["targetTitle"]).is_none() {
        return None;
    }
    let episode = &sample["targetEpisode"];
    if episode
        .as_object()?
        .keys()
        .any(|k| !matches!(k.as_str(), "season" | "number" | "variant"))
    {
        return None;
    }
    let season = episode["season"].as_i64().filter(|n| *n >= 0)?;
    let number = episode["number"].as_i64().filter(|n| *n >= 0)?;
    let variant = match &episode["variant"] {
        Value::Null => None,
        value => Some(episode_variant(value)?),
    };
    Some(TargetEpisode {
        season,
        number,
        variant,
    })
}

fn payload<'a>(
    details: &'a Value,
    target: Option<&TargetEpisode<'_>>,
) -> Option<(&'a str, Option<&'a Value>)> {
    if details["episodes"].is_null() {
        return if target.is_some() {
            None
        } else {
            Some((text(&details["dataUrl"])?, None))
        };
    }
    let candidates = episodes(details).filter(|episode| text(&episode["data"]).is_some());
    let episode = if let Some(target) = target {
        let mut matches = candidates.filter(|ep| {
            let season = ep["season"]
                .as_i64()
                .or_else(|| ep["season"].is_null().then_some(1));
            season == Some(target.season)
                && ep["episode"].as_i64() == Some(target.number)
                && target
                    .variant
                    .is_none_or(|v| episode_variant(&ep["variant"]) == Some(v))
        });
        let first = matches.next()?;
        matches.next().is_none().then_some(first)?
    } else {
        first_episode(candidates, Some(1))?
    };
    Some((text(&episode["data"])?, Some(episode)))
}

fn sample_indices(sources: &[Value], allowlist: Option<&[String]>) -> Vec<usize> {
    let Some(allowlist) = allowlist else {
        return (0..sources.len().min(2)).collect();
    };
    let mut eligible = sources.iter().enumerate().filter_map(|(index, source)| {
        let url = source["url"].as_str()?;
        let authority = url
            .strip_prefix("https://")?
            .split(['/', '?', '#'])
            .next()?;
        let host = match authority.split_once(':') {
            Some((host, port)) if port == "443" => host,
            Some(_) => return None,
            None => authority,
        };
        (url.len() <= 16_384
            && !url.bytes().any(|b| b <= b' ' || b == 127 || b == b'\\')
            && host.contains('.')
            && host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
            && allowlist
                .iter()
                .any(|allowed| host.eq_ignore_ascii_case(allowed)))
        .then_some((index, host))
    });
    let Some((first, host)) = eligible.next() else {
        return Vec::new();
    };
    let mut fallback = None;
    let alternate = eligible.find_map(|(index, next_host)| {
        fallback.get_or_insert(index);
        (!host.eq_ignore_ascii_case(next_host)).then_some(index)
    });
    // Diversify the two probes; the transport still validates each request and redirect.
    std::iter::once(first)
        .chain(alternate.or(fallback))
        .collect()
}

fn inspect_providers<T: Send>(
    count: usize,
    inspect: impl Fn(usize) -> std::io::Result<T> + Sync,
) -> std::io::Result<Vec<T>> {
    let next = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        let mut jobs = Vec::new();
        for _ in 0..count.min(2) {
            jobs.push(
                std::thread::Builder::new()
                    .stack_size(8 * 1024 * 1024)
                    .spawn_scoped(scope, || {
                        let mut done = Vec::new();
                        loop {
                            let index = next.fetch_add(1, Ordering::Relaxed);
                            if index >= count {
                                break;
                            }
                            let result = inspect(index);
                            if result.is_err() {
                                next.store(count, Ordering::Relaxed);
                            }
                            done.push((index, result));
                        }
                        done
                    })
                    .inspect_err(|_| next.store(count, Ordering::Relaxed))?,
            );
        }
        // Completion order is independent of the public inventory/report order.
        let mut results: Vec<_> = (0..count).map(|_| None).collect();
        for job in jobs {
            for (index, result) in job
                .join()
                .map_err(|_| std::io::Error::other("provider probe failed"))?
            {
                results[index] = Some(result);
            }
        }
        results.into_iter().flatten().collect()
    })
}

fn inspect_provider(
    package: &[u8],
    class: &str,
    provider: &Value,
    root: &ProbeStorage,
    targets: Option<&serde_json::Map<String, Value>>,
) -> std::io::Result<([Value; 2], [Value; 2])> {
    let index = provider["index"].as_u64().unwrap_or_default() as usize;
    let skip = |phase| {
        json!({"phase":phase,"provider_index":index,"status":"not_requested",
            "http_attempts":0,"browser_content_attempts":0})
    };
    let target = targets.and_then(|rows| rows.get(provider["name"].as_str()?));
    if targets.is_some() && target.is_none() {
        return Ok((
            [skip("home"), skip("search")],
            [skip("details"), skip("streams")],
        ));
    }
    let resolve_only = targets.is_some();
    let from_home = target.is_some_and(Value::is_null);
    let location = root.path.join(format!("provider-{index}"));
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
        if (root.live.is_some() || resolve_only) && operation != "home" && query.is_none() {
            return (
                json!({"phase":operation,"provider_index":index,"status":"blocked_missing_input",
                "http_attempts":0,"browser_content_attempts":0}),
                Value::Null,
            );
        }
        probe(package, class, operation, &directory, index, query, root)
    };
    let (home, shelves) = if !resolve_only || from_home {
        run("home", None)
    } else {
        (skip("home"), Value::Null)
    };
    let first = card(&shelves);
    let title = first.and_then(|item| text(&item["name"]));
    let live = root.live.is_some() || resolve_only;
    let fallback = |value| if live { None } else { Some(value) };
    let seed = if live && !resolve_only {
        std::env::var("CLOUDSTREAM_SCREEN_QUERIES")
            .ok()
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
    } else {
        None
    };
    let exact_episode = target.and_then(target_episode);
    let known = target
        .and_then(|v| text(v).or_else(|| text(&v["targetTitle"])))
        .or_else(|| {
            seed.as_ref()
                .and_then(|queries| text(&queries[provider["name"].as_str()?]))
        });
    let query = known.or(title);
    let (mut search, items) = if from_home {
        (skip("search"), Value::Null)
    } else {
        run(
            "search",
            query.or(fallback("Cloudstream compatibility probe")),
        )
    };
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
        let mut matches = items["items"].as_array()?.iter().filter(|item| {
            text(&item["url"]).is_some()
                && text(&item["name"]).is_some_and(|s| s.eq_ignore_ascii_case(name))
        });
        let first = matches.next()?;
        (!resolve_only || matches.all(|item| item["url"] == first["url"])).then_some(first)
    });
    let selected = if resolve_only {
        if from_home {
            first
        } else {
            matched
        }
    } else if live {
        matched.or_else(|| first.filter(|_| known.is_none() || title == known))
    } else {
        card(&items).or(first)
    };
    let url = selected.and_then(|item| text(&item["url"]));
    const FALLBACK: &str = "https://example.invalid/offline-probe";
    let missing = if live { "none" } else { "placeholder" };
    let (mut details, response) = run("details", url.or(fallback(FALLBACK)));
    details["input"] = json!(if url.is_some() { "catalog" } else { missing });
    let detail_title = text(&response["name"]).map(str::trim);
    if live {
        search["title_matched"] = json!(matched.is_some());
        details["episodes"] = json!(episodes(&response).count());
        details["has_standalone_data"] = json!(text(&response["dataUrl"]).is_some());
        let observed_title = if exact_episode.is_some() {
            detail_title
        } else {
            selected.and_then(|card| text(&card["name"]))
        };
        details["title"] = json!(observed_title.map(|t| t.chars().take(200).collect::<String>()));
    }
    let title_matches = exact_episode.is_none()
        || detail_title
            .zip(known)
            .is_some_and(|(actual, wanted)| actual.eq_ignore_ascii_case(wanted.trim()));
    let data = title_matches
        .then(|| payload(&response, exact_episode.as_ref()))
        .flatten();
    if exact_episode.is_some() && response.is_object() && data.is_none() {
        details["status"] = json!(if title_matches {
            "episode_not_found"
        } else {
            "title_unmatched"
        });
    }
    if let (true, Some((_, Some(ep)))) = (live, data) {
        details["season"] = json!(ep["season"].as_i64());
        details["episode"] = json!(ep["episode"].as_i64());
        if exact_episode.is_some() {
            details["season"] = json!(ep["season"].as_i64().unwrap_or(1));
            details["variant"] = json!(episode_variant(&ep["variant"]));
        }
    }
    let (mut streams, links) = run("streams", data.map(|p| p.0).or(fallback(FALLBACK)));
    streams["input"] = json!(match (url, data) {
        (Some(_), Some((_, Some(_)))) => "episode",
        (Some(_), Some((_, None))) => "standalone",
        _ => missing,
    });
    if let (false, Some(transport), Some(sources)) =
        (resolve_only, &root.live, links["links"].as_array())
    {
        // A malformed explicit scope is not equivalent to an unscoped run.
        let allowlist = std::env::var_os("CLOUDSTREAM_SCREEN_ALLOWED_HOSTS").map(|raw| {
            raw.to_str()
                .and_then(|json| serde_json::from_str::<Vec<String>>(json).ok())
                .unwrap_or_default()
        });
        let indices = sample_indices(sources, allowlist.as_deref());
        let started = std::time::Instant::now();
        // Keep sampled indices in source order even when responses arrive out of order.
        let results = std::thread::scope(|scope| {
            let jobs: Vec<_> = indices
                .iter()
                .map(|&index| scope.spawn(move || transport.sample(&sources[index])))
                .collect();
            jobs.into_iter()
                .map(|job| job.join().unwrap_or_else(|_| json!("probe error")))
                .collect::<Vec<_>>()
        });
        streams["prefix_elapsed_ms"] = json!(started.elapsed().as_millis());
        streams["prefix_candidates"] = json!(results.len());
        if !results.is_empty() {
            if indices.first() == Some(&0) {
                streams["first_source_prefix"] = results[0].clone();
            }
            if allowlist.is_some() {
                streams["source_prefix_indices"] = json!(indices);
            }
            streams["source_prefixes"] = json!(results);
        }
    }
    Ok(([home, search], [details, streams]))
}

pub(super) struct ProbeStorage {
    path: std::path::PathBuf,
    replay: Option<Arc<replay::Replay>>,
    live: Option<Arc<live::Transport>>,
    resolve_only: bool,
    programs: Arc<extension_runtime_core::ProgramCache>,
    package_snapshot: Option<dexvm::PackageSnapshot>,
}

impl ProbeStorage {
    pub(super) fn new() -> std::io::Result<Self> {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |time| time.as_nanos());
        let path =
            std::env::temp_dir().join(format!("cloudstream-probe-{}-{nonce}", std::process::id()));
        std::fs::create_dir(&path)?;
        Ok(Self {
            path,
            replay: None,
            live: None,
            resolve_only: false,
            programs: Arc::default(),
            package_snapshot: None,
        })
    }

    pub(super) fn private_files(&self) -> String {
        self.path.join("files").to_string_lossy().into_owned()
    }
}

impl Drop for ProbeStorage {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

#[derive(Default)]
struct Attempts {
    http: AtomicUsize,
    requests: AtomicUsize,
    transport: live::TransportMetrics,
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

fn browser(attempts: &Attempts, request: &Value) -> Result<Value, String> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_observations_reject_other_probe_modes() {
        let positional = ["unused.cs3", "Lfixture/Plugin;", "unused digest"];
        for flags in [
            &["--preflight-only"][..],
            &["--resolve-only"],
            &["--replay", "unused.json"],
        ] {
            let args = positional
                .iter()
                .chain(flags)
                .map(ToString::to_string)
                .collect::<Vec<_>>();
            assert_eq!(
                run(&args, None, true).unwrap_err().to_string(),
                "public observations require a fresh offline probe",
            );
        }
        let args = positional.map(str::to_owned);
        assert_eq!(
            run(&args, Some(("unused", "unused")), true)
                .unwrap_err()
                .to_string(),
            "public observations require a fresh offline probe",
        );
    }

    #[test]
    fn scoped_prefix_samples_choose_another_host_without_increasing_the_budget() {
        let sources = json!([
            {"url":"https://mirror-a.example/unavailable-1.m3u8"},
            {"url":"https://MIRROR-A.example:443/unavailable-2.m3u8"},
            {"url":"https://mirror-b.example/readable.m3u8"},
            {"url":"https://mirror-c.example/unsampled.m3u8"}
        ]);
        let sources = sources.as_array().unwrap();
        let prefixes = ["HTTP 404", "HTTP 503", "ISO BMFF", "ISO BMFF"];
        let allowed = [
            "mirror-a.example".into(),
            "mirror-b.example".into(),
            "mirror-c.example".into(),
        ];
        let selected = sample_indices(sources, Some(&allowed));
        assert_eq!(selected, [0, 2]);
        assert_eq!(
            selected
                .into_iter()
                .map(|i| prefixes[i])
                .collect::<Vec<_>>(),
            ["HTTP 404", "ISO BMFF"]
        );
        assert_eq!(sample_indices(sources, None), [0, 1]);
        assert_eq!(sample_indices(sources, Some(&allowed[..1])), [0, 1]);
    }

    #[test]
    fn scoped_prefix_samples_skip_ineligible_routes_without_reindexing() {
        let sources = json!([
            {"url":"https://external.example/a.m3u8"},
            {"url":"http://approved.example/b.m3u8"},
            {"url":"https://sub.approved.example/c.m3u8"},
            {"url":"https://id@approved.example/d.m3u8"},
            {"url":"https://approved.example:8443/e.m3u8"},
            {"url":"https://approved.example/good.m3u8"},
            {"url":"https://other.example/good.m3u8"}
        ]);
        let sources = sources.as_array().unwrap();
        let allowed = ["approved.example".into(), "other.example".into()];
        assert_eq!(sample_indices(sources, Some(&allowed)), [5, 6]);
        assert!(sample_indices(sources, Some(&[])).is_empty());
    }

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
        assert_eq!(
            payload(&data, None),
            Some(("pilot", Some(&data["episodes"][1])))
        );
        assert_eq!(
            first_episode(episodes(&data), None),
            Some(&data["episodes"][1])
        );
    }

    #[test]
    fn live_scan_skips_invalid_payloads_and_treats_missing_season_as_one() {
        let data = json!({"episodes":[{"season":3,"episode":5,"data":"recent"},
            {"season":1,"episode":1,"data":" "}, {"episode":1,"data":"pilot"}]});
        assert_eq!(
            payload(&data, None),
            Some(("pilot", Some(&data["episodes"][2])))
        );
        assert_eq!(
            first_episode(episodes(&data), None),
            Some(&data["episodes"][1])
        );
    }

    #[test]
    fn exact_episode_targets_reject_fallbacks_and_ambiguous_variants() {
        let details = json!({"episodes":[
            {"episode":15,"data":"first-visible"},
            {"season":2,"episode":1,"data":"wrong-season"},
            {"displayNumber":1,"data":"display-only"},
            {"season":1,"episode":1,"data":" "},
            {"season":1,"episode":1,"variant":"Subbed","data":"exact"},
            {"season":1,"episode":1,"variant":"Dubbed","data":"ambiguous"}
        ]});
        let select = |coordinates| {
            let sample = json!({"targetTitle":"Series", "targetEpisode": coordinates});
            let target = target_episode(&sample).unwrap();
            payload(&details, Some(&target)).map(|(data, _)| data)
        };
        assert_eq!(
            select(json!({"season":1,"number":1,"variant":"Subbed"})),
            Some("exact")
        );
        assert_eq!(
            select(json!({"season":1,"number":15})),
            Some("first-visible")
        );
        assert_eq!(select(json!({"season":1,"number":1})), None);
        assert_eq!(select(json!({"season":1,"number":2})), None);
        let sample = json!({"targetTitle":"Series", "targetEpisode":{"season":1,"number":1}});
        let target = target_episode(&sample).unwrap();
        assert_eq!(payload(&json!({"dataUrl":"fallback"}), Some(&target)), None);
        assert_eq!(
            payload(
                &json!({"episodes":[{"episode":15,"data":"fallback"}]}),
                Some(&target)
            ),
            None
        );
    }

    #[test]
    fn catalog_and_payload_use_opaque_provider_values() {
        let home = json!({"shelves":[{"items":[]},{"items":[{},{"url":"opaque-id"}]}]});
        assert_eq!(card(&home).unwrap()["url"], "opaque-id");
        let series =
            json!({"episodes":{"Dubbed":[],"Subbed":[{"data":"episode-1"}]}, "dataUrl":"wrong"});
        assert_eq!(episodes(&series).count(), 1);
        assert_eq!(
            payload(&series, None),
            Some(("episode-1", Some(&series["episodes"]["Subbed"][0])))
        );
        assert_eq!(
            payload(&json!({"episodes":[], "dataUrl":"wrong"}), None),
            None
        );
        assert_eq!(
            payload(&json!({"dataUrl":"movie"}), None),
            Some(("movie", None))
        );
    }

    #[test]
    fn ready_provider_starts_before_slow_sibling_finishes_without_reordering_the_report() {
        use std::{
            sync::{Condvar, Mutex},
            time::Duration,
        };
        let stage = Mutex::new(0);
        let wake = Condvar::new();
        let active = AtomicUsize::new(0);
        let peak = AtomicUsize::new(0);
        let order = inspect_providers(4, |i| {
            peak.fetch_max(active.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
            let mut s = stage.lock().unwrap();
            if i == 0 {
                *s = 1;
                wake.notify_all();
                s = wake
                    .wait_timeout_while(s, Duration::from_secs(3), |s| *s < 2)
                    .unwrap()
                    .0;
                if *s < 2 {
                    return Err(std::io::Error::other(
                        "third provider never got the free slot",
                    ));
                }
            } else if i == 1 {
                s = wake
                    .wait_timeout_while(s, Duration::from_secs(3), |s| *s < 1)
                    .unwrap()
                    .0;
                if *s < 1 {
                    return Err(std::io::Error::other("first provider never started"));
                }
            } else if i == 2 {
                *s = 2;
                wake.notify_all();
            }
            active.fetch_sub(1, Ordering::SeqCst);
            Ok(i)
        })
        .unwrap();
        assert_eq!(peak.load(Ordering::SeqCst), 2);
        assert_eq!(order, [0, 1, 2, 3]);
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
                        None,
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
    fn verified_archive_reuse_keeps_phase_output_and_rejects_mismatched_bytes() {
        crate::tool_sdk::install().unwrap();
        let package = include_bytes!("../../Tests/Fixtures/catalog.cs3").as_slice();
        let digest = dexvm::vm::execution::package_fingerprint(package);
        let snapshot = dexvm::PackageSnapshot::new(package)
            .verified(&digest)
            .unwrap();
        let unshared = ProbeStorage::new().unwrap();
        let mut shared = ProbeStorage::new().unwrap();
        shared.package_snapshot = Some(snapshot.clone());
        let plugin = "Lapp/cloudstream/CatalogFixture;";
        for (operation, query) in [
            ("discover", None),
            ("home", None),
            ("search", Some("Title 0")),
            ("details", Some("https://catalog.example/0")),
        ] {
            let expected = probe(
                package,
                plugin,
                operation,
                &unshared.private_files(),
                0,
                query,
                &unshared,
            );
            let actual = probe(
                snapshot.as_ref(),
                plugin,
                operation,
                &shared.private_files(),
                0,
                query,
                &shared,
            );
            assert_eq!(actual, expected);
        }
        let other = include_bytes!("../../Tests/Fixtures/concurrent-lookup.cs3");
        let (rejected, value) = probe(
            other,
            plugin,
            "discover",
            &shared.private_files(),
            0,
            None,
            &shared,
        );
        assert_eq!(rejected["error"], "package integrity mismatch");
        assert!(value.is_null());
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
