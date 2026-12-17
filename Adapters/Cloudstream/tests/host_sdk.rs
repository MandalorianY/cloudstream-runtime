//! Exercise the library without cfg(test)'s embedded SDK fixture.

use cloudstream_adapter::operations::{execute, install_sdk, sdk_libraries};
use extension_runtime_core::HostCapabilities;
use serde_json::json;

#[test]
fn pinned_resources_are_atomic_and_shared_across_invocations() {
    let inventory: serde_json::Value =
        serde_json::from_str(include_str!("../SDK/inventory.json")).unwrap();
    let files: Vec<&'static [u8]> = inventory
        .as_array()
        .unwrap()
        .iter()
        .map(|record| {
            let name = record["name"].as_str().unwrap();
            let path = format!(
                "{}/../../Resources/Cloudstream/{name}.dex",
                env!("CARGO_MANIFEST_DIR")
            );
            &*std::fs::read(path).unwrap().leak()
        })
        .collect();
    let package = include_bytes!("../../../Tests/Fixtures/custom-settings.cs3");
    let request = json!({
        "operation": "preferences", "preferences": {},
        "pluginClass": "Lapp/cloudstream/CustomSettingsFixture;",
        "useBundledSDK": true
    });
    let run = || execute(package, &[], &request, &HostCapabilities::default());
    assert!(run().is_err());
    assert!(!install_sdk(files[1..].to_vec()));
    let mut reordered = files.clone();
    reordered.swap(0, 1);
    assert!(!install_sdk(reordered));
    let mut corrupt = files.clone();
    corrupt[2] = b"invalid";
    assert!(!install_sdk(corrupt));
    assert!(sdk_libraries().is_err());
    assert!(install_sdk(files.clone()));
    assert!(std::ptr::eq(sdk_libraries().unwrap()[0], files[0]));
    assert!(!install_sdk(files.clone()));
    let mut explicit = request.clone();
    explicit["useBundledSDK"] = json!(false);
    let expected = execute(package, &files, &explicit, &HostCapabilities::default()).unwrap();
    std::thread::scope(|scope| {
        let first = scope.spawn(run);
        assert_eq!(run().unwrap(), expected);
        assert_eq!(first.join().unwrap().unwrap(), expected);
    });
}
