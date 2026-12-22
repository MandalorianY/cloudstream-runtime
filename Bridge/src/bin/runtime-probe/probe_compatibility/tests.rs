use super::*;
use super::{
    phase::{browser, Attempts},
    selection::{card, payload, sample_indices},
};
use std::sync::atomic::{AtomicUsize, Ordering};

#[test]
fn probe_keeps_failed_operation_diagnostics_and_recovers() {
    crate::tool_sdk::install().unwrap();
    let storage = ProbeStorage::new().unwrap();
    let files = storage.private_files();
    let settings = include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../Tests/Fixtures/custom-settings.cs3"
    ));
    let (failed, value) = probe(
        settings,
        "Lapp/cloudstream/CustomSettingsFixture$EmptyPlugin;",
        "preferences",
        &files,
        0,
        None,
        &storage,
    );
    assert_eq!(failed["error"], "plugin registered no providers");
    assert_eq!(failed["status"], "failed");
    assert_eq!(failed["activation_failed"], true);
    assert!(failed["lookups"].is_object());
    assert!(value.is_null());
    let (opened, _) = probe(
        settings,
        "Lapp/cloudstream/CustomSettingsFixture;",
        "preferences",
        &files,
        0,
        None,
        &storage,
    );
    assert_eq!(opened["status"], "opened");
    assert!(opened.get("error").is_none());

    let package = include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../Tests/Fixtures/concurrent-lookup.cs3"
    ));
    let (cutoff, value) = probe(
        package,
        "Lapp/cloudstream/ConcurrentLookupFixture;",
        "search",
        &files,
        0,
        Some("offline"),
        &storage,
    );
    assert_eq!(cutoff["stopped_at_external_input"], true);
    assert!(cutoff["error"].is_string());
    assert!(cutoff["lookups"].is_object());
    assert!(value.is_null());
}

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
    assert!(browser(&attempts, &json!({"command":{"op":"musicActive"}})).is_err());
    let step = browser(
        &attempts,
        &json!({"command":{"op":"playerVolumeStep","step":-1}}),
    )
    .unwrap();
    assert_eq!(step["accepted"], false);
    assert_eq!(attempts.browser_content.load(Ordering::Relaxed), 0);
}

#[test]
fn offline_browser_allows_setup_but_never_executes_page_code() {
    let attempts = Attempts::default();
    for op in [
        "javascript",
        "interface",
        "interception",
        "removeInterface",
        "windowVisibility",
    ] {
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
    let package = include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../Tests/Fixtures/concurrent-lookup.cs3"
    ));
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
                assert!(extraction.iter().all(
                    |phase| phase["input"] == "placeholder" && phase["provider_index"] == index
                ));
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
    let package = include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../Tests/Fixtures/catalog.cs3"
    ))
    .as_slice();
    let digest = dexvm::vm::execution::package_fingerprint(package);
    let snapshot = dexvm::PackageSnapshot::new(package)
        .verified(&digest)
        .unwrap();
    let mut unshared = ProbeStorage::new().unwrap();
    let mut shared = ProbeStorage::new().unwrap();
    shared.package_snapshot = Some(snapshot.clone());
    // Replay successful Home rows. With the normal offline cutoff the number of
    // siblings that reach the broker before cancellation depends on scheduling.
    let responses: Vec<_> = (0..20)
        .map(|index| {
            let request = extension_runtime_core::HttpData {
                method: "GET".into(),
                url: format!("https://catalog.example/{index}"),
                headers: Vec::new(),
                body: None,
                connect_timeout_ms: None,
                read_timeout_ms: None,
                proxy: None,
                follow_redirects: None,
                use_caches: None,
                pool_epoch: 0,
                client_identity: Vec::new(),
            };
            json!({"key": replay::key("home", 0, &request), "code": 200, "headers": [], "body": ""})
        })
        .collect();
    let fixture = unshared.path.join("home-replay.json");
    std::fs::write(
        &fixture,
        json!({"sha256": digest, "responses": responses}).to_string(),
    )
    .unwrap();
    let (replay, _) = replay::Replay::load(fixture.to_str().unwrap(), &digest).unwrap();
    let replay = Arc::new(replay);
    unshared.replay = Some(replay.clone());
    shared.replay = Some(replay);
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
        if operation == "home" {
            assert_eq!(actual.0["replayed_responses"], 20);
            assert_eq!(actual.0["http_attempts"], 0);
            assert!(actual.0.get("error").is_none());
        }
        assert_eq!(actual, expected);
    }
    let other = include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../Tests/Fixtures/concurrent-lookup.cs3"
    ));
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
