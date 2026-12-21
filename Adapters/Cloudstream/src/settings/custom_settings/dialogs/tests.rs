use super::*;

#[test]
fn settings_dialog_owns_a_stable_window_without_losing_its_content() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    super::super::install(&mut vm).unwrap();
    let context = new(&mut vm, "Landroid/content/Context;").unwrap();
    let content = new(&mut vm, "Landroid/view/View;").unwrap();
    let dialog = new(&mut vm, "Landroidx/activity/ComponentDialog;").unwrap();
    component_init(&mut vm, &[dialog, context]).unwrap();
    set_content_view(&mut vm, &[dialog, content]).unwrap();
    let window = |vm: &mut Vm, owner| {
        vm.invoke_virtual_args(owner, "getWindow", "()Landroid/view/Window;", vec![])
            .unwrap()
    };
    let first = window(&mut vm, dialog);
    assert!(!first.is_null_ref());
    vm.invoke_virtual_args(
        first,
        "setLayout",
        "(II)V",
        vec![JValue::Int(-1), JValue::Int(-1)],
    )
    .unwrap();
    assert_eq!(window(&mut vm, dialog), first);
    assert_eq!(get(&vm, dialog, "context"), context);
    assert!(!get(&vm, dialog, "children").is_null_ref());
    let other = new(&mut vm, "Landroid/app/Dialog;").unwrap();
    component_init(&mut vm, &[other, context]).unwrap();
    assert_ne!(window(&mut vm, other), first);
}

#[test]
fn settings_dialog_can_retain_and_clear_a_key_listener() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    super::super::install(&mut vm).unwrap();
    let dialog = new(&mut vm, "Landroid/app/Dialog;").unwrap();
    let listener = new(&mut vm, "Ljava/lang/Object;").unwrap();
    for value in [listener, JValue::Null] {
        vm.invoke_virtual_args(
            dialog,
            "setOnKeyListener",
            "(Landroid/content/DialogInterface$OnKeyListener;)V",
            vec![value],
        )
        .unwrap();
        assert_eq!(get(&vm, dialog, "onKey"), value);
    }
}

#[test]
fn plain_alert_items_call_the_guest_and_dismiss_the_dialog() {
    fn on_click(vm: &mut Vm, args: &[JValue]) -> R {
        let root = roots(vm)?;
        assert_eq!(vm.classes[root as usize].statics[1], args[1]);
        set(vm, args[0], "selected", args[2]);
        Ok(JValue::Null)
    }

    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    super::super::install(&mut vm).unwrap();
    let class = "Lruntime/AlertItemTestListener;";
    vm.define_host_class(class).unwrap();
    register(
        &mut vm,
        class,
        "onClick",
        "(Landroid/content/DialogInterface;I)V",
        true,
        on_click,
    )
    .unwrap();
    let owner = new(&mut vm, "Landroid/widget/LinearLayout;").unwrap();
    screen(&mut vm, owner).unwrap();
    let listener = new(&mut vm, class).unwrap();
    let first = vm.alloc_string("First");
    let second = vm.alloc_string("Second");
    let labels = array(&mut vm, vec![first, second]).unwrap();
    let builder = new(&mut vm, "Landroidx/appcompat/app/AlertDialog$Builder;").unwrap();
    let context = new(&mut vm, "Landroid/content/Context;").unwrap();
    vm.invoke_virtual_args(
        builder,
        "<init>",
        "(Landroid/content/Context;)V",
        vec![context],
    )
    .unwrap();
    assert_eq!(
        vm.invoke_virtual_args(builder, "setItems", "([Ljava/lang/CharSequence;Landroid/content/DialogInterface$OnClickListener;)Landroidx/appcompat/app/AlertDialog$Builder;", vec![labels, listener]).unwrap(),
        builder,
    );
    let dialog = vm
        .invoke_virtual_args(
            builder,
            "show",
            "()Landroidx/appcompat/app/AlertDialog;",
            vec![],
        )
        .unwrap();
    let rows = list(&vm, get(&vm, dialog, "children"));
    assert_eq!(rows.len(), 2);
    assert_eq!(get(&vm, rows[1], "text"), second);
    assert_eq!(text(&vm, get(&vm, rows[1], "kind")), "button");
    button_click(&mut vm, rows[1]).unwrap();
    assert_eq!(get(&vm, listener, "selected"), JValue::Int(1));
    let root = roots(&mut vm).unwrap();
    assert_eq!(vm.classes[root as usize].statics[1], owner);
}

