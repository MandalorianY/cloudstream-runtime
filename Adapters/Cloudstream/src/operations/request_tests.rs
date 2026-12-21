use super::*;

#[test]
fn catalog_results_keep_metadata_after_normalizing_sdk_shapes() {
    let package = include_bytes!("../../../../Tests/Fixtures/catalog.cs3");
    let host = HostCapabilities::default();
    let mut request = json!({
        "operation":"search", "query":"list", "page":1,
        "pluginClass":"Lapp/cloudstream/CatalogFixture;", "useBundledSDK": true,
    });
    let list = execute(package, &[], &request, &host).unwrap();
    request["query"] = json!("page");
    let paged = execute(package, &[], &request, &host).unwrap();
    assert_eq!(list, paged);
    assert_eq!(list["value"]["hasNext"], false);
    let card = &list["value"]["items"][0];
    assert_eq!(card["name"], "Title search?id=one%2Btwo");
    assert_eq!(card["url"], "https://catalog.example/search?id=one%2Btwo");
    assert_eq!(card["tags"], json!(["Adventure"]));
    assert_eq!(card["posterUrl"], "https://catalog.example/art/search.jpg");
}

#[test]
fn home_preview_excludes_private_row_data_and_preserves_the_final_projection() {
    use std::sync::Mutex;
    let package = include_bytes!("../../../../Tests/Fixtures/catalog.cs3");
    let events = Arc::new(Mutex::new(Vec::new()));
    let sink = events.clone();
    let host = HostCapabilities {
        http: Some(Arc::new(|_| Ok(dexvm::vm::native::http::HttpResp::ok("")))),
        events: Some(Arc::new(move |event| {
            sink.lock().unwrap().push(event.clone())
        })),
        ..HostCapabilities::default()
    };
    let mut request = json!({
        "operation":"home", "page":1, "reportHome":true,
        "pluginClass":"Lapp/cloudstream/CatalogFixture;", "useBundledSDK": true,
    });
    let reported = execute(package, &[], &request, &host).unwrap();
    request["reportHome"] = json!(false);
    let final_only = execute(package, &[], &request, &host).unwrap();
    assert_eq!(reported, final_only);
    let shelves = reported["value"]["shelves"].as_array().unwrap();
    let events = events.lock().unwrap();
    assert_eq!(shelves.len(), 20);
    assert_eq!(events.len(), shelves.len());
    for event in events.iter() {
        let event = &event["runtimeEvent"];
        let position = event["position"].as_u64().unwrap() as usize;
        let preview = &event["page"]["shelves"][0];
        assert!(preview.get("request").is_none());
        assert_eq!(preview["id"], shelves[position]["id"]);
        assert_eq!(
            preview["items"][0]["url"],
            shelves[position]["items"][0]["url"]
        );
    }
    assert_eq!(shelves[0]["discoveryRole"], "editorial");
    assert_eq!(
        shelves[0]["items"][0]["posterUrl"],
        "https://catalog.example/art/home.jpg"
    );
}

#[test]
fn settings_omit_unchanged_preferences_and_report_only_real_updates() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let package = include_bytes!("../../../../Tests/Fixtures/custom-settings.cs3");
    let changed = Arc::new(AtomicBool::new(false));
    let host = HostCapabilities {
        state_changed: Some(changed.clone()),
        ..HostCapabilities::default()
    };
    let mut request: Value =
        serde_json::from_str(include_str!("../../Contracts/v1/example.json")).unwrap();
    let opened = execute(package, &[], &request, &host).unwrap();
    assert!(opened["preferences"].is_object());
    assert!(changed.load(Ordering::Relaxed));

    request["preferences"] = opened["preferences"].clone();
    let reopened = execute(package, &[], &request, &host).unwrap();
    assert!(reopened["value"]["interface"].is_object());
    assert!(reopened.get("preferences").is_none());
    assert!(!changed.load(Ordering::Relaxed));
}
use extension_runtime_core::ExtensionAdapter;

#[test]
fn rejects_malformed_controls_before_package_preparation() {
    for (operation, fields, message) in [
        (
            "details",
            json!({"query":"id","provider":-1}),
            "invalid provider",
        ),
        (
            "details",
            json!({"query":"id","provider":1.5}),
            "invalid provider",
        ),
        (
            "details",
            json!({"query":"id","provider":"0"}),
            "invalid provider",
        ),
        (
            "details",
            json!({"query":"id","provider":null}),
            "invalid provider",
        ),
        (
            "sources",
            json!({"providerIdentity":""}),
            "invalid provider identity",
        ),
        (
            "details",
            json!({"query":"id","providerIdentity":1}),
            "invalid provider identity",
        ),
        (
            "discover",
            json!({"providerIdentity":"stale"}),
            "unexpected provider identity",
        ),
        ("details", json!({"query":null}), "missing content URL"),
        (
            "streams",
            json!({"query":{"opaque":1}}),
            "missing playback data",
        ),
        ("search", json!({"page":1}), "missing query"),
        (
            "search",
            json!({"query":"","page":2147483648_u64}),
            "invalid page",
        ),
        ("home", json!({}), "invalid page"),
        (
            "preferences",
            json!({"query":"{"}),
            "invalid settings request",
        ),
        (
            "preferences",
            json!({"query":{"interaction":{}}}),
            "invalid settings request",
        ),
        (
            "seasonDetails",
            json!({"query":"id","page":-3}),
            "invalid season",
        ),
        (
            "describe",
            json!({"executionTimeoutMillis":999}),
            "invalid execution timeout",
        ),
    ] {
        let mut request = fields;
        request["operation"] = json!(operation);
        request["pluginClass"] = json!("LFixture;");
        // Invalid package bytes would have failed before any late validation.
        let error = CloudstreamAdapter
            .execute(b"", &[], &request.to_string(), &HostCapabilities::default())
            .unwrap_err();
        assert_eq!(error.code, Status::InvalidRequest, "{request}");
        assert_eq!(error.message, message, "{request}");
    }
}

