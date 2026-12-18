use super::*;

const PACKAGE: &[u8] = include_bytes!("../../../../../Tests/Fixtures/custom-settings.cs3");

struct Session {
    preferences: Value,
    initial: Value,
    actions: Vec<Value>,
    result: Value,
}
impl Session {
    fn open(preferences: Value) -> Self {
        let result = execute(&preferences, None);
        assert!(result.get("error").is_none(), "{result}");
        Self {
            preferences: result["preferences"].clone(),
            initial: result["value"]["interface"]["preferences"].clone(),
            actions: vec![],
            result,
        }
    }
    fn node(&self, title: &str) -> Value {
        fn find(value: &Value, title: &str) -> Option<Value> {
            if value["title"] == title {
                return Some(value.clone());
            }
            value["children"]
                .as_array()?
                .iter()
                .find_map(|child| find(child, title))
        }
        find(&self.result["value"]["interface"]["root"], title)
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
        );
        assert!(self.result.get("error").is_none(), "{}", self.result);
        self.preferences = self.result["preferences"].clone();
    }
    fn click(&mut self, title: &str) {
        self.act(title, "click", json!({}));
    }
}
fn execute(preferences: &Value, query: Option<Value>) -> Value {
    let request = json!({"operation":"preferences","pluginClass":"Lapp/cloudstream/CustomSettingsFixture;","useBundledSDK":true,"diagnostics":true,"preferences":preferences,"query":query.map(|q|q.to_string())});
    crate::operations::execute(
        PACKAGE,
        &[],
        &request,
        &extension_runtime_core::HostCapabilities::default(),
    )
    .unwrap()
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
        let result = execute(
            &session.preferences,
            Some(
                json!({"interaction":{"preferences":session.initial,"actions":[{"id":node["id"],"title":title,"kind":kind,"text":"tampered"}]}}),
            ),
        );
        assert!(result["error"].is_string(), "{result}");
        assert!(result.get("preferences").is_none());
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
}

#[test]
fn headless_settings_preserve_layout_rules_and_scope_child_managers() {
    let mut runtime = crate::Runtime::prepare(PACKAGE, crate::operations::BUNDLED_SDK).unwrap();
    let vm = runtime.context.vm();
    install(vm).unwrap();
    let params = new(vm, "Landroid/widget/RelativeLayout$LayoutParams;").unwrap();
    let rule = JValue::Int(3);
    invoke(vm, params, "addRule", "(II)V", vec![rule, JValue::Int(42)]).unwrap();
    assert_eq!(
        invoke(vm, params, "getRule", "(I)I", vec![rule]).unwrap(),
        JValue::Int(42)
    );
    invoke(vm, params, "removeRule", "(I)V", vec![rule]).unwrap();
    assert_eq!(
        invoke(vm, params, "getRule", "(I)I", vec![rule]).unwrap(),
        JValue::Int(0)
    );

    let resources = new(vm, "Landroid/content/res/Resources;").unwrap();
    let config = invoke(
        vm,
        resources,
        "getConfiguration",
        "()Landroid/content/res/Configuration;",
        vec![],
    )
    .unwrap();
    assert_eq!(
        vm.instance_field(config.as_obj(), "uiMode"),
        Some(JValue::Int(1))
    );

    let a = new(vm, "Landroidx/fragment/app/Fragment;").unwrap();
    let b = new(vm, "Landroidx/fragment/app/Fragment;").unwrap();
    let mut manager = |owner| {
        invoke(
            vm,
            owner,
            "getChildFragmentManager",
            "()Landroidx/fragment/app/FragmentManager;",
            vec![],
        )
        .unwrap()
    };
    assert_eq!(manager(a), manager(a));
    assert_ne!(manager(a), manager(b));
}

