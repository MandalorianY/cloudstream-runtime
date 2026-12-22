use super::*;

#[test]
fn indexed_children_inherit_direction_until_detached() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    super::super::install(&mut vm).unwrap();
    let parent = new(&mut vm, "Landroid/widget/LinearLayout;").unwrap();
    let last = new(&mut vm, "Landroid/view/View;").unwrap();
    let first = new(&mut vm, "Landroid/view/View;").unwrap();
    add(&mut vm, parent, last).unwrap();
    assert!(add_indexed(&mut vm, &[parent, first, JValue::Int(2)]).is_err());
    add_indexed(&mut vm, &[parent, first, JValue::Int(0)]).unwrap();
    set_direction(&mut vm, &[parent, JValue::Int(1)]).unwrap();
    assert_eq!(direction(&mut vm, &[first]).unwrap(), JValue::Int(1));
    set_direction(&mut vm, &[last, JValue::Int(0)]).unwrap();
    assert_eq!(
        vm.invoke_virtual_args(parent, "getClipChildren", "()Z", vec![])
            .unwrap(),
        JValue::Int(1)
    );
    vm.invoke_virtual_args(parent, "setClipChildren", "(Z)V", vec![JValue::Int(0)])
        .unwrap();
    assert_eq!(
        vm.invoke_virtual_args(parent, "getClipChildren", "()Z", vec![])
            .unwrap(),
        JValue::Int(0)
    );
    let tree = node(&mut vm, parent, 0, &mut Default::default(), &mut 0).unwrap();
    assert_eq!(tree["clipping"], "visible");
    assert_eq!(tree["direction"], 1);
    assert_eq!(tree["children"][0]["id"], id(&mut vm, first).unwrap());
    assert!(tree["children"][0].get("direction").is_none());
    assert_eq!(tree["children"][1]["direction"], 0);
    remove_children(&mut vm, &[parent, JValue::Int(0), JValue::Int(1)]).unwrap();
    assert_eq!(direction(&mut vm, &[first]).unwrap(), JValue::Int(0));
}

#[test]
fn editable_mutations_update_the_control_and_utf16_selection() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    register(
        &mut vm,
        "Landroid/widget/TextView;",
        "setText",
        "(Ljava/lang/CharSequence;)V",
        true,
        set_text,
    )
    .unwrap();
    let editor = allocate(&mut vm, "Landroid/widget/EditText;").unwrap();
    let initial = vm.alloc_string("a😀c");
    set_text(&mut vm, &[editor, initial]).unwrap();
    let buffer = text_input::editable(&mut vm, &[editor]).unwrap();
    text_input::select_text(&mut vm, &[editor, JValue::Int(4)]).unwrap();
    assert!(text_input::select_text(&mut vm, &[editor, JValue::Int(5)]).is_err());
    let insert = vm.alloc_string("b");
    let result = invoke(
        &mut vm,
        buffer,
        "replace",
        "(IILjava/lang/CharSequence;)Landroid/text/Editable;",
        vec![JValue::Int(1), JValue::Int(3), insert],
    )
    .unwrap();
    assert_eq!(result, buffer);
    assert_eq!(text(&vm, get(&vm, editor, "text")), "abc");
    assert_eq!(get(&vm, editor, "selectionEnd"), JValue::Int(3));
    invoke(&mut vm, buffer, "clear", "()V", vec![]).unwrap();
    assert_eq!(get(&vm, editor, "selectionStart"), JValue::Int(0));
    assert_eq!(text(&vm, get(&vm, editor, "text")), "");
}

#[test]
fn tag_lookup_follows_child_order_and_removal_detaches() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    super::super::install(&mut vm).unwrap();
    let parent = new(&mut vm, "Landroid/widget/LinearLayout;").unwrap();
    let first = new(&mut vm, "Landroid/view/View;").unwrap();
    let second = new(&mut vm, "Landroid/view/View;").unwrap();
    for child in [first, second] {
        let tag = vm.alloc_string("same");
        set(&mut vm, child, "tag", tag);
        add(&mut vm, parent, child).unwrap();
    }
    let key = vm.alloc_string("same");
    let lookup = |vm: &mut Vm| {
        invoke(
            vm,
            parent,
            "findViewWithTag",
            "(Ljava/lang/Object;)Landroid/view/View;",
            vec![key],
        )
        .unwrap()
    };
    assert_eq!(lookup(&mut vm), first);
    assert!(find_tag(&mut vm, &[parent, JValue::Null])
        .unwrap()
        .is_null_ref());
    assert!(remove_at(&mut vm, &[parent, JValue::Int(-1)]).is_err());
    invoke(
        &mut vm,
        parent,
        "removeViewAt",
        "(I)V",
        vec![JValue::Int(0)],
    )
    .unwrap();
    assert!(get(&vm, first, "viewParent").is_null_ref());
    assert_eq!(lookup(&mut vm), second);
    assert_eq!(
        child_index(&mut vm, &[parent, first]).unwrap(),
        JValue::Int(-1)
    );
    assert_eq!(
        child_index(&mut vm, &[parent, second]).unwrap(),
        JValue::Int(0)
    );
}


