//! Per-provider scan orchestration with independent work and stable report order.

use super::{
    phase::probe,
    selection::{card, episode_variant, episodes, payload, sample_indices, target_episode, text},
    ProbeStorage,
};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};

pub(super) fn inspect_providers<T: Send>(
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

pub(super) fn inspect_provider(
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