#[test]
fn radio_selection_and_typeface_state_are_local_to_each_control() {
    let mut runtime = crate::Runtime::prepare(PACKAGE, crate::operations::BUNDLED_SDK).unwrap();
    let vm = runtime.context.vm();
    install(vm).unwrap();
    let group = new(vm, "Landroid/widget/RadioGroup;").unwrap();
    let a = new(vm, "Landroid/widget/RadioButton;").unwrap();
    let b = new(vm, "Landroid/widget/RadioButton;").unwrap();
    add(vm, group, a).unwrap();
    add(vm, group, b).unwrap();
    assert_ne!(get(vm, a, "viewId"), get(vm, b, "viewId"));
    let tree = node(vm, group, 0, &mut Default::default(), &mut 0).unwrap();
    assert_eq!(tree["children"][0]["selectionRole"], "radio");
    assert!(tree.get("selectionRole").is_none());
    for child in [a, b] {
        invoke(vm, child, "setChecked", "(Z)V", vec![JValue::Int(1)]).unwrap();
        assert_eq!(
            invoke(vm, group, "getCheckedRadioButtonId", "()I", vec![]).unwrap(),
            get(vm, child, "viewId")
        );
    }
    assert_eq!(get(vm, a, "checked"), JValue::Int(0));
    invoke(vm, group, "clearCheck", "()V", vec![]).unwrap();
    assert_eq!(get(vm, b, "checked"), JValue::Int(0));
    invoke(
        vm,
        a,
        "setTypeface",
        "(Landroid/graphics/Typeface;I)V",
        vec![JValue::Null, JValue::Int(3)],
    )
    .unwrap();
    for (child, style) in [(a, 3), (b, 0)] {
        let face = invoke(
            vm,
            child,
            "getTypeface",
            "()Landroid/graphics/Typeface;",
            vec![],
        )
        .unwrap();
        assert_eq!(
            invoke(vm, face, "getStyle", "()I", vec![]).unwrap(),
            JValue::Int(style)
        );
    }
}

