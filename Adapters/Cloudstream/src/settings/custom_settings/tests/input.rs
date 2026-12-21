use super::*;

#[test]
fn input_types_and_forward_focus_are_per_view_not_name_based() {
    let mut runtime = crate::Runtime::prepare(PACKAGE, crate::bundled_sdk::BUNDLED_SDK).unwrap();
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
    let mut runtime = crate::Runtime::prepare(PACKAGE, crate::bundled_sdk::BUNDLED_SDK).unwrap();
    let vm = runtime.context.vm();
    install(vm).unwrap();
    let field = new(vm, "Landroid/widget/EditText;").unwrap();
    invoke(vm, field, "setInputType", "(I)V", vec![JValue::Int(1)]).unwrap();
    let method = |vm: &mut Vm| {
        vm.invoke_static(
            "Landroid/text/method/PasswordTransformationMethod;",
            "getInstance",
            "()Landroid/text/method/PasswordTransformationMethod;",
            vec![],
        )
        .unwrap()
    };
    let transformation = method(vm);
    assert_eq!(transformation, method(vm));
    assert!(!transformation.is_null_ref());
    invoke(
        vm,
        field,
        "setTransformationMethod",
        "(Landroid/text/method/TransformationMethod;)V",
        vec![transformation],
    )
    .unwrap();
    for key in ["text", "error", "hint"] {
        string(vm, field, key, SECRET);
    }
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

    invoke(
        vm,
        field,
        "setTransformationMethod",
        "(Landroid/text/method/TransformationMethod;)V",
        vec![JValue::Null],
    )
    .unwrap();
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
    let mut runtime = crate::Runtime::prepare(PACKAGE, crate::bundled_sdk::BUNDLED_SDK).unwrap();
    let vm = runtime.context.vm();
    install(vm).unwrap();
    let host = activity(vm, &[]).unwrap();
    let root = new(vm, "Landroid/widget/LinearLayout;").unwrap();
    let editor = new(vm, CLASS).unwrap();
    invoke(
        vm,
        editor,
        "<init>",
        "(Landroid/content/Context;)V",
        vec![host],
    )
    .unwrap();
    let edit_text = vm
        .ensure_class_by_desc("Landroid/widget/EditText;")
        .unwrap();
    assert!(vm
        .is_assignable(vm.object_class(editor).unwrap(), edit_text)
        .unwrap());
    let password = new(vm, "Landroid/widget/EditText;").unwrap();
    invoke(
        vm,
        password,
        "setInputType",
        "(I)V",
        vec![JValue::Int(0x81)],
    )
    .unwrap();
    string(vm, password, "text", SECRET);
    add(vm, root, editor).unwrap();
    add(vm, root, password).unwrap();
    screen(vm, root).unwrap();

    vm.define_host_class(WATCHER).unwrap();
    register_methods(
        vm,
        WATCHER,
        true,
        &[
            (
                "beforeTextChanged",
                "(Ljava/lang/CharSequence;III)V",
                |_, _| Ok(JValue::Null),
            ),
            (
                "onTextChanged",
                "(Ljava/lang/CharSequence;III)V",
                |vm, a| {
                    let count = get(vm, a[0], "changes").as_int();
                    set(vm, a[0], "changes", JValue::Int(count + 1));
                    Ok(JValue::Null)
                },
            ),
            ("afterTextChanged", "(Landroid/text/Editable;)V", |_, _| {
                Ok(JValue::Null)
            }),
        ],
    )
    .unwrap();
    let watcher = new(vm, WATCHER).unwrap();
    invoke(
        vm,
        editor,
        "addTextChangedListener",
        "(Landroid/text/TextWatcher;)V",
        vec![watcher],
    )
    .unwrap();
    let change = |vm: &mut Vm, row: &Value, kind: &str| {
        act(
            vm,
            &json!({"kind":kind,"id":row["id"],"title":row["title"],"text":"custom-model"}),
        )
    };
    let start = snapshot(vm).unwrap();
    assert_eq!(start["children"][0]["kind"], "text");
    assert_eq!(start["children"][0]["clickable"], false);
    change(vm, &start["children"][0], "text").unwrap();
    assert_eq!(get(vm, watcher, "changes").as_int(), 1);

    let adapter = new(vm, ADAPTER).unwrap();
    let models = vec![vm.alloc_string("model-a"), vm.alloc_string("model-b")];
    let models = array(vm, models).unwrap();
    invoke(
        vm,
        adapter,
        "<init>",
        "(Landroid/content/Context;ILjava/util/List;)V",
        vec![host, JValue::Int(0), models],
    )
    .unwrap();
    invoke(vm, editor, "setThreshold", "(I)V", vec![JValue::Int(0)]).unwrap();
    invoke(
        vm,
        editor,
        "setDropDownWidth",
        "(I)V",
        vec![JValue::Int(-1)],
    )
    .unwrap();
    invoke(vm, editor, "setAdapter", SET_ADAPTER, vec![adapter]).unwrap();
    assert_eq!(
        invoke(
            vm,
            editor,
            "getAdapter",
            "()Landroid/widget/ListAdapter;",
            vec![]
        )
        .unwrap(),
        adapter
    );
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
