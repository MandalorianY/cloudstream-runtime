//! Race independently configurable internal sources in fresh, thread-owned VMs.
//! A registered MainAPI stays indivisible. A winning source cancels brokered HTTP
//! and all workers join before any borrowed package buffer or C callback is released.
use serde_json::{json, Value};
use std::sync::{
    atomic::{AtomicBool, AtomicUsize, Ordering},
    mpsc, Arc,
};

use extension_runtime_core::{status::Status, AdapterFailure};
const SOURCE_WORKERS: usize = 4;
fn panic_error(error: Box<dyn std::any::Any + Send>) -> AdapterFailure {
    if extension_runtime_core::is_heap_limit(error.as_ref()) {
        AdapterFailure::new(
            Status::ResourceLimit,
            "parallel source allocation budget exhausted",
        )
    } else {
        AdapterFailure::new(Status::ProviderFailure, "unsupported source bytecode")
    }
}

pub(super) fn independent_sources(value: Value) -> Option<Vec<Value>> {
    let Value::Array(sources) = value else {
        return None;
    };
    if sources.is_empty()
        || sources.len() > 64
        || sources
            .iter()
            .any(|source| source["isRegisteredProvider"] != false)
    {
        return None;
    }
    (sources
        .iter()
        .filter(|source| source["isEnabled"] == true)
        .count()
        > 1)
    .then_some(sources)
}

fn worker_request(
    request: &serde_json::Map<String, Value>,
    sources: &[Value],
    selected: usize,
) -> Value {
    // Both fields are replaced for every worker. Don't clone the original
    // overrides or serialize the already-built list back through Serde.
    let mut job: serde_json::Map<_, _> = request
        .iter()
        .filter(|(key, _)| !matches!(key.as_str(), "sourceOverrides" | "parallelSources"))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    let overrides = sources
        .iter()
        .cloned()
        .enumerate()
        .map(|(index, mut source)| {
            source["isEnabled"] = Value::Bool(index == selected);
            source
        })
        .collect();
    job.insert("sourceOverrides".into(), Value::Array(overrides));
    job.insert("parallelSources".into(), Value::Bool(false));
    Value::Object(job)
}

fn resolve(
    request: &Value,
    sources: &[Value],
    run: impl Fn(Value, Arc<AtomicBool>) -> Result<Value, AdapterFailure> + Sync,
    cancel_http: impl Fn() + Sync,
) -> Result<Value, AdapterFailure> {
    let request = request.as_object().ok_or("invalid source request")?;
    let active: Vec<_> = sources
        .iter()
        .enumerate()
        .filter(|(_, source)| source["isEnabled"] == true)
        .map(|(index, _)| index)
        .collect();
    let next = AtomicUsize::new(0);
    let stopped = Arc::new(AtomicBool::new(false));
    let (sender, receiver) = mpsc::channel();
    std::thread::scope(|scope| {
        // Bound VM/HTTP fan-out even when an extension exposes dozens of sources.
        for _ in 0..active.len().min(SOURCE_WORKERS) {
            let sender = sender.clone();
            let stopped = stopped.clone();
            let active = &active;
            let next = &next;
            let run = &run;
            scope.spawn(move || {
                while !stopped.load(Ordering::Acquire) {
                    let Some(&selected) = active.get(next.fetch_add(1, Ordering::Relaxed)) else {
                        break;
                    };
                    let job = worker_request(request, sources, selected);
                    // Malformed bytecode in one source must not discard another VM's links.
                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        run(job, stopped.clone())
                    }))
                    .unwrap_or_else(|error| Err(panic_error(error)));
                    // Stop admission before sending a winner. Otherwise this worker
                    // can start another VM while the receiver is cancelling losers.
                    if result.as_ref().is_ok_and(has_video) {
                        stopped.store(true, Ordering::Release);
                    }
                    if sender.send(result).is_err() {
                        break;
                    }
                }
            });
        }
        drop(sender);
        let mut last_error = AdapterFailure::from("no playable streams");
        let mut empty = None;
        let mut heap_limited = false;
        for result in receiver {
            match result {
                Ok(value) if has_video(&value) => {
                    stopped.store(true, Ordering::Release);
                    cancel_http();
                    return Ok(value);
                }
                Ok(value) => {
                    // Preserve a deferred host candidate over an empty subtitle-only result.
                    if empty.is_none()
                        || deferred_rank(&value) > empty.as_ref().map_or(0, deferred_rank)
                    {
                        empty = Some(value);
                    }
                }
                Err(error) => {
                    heap_limited |= error.code == Status::ResourceLimit;
                    last_error = error;
                }
            }
        }
        if heap_limited {
            Err(AdapterFailure::new(
                Status::ResourceLimit,
                "parallel source allocation budget exhausted",
            ))
        } else {
            empty.ok_or(last_error)
        }
    })
}