#[test]
fn preference_switch_reads_persisted_value_after_reopening_and_respects_other_keys() {
    let mut runtime = crate::Runtime::prepare(PACKAGE, crate::operations::BUNDLED_SDK).unwrap();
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
fn property_animations_commit_only_the_requested_final_values() {
    let mut runtime = crate::Runtime::prepare(PACKAGE, crate::operations::BUNDLED_SDK).unwrap();
    let vm = runtime.context.vm();
    install(vm).unwrap();
    let view = new(vm, "Landroid/widget/LinearLayout;").unwrap();
    let animation = invoke(
        vm,
        view,
        "animate",
        "()Landroid/view/ViewPropertyAnimator;",
        vec![],
    )
    .unwrap();
    invoke(
        vm,
        animation,
        "alpha",
        "(F)Landroid/view/ViewPropertyAnimator;",
        vec![JValue::Float(0.5)],
    )
    .unwrap();
    assert_eq!(
        invoke(vm, view, "getAlpha", "()F", vec![]).unwrap(),
        JValue::Float(1.0)
    );
    invoke(vm, animation, "start", "()V", vec![]).unwrap();
    assert_eq!(
        invoke(vm, view, "getAlpha", "()F", vec![]).unwrap(),
        JValue::Float(0.5)
    );
    assert_eq!(
        invoke(vm, view, "getScaleX", "()F", vec![]).unwrap(),
        JValue::Float(1.0)
    );
}

#[test]
fn android_view_state_and_layer_properties_are_independent() {
    let mut runtime = crate::Runtime::prepare(PACKAGE, crate::operations::BUNDLED_SDK).unwrap();
    let vm = runtime.context.vm();
    install(vm).unwrap();
    let view = new(vm, "Landroid/widget/LinearLayout;").unwrap();
    invoke(vm, view, "setPressed", "(Z)V", vec![JValue::Int(1)]).unwrap();
    assert_eq!(
        invoke(vm, view, "isPressed", "()Z", vec![]).unwrap(),
        JValue::Int(1)
    );
    let curve = new(vm, "Landroid/view/animation/DecelerateInterpolator;").unwrap();
    invoke(vm, curve, "<init>", "()V", vec![]).unwrap();
    assert_eq!(
        invoke(
            vm,
            curve,
            "getInterpolation",
            "(F)F",
            vec![JValue::Float(0.5)]
        )
        .unwrap(),
        JValue::Float(0.75)
    );
    let layers = new(vm, "Landroid/graphics/drawable/LayerDrawable;").unwrap();
    let items = array(vm, vec![JValue::Null, JValue::Null]).unwrap();
    invoke(
        vm,
        layers,
        "<init>",
        "([Landroid/graphics/drawable/Drawable;)V",
        vec![items],
    )
    .unwrap();
    invoke(
        vm,
        layers,
        "setLayerInset",
        "(IIIII)V",
        (1..=5).map(JValue::Int).collect(),
    )
    .unwrap();
    for (index, expected) in [(0, 0), (1, 5)] {
        assert_eq!(
            invoke(
                vm,
                layers,
                "getLayerInsetBottom",
                "(I)I",
                vec![JValue::Int(index)]
            )
            .unwrap(),
            JValue::Int(expected)
        );
    }
}

#[test]
fn fragment_lookup_is_manager_scoped_and_tracks_duplicates_and_removal() {
    let mut runtime = crate::Runtime::prepare(PACKAGE, crate::operations::BUNDLED_SDK).unwrap();
    let vm = runtime.context.vm();
    install(vm).unwrap();
    let first = new(vm, "Landroidx/fragment/app/FragmentManager;").unwrap();
    let second = new(vm, "Landroidx/fragment/app/FragmentManager;").unwrap();
    let a = new(vm, "Landroidx/fragment/app/Fragment;").unwrap();
    let b = new(vm, "Landroidx/fragment/app/Fragment;").unwrap();
    let tag = vm.alloc_string("settings-dialog");
    let find = |vm: &mut Vm, manager, name| {
        invoke(
            vm,
            manager,
            "findFragmentByTag",
            "(Ljava/lang/String;)Landroidx/fragment/app/Fragment;",
            vec![name],
        )
        .unwrap()
    };
    assert_eq!(find(vm, first, tag), JValue::Null);
    transactions::attach(vm, first, a, tag).unwrap();
    assert_eq!(find(vm, first, tag), a);
    assert_eq!(find(vm, second, tag), JValue::Null);
    assert_eq!(find(vm, first, JValue::Null), JValue::Null);
    transactions::attach(vm, first, b, tag).unwrap();
    assert_eq!(find(vm, first, tag), b);
    transactions::detach(vm, b).unwrap();
    assert_eq!(find(vm, first, tag), a);
    transactions::detach(vm, a).unwrap();
    assert_eq!(find(vm, first, tag), JValue::Null);
    transactions::attach(vm, second, a, tag).unwrap();
    assert_eq!(find(vm, second, tag), a);
}

#[test]
fn dialog_fragment_callbacks_keep_secure_fields_and_persist_without_provider_identity() {
    fn open(preferences: Value, interaction: Option<Value>) -> Value {
        let request = json!({"operation":"preferences", "pluginClass":"Lapp/cloudstream/CustomSettingsFixture$DialogPlugin;",
            "useBundledSDK":true, "preferences":preferences, "query":interaction.map(|v| v.to_string())});
        crate::operations::execute(
            PACKAGE,
            &[],
            &request,
            &extension_runtime_core::HostCapabilities::default(),
        )
        .unwrap()
    }
    fn find<'a>(node: &'a Value, key: &str, value: &str) -> Option<&'a Value> {
        if node[key] == value {
            return Some(node);
        }
        node["children"]
            .as_array()?
            .iter()
            .find_map(|child| find(child, key, value))
    }
    let result = open(json!({}), None);
    assert!(result.get("error").is_none(), "{result}");
    let interface = &result["value"]["interface"];
    assert!(
        find(&interface["root"], "title", "Shown and started").is_some(),
        "{result}"
    );
    let secret = find(&interface["root"], "hint", "Secret").unwrap();
    assert_eq!(secret["kind"], "password");
    let toggle = find(&interface["root"], "title", "Remember choice").unwrap();
    let interaction = json!({"interaction":{"preferences":interface["preferences"],"actions":[
        {"id":toggle["id"],"title":"Remember choice","kind":"toggle","checked":true}
    ],"previousActionCount":0}});
    let saved = open(result["preferences"].clone(), Some(interaction));
    assert!(saved.get("error").is_none(), "{saved}");
    let reopened = open(saved["preferences"].clone(), None);
    assert_eq!(
        find(
            &reopened["value"]["interface"]["root"],
            "title",
            "Remember choice"
        )
        .unwrap()["checked"],
        true
    );
}

