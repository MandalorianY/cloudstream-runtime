use super::*;

mod dialogs;
mod input;
mod views;

const PACKAGE: &[u8] = include_bytes!("../../../../../Tests/Fixtures/custom-settings.cs3");

fn find_node<'a>(value: &'a Value, title: &str) -> Option<&'a Value> {
    if value["title"] == title {
        return Some(value);
    }
    value["children"]
        .as_array()?
        .iter()
        .find_map(|child| find_node(child, title))
}

struct Session {
    preferences: Value,
    initial: Value,
    actions: Vec<Value>,
    result: Value,
}
impl Session {
    fn open(preferences: Value) -> Self {
        let result = execute(&preferences, None).unwrap();
        Self {
            preferences: result.get("preferences").cloned().unwrap_or(preferences),
            initial: result["value"]["interface"]["preferences"].clone(),
            actions: vec![],
            result,
        }
    }
    fn node(&self, title: &str) -> Value {
        find_node(&self.result["value"]["interface"]["root"], title)
            .cloned()
            .unwrap_or_else(|| panic!("missing {title}: {}", self.result))
    }
    fn act(&mut self, title: &str, kind: &str, data: Value) {
        let node = self.node(title);
        let previous = self.actions.len();
        let mut action = json!({"id":node["id"],"title":title,"kind":kind});
        action
            .as_object_mut()
            .unwrap()
            .extend(data.as_object().unwrap().clone());
        self.actions.push(action);
        self.result = execute(
            &self.preferences,
            Some(
                json!({"interaction":{"preferences":self.initial,"actions":self.actions,"previousActionCount":previous}}),
            ),
        )
        .unwrap();
        if let Some(preferences) = self.result.get("preferences") {
            self.preferences = preferences.clone();
        }
    }
    fn click(&mut self, title: &str) {
        self.act(title, "click", json!({}));
    }
}
fn execute(
    preferences: &Value,
    query: Option<Value>,
) -> Result<Value, extension_runtime_core::AdapterFailure> {
    let request = json!({"operation":"preferences","pluginClass":"Lapp/cloudstream/CustomSettingsFixture;","useBundledSDK":true,"diagnostics":true,"preferences":preferences,"query":query.map(|q|q.to_string())});
    crate::operations::execute(
        PACKAGE,
        &[],
        &request,
        &extension_runtime_core::HostCapabilities::default(),
    )
}

#[test]
fn settings_resource_table_is_reused_only_within_one_invocation() {
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };
    let (_, entries) = dexvm::archive_metadata(PACKAGE, "manifest.json", 128 * 1024).unwrap();
    // The host sees this reservation just before the resource entry is inflated.
    let reservation = 2 * entries["resources.arsc"] as usize;
    let reads = Arc::new(AtomicUsize::new(0));
    let count = reads.clone();
    let host = extension_runtime_core::HostCapabilities {
        memory_pressure: Some(Arc::new(move |bytes| {
            if bytes == reservation {
                count.fetch_add(1, Ordering::Relaxed);
            }
            false
        })),
        ..Default::default()
    };
    let request = json!({"operation":"preferences","pluginClass":"Lapp/cloudstream/CustomSettingsFixture;",
        "useBundledSDK":true,"preferences":{}});
    for invocations in 1..=2 {
        let response = crate::operations::execute(PACKAGE, &[], &request, &host).unwrap();
        assert_eq!(
            find_node(
                &response["value"]["interface"]["root"],
                "Guest-defined controls"
            )
            .unwrap()["kind"],
            "group"
        );
        assert_eq!(reads.load(Ordering::Relaxed), invocations);
    }
}

#[test]
fn guest_controls_validate_persist_reopen_and_reset() {
    let mut session = Session::open(json!({}));
    assert_eq!(session.node("Guest-defined controls")["kind"], "group");
    assert_eq!(session.node("Enabled")["checked"], true);
    session.act("Enabled", "toggle", json!({"checked":false}));
    assert_eq!(
        session.preferences["custom.controls"]["enabled"]["boolean"],
        false
    );
    session.click("Edit address");
    assert_eq!(session.node("Cancel")["kind"], "button");
    session.act("https://default.example", "text", json!({"text":"bad"}));
    session.click("Save");
    assert_eq!(session.node("bad")["error"], "Use HTTPS");
    assert!(session.preferences["custom.controls"]["address"].is_null());
    session.act("bad", "text", json!({"text":"https://edited.example"}));
    session.click("Save");
    assert_eq!(
        session.preferences["custom.controls"]["address"]["text"],
        "https://edited.example"
    );
    let mut reopened = Session::open(session.preferences);
    assert_eq!(reopened.node("Enabled")["checked"], false);
    reopened.click("Edit address");
    reopened.node("https://edited.example");
    reopened.click("Reset");
    assert!(reopened.preferences["custom.controls"]["address"].is_null());
    reopened.click("Choose quality");
    assert_eq!(reopened.node("Auto")["checked"], true);
    reopened.click("High");
    assert_eq!(
        reopened.preferences["custom.controls"]["quality"]["integer"],
        1
    );
    reopened.click("Done");
    assert!(reopened.result["value"]["interface"].is_null());
}
#[test]
fn spinner_selects_guest_values_and_reopens_with_the_saved_position() {
    let mut session = Session::open(json!({}));
    assert_eq!(
        session.preferences["custom.controls"]["preview"]["text"],
        "Balanced"
    );
    session.click("Balanced");
    assert_eq!(session.node("Balanced")["checked"], true);
    assert_eq!(session.node("Data saver")["checked"], false);
    session.act("Playback quality", "back", json!({}));
    assert!(session.preferences["custom.controls"]["playback"].is_null());
    session.click("Balanced");
    session.click("Data saver");
    session.node("Data saver");
    assert_eq!(
        session.preferences["custom.controls"]["preview"]["text"],
        "Data saver"
    );
    session.click("Save playback quality");
    assert_eq!(
        session.preferences["custom.controls"]["playback"]["integer"],
        1
    );
    let mut reopened = Session::open(session.preferences);
    reopened.click("Data saver");
    assert_eq!(reopened.node("Data saver")["checked"], true);
}

