use super::*;

#[test]
fn bundled_browser_glue_uses_host_facade_without_android_initializers() {
    let mut dex = dexvm::dex::DexFile::parse(include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../Tests/Fixtures/runtime-fixture.dex"
    )))
    .unwrap();
    let class = dex
        .classes
        .iter()
        .find(|class| dex.type_descriptor(class.class_idx) == "Lapp/cloudstream/RuntimeFixture;")
        .unwrap();
    let type_id = class.class_idx;
    assert!(dex
        .class_data(class)
        .unwrap()
        .is_some_and(|data| !data.direct_methods.is_empty()));
    dex.strings.replace(
        dex.types[type_id as usize] as usize,
        "Landroidx/webkit/WebViewFeature;".into(),
    );
    for by_type in [false, true] {
        let mut vm = Vm::new(vec![dex.clone()], Box::new(std::io::sink())).unwrap();
        let class = if by_type {
            vm.ensure_class_by_type(0, type_id).unwrap()
        } else {
            vm.ensure_class_by_desc("Landroidx/webkit/WebViewFeature;")
                .unwrap()
        };
        assert!(vm.classes[class as usize]
            .methods
            .iter()
            .all(|method| method.native_key.is_some()));
        let feature = vm.alloc_string("DOCUMENT_START_SCRIPT");
        assert_eq!(
            vm.invoke_static(
                "Landroidx/webkit/WebViewFeature;",
                "isFeatureSupported",
                "(Ljava/lang/String;)Z",
                vec![feature]
            )
            .unwrap(),
            JValue::Int(0)
        );
        vm.browser = Some(Rc::new(|_| Ok(r#"{"available":true}"#.parse().unwrap())));
        assert_eq!(
            vm.invoke_static(
                "Landroidx/webkit/WebViewFeature;",
                "isFeatureSupported",
                "(Ljava/lang/String;)Z",
                vec![feature]
            )
            .unwrap(),
            JValue::Int(1)
        );
        let unsupported = vm.alloc_string("SERVICE_WORKER_BASIC_USAGE");
        assert_eq!(
            vm.invoke_static(
                "Landroidx/webkit/WebViewFeature;",
                "isFeatureSupported",
                "(Ljava/lang/String;)Z",
                vec![unsupported]
            )
            .unwrap(),
            JValue::Int(0)
        );
    }
}

#[test]
fn browser_activity_is_stable_and_application_context_survives_gc() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    assert_eq!(dexvm::vm::browser::activity(&mut vm).unwrap(), JValue::Null);
    vm.browser = Some(Rc::new(|_| Ok(r#"{"available":true}"#.parse().unwrap())));
    let activity = dexvm::vm::browser::activity(&mut vm).unwrap();
    let app = call(
        &mut vm,
        activity,
        "getApplicationContext",
        "()Landroid/content/Context;",
        vec![],
    );
    assert_ne!(activity, app);
    let app_class = vm
        .ensure_class_by_desc("Landroid/app/Application;")
        .unwrap();
    assert!(vm
        .is_assignable(vm.arena.objects[app.as_obj() as usize].class, app_class)
        .unwrap());
    vm.gc(&[]);
    assert!(vm.arena.get(app.as_obj()).is_some());
    assert_eq!(dexvm::vm::browser::activity(&mut vm).unwrap(), activity);
    assert_eq!(
        call(&mut vm, activity, "isFinishing", "()Z", vec![]),
        JValue::Int(0)
    );
    call(&mut vm, activity, "finish", "()V", vec![]);
    assert_eq!(
        call(&mut vm, activity, "isFinishing", "()Z", vec![]),
        JValue::Int(1)
    );
}

#[test]
fn browser_dialog_cancel_dismisses_once_and_releases_callback_graph() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let commands = Rc::new(RefCell::new(vec![]));
    let captured = commands.clone();
    vm.browser = Some(Rc::new(move |request| {
        captured.borrow_mut().push(request["command"].clone());
        Ok(
            r#"{"available":true,"session":"fixture","userAgent":"fixture"}"#
                .parse()
                .unwrap(),
        )
    }));
    let activity = dexvm::vm::browser::activity(&mut vm).unwrap();
    let root = instance(&mut vm, "Landroid/widget/LinearLayout;");
    call(
        &mut vm,
        root,
        "<init>",
        "(Landroid/content/Context;)V",
        vec![activity],
    );
    let browser = instance(&mut vm, "Landroid/webkit/WebView;");
    call(
        &mut vm,
        browser,
        "<init>",
        "(Landroid/content/Context;)V",
        vec![activity],
    );
    call(
        &mut vm,
        root,
        "addView",
        "(Landroid/view/View;)V",
        vec![browser],
    );
    assert!(vm
        .invoke_virtual_args(root, "addView", "(Landroid/view/View;)V", vec![root])
        .is_err());
    let dialog = instance(&mut vm, "Landroid/app/Dialog;");
    call(
        &mut vm,
        dialog,
        "<init>",
        "(Landroid/content/Context;)V",
        vec![activity],
    );
    call(
        &mut vm,
        dialog,
        "setContentView",
        "(Landroid/view/View;)V",
        vec![root],
    );
    call(&mut vm, dialog, "show", "()V", vec![]);
    vm.gc(&[]);
    assert!(vm.arena.get(root.as_obj()).is_some());
    assert!(vm.arena.get(dialog.as_obj()).is_some());
    call(&mut vm, dialog, "cancel", "()V", vec![]);
    call(&mut vm, dialog, "cancel", "()V", vec![]);
    assert_eq!(
        commands
            .borrow()
            .iter()
            .filter(|command| command["op"] == "dialog")
            .count(),
        2
    );
    vm.gc(&[]);
    assert!(vm.arena.get(dialog.as_obj()).is_none());
    // An open WebView still owns its containing ViewGroup after the dialog is dismissed.
    assert_eq!(
        call(
            &mut vm,
            browser,
            "getParent",
            "()Landroid/view/ViewParent;",
            vec![]
        ),
        root
    );
    call(&mut vm, browser, "destroy", "()V", vec![]);
    assert!(vm.browser_views.is_empty());
    vm.gc(&[]);
    assert!(vm.arena.get(root.as_obj()).is_none());
}

#[test]
fn dialog_without_browser_does_not_claim_to_render() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let context = instance(&mut vm, "Landroid/content/Context;");
    let dialog = instance(&mut vm, "Landroid/app/Dialog;");
    call(
        &mut vm,
        dialog,
        "<init>",
        "(Landroid/content/Context;)V",
        vec![context],
    );
    let error = vm
        .invoke_virtual_args(dialog, "show", "()V", vec![])
        .unwrap_err();
    assert!(
        matches!(error, JvmError::Uncaught(id) if vm.class_desc_str(vm.arena.objects[id as usize].class) == "java.lang.UnsupportedOperationException")
    );
}

#[test]
fn headless_contexts_do_not_gain_androidx_activity_capabilities() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let context = vm
        .ensure_class_by_desc("Landroid/content/Context;")
        .unwrap();
    let activity = vm.ensure_class_by_desc("Landroid/app/Activity;").unwrap();
    let fragment = vm
        .ensure_class_by_desc("Landroidx/fragment/app/FragmentActivity;")
        .unwrap();
    let compat = vm
        .ensure_class_by_desc("Landroidx/appcompat/app/AppCompatActivity;")
        .unwrap();
    assert!(vm.is_assignable(compat, fragment).unwrap());
    assert!(vm.is_assignable(compat, activity).unwrap());
    assert!(vm.is_assignable(compat, context).unwrap());
    assert!(!vm.is_assignable(context, compat).unwrap());
    assert!(!vm.is_assignable(activity, compat).unwrap());
}