#[test]
fn input_types_and_forward_focus_are_per_view_not_name_based() {
    let mut runtime = crate::Runtime::prepare(PACKAGE, crate::operations::BUNDLED_SDK).unwrap();
    let vm = runtime.context.vm();
    install(vm).unwrap();
    let field = new(vm, "Landroid/widget/EditText;").unwrap();
    for (input, expected) in [
        (0x81, "password"),
        (0xE1, "password"),
        (0x12, "password"),
        (0x21, "text"),
        (0x91, "password"),
    ] {
        let field = new(vm, "Landroid/widget/EditText;").unwrap();
        invoke(vm, field, "setInputType", "(I)V", vec![JValue::Int(input)]).unwrap();
        assert_eq!(text(vm, get(vm, field, "kind")), expected);
        assert_eq!(
            invoke(vm, field, "getInputType", "()I", vec![]).unwrap(),
            JValue::Int(input)
        );
    }
    invoke(vm, field, "setSaveEnabled", "(Z)V", vec![JValue::Int(0)]).unwrap();
    assert_eq!(
        invoke(vm, field, "isSaveEnabled", "()Z", vec![]).unwrap(),
        JValue::Int(0)
    );
    let other = new(vm, "Landroid/widget/EditText;").unwrap();
    let directions = ["Forward", "Up", "Down", "Left", "Right"];
    for (i, direction) in directions.iter().enumerate() {
        let setter = format!("setNextFocus{direction}Id");
        invoke(vm, field, &setter, "(I)V", vec![JValue::Int(42 + i as i32)]).unwrap();
    }
    for (i, direction) in directions.iter().enumerate() {
        let getter = format!("getNextFocus{direction}Id");
        for (view, expected) in [(field, 42 + i as i32), (other, -1)] {
            assert_eq!(
                invoke(vm, view, &getter, "()I", vec![]).unwrap(),
                JValue::Int(expected),
            );
        }
    }
}

#[test]
fn password_transformation_masks_existing_text_without_clearing_it() {
    const SECRET: &str = "dummy-private-fixture-input";
    let mut runtime = crate::Runtime::prepare(PACKAGE, crate::operations::BUNDLED_SDK).unwrap();
    let vm = runtime.context.vm();
    install(vm).unwrap();
    let field = new(vm, "Landroid/widget/EditText;").unwrap();
    invoke(vm, field, "setInputType", "(I)V", vec![JValue::Int(1)]).unwrap();
    let method = |vm: &mut Vm| vm.invoke_static(
        "Landroid/text/method/PasswordTransformationMethod;",
        "getInstance", "()Landroid/text/method/PasswordTransformationMethod;", vec![],
    ).unwrap();
    let transformation = method(vm);
    assert_eq!(transformation, method(vm));
    assert!(!transformation.is_null_ref());
    invoke(vm, field, "setTransformationMethod",
        "(Landroid/text/method/TransformationMethod;)V", vec![transformation]).unwrap();
    for key in ["text", "error", "hint"] { string(vm, field, key, SECRET); }
    let root = roots(vm).unwrap();
    vm.classes[root as usize].statics[1] = field;

    let report = node(vm, field, 0, &mut Default::default(), &mut 0).unwrap();
    assert_eq!(report["kind"], "password");
    assert_eq!(report["title"], "");
    assert!(!report.to_string().contains(SECRET));
    assert!(text(vm, get(vm, field, "text")) == SECRET);
    let id = report["id"].as_u64().unwrap();
    // Opening the view is read-only. Only a submitted, explicit clear mutates it.
    act(vm, &json!({"kind":"text","id":id,"title":"","text":""})).unwrap();
    assert!(text(vm, get(vm, field, "text")).is_empty());

    invoke(vm, field, "setTransformationMethod",
        "(Landroid/text/method/TransformationMethod;)V", vec![JValue::Null]).unwrap();
    assert_eq!(text(vm, get(vm, field, "kind")), "password");
    let plain = new(vm, "Landroid/widget/EditText;").unwrap();
    invoke(vm, plain, "setInputType", "(I)V", vec![JValue::Int(1)]).unwrap();
    assert_eq!(text(vm, get(vm, plain, "kind")), "text");
}