#[test]
fn replay_does_not_repeat_writes_over_concurrent_host_edits() {
    let mut session = Session::open(json!({}));
    session.act("Enabled", "toggle", json!({"checked":false}));
    session.preferences["custom.controls"]["enabled"]["boolean"] = json!(true);
    session.preferences["custom.controls"]["newKey"] = json!({"kind":"string","text":"new"});
    session.click("Edit address");
    assert_eq!(
        session.preferences["custom.controls"]["enabled"]["boolean"],
        true
    );
    assert_eq!(
        session.preferences["custom.controls"]["newKey"]["text"],
        "new"
    );
    session.act("Address", "back", json!({}));
    session.node("Enabled");
}
#[test]
fn disabled_and_wrong_control_actions_are_rejected() {
    for (title, kind) in [
        ("Disabled", "click"),
        ("Enabled", "text"),
        ("Guest-defined controls", "click"),
    ] {
        let session = Session::open(json!({}));
        let node = session.node(title);
        let error = execute(
            &session.preferences,
            Some(
                json!({"interaction":{"preferences":session.initial,"actions":[{"id":node["id"],"title":title,"kind":kind,"text":"tampered"}]}}),
            ),
        ).unwrap_err();
        assert_eq!(
            error.code,
            extension_runtime_core::status::Status::ProviderFailure
        );
        let diagnostics: Value =
            serde_json::from_str(error.diagnostics.as_deref().unwrap()).unwrap();
        assert_eq!(diagnostics["error"], error.message);
        assert!(diagnostics.get("preferences").is_none());
    }
}

#[test]
#[ignore = "requires an external extension package"]
fn installed_extension_settings() {
    let path = std::env::var("SETTINGS_PACKAGE").unwrap();
    let class = std::env::var("SETTINGS_PLUGIN").unwrap();
    let package = std::fs::read(path).unwrap();
    let request = json!({"operation":"preferences","pluginClass":class,"useBundledSDK":true,"diagnostics":true,"preferences":std::env::var("SETTINGS_PREFERENCES").ok().and_then(|v|serde_json::from_str::<Value>(&v).ok()),"query":std::env::var("SETTINGS_QUERY").ok()});
    let result = crate::operations::execute(
        &package,
        &[],
        &request,
        &extension_runtime_core::HostCapabilities::default(),
    )
    .unwrap();
    std::fs::write(
        "/tmp/cloudstream-custom-settings-result.json",
        result.to_string(),
    )
    .unwrap();
    assert!(
        result["value"].is_object() && result.get("error").is_none(),
        "{result}"
    );
    if std::env::var("SETTINGS_QUERY").is_err() {
        assert!(result["value"]["interface"].is_object(), "{result}");
    }
}

#[test]
fn shared_or_cyclic_view_trees_are_bounded() {
    let program = extension_runtime_core::PreparedProgram::load(
        PACKAGE,
        &[
            include_bytes!("../../../../../Resources/Cloudstream/cloudstream.dex"),
            include_bytes!("../../../../../Resources/Cloudstream/jackson.dex"),
            include_bytes!("../../../../../Resources/Cloudstream/kotlin-support.dex"),
            include_bytes!("../../../../../Resources/Cloudstream/nicehttp.dex"),
            include_bytes!("../../../../../Resources/Cloudstream/datetime.dex"),
            include_bytes!("../../../../../Resources/Cloudstream/cryptography.dex"),
        ],
    )
    .unwrap();
    let mut runtime = crate::Runtime::prepare_program(&program).unwrap();
    let vm = runtime.context.vm();
    install(vm).unwrap();
    let group = new(vm, "Landroid/widget/LinearLayout;").unwrap();
    add(vm, group, group).unwrap();
    screen(vm, group).unwrap();
    assert!(snapshot(vm).is_err());
}