#[test]
fn settings_views_preserve_the_guest_draw_flag() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    super::super::install(&mut vm).unwrap();
    let view = new(&mut vm, "Landroid/view/View;").unwrap();
    assert_eq!(
        vm.invoke_virtual_args(view, "willNotDraw", "()Z", vec![])
            .unwrap(),
        JValue::Int(0),
    );
    for flag in [1, 0] {
        vm.invoke_virtual_args(view, "setWillNotDraw", "(Z)V", vec![JValue::Int(flag)])
            .unwrap();
        assert_eq!(
            vm.invoke_virtual_args(view, "willNotDraw", "()Z", vec![])
                .unwrap(),
            JValue::Int(flag),
        );
    }
}


#[test]
fn settings_text_selection_is_exposed_to_the_renderer() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    super::super::install(&mut vm).unwrap();
    let label = new(&mut vm, "Landroid/widget/TextView;").unwrap();
    screen(&mut vm, label).unwrap();
    assert!(snapshot(&mut vm).unwrap()["textSelectable"].is_null());
    vm.invoke_virtual_args(label, "setTextIsSelectable", "(Z)V", vec![JValue::Int(1)]).unwrap();
    assert_eq!(snapshot(&mut vm).unwrap()["textSelectable"], true);
    assert_eq!(vm.invoke_virtual_args(label, "isTextSelectable", "()Z", vec![]).unwrap(), JValue::Int(1));
    vm.invoke_virtual_args(label, "setTextIsSelectable", "(Z)V", vec![JValue::Int(0)]).unwrap();
    assert!(snapshot(&mut vm).unwrap()["textSelectable"].is_null());
}


#[test]
fn settings_programmatic_scroll_delivers_new_and_old_coordinates() {
    fn on_scroll(vm: &mut Vm, a: &[JValue]) -> R {
        assert_eq!(get(vm, a[1], "scrollY"), a[3]);
        set(vm, a[0], "newY", a[3]);
        set(vm, a[0], "oldY", a[5]);
        Ok(JValue::Null)
    }
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    super::super::install(&mut vm).unwrap();
    let class = "Lruntime/ScrollTestListener;";
    vm.define_host_class(class).unwrap();
    register(&mut vm, class, "onScrollChange", "(Landroid/view/View;IIII)V", true, on_scroll).unwrap();
    let listener = new(&mut vm, class).unwrap();
    let view = new(&mut vm, "Landroid/widget/ScrollView;").unwrap();
    vm.invoke_virtual_args(view, "setOnScrollChangeListener", "(Landroid/view/View$OnScrollChangeListener;)V", vec![listener]).unwrap();
    for y in [10, 30, 30] {
        vm.invoke_virtual_args(view, "scrollTo", "(II)V", vec![JValue::Int(0), JValue::Int(y)]).unwrap();
    }
    assert_eq!(get(&vm, listener, "newY"), JValue::Int(30));
    assert_eq!(get(&vm, listener, "oldY"), JValue::Int(10));
}

#[test]
fn semantic_controls_do_not_report_a_native_window() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    super::super::install(&mut vm).unwrap();
    let parent = new(&mut vm, "Landroid/widget/LinearLayout;").unwrap();
    let view = new(&mut vm, "Landroid/widget/TextView;").unwrap();
    add(&mut vm, parent, view).unwrap();
    for method in ["isAttachedToWindow", "isLaidOut"] {
        assert_eq!(
            vm.invoke_virtual_args(view, method, "()Z", vec![]).unwrap(),
            JValue::Int(0)
        );
    }
}