#[test]
fn autocomplete_keeps_free_text_and_selects_suggestions_once() {
    const CLASS: &str = "Landroid/widget/AutoCompleteTextView;";
    const ADAPTER: &str = "Landroid/widget/ArrayAdapter;";
    const WATCHER: &str = "Lapp/cloudstream/AutocompleteFixtureWatcher;";
    const SET_ADAPTER: &str = "(Landroid/widget/ListAdapter;)V";
    const SECRET: &str = "private-dummy-fixture";
    let mut runtime = crate::Runtime::prepare(PACKAGE, crate::operations::BUNDLED_SDK).unwrap();
    let vm = runtime.context.vm();
    install(vm).unwrap();
    let host = activity(vm, &[]).unwrap();
    let root = new(vm, "Landroid/widget/LinearLayout;").unwrap();
    let editor = new(vm, CLASS).unwrap();
    invoke(vm, editor, "<init>", "(Landroid/content/Context;)V", vec![host]).unwrap();
    let edit_text = vm.ensure_class_by_desc("Landroid/widget/EditText;").unwrap();
    assert!(vm.is_assignable(vm.object_class(editor).unwrap(), edit_text).unwrap());
    let password = new(vm, "Landroid/widget/EditText;").unwrap();
    invoke(vm, password, "setInputType", "(I)V", vec![JValue::Int(0x81)]).unwrap();
    string(vm, password, "text", SECRET);
    add(vm, root, editor).unwrap();
    add(vm, root, password).unwrap();
    screen(vm, root).unwrap();

    vm.define_host_class(WATCHER).unwrap();
    register_methods(vm, WATCHER, true, &[
        ("beforeTextChanged", "(Ljava/lang/CharSequence;III)V", |_, _| Ok(JValue::Null)),
        ("onTextChanged", "(Ljava/lang/CharSequence;III)V", |vm, a| {
            let count = get(vm, a[0], "changes").as_int();
            set(vm, a[0], "changes", JValue::Int(count + 1));
            Ok(JValue::Null)
        }),
        ("afterTextChanged", "(Landroid/text/Editable;)V", |_, _| Ok(JValue::Null)),
    ]).unwrap();
    let watcher = new(vm, WATCHER).unwrap();
    invoke(vm, editor, "addTextChangedListener", "(Landroid/text/TextWatcher;)V", vec![watcher]).unwrap();
    let change = |vm: &mut Vm, row: &Value, kind: &str| {
        act(vm, &json!({"kind":kind,"id":row["id"],"title":row["title"],"text":"custom-model"}))
    };
    let start = snapshot(vm).unwrap();
    assert_eq!(start["children"][0]["kind"], "text");
    assert_eq!(start["children"][0]["clickable"], false);
    change(vm, &start["children"][0], "text").unwrap();
    assert_eq!(get(vm, watcher, "changes").as_int(), 1);

    let adapter = new(vm, ADAPTER).unwrap();
    let models = vec![vm.alloc_string("model-a"), vm.alloc_string("model-b")];
    let models = array(vm, models).unwrap();
    invoke(vm, adapter, "<init>", "(Landroid/content/Context;ILjava/util/List;)V",
        vec![host, JValue::Int(0), models]).unwrap();
    invoke(vm, editor, "setThreshold", "(I)V", vec![JValue::Int(0)]).unwrap();
    invoke(vm, editor, "setDropDownWidth", "(I)V", vec![JValue::Int(-1)]).unwrap();
    invoke(vm, editor, "setAdapter", SET_ADAPTER, vec![adapter]).unwrap();
    assert_eq!(invoke(vm, editor, "getAdapter", "()Landroid/widget/ListAdapter;", vec![]).unwrap(), adapter);
    let updated = snapshot(vm).unwrap();
    let field = &updated["children"][0];
    assert_eq!(field["title"], "custom-model");
    assert_eq!(field["clickable"], true);
    change(vm, field, "click").unwrap();
    let menu = snapshot(vm).unwrap();
    assert_eq!(menu["children"][0]["title"], "model-a");
    assert_eq!(menu["children"][1]["title"], "model-b");
    assert!(!menu.to_string().contains(SECRET));
    change(vm, &menu["children"][1], "click").unwrap();
    let result = snapshot(vm).unwrap();
    assert_eq!(result["children"][0]["title"], "model-b");
    assert_eq!(get(vm, watcher, "changes").as_int(), 2);
    assert_eq!(result["children"][1]["kind"], "password");
    assert!(!result.to_string().contains(SECRET));
    assert!(change(vm, &menu["children"][1], "click").is_err());

    invoke(vm, editor, "showDropDown", "()V", vec![]).unwrap();
    let outdated = snapshot(vm).unwrap();
    invoke(vm, editor, "setAdapter", SET_ADAPTER, vec![JValue::Null]).unwrap();
    let cleared = snapshot(vm).unwrap();
    assert_eq!(cleared["children"][0]["clickable"], false);
    assert_eq!(cleared["children"][0]["title"], "model-b");
    assert!(change(vm, &outdated["children"][0], "click").is_err());
    assert_eq!(get(vm, watcher, "changes").as_int(), 2);

    invoke(vm, editor, "setAdapter", SET_ADAPTER, vec![adapter]).unwrap();
    invoke(vm, editor, "showDropDown", "()V", vec![]).unwrap();
    invoke(vm, editor, "setInputType", "(I)V", vec![JValue::Int(0x81)]).unwrap();
    let masked = snapshot(vm).unwrap();
    assert_eq!(masked["children"][0]["kind"], "password");
    assert_eq!(masked["children"][0]["title"], "");
    assert_eq!(masked["children"][0]["clickable"], false);
    invoke(vm, editor, "showDropDown", "()V", vec![]).unwrap();
    assert_eq!(snapshot(vm).unwrap(), masked);
}