#[test]
fn closing_the_dialog_below_the_active_one_does_not_restore_it_later() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    super::super::install(&mut vm).unwrap();
    let owner = new(&mut vm, "Landroid/widget/LinearLayout;").unwrap();
    let menu = new(&mut vm, "Landroid/app/Dialog;").unwrap();
    let submenu = new(&mut vm, "Landroid/app/Dialog;").unwrap();
    screen(&mut vm, owner).unwrap();
    screen(&mut vm, menu).unwrap();
    screen(&mut vm, submenu).unwrap();
    dismiss(&mut vm, &[menu]).unwrap();
    let root = roots(&mut vm).unwrap();
    assert_eq!(vm.classes[root as usize].statics[1], submenu);
    assert_eq!(is_showing(&mut vm, &[menu]).unwrap(), JValue::Int(0));
    dismiss(&mut vm, &[submenu]).unwrap();
    assert_eq!(vm.classes[root as usize].statics[1], owner);
}

#[test]
fn back_dispatches_to_last_enabled_callback_only_on_its_own_dialog() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    super::super::install(&mut vm).unwrap();
    let callback = "Landroidx/activity/OnBackPressedCallback;";
    register(
        &mut vm,
        callback,
        "handleOnBackPressed",
        "()V",
        true,
        |vm, a| {
            set(vm, a[0], "called", JValue::Int(1));
            invoke(vm, a[0], "setEnabled", "(Z)V", vec![JValue::Int(0)])
        },
    )
    .unwrap();
    let dialog = new(
        &mut vm,
        "Lcom/google/android/material/bottomsheet/BottomSheetDialog;",
    )
    .unwrap();
    let other = new(&mut vm, "Landroidx/activity/ComponentDialog;").unwrap();
    let owner = vm
        .invoke_virtual(
            dialog,
            "getOnBackPressedDispatcher",
            "()Landroidx/activity/OnBackPressedDispatcher;",
        )
        .unwrap();
    let first = new(&mut vm, callback).unwrap();
    let last = new(&mut vm, callback).unwrap();
    for handler in [first, last] {
        invoke(&mut vm, handler, "<init>", "(Z)V", vec![JValue::Int(1)]).unwrap();
        invoke(
            &mut vm,
            owner,
            "addCallback",
            "(Landroidx/activity/OnBackPressedCallback;)V",
            vec![handler],
        )
        .unwrap();
    }
    assert!(back::available(&vm, dialog));
    assert!(!back::available(&vm, other));
    back::handle(&mut vm, dialog).unwrap();
    assert_eq!(get(&vm, last, "called"), JValue::Int(1));
    assert_eq!(get(&vm, first, "called"), JValue::Null);
    back::handle(&mut vm, dialog).unwrap();
    assert_eq!(get(&vm, first, "called"), JValue::Int(1));
    assert!(!back::available(&vm, dialog));
}

#[test]
fn android_color_utils_blend_all_channels_and_reject_invalid_alpha() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    super::super::install(&mut vm).unwrap();
    let owner = "Landroidx/core/graphics/ColorUtils;";
    let gray = vm
        .invoke_static(
            owner,
            "blendARGB",
            "(IIF)I",
            vec![JValue::Int(0), JValue::Int(-1), JValue::Float(0.5)],
        )
        .unwrap();
    assert_eq!(gray, JValue::Int(0x7f7f7f7f));
    assert_eq!(
        vm.invoke_static(
            owner,
            "setAlphaComponent",
            "(II)I",
            vec![gray, JValue::Int(1)]
        )
        .unwrap(),
        JValue::Int(0x017f7f7f)
    );
    assert!(vm
        .invoke_static(
            owner,
            "setAlphaComponent",
            "(II)I",
            vec![gray, JValue::Int(256)]
        )
        .is_err());
}
