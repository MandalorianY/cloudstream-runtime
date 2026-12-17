use super::*;
use extension_runtime_core::HostCapabilities;

const FIXTURE: &[u8] = include_bytes!("../../../../Tests/Fixtures/extension-settings-fixture.dex");

fn request(plugin: &str, operation: &str) -> Value {
    json!({
        "pluginClass": format!("Lapp/cloudstream/GenericSettingsFixture${plugin};"),
        "operation": operation,
        "useBundledSDK": true
    })
}

fn legacy_discovery(package: &[u8], request: &Value) -> Value {
    let host = HostCapabilities::default();
    let mut request = request.clone();
    request["operation"] = json!("describe");
    let mut response = operations::execute(package, &[], &request, &host).unwrap();
    for (index, provider) in response["value"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .enumerate()
    {
        request["operation"] = json!("sources");
        request["provider"] = json!(index);
        provider["sources"] =
            operations::execute(package, &[], &request, &host).unwrap()["value"].clone();
    }
    response
}

#[test]
fn cloudstream_context_facades_use_the_same_android_application() {
    let sdk = include_bytes!("../../../../Resources/Cloudstream/cloudstream.dex");
    let mut runtime = Runtime::prepare(FIXTURE, &[sdk]).unwrap();
    let vm = runtime.context.vm();
    let jvm = vm
        .invoke_static(
            "Lcom/lagradost/api/ContextHelper_jvmKt;",
            "getContext",
            "()Ljava/lang/Object;",
            vec![],
        )
        .unwrap();
    let android = vm
        .invoke_static(
            "Lcom/lagradost/api/ContextHelper_androidKt;",
            "getContext",
            "()Ljava/lang/Object;",
            vec![],
        )
        .unwrap();
    assert_eq!(android, jvm);
    assert_eq!(
        vm.class_desc_str(vm.arena.objects[android.as_obj() as usize].class),
        "android.app.Application"
    );
}

#[test]
fn combined_discovery_preserves_capabilities_sources_and_registration_order() {
    for plugin in [
        "CrossPlatformPlugin",
        "AndroidPortablePlugin",
        "RegisteredPlugin",
        "ReorderedPlugin",
        "SnapshotPlugin",
        "LivePlugin",
        "SearchPlugin",
    ] {
        let request = request(plugin, "discover");
        let combined =
            operations::execute(FIXTURE, &[], &request, &HostCapabilities::default()).unwrap();
        assert_eq!(combined, legacy_discovery(FIXTURE, &request), "{plugin}");
    }
}

#[test]
fn combined_discovery_preserves_scheduled_source_metadata() {
    let package = FIXTURE;
    let request = request("SnapshotPlugin", "discover");
    let combined =
        operations::execute(package, &[], &request, &HostCapabilities::default()).unwrap();
    let host = HostCapabilities {
        http: Some(std::sync::Arc::new(|_| {
            dexvm::vm::native::http::HttpResp::ok("{}")
        })),
        browser: Some(std::sync::Arc::new(|_| Ok(json!({"available": false})))),
        ..Default::default()
    };
    let scheduled = operations::execute(package, &[], &request, &host).unwrap();
    let sources = &scheduled["value"][0]["sources"];
    assert_eq!(sources, &combined["value"][0]["sources"]);
    assert!(sources
        .as_array()
        .unwrap()
        .iter()
        .any(|source| source["supportsBackupURLs"] == true));
    assert_eq!(combined, legacy_discovery(package, &request));
}

#[test]
fn combined_discovery_keeps_integrity_and_cancellation_checks() {
    let mut request = request("RegisteredPlugin", "discover");
    request["expectedFingerprint"] = json!("wrong");
    assert!(
        operations::execute(FIXTURE, &[], &request, &HostCapabilities::default())
            .unwrap_err()
            .contains("integrity")
    );
    request
        .as_object_mut()
        .unwrap()
        .remove("expectedFingerprint");
    let host = HostCapabilities {
        cancelled: Some(std::sync::Arc::new(|| true)),
        ..HostCapabilities::default()
    };
    assert!(operations::execute(FIXTURE, &[], &request, &host).is_err());
}

#[test]
#[ignore = "Opt-in release benchmark; measures adapter execution, not iOS process launch"]
fn benchmark_startup_discovery() {
    let request = request("RegisteredPlugin", "discover");
    let mut legacy = Vec::new();
    let mut combined = Vec::new();
    for _ in 0..7 {
        let start = std::time::Instant::now();
        let expected = legacy_discovery(FIXTURE, &request);
        legacy.push(start.elapsed());
        let start = std::time::Instant::now();
        let actual =
            operations::execute(FIXTURE, &[], &request, &HostCapabilities::default()).unwrap();
        combined.push(start.elapsed());
        assert_eq!(actual, expected);
    }
    legacy.sort();
    combined.sort();
    eprintln!(
        "two-provider discovery median: separate={:?}, combined={:?}",
        legacy[3], combined[3]
    );
}