#[test]
fn dialog_content_with_layout_params_uses_the_settings_tree() {
    let mut runtime = crate::Runtime::prepare(PACKAGE, crate::operations::BUNDLED_SDK).unwrap();
    let vm = runtime.context.vm();
    install(vm).unwrap();
    let host = activity(vm, &[]).unwrap();
    let dialog = new(vm, "Landroid/app/Dialog;").unwrap();
    invoke(vm, dialog, "<init>", "(Landroid/content/Context;)V", vec![host]).unwrap();
    let first = new(vm, "Landroid/widget/FrameLayout;").unwrap();
    let next = new(vm, "Landroid/widget/FrameLayout;").unwrap();
    string(vm, next, "text", "Settings dialog content");
    let params = new(vm, "Landroid/view/ViewGroup$LayoutParams;").unwrap();
    invoke(vm, dialog, "setContentView", "(Landroid/view/View;)V", vec![first]).unwrap();
    invoke(vm, dialog, "setContentView", "(Landroid/view/View;Landroid/view/ViewGroup$LayoutParams;)V", vec![next, params]).unwrap();
    assert_eq!(get(vm, next, "params"), params);
    assert_eq!(list(vm, get(vm, dialog, "children")), vec![next]);
    invoke(vm, dialog, "setCanceledOnTouchOutside", "(Z)V", vec![JValue::Int(1)]).unwrap();
    assert_eq!(get(vm, dialog, "outsideCancel"), JValue::Int(1));
    assert_eq!(get(vm, dialog, "cancelable"), JValue::Int(1));
    invoke(vm, dialog, "setCanceledOnTouchOutside", "(Z)V", vec![JValue::Int(0)]).unwrap();
    assert_eq!(get(vm, dialog, "outsideCancel"), JValue::Int(0));
    assert_eq!(get(vm, dialog, "cancelable"), JValue::Int(1));
    invoke(vm, dialog, "show", "()V", vec![]).unwrap();
    assert_eq!(snapshot(vm).unwrap()["children"][0]["title"], "Settings dialog content");
}

#[test]
fn dialog_window_colors_are_exact_and_local_to_the_guest_window() {
    let mut runtime = crate::Runtime::prepare(PACKAGE, crate::operations::BUNDLED_SDK).unwrap();
    let vm = runtime.context.vm();
    install(vm).unwrap();
    let context = activity(vm, &[]).unwrap();
    let mut make_dialog = || {
        let dialog = new(vm, "Landroid/app/Dialog;").unwrap();
        invoke(vm, dialog, "<init>", "(Landroid/content/Context;)V", vec![context]).unwrap();
        let window = invoke(vm, dialog, "getWindow", "()Landroid/view/Window;", vec![]).unwrap();
        (dialog, window)
    };
    let (dialog, window) = make_dialog();
    let (_, other) = make_dialog();
    let attrs = |vm: &mut Vm| {
        invoke(vm, window, "getAttributes", "()Landroid/view/WindowManager$LayoutParams;", vec![]).unwrap()
    };
    let original = attrs(vm);
    for (set, get, color) in [
        ("setStatusBarColor", "getStatusBarColor", 0x80ab_cdef_u32 as i32),
        ("setNavigationBarColor", "getNavigationBarColor", 0x0102_0304),
    ] {
        assert_eq!(invoke(vm, window, get, "()I", vec![]).unwrap(), JValue::Int(0));
        invoke(vm, window, set, "(I)V", vec![JValue::Int(color)]).unwrap();
        let still_window = invoke(vm, dialog, "getWindow", "()Landroid/view/Window;", vec![]).unwrap();
        assert_eq!(invoke(vm, still_window, get, "()I", vec![]).unwrap(), JValue::Int(color));
        assert_eq!(invoke(vm, other, get, "()I", vec![]).unwrap(), JValue::Int(0));
    }
    assert_eq!(attrs(vm), original);
}