#[test]
fn settings_focus_follows_tree_and_selects_utf16_range() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    super::super::install(&mut vm).unwrap();
    let row = new(&mut vm, "Landroid/widget/LinearLayout;").unwrap();
    let editor = new(&mut vm, "Landroid/widget/AutoCompleteTextView;").unwrap();
    let host = activity(&mut vm, &[]).unwrap();
    invoke(
        &mut vm,
        editor,
        "<init>",
        "(Landroid/content/Context;)V",
        vec![host],
    )
    .unwrap();
    add(&mut vm, row, editor).unwrap();
    let label = vm.alloc_string("a😀");
    invoke(
        &mut vm,
        editor,
        "setText",
        "(Ljava/lang/CharSequence;Z)V",
        vec![label, JValue::Int(0)],
    )
    .unwrap();
    invoke(
        &mut vm,
        editor,
        "setSelectAllOnFocus",
        "(Z)V",
        vec![JValue::Int(1)],
    )
    .unwrap();
    invoke(&mut vm, editor, "requestFocus", "()Z", vec![]).unwrap();
    let focused =
        |vm: &mut Vm| invoke(vm, row, "findFocus", "()Landroid/view/View;", vec![]).unwrap();
    assert_eq!(focused(&mut vm), editor);
    assert_eq!(get(&vm, editor, "selectionEnd"), JValue::Int(3));
    invoke(&mut vm, row, "clearFocus", "()V", vec![]).unwrap();
    assert_eq!(focused(&mut vm), JValue::Null);
    invoke(&mut vm, editor, "dismissDropDown", "()V", vec![]).unwrap();
    assert_eq!(
        invoke(&mut vm, row, "callOnClick", "()Z", vec![]).unwrap(),
        JValue::Int(0)
    );
    invoke(
        &mut vm,
        editor,
        "setPaintFlags",
        "(I)V",
        vec![JValue::Int(16)],
    )
    .unwrap();
    assert_eq!(
        invoke(&mut vm, editor, "getPaintFlags", "()I", vec![]).unwrap(),
        JValue::Int(16)
    );
}

#[test]
fn widget_color_lists_survive_retrieval_and_button_tinting() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    super::super::install(&mut vm).unwrap();
    let b = new(&mut vm, "Landroid/widget/CheckBox;").unwrap();
    invoke(&mut vm, b, "setTextColor", "(I)V", vec![JValue::Int(123)]).unwrap();
    let colors = invoke(
        &mut vm,
        b,
        "getTextColors",
        "()Landroid/content/res/ColorStateList;",
        vec![],
    )
    .unwrap();
    assert_eq!(
        invoke(&mut vm, colors, "getDefaultColor", "()I", vec![]).unwrap(),
        JValue::Int(123)
    );
    invoke(
        &mut vm,
        b,
        "setButtonTintList",
        "(Landroid/content/res/ColorStateList;)V",
        vec![colors],
    )
    .unwrap();
    assert_eq!(
        invoke(
            &mut vm,
            b,
            "getButtonTintList",
            "()Landroid/content/res/ColorStateList;",
            vec![]
        )
        .unwrap(),
        colors
    );
}

#[test]
fn text_overload_filters_open_suggestions_without_reindexing() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    super::super::install(&mut vm).unwrap();
    let host = activity(&mut vm, &[]).unwrap();
    let editor = new(&mut vm, "Landroid/widget/AutoCompleteTextView;").unwrap();
    invoke(
        &mut vm,
        editor,
        "<init>",
        "(Landroid/content/Context;)V",
        vec![host],
    )
    .unwrap();
    screen(&mut vm, editor).unwrap();
    let items = vec![vm.alloc_string("Title One"), vm.alloc_string("Title Two")];
    let items = array(&mut vm, items).unwrap();
    let adapter = new(&mut vm, "Landroid/widget/ArrayAdapter;").unwrap();
    invoke(
        &mut vm,
        adapter,
        "<init>",
        "(Landroid/content/Context;ILjava/util/List;)V",
        vec![host, JValue::Int(0), items],
    )
    .unwrap();
    invoke(
        &mut vm,
        editor,
        "setAdapter",
        "(Landroid/widget/ListAdapter;)V",
        vec![adapter],
    )
    .unwrap();
    invoke(&mut vm, editor, "showDropDown", "()V", vec![]).unwrap();
    let token = vm.alloc_string("tw");
    for (flag, n) in [(0, 2), (1, 1)] {
        invoke(
            &mut vm,
            editor,
            "setText",
            "(Ljava/lang/CharSequence;Z)V",
            vec![token, JValue::Int(flag)],
        )
        .unwrap();
        let popup = get(&vm, editor, "completionDialog");
        let choices = list(&vm, get(&vm, popup, "children"));
        assert_eq!(choices.len(), n);
        assert_eq!(get(&vm, choices[n - 1], "choicePosition"), JValue::Int(1));
    }
    invoke(&mut vm, editor, "dismissDropDown", "()V", vec![]).unwrap();
    assert!(get(&vm, editor, "completionDialog").is_null_ref());
}

#[test]
fn disabling_button_stacking_updates_the_settings_orientation() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    crate::custom_settings::install(&mut vm).unwrap();
    let bar = allocate(&mut vm, "Landroidx/appcompat/widget/ButtonBarLayout;").unwrap();
    invoke(&mut vm, bar, "<init>", "(Landroid/content/Context;)V", vec![JValue::Null]).unwrap();
    invoke(&mut vm, bar, "setOrientation", "(I)V", vec![JValue::Int(1)]).unwrap();
    assert_eq!(get(&vm, bar, "orientation"), JValue::Int(1));
    invoke(&mut vm, bar, "setAllowStacking", "(Z)V", vec![JValue::Int(0)]).unwrap();
    assert_eq!(get(&vm, bar, "orientation"), JValue::Int(0));
}