/// A source too large for concurrent execution gets one serial attempt after all workers drop.
pub(super) fn resolve_with_headroom(
    request: &Value,
    sources: &[Value],
    run: impl Fn(Value, Arc<AtomicBool>) -> Result<Value, AdapterFailure> + Sync,
    run_serial: impl FnOnce(Value) -> Result<Value, AdapterFailure>,
    cancel_http: impl Fn() + Sync,
) -> Result<Value, AdapterFailure> {
    let result = resolve(request, sources, run, cancel_http);
    if result
        .as_ref()
        .is_err_and(|error| error.code == Status::ResourceLimit)
    {
        let mut request = request.clone();
        request["parallelSources"] = json!(false);
        run_serial(request)
    } else {
        result
    }
}

fn deferred_rank(value: &Value) -> usize {
    value["value"]["links"].as_array().map_or(0, |links| {
        links
            .iter()
            .filter(|link| {
                !matches!(link["type"].as_str(), Some("TORRENT" | "MAGNET"))
                    && link["url"]
                        .as_str()
                        .is_some_and(|url| url.starts_with("https://"))
            })
            .count()
    })
}

fn has_video(value: &Value) -> bool {
    value["value"]["links"]
        .as_array()
        .is_some_and(|links| links.iter().any(super::stream_callbacks::early_candidate))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Barrier, Mutex};

    #[test]
    fn deferred_candidates_do_not_win_or_disappear() {
        for extra in [
            json!({"type":"DASH"}),
            json!({"isDash":true}),
            json!({"uuid":"protected"}),
            json!({"audioTracks":[{"url":"https://audio.example/a"}]}),
        ] {
            let mut link = extra;
            link["url"] = json!("https://example.org/stream");
            let reply = json!({"value":{"links":[link]}});
            assert!(!has_video(&reply));
            assert_eq!(deferred_rank(&reply), 1);
        }
        assert!(!has_video(
            &json!({"value":{"links":[{"url":"https://example.org/a.MPD?x=1"}]}})
        ));
        assert!(has_video(
            &json!({"value":{"links":[{"url":"https://example.org/a?x=.mpd"}]}})
        ));
    }

    fn sources() -> Vec<Value> {
        vec![
            json!({"name":"slow","isEnabled":true,"isRegisteredProvider":false,"primaryURL":"https://custom.example","backupURLs":["https://backup.example"]}),
            json!({"name":"video","isEnabled":true,"isRegisteredProvider":false}),
            json!({"name":"disabled","isEnabled":false,"isRegisteredProvider":false}),
        ]
    }

    #[test]
    fn worker_replaces_overrides_without_changing_request_or_source_metadata() {
        let sources = Value::Array(sources());
        let request = json!({
            "query": "episode3", "preferences": {"subtitle": true},
            "parallelSources": true, "sourceOverrides": [{"name": "user override"}]
        });
        let original = sources.as_array().unwrap().as_ptr();
        let selected = independent_sources(sources).unwrap();
        assert_eq!(selected.as_ptr(), original);
        let candidate = worker_request(request.as_object().unwrap(), &selected, 1);
        let mut expected = request.clone();
        expected["parallelSources"] = Value::Bool(false);
        expected["sourceOverrides"] = Value::Array(selected.clone());
        expected["sourceOverrides"][0]["isEnabled"] = Value::Bool(false);
        assert_eq!(candidate, expected);
        assert_eq!(request["sourceOverrides"][0]["name"], "user override");
        assert_eq!(selected[0]["isEnabled"], true);
    }

    #[test]
    fn allocation_failure_retries_once_serially_with_original_source_settings() {
        let request = json!({"parallelSources":true,"query":"episode3","sourceOverrides":sources(),"preferences":{"key":"value"}});
        let active = AtomicUsize::new(0);
        let serial_runs = AtomicUsize::new(0);
        struct Worker<'a>(&'a AtomicUsize);
        impl Drop for Worker<'_> {
            fn drop(&mut self) {
                self.0.fetch_sub(1, Ordering::SeqCst);
            }
        }
        let result = resolve_with_headroom(
            &request,
            &sources(),
            |_, _| {
                active.fetch_add(1, Ordering::SeqCst);
                let _worker = Worker(&active);
                let mut arena = dexvm::vm::object::Arena::default();
                arena.enforce_limits = true;
                arena.limits.bytes = 1;
                arena.alloc(0, vec![], None); // Real budget exhaustion, caught at the worker boundary.
                unreachable!()
            },
            |serial| {
                assert_eq!(active.load(Ordering::SeqCst), 0);
                serial_runs.fetch_add(1, Ordering::SeqCst);
                assert_eq!(serial["parallelSources"], false);
                assert_eq!(serial["sourceOverrides"], request["sourceOverrides"]);
                assert_eq!(serial["preferences"], request["preferences"]);
                assert_eq!(serial["query"], request["query"]);
                Ok(json!({"value":{"links":[{"url":"https://video.example/episode3.m3u8"}]}}))
            },
            || panic!("Failed workers must leave the HTTP broker available for retry"),
        )
        .unwrap();
        assert!(has_video(&result));
        assert_eq!(serial_runs.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn unsupported_bytecode_does_not_trigger_a_larger_memory_retry() {
        let error = resolve_with_headroom(
            &json!({}),
            &sources(),
            |_, _| panic!("unsupported native"),
            |_| panic!("Only allocation-budget failures should retry"),
            || {},
        )
        .unwrap_err();
        assert_eq!(error.code, Status::ProviderFailure);
    }

    #[test]
    fn sibling_video_avoids_retry_when_another_source_exhausts_its_budget() {
        let result = resolve_with_headroom(
            &json!({}),
            &sources(),
            |job, _| {
                if job["sourceOverrides"][0]["isEnabled"] == true {
                    std::panic::panic_any(dexvm::vm::object::HeapLimit);
                }
                Ok(json!({"value":{"links":[{"url":"https://video.example/episode3.m3u8"}]}}))
            },
            |_| panic!("A working sibling must win without retry"),
            || {},
        )
        .unwrap();
        assert!(has_video(&result));
    }

    #[test]
    fn concurrent_video_wins_and_cancels_a_slow_source_without_enabling_disabled_sources() {
        let barrier = Barrier::new(2);
        let calls = Mutex::new(Vec::new());
        let cancelled = AtomicBool::new(false);
        let result = resolve(&json!({"query":"episode3"}), &sources(), |job, stop| {
            let overrides = job["sourceOverrides"].as_array().unwrap();
            assert_eq!(overrides.iter().filter(|source| source["isEnabled"] == true).count(), 1);
            assert_eq!(overrides[0]["primaryURL"], "https://custom.example");
            assert_eq!(overrides[0]["backupURLs"], json!(["https://backup.example"]));
            let name = overrides.iter().find(|source| source["isEnabled"] == true).unwrap()["name"].as_str().unwrap();
            calls.lock().unwrap().push(name.to_string());
            barrier.wait(); // Both jobs must be inside resolution before either finishes.
            if name == "slow" {
                while !stop.load(Ordering::Acquire) { std::thread::yield_now(); }
                Err("cancelled".into())
            } else { Ok(json!({"value":{"links":[{"url":"https://video.example/episode3.m3u8"}]},"preferences":{"winner":true}})) }
        }, || { cancelled.store(true, Ordering::Release); }).unwrap();
        assert!(has_video(&result));
        assert_eq!(result["preferences"], json!({"winner":true}));
        assert!(cancelled.load(Ordering::Acquire));
        assert_eq!(calls.lock().unwrap().len(), 2);
    }

    #[test]
    fn subtitles_and_errors_do_not_cancel_the_video_candidate() {
        let calls = AtomicUsize::new(0);
        let cancel = AtomicUsize::new(0);
        let mut source_list = sources();
        source_list[2]["isEnabled"] = json!(true);
        let result = resolve(&json!({}), &source_list, |job, _| {
            calls.fetch_add(1, Ordering::Relaxed);
            let overrides = job["sourceOverrides"].as_array().unwrap();
            match overrides.iter().find(|source| source["isEnabled"] == true).unwrap()["name"].as_str().unwrap() {
                "slow" => Ok(json!({"value":{"links":[],"subtitles":[{"url":"https://subtitle.example/file.vtt"}]}})),
                "video" => Err("failed host".into()),
                _ => Ok(json!({"value":{"links":[]}})),
            }
        }, || { cancel.fetch_add(1, Ordering::Relaxed); }).unwrap();
        assert!(!has_video(&result));
        assert_eq!(calls.load(Ordering::Relaxed), 3);
        assert_eq!(cancel.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn ordinary_registered_providers_and_single_sources_keep_the_native_path() {
        assert!(independent_sources(json!(sources())).is_some());
        assert!(
            independent_sources(json!([{"isEnabled":true,"isRegisteredProvider":true}])).is_none()
        );
        assert!(
            independent_sources(json!([{"isEnabled":true,"isRegisteredProvider":false}])).is_none()
        );
    }

    #[test]
    fn panicking_source_does_not_discard_a_sibling_video() {
        let result = resolve(
            &json!({}),
            &sources(),
            |job, _| {
                if job["sourceOverrides"][0]["isEnabled"] == true {
                    panic!("malformed guest");
                }
                Ok(json!({"value":{"links":[{"url":"https://video.example/episode3.m3u8"}]}}))
            },
            || {},
        )
        .unwrap();
        assert!(has_video(&result));
    }

    #[test]
    fn dozens_of_sources_remain_bounded_and_all_workers_join() {
        let source_list: Vec<_> = (0..24)
            .map(|index| {
                json!({
                    "id":index,"isEnabled":true,"isRegisteredProvider":false
                })
            })
            .collect();
        let barrier = Barrier::new(4);
        let started = AtomicUsize::new(0);
        let active = AtomicUsize::new(0);
        let maximum = AtomicUsize::new(0);
        let result = resolve(
            &json!({}),
            &source_list,
            |job, stop| {
                started.fetch_add(1, Ordering::Relaxed);
                let count = active.fetch_add(1, Ordering::AcqRel) + 1;
                maximum.fetch_max(count, Ordering::Relaxed);
                barrier.wait();
                let selected = job["sourceOverrides"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|source| source["isEnabled"] == true)
                    .unwrap()["id"]
                    .as_u64()
                    .unwrap();
                let output = if selected == 0 {
                    Ok(json!({"value":{"links":[{"url":"https://fixture.example/video.m3u8"}]}}))
                } else {
                    while !stop.load(Ordering::Acquire) {
                        std::thread::yield_now();
                    }
                    Err("cancelled".into())
                };
                active.fetch_sub(1, Ordering::AcqRel);
                output
            },
            || {},
        )
        .unwrap();
        assert!(has_video(&result));
        assert_eq!(maximum.load(Ordering::Relaxed), 4);
        assert_eq!(started.load(Ordering::Relaxed), 4);
        assert_eq!(active.load(Ordering::Acquire), 0);
    }

    // Run with --release --ignored --nocapture. Delays model independent HTTP
    // latency; this measures scheduling, not remote CDN or VM startup performance.
    #[test]
    #[ignore]
    fn benchmark_24_sources() {
        for scenario in ["late-winner", "stalled-leaders"] {
            for round in 0..5 {
                let sources: Vec<_> = (0..24)
                    .map(|index| {
                        json!({
                            "id": index, "isEnabled": true, "isRegisteredProvider": false
                        })
                    })
                    .collect();
                let start = std::time::Instant::now();
                let result = resolve(&json!({}), &sources, |job, stop| {
                    let selected = job["sourceOverrides"].as_array().unwrap().iter()
                        .find(|source| source["isEnabled"] == true).unwrap()["id"].as_u64().unwrap();
                    let delay = if scenario == "stalled-leaders" && selected < 2 { 150 } else { 20 };
                    for _ in 0..delay {
                        if stop.load(Ordering::Acquire) { return Err("cancelled".into()); }
                        std::thread::sleep(std::time::Duration::from_millis(1));
                    }
                    if selected == (if scenario == "late-winner" { 23 } else { 2 }) {
                        Ok(json!({"value":{"links":[{"url":"https://fixture.example/video.m3u8"}]}}))
                    } else { Ok(json!({"value":{"links":[]}})) }
                }, || {}).unwrap();
                assert!(has_video(&result));
                eprintln!(
                    "source-benchmark scenario={scenario} round={round} milliseconds={:.3}",
                    start.elapsed().as_secs_f64() * 1000.0
                );
            }
        }
    }
}