#[test]
fn horizontal_scroll_fading_flags_are_independent_and_per_view() {
    let mut runtime = crate::Runtime::prepare(PACKAGE, crate::operations::BUNDLED_SDK).unwrap();
    let vm = runtime.context.vm();
    install(vm).unwrap();
    let view = new(vm, "Landroid/widget/HorizontalScrollView;").unwrap();
    let other = new(vm, "Landroid/widget/HorizontalScrollView;").unwrap();
    let horizontal = |vm: &mut Vm, view| {
        invoke(vm, view, "isHorizontalFadingEdgeEnabled", "()Z", vec![]).unwrap()
    };
    assert_eq!(horizontal(vm, view), JValue::Int(0));
    invoke(vm, view, "setHorizontalFadingEdgeEnabled", "(Z)V", vec![JValue::Int(1)]).unwrap();
    assert_eq!(horizontal(vm, view), JValue::Int(1));
    assert_eq!(horizontal(vm, other), JValue::Int(0));
    assert_eq!(invoke(vm, view, "isVerticalFadingEdgeEnabled", "()Z", vec![]).unwrap(), JValue::Int(0));
    invoke(vm, view, "setHorizontalFadingEdgeEnabled", "(Z)V", vec![JValue::Int(0)]).unwrap();
    assert_eq!(horizontal(vm, view), JValue::Int(0));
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
    assert!(opened.get("error").is_none(), "{opened}");
    let node = &opened["value"]["interface"]["root"];
    let query = json!({"interaction":{
        "preferences":opened["value"]["interface"]["preferences"],
        "previousActionCount":0,
        "actions":[{"id":node["children"][0]["id"],"title":"Enable configured source","kind":"toggle","checked":true}]
    }});
    let edited = run("preferences", &opened["preferences"], Some(query));
    assert!(edited.get("error").is_none(), "{edited}");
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
    }), &extension_runtime_core::HostCapabilities::default()).unwrap();
    assert_eq!(empty["error"], "plugin registered no providers");
}

#[test]
fn provider_text_views_accept_typefaces_without_installing_settings() {
    let mut runtime = crate::Runtime::prepare(PACKAGE, crate::operations::BUNDLED_SDK).unwrap();
    let vm = runtime.context.vm();
    install_prompt_styles(vm).unwrap();
    let text = allocate(vm, "Landroid/widget/TextView;").unwrap();
    let face = invoke(
        vm,
        text,
        "getTypeface",
        "()Landroid/graphics/Typeface;",
        vec![],
    )
    .unwrap();
    let other = allocate(vm, "Landroid/widget/TextView;").unwrap();
    invoke(
        vm,
        other,
        "setTypeface",
        "(Landroid/graphics/Typeface;)V",
        vec![face],
    )
    .unwrap();
    assert_eq!(
        invoke(
            vm,
            other,
            "getTypeface",
            "()Landroid/graphics/Typeface;",
            vec![]
        )
        .unwrap(),
        face
    );
    assert!(installed_activity(vm).is_none());
}

#[test]
fn browsing_activity_keeps_its_intent_and_owns_one_fragment_manager() {
    let mut runtime = crate::Runtime::prepare(PACKAGE, crate::operations::BUNDLED_SDK).unwrap();
    let vm = runtime.context.vm();
    install_prompt_styles(vm).unwrap();
    let intent = vm.alloc_string("intent");
    let activity = vm
        .alloc_native(
            "Landroidx/appcompat/app/AppCompatActivity;",
            Native::Activity {
                intent,
                window: JValue::Null,
                content_view: JValue::Null,
                focused_view: JValue::Null,
                requested_orientation: -1,
                fragment_manager: JValue::Null,
                finished: false,
            },
        )
        .unwrap();
    let manager = |vm: &mut Vm| {
        invoke(
            vm,
            activity,
            "getSupportFragmentManager",
            "()Landroidx/fragment/app/FragmentManager;",
            vec![],
        )
        .unwrap()
    };
    let first = manager(vm);
    assert_eq!(manager(vm), first);
    assert_eq!(get(vm, first, "owner"), activity);
    assert_eq!(
        invoke(
            vm,
            activity,
            "getIntent",
            "()Landroid/content/Intent;",
            vec![]
        )
        .unwrap(),
        intent
    );
    let tag = vm.alloc_string("nothing attached");
    assert!(invoke(
        vm,
        first,
        "findFragmentByTag",
        "(Ljava/lang/String;)Landroidx/fragment/app/Fragment;",
        vec![tag]
    )
    .unwrap()
    .is_null_ref());
    assert_eq!(
        invoke(vm, first, "isDestroyed", "()Z", vec![]).unwrap(),
        JValue::Int(0)
    );
    let tx = invoke(
        vm,
        first,
        "beginTransaction",
        "()Landroidx/fragment/app/FragmentTransaction;",
        vec![],
    )
    .unwrap();
    assert_eq!(get(vm, tx, "manager"), first);
    assert_eq!(
        invoke(vm, tx, "commit", "()I", vec![]).unwrap(),
        JValue::Int(-1)
    );
    assert!(invoke(vm, tx, "commit", "()I", vec![]).is_err());
    invoke(vm, activity, "finish", "()V", vec![]).unwrap();
    assert_eq!(
        invoke(vm, first, "isDestroyed", "()Z", vec![]).unwrap(),
        JValue::Int(1)
    );
    assert!(installed_activity(vm).is_none());
}

