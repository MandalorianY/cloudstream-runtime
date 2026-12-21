use super::*;
use extension_runtime_core::HostCapabilities;

#[test]
fn snapshot_sources_can_be_discovered_and_configured_by_stable_id() {
    let package = include_bytes!("../../../../../../Tests/Fixtures/extension-settings-fixture.dex");
    let host = HostCapabilities::default();
    let mut request = json!({
        "pluginClass": "Lapp/cloudstream/GenericSettingsFixture$SnapshotPlugin;",
        "operation": "sources",
        "useBundledSDK": true,
    });
    let discovered = crate::operations::execute(package, &[], &request, &host).unwrap();
    let first = &discovered["value"][0];
    assert_eq!(first["key"], "one");
    assert_eq!(first["name"], "First Source");
    assert_eq!(first["primaryURL"], "https://current.example");
    assert_eq!(first["backupURLs"], json!(["https://mirror.example"]));

    let mut edited = first.clone();
    edited["isEnabled"] = json!(false);
    edited["primaryURL"] = json!("https://custom.example");
    edited["backupURLs"] = json!([]);
    request["sourceOverrides"] = json!([edited.clone()]);
    let configured = crate::operations::execute(package, &[], &request, &host).unwrap();
    assert_eq!(configured["value"][0], edited);
    assert_eq!(configured["value"][1], discovered["value"][1]);
}

#[test]
fn sources_rejects_an_acknowledged_but_ignored_override() {
    use extension_runtime_core::{status::Status, ExtensionAdapter};

    let package = include_bytes!("../../../../../../Tests/Fixtures/extension-settings-fixture.dex");
    let host = HostCapabilities::default();
    let mut request = json!({
        "pluginClass": "Lapp/cloudstream/GenericSettingsFixture$SnapshotPlugin;",
        "operation": "sources",
        "sourceOverrides": [{"key":"one","name":"First Source","isEnabled":true,
            "primaryURL":"https://ignored.example","backupURLs":["https://mirror.example"]}],
        "useBundledSDK": true,
    });
    let failure = crate::operations::CloudstreamAdapter
        .execute(package, &[], &request.to_string(), &host)
        .unwrap_err();
    assert_eq!(failure.code, Status::ProviderFailure);
    assert_eq!(failure.message, "extension rejected source settings");

    request["operation"] = json!("describe");
    assert!(crate::operations::execute(package, &[], &request, &host).is_ok());
}