#[test]
fn supports_legacy_version_and_provider_defaults_but_rejects_unknown_versions() {
    let package = include_bytes!("../../../../Tests/Fixtures/catalog.cs3");
    let host = HostCapabilities::default();
    let mut request = json!({
        "operation": "describe",
        "pluginClass": "Lapp/cloudstream/CatalogFixture;"
    });
    let legacy = execute(package, BUNDLED_SDK, &request, &host).unwrap();
    request["provider"] = json!(0);
    request["schemaVersion"] = json!(1);
    request["futureField"] = json!({"extra":[1,true]});
    assert_eq!(
        execute(package, BUNDLED_SDK, &request, &host).unwrap(),
        legacy
    );

    request["schemaVersion"] = json!(2);
    let error = execute(package, BUNDLED_SDK, &request, &host).unwrap_err();
    assert_eq!(error.code, Status::UnsupportedOperation);
    assert_eq!(error.message, "unsupported adapter schema version");
}

#[test]
fn accepts_signed_pages_unknown_season_and_opaque_queries() {
    for (operation, args) in [
        (Operation::Home, json!({"page":i32::MIN})),
        (Operation::Search, json!({"page":i32::MAX,"query":""})),
        (Operation::Details, json!({"query":"anything not a URL"})),
        (Operation::SeasonDetails, json!({"page":-2,"query":" id "})),
        (Operation::Streams, json!({"query":"{ \"opaque\":true }"})),
        (Operation::Preferences, json!({"query":null})),
    ] {
        let mut request = args;
        request["pluginClass"] = json!("LFixture;");
        assert!(Invocation::parse(operation, &request).is_ok(), "{request}");
    }
}

const SOURCE_FIXTURE: &[u8] =
    include_bytes!("../../../../Tests/Fixtures/extension-settings-fixture.dex");

#[test]
fn sources_toggle_without_requiring_optional_addresses() {
    let host = HostCapabilities::default();
    for (plugin, index) in [
        ("UnconfiguredPlugin", 1),
        ("NamedPlugin", 0),
        ("SnapshotPlugin", 0),
    ] {
        let mut request = json!({
            "operation":"discover", "useBundledSDK":true,
            "pluginClass":format!("Lapp/cloudstream/GenericSettingsFixture${plugin};"),
        });
        let discovery = execute(SOURCE_FIXTURE, &[], &request, &host).unwrap();
        let mut expected = discovery["value"][index]["sources"].clone();
        let source = &mut expected[0];
        if plugin != "SnapshotPlugin" {
            assert!(source["primaryURL"].is_null());
        } else {
            assert_eq!(source["backupURLs"], json!(["https://mirror.example"]));
        }
        source["isEnabled"] = json!(false);
        let toggle = json!({"key":source["key"],"name":source["name"],"isEnabled":false});
        request["operation"] = json!("sources");
        request["provider"] = json!(index);
        for primary in [None, Some(Value::Null), Some(json!(""))] {
            let mut edit = toggle.clone();
            if let Some(primary) = primary {
                edit["primaryURL"] = primary;
            }
            request["sourceOverrides"] = json!([edit]);
            let reply = execute(SOURCE_FIXTURE, &[], &request, &host).unwrap();
            assert_eq!(reply["value"], expected, "{request}");
        }
        if plugin == "SnapshotPlugin" {
            request["sourceOverrides"][0]["backupURLs"] = json!([]);
            let reply = execute(SOURCE_FIXTURE, &[], &request, &host).unwrap();
            expected[0]["backupURLs"] = json!([]);
            assert_eq!(reply["value"], expected);
        }
    }
}

#[test]
fn stream_completion_follows_lookup_intent_with_or_without_http() {
    let offline = HostCapabilities::default();
    let brokered = HostCapabilities {
        http: Some(Arc::new(|_| {
            panic!("the fixture performs no HTTP requests")
        })),
        ..HostCapabilities::default()
    };
    let mut request = json!({
        "operation":"streams", "query":"fixture", "useBundledSDK":true,
        "pluginClass":"Lapp/cloudstream/GenericSettingsFixture$StreamSourcesPlugin;",
    });
    for first_link in [Value::Null, json!(false)] {
        if first_link.is_null() {
            request.as_object_mut().unwrap().remove("firstLink");
        } else {
            request["firstLink"] = first_link;
        }
        let full = execute(SOURCE_FIXTURE, &[], &request, &offline).unwrap();
        assert_eq!(
            full,
            execute(SOURCE_FIXTURE, &[], &request, &brokered).unwrap()
        );
        for (field, extension) in [("links", "m3u8"), ("subtitles", "vtt")] {
            let urls: Vec<_> = full["value"][field]
                .as_array()
                .unwrap()
                .iter()
                .map(|item| item["url"].as_str().unwrap())
                .collect();
            assert_eq!(
                urls,
                [
                    format!("https://stream.example/one.{extension}"),
                    format!("https://stream.example/two.{extension}"),
                ]
            );
        }
    }
    request["firstLink"] = json!(true);
    for host in [&offline, &brokered] {
        let early = execute(SOURCE_FIXTURE, &[], &request, host).unwrap();
        assert_eq!(early["value"]["links"].as_array().unwrap().len(), 1);
        assert_eq!(early["value"]["subtitles"].as_array().unwrap().len(), 1);
    }
}