#[test]
fn tagged_browsing_transactions_keep_context_local_and_roll_back_unavailable_dialogs() {
    let mut runtime = crate::Runtime::prepare(PACKAGE, crate::operations::BUNDLED_SDK).unwrap();
    let vm = runtime.context.vm();
    install_prompt_styles(vm).unwrap();
    let manager = allocate(vm, "Landroidx/fragment/app/FragmentManager;").unwrap();
    let owner = allocate(vm, "Landroidx/appcompat/app/AppCompatActivity;").unwrap();
    set(vm, manager, "owner", owner);
    let add = |vm: &mut Vm, fragment, tag| {
        let tx = invoke(
            vm,
            manager,
            "beginTransaction",
            "()Landroidx/fragment/app/FragmentTransaction;",
            vec![],
        )
        .unwrap();
        let sig = "(Landroidx/fragment/app/Fragment;Ljava/lang/String;)Landroidx/fragment/app/FragmentTransaction;";
        assert_eq!(invoke(vm, tx, "add", sig, vec![fragment, tag]).unwrap(), tx);
        assert!(get(vm, fragment, "parentFragmentManager").is_null_ref());
        invoke(vm, tx, "commitAllowingStateLoss", "()I", vec![])
    };
    let fragment = allocate(vm, "Landroidx/fragment/app/Fragment;").unwrap();
    let tag = vm.alloc_string("example");
    let resources = |vm: &mut Vm| {
        invoke(
            vm,
            fragment,
            "getResources",
            "()Landroid/content/res/Resources;",
            vec![],
        )
    };
    assert!(matches!(resources(vm), Err(NatErr::Throw(_))));
    add(vm, fragment, tag).unwrap();
    let package_resources = resources(vm).unwrap();
    assert!(!invoke(
        vm,
        package_resources,
        "getDisplayMetrics",
        "()Landroid/util/DisplayMetrics;",
        vec![]
    )
    .unwrap()
    .is_null_ref());
    assert_eq!(
        invoke(
            vm,
            fragment,
            "requireContext",
            "()Landroid/content/Context;",
            vec![]
        )
        .unwrap(),
        owner
    );
    let dialog = allocate(vm, "Landroidx/fragment/app/DialogFragment;").unwrap();
    let bundle = allocate(vm, "Landroid/os/Bundle;").unwrap();
    invoke(
        vm,
        dialog,
        "setArguments",
        "(Landroid/os/Bundle;)V",
        vec![bundle],
    )
    .unwrap();
    assert_eq!(
        invoke(
            vm,
            dialog,
            "requireArguments",
            "()Landroid/os/Bundle;",
            vec![]
        )
        .unwrap(),
        bundle
    );
    assert!(invoke(
        vm,
        fragment,
        "getArguments",
        "()Landroid/os/Bundle;",
        vec![]
    )
    .unwrap()
    .is_null_ref());
    assert!(matches!(add(vm, dialog, tag), Err(NatErr::Throw(_))));
    assert!(get(vm, dialog, "parentFragmentManager").is_null_ref());
    assert!(get(vm, dialog, "dialogInstance").is_null_ref());
    assert_eq!(
        list(vm, get(vm, manager, "activeFragments")),
        vec![fragment]
    );
    assert!(installed_activity(vm).is_none());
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
