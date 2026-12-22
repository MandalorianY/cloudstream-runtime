use super::*;

#[test]
fn fragment_lookup_is_manager_scoped_and_tracks_duplicates_and_removal() {
    let mut runtime = crate::Runtime::prepare(PACKAGE, crate::bundled_sdk::BUNDLED_SDK).unwrap();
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
fn dialog_content_with_layout_params_uses_the_settings_tree() {
    let mut runtime = crate::Runtime::prepare(PACKAGE, crate::bundled_sdk::BUNDLED_SDK).unwrap();
    let vm = runtime.context.vm();
    install(vm).unwrap();
    let host = activity(vm, &[]).unwrap();
    let dialog = new(vm, "Landroid/app/Dialog;").unwrap();
    invoke(
        vm,
        dialog,
        "<init>",
        "(Landroid/content/Context;)V",
        vec![host],
    )
    .unwrap();
    let first = new(vm, "Landroid/widget/FrameLayout;").unwrap();
    let next = new(vm, "Landroid/widget/FrameLayout;").unwrap();
    string(vm, next, "text", "Settings dialog content");
    let params = new(vm, "Landroid/view/ViewGroup$LayoutParams;").unwrap();
    invoke(
        vm,
        dialog,
        "setContentView",
        "(Landroid/view/View;)V",
        vec![first],
    )
    .unwrap();
    invoke(
        vm,
        dialog,
        "setContentView",
        "(Landroid/view/View;Landroid/view/ViewGroup$LayoutParams;)V",
        vec![next, params],
    )
    .unwrap();
    assert_eq!(get(vm, next, "params"), params);
    assert_eq!(list(vm, get(vm, dialog, "children")), vec![next]);
    invoke(
        vm,
        dialog,
        "setCanceledOnTouchOutside",
        "(Z)V",
        vec![JValue::Int(1)],
    )
    .unwrap();
    assert_eq!(get(vm, dialog, "outsideCancel"), JValue::Int(1));
    assert_eq!(get(vm, dialog, "cancelable"), JValue::Int(1));
    invoke(
        vm,
        dialog,
        "setCanceledOnTouchOutside",
        "(Z)V",
        vec![JValue::Int(0)],
    )
    .unwrap();
    assert_eq!(get(vm, dialog, "outsideCancel"), JValue::Int(0));
    assert_eq!(get(vm, dialog, "cancelable"), JValue::Int(1));
    invoke(vm, dialog, "show", "()V", vec![]).unwrap();
    assert_eq!(
        snapshot(vm).unwrap()["children"][0]["title"],
        "Settings dialog content"
    );
}

#[test]
fn dialog_window_colors_are_exact_and_local_to_the_guest_window() {
    let mut runtime = crate::Runtime::prepare(PACKAGE, crate::bundled_sdk::BUNDLED_SDK).unwrap();
    let vm = runtime.context.vm();
    install(vm).unwrap();
    let context = activity(vm, &[]).unwrap();
    let mut make_dialog = || {
        let dialog = new(vm, "Landroid/app/Dialog;").unwrap();
        invoke(
            vm,
            dialog,
            "<init>",
            "(Landroid/content/Context;)V",
            vec![context],
        )
        .unwrap();
        let window = invoke(vm, dialog, "getWindow", "()Landroid/view/Window;", vec![]).unwrap();
        (dialog, window)
    };
    let (dialog, window) = make_dialog();
    let (_, other) = make_dialog();
    let attrs = |vm: &mut Vm| {
        invoke(
            vm,
            window,
            "getAttributes",
            "()Landroid/view/WindowManager$LayoutParams;",
            vec![],
        )
        .unwrap()
    };
    let original = attrs(vm);
    for (set, get, color) in [
        (
            "setStatusBarColor",
            "getStatusBarColor",
            0x80ab_cdef_u32 as i32,
        ),
        (
            "setNavigationBarColor",
            "getNavigationBarColor",
            0x0102_0304,
        ),
    ] {
        assert_eq!(
            invoke(vm, window, get, "()I", vec![]).unwrap(),
            JValue::Int(0)
        );
        invoke(vm, window, set, "(I)V", vec![JValue::Int(color)]).unwrap();
        let still_window =
            invoke(vm, dialog, "getWindow", "()Landroid/view/Window;", vec![]).unwrap();
        assert_eq!(
            invoke(vm, still_window, get, "()I", vec![]).unwrap(),
            JValue::Int(color)
        );
        assert_eq!(
            invoke(vm, other, get, "()I", vec![]).unwrap(),
            JValue::Int(0)
        );
    }
    assert_eq!(attrs(vm), original);
}

#[test]
fn browsing_activity_keeps_its_intent_and_owns_one_fragment_manager() {
    let mut runtime = crate::Runtime::prepare(PACKAGE, crate::bundled_sdk::BUNDLED_SDK).unwrap();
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
    let mut runtime = crate::Runtime::prepare(PACKAGE, crate::bundled_sdk::BUNDLED_SDK).unwrap();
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
    let tx = invoke(
        vm,
        manager,
        "beginTransaction",
        "()Landroidx/fragment/app/FragmentTransaction;",
        vec![],
    )
    .unwrap();
    let remove = "(Landroidx/fragment/app/Fragment;)Landroidx/fragment/app/FragmentTransaction;";
    assert_eq!(
        invoke(vm, tx, "remove", remove, vec![fragment]).unwrap(),
        tx
    );
    assert_eq!(get(vm, fragment, "parentFragmentManager"), manager);
    invoke(vm, tx, "commitNow", "()V", vec![]).unwrap();
    assert!(get(vm, fragment, "parentFragmentManager").is_null_ref());
    assert!(list(vm, get(vm, manager, "activeFragments")).is_empty());
    assert!(installed_activity(vm).is_none());
}

#[test]
fn dialog_theme_is_inherited_and_local_to_the_fragment() {
    let mut runtime = crate::Runtime::prepare(PACKAGE, crate::bundled_sdk::BUNDLED_SDK).unwrap();
    let vm = runtime.context.vm();
    install(vm).unwrap();
    let dialog = new(vm, "Landroidx/fragment/app/DialogFragment;").unwrap();
    let sheet = new(
        vm,
        "Lcom/google/android/material/bottomsheet/BottomSheetDialogFragment;",
    )
    .unwrap();
    let theme = |vm: &mut Vm, fragment| invoke(vm, fragment, "getTheme", "()I", vec![]).unwrap();
    assert_eq!(theme(vm, sheet), JValue::Int(0));
    invoke(
        vm,
        sheet,
        "setStyle",
        "(II)V",
        vec![JValue::Int(0), JValue::Int(42)],
    )
    .unwrap();
    assert_eq!(theme(vm, sheet), JValue::Int(42));
    assert_eq!(theme(vm, dialog), JValue::Int(0));
}