#[test]
fn portable_plugins_without_android_settings_keep_their_source_controls() {
    let package = include_bytes!("../../../../../Tests/Fixtures/extension-settings-fixture.dex");
    let request = json!({"operation":"preferences","pluginClass":"Lapp/cloudstream/GenericSettingsFixture$CrossPlatformPlugin;","useBundledSDK":true});
    let result = crate::operations::execute(
        package,
        &[],
        &request,
        &extension_runtime_core::HostCapabilities::default(),
    )
    .unwrap();
    assert_eq!(result["value"]["settings"], json!([]));
    assert_eq!(result["value"]["requiresAndroidInterface"], false);
    assert_eq!(result["value"]["restartRequired"], false);
}

#[test]
fn preference_switch_reads_persisted_value_after_reopening_and_respects_other_keys() {
    let mut runtime = crate::Runtime::prepare(PACKAGE, crate::bundled_sdk::BUNDLED_SDK).unwrap();
    let vm = runtime.context.vm();
    install(vm).unwrap();
    preference_fragments::install_controls(vm).unwrap();
    let context = activity(vm, &[]).unwrap();
    let manager = new(vm, "Landroidx/preference/PreferenceManager;").unwrap();
    let make_switch = |vm: &mut Vm, key: &str| {
        let screen = invoke(
            vm,
            manager,
            "createPreferenceScreen",
            "(Landroid/content/Context;)Landroidx/preference/PreferenceScreen;",
            vec![context],
        )
        .unwrap();
        let toggle = new(vm, "Landroidx/preference/SwitchPreferenceCompat;").unwrap();
        invoke(
            vm,
            toggle,
            "<init>",
            "(Landroid/content/Context;)V",
            vec![context],
        )
        .unwrap();
        let name = vm.alloc_string(key);
        invoke(vm, toggle, "setKey", "(Ljava/lang/String;)V", vec![name]).unwrap();
        invoke(
            vm,
            toggle,
            "setDefaultValue",
            "(Ljava/lang/Object;)V",
            vec![JValue::Null],
        )
        .unwrap();
        invoke(
            vm,
            screen,
            "addPreference",
            "(Landroidx/preference/Preference;)Z",
            vec![toggle],
        )
        .unwrap();
        toggle
    };
    let toggle = make_switch(vm, "captions");
    assert_eq!(get(vm, toggle, "checked"), JValue::Int(0));
    preference_fragments::change(vm, toggle, true).unwrap();
    let reopened = make_switch(vm, "captions");
    assert_eq!(get(vm, reopened, "checked"), JValue::Int(1));
    let unrelated = make_switch(vm, "alternate");
    assert_eq!(get(vm, unrelated, "checked"), JValue::Int(0));
    preference_fragments::change(vm, reopened, false).unwrap();
    let restored = make_switch(vm, "captions");
    assert_eq!(get(vm, restored, "checked"), JValue::Int(0));
}

#[test]
fn settings_can_configure_a_package_before_it_registers_any_provider() {
    let run = |operation: &str, preferences: &Value, query: Option<Value>| {
        crate::operations::execute(PACKAGE, &[], &json!({
            "operation":operation, "pluginClass":"Lapp/cloudstream/CustomSettingsFixture$ConfigurablePlugin;",
            "useBundledSDK":true, "diagnostics":true, "preferences":preferences,
            "query":query.map(|value|value.to_string())
        }), &extension_runtime_core::HostCapabilities::default()).unwrap()
    };
    assert_eq!(run("discover", &json!({}), None)["value"], json!([]));
    let opened = run("preferences", &json!({}), None);
    let unchanged = json!({});
    let before = opened.get("preferences").unwrap_or(&unchanged);
    let node = &opened["value"]["interface"]["root"];
    let query = json!({"interaction":{
        "preferences":opened["value"]["interface"]["preferences"],
        "previousActionCount":0,
        "actions":[{"id":node["children"][0]["id"],"title":"Enable configured source","kind":"toggle","checked":true}]
    }});
    let edited = run("preferences", before, Some(query));
    let discovered = run("discover", &edited["preferences"], None);
    assert_eq!(
        discovered["value"].as_array().unwrap().len(),
        1,
        "{discovered}"
    );
    assert_eq!(discovered["value"][0]["name"], "Configured source");
    let empty = crate::operations::execute(PACKAGE, &[], &json!({
        "operation":"discover", "pluginClass":"Lapp/cloudstream/CustomSettingsFixture$EmptyPlugin;",
        "useBundledSDK":true, "diagnostics":true
    }), &extension_runtime_core::HostCapabilities::default()).unwrap_err();
    assert_eq!(empty.message, "plugin registered no providers");
}

#[test]
fn native_preferences_load_with_bundled_sdk() {
    let package = include_bytes!("../../../../../Tests/Fixtures/extension-settings-fixture.dex");
    let request = json!({
        "operation": "preferences",
        "pluginClass": "Lapp/cloudstream/GenericSettingsFixture$PreferencesPlugin;",
        "useBundledSDK": true,
        "preferences": {},
        "diagnostics": true
    });
    let result = crate::operations::execute(
        package,
        &[],
        &request,
        &extension_runtime_core::HostCapabilities::default(),
    )
    .unwrap();
    assert_eq!(
        result["value"]["settings"].as_array().map(Vec::len),
        Some(3),
        "{result}"
    );
}
