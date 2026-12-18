use super::*;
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
    assert_eq!(
        execute(package, BUNDLED_SDK, &request, &host).unwrap_err(),
        "unsupported adapter schema version"
    );
    let error = CloudstreamAdapter
        .execute(package, BUNDLED_SDK, &request.to_string(), &host)
        .unwrap_err();
    assert_eq!(error.code, Status::UnsupportedOperation);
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
