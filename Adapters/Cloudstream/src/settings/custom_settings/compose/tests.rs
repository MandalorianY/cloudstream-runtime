use super::*;

#[test]
fn partial_compose_references_do_not_require_unrelated_view_classes() {
    for (reference, parent) in [
        ("Landroidx/compose/runtime/Immutable;", "Ljava/lang/Object;"),
        (
            "Landroidx/compose/runtime/MutableState;",
            "Landroidx/compose/runtime/State;",
        ),
        (
            "Landroidx/compose/runtime/snapshots/SnapshotStateList;",
            "Ljava/util/ArrayList;",
        ),
        (VIEW, "Landroid/view/View;"),
    ] {
        let mut dex = dexvm::dex::DexFile::parse(include_bytes!(
            "../../../../../../Tests/Fixtures/runtime-fixture.dex"
        ))
        .unwrap();
        // Model a package that references one Compose type, without bundling Compose.
        dex.types.push(dex.strings.len() as u32);
        dex.strings.push(reference.into());
        let mut vm = Vm::new(vec![dex], Box::new(std::io::sink())).unwrap();
        super::super::install(&mut vm).unwrap();
        let class = vm.ensure_class_by_desc(reference).unwrap();
        let parent = vm.ensure_class_by_desc(parent).unwrap();
        assert!(vm.is_assignable(class, parent).unwrap());
        if reference != VIEW {
            assert!(vm.ensure_class_by_desc(VIEW).is_err());
        }
    }
}

fn vm() -> Vm {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    super::super::install(&mut vm).unwrap();
    vm.define_host_class(COMPOSER).unwrap();
    vm.define_host_class(VIEW).unwrap();
    vm
}
#[test]
fn remembered_null_and_sibling_groups_keep_distinct_slots() {
    let mut vm = vm();
    let c = composer(&mut vm).unwrap();
    let empty = runtime::empty(&mut vm).unwrap();
    slots::reset(&mut vm, c).unwrap();
    slots::start(&mut vm, c, 10).unwrap();
    assert_eq!(slots::read(&mut vm, c).unwrap(), empty);
    slots::write(&mut vm, c, JValue::Null).unwrap();
    slots::end(&mut vm, c).unwrap();
    slots::start(&mut vm, c, 20).unwrap();
    slots::read(&mut vm, c).unwrap();
    slots::write(&mut vm, c, JValue::Int(7)).unwrap();
    slots::reset(&mut vm, c).unwrap();
    slots::start(&mut vm, c, 20).unwrap();
    assert_eq!(slots::read(&mut vm, c).unwrap(), JValue::Int(7));
    slots::end(&mut vm, c).unwrap();
    slots::start(&mut vm, c, 10).unwrap();
    assert_eq!(slots::read(&mut vm, c).unwrap(), JValue::Null);
}

#[test]
fn remembered_coroutine_scope_is_cancelled_when_its_slot_disappears() {
    let mut vm = vm();
    let c = composer(&mut vm).unwrap();
    let dispatcher = vm
        .invoke_static(
            "Lkotlinx/coroutines/Dispatchers;",
            "getIO",
            "()Lkotlinx/coroutines/CoroutineDispatcher;",
            vec![],
        )
        .unwrap();
    slots::reset(&mut vm, c).unwrap();
    slots::read(&mut vm, c).unwrap();
    let scope = runtime::dispatch(
        &mut vm,
        "Landroidx/compose/runtime/EffectsKt;",
        "createCompositionCoroutineScope",
        "(Lkotlin/coroutines/CoroutineContext;Landroidx/compose/runtime/Composer;)Lkotlinx/coroutines/CoroutineScope;",
        &[dispatcher, c],
    ).unwrap();
    slots::write(&mut vm, c, scope).unwrap();
    let context = invoke(
        &mut vm,
        scope,
        "getCoroutineContext",
        "()Lkotlin/coroutines/CoroutineContext;",
        vec![],
    )
    .unwrap();
    let job = vm
        .invoke_static(
            "Lkotlinx/coroutines/JobKt;",
            "getJob",
            "(Lkotlin/coroutines/CoroutineContext;)Lkotlinx/coroutines/Job;",
            vec![context],
        )
        .unwrap();

    slots::reset(&mut vm, c).unwrap();
    assert_eq!(slots::read(&mut vm, c).unwrap(), scope);
    slots::remove_inactive(&mut vm, c).unwrap();
    assert_eq!(
        invoke(&mut vm, job, "isCancelled", "()Z", vec![]).unwrap(),
        JValue::Int(0)
    );

    slots::reset(&mut vm, c).unwrap();
    slots::remove_inactive(&mut vm, c).unwrap();
    assert_eq!(
        invoke(&mut vm, job, "isCancelled", "()Z", vec![]).unwrap(),
        JValue::Int(1)
    );
}

fn content(vm: &mut Vm, a: &[JValue]) -> R {
    let c = a[1];
    slots::start(vm, c, 123)?;
    let previous = slots::read(vm, c)?;
    let state = if previous == runtime::empty(vm)? {
        let state = opaque(vm, "Landroidx/compose/runtime/MutableState;")?;
        set(vm, state, "value", JValue::Int(0));
        slots::write(vm, c, state)?;
        state
    } else {
        previous
    };
    let label = new(vm, "Landroid/view/View;")?;
    let view = get(vm, c, "view");
    set(vm, label, "composeView", view);
    string(vm, label, "kind", "label");
    string(
        vm,
        label,
        "text",
        &format!("Value {}", get(vm, state, "value").as_int()),
    );
    add(vm, view, label)?;
    let button = new(vm, "Landroid/view/View;")?;
    string(vm, button, "kind", "button");
    string(vm, button, "text", "Change");
    let listener = opaque(vm, "Ltest/ComposeCallback;")?;
    set(vm, listener, "state", state);
    set(vm, button, "composeCallback", JValue::Int(1));
    set(vm, button, "click", listener);
    set(vm, button, "composeView", view);
    add(vm, view, button)?;
    // The effect updates state after the first composition, requiring another pass.
    if get(vm, state, "value") == JValue::Int(0) {
        runtime::dispatch(
            vm,
            "Landroidx/compose/runtime/EffectsKt;",
            "SideEffect",
            "(Lkotlin/jvm/functions/Function0;Landroidx/compose/runtime/Composer;I)V",
            &[listener, c, JValue::Int(0)],
        )?;
    }
    slots::end(vm, c)
}
fn change(vm: &mut Vm, a: &[JValue]) -> R {
    let state = get(vm, a[0], "state");
    let value = JValue::Int(get(vm, state, "value").as_int() + 1);
    runtime::dispatch(
        vm,
        "Landroidx/compose/runtime/MutableState;",
        "setValue",
        "(Ljava/lang/Object;)V",
        &[state, value],
    )
}
#[test]
fn callbacks_recompose_nested_views_and_reuse_control_roots() {
    let mut vm = vm();
    vm.define_host_class("Ltest/ComposeContent;").unwrap();
    vm.define_host_class("Ltest/ComposeCallback;").unwrap();
    vm.register_platform_method(
        "Ltest/ComposeContent;",
        "invoke",
        "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
        true,
        content,
    )
    .unwrap();
    vm.register_platform_method(
        "Ltest/ComposeCallback;",
        "invoke",
        "()Ljava/lang/Object;",
        true,
        change,
    )
    .unwrap();
    let view = new(&mut vm, VIEW).unwrap();
    string(&mut vm, view, "kind", "group");
    let content = opaque(&mut vm, "Ltest/ComposeContent;").unwrap();
    set(&mut vm, view, "composeContent", content);
    let dialog = new(&mut vm, "Landroid/view/View;").unwrap();
    string(&mut vm, dialog, "kind", "group");
    add(&mut vm, dialog, view).unwrap();
    screen(&mut vm, dialog).unwrap();
    runtime::render(&mut vm, view).unwrap();
    for value in 1..=100 {
        let controls = list(&vm, get(&vm, view, "children"));
        assert_eq!(
            text(&vm, get(&vm, controls[0], "text")),
            format!("Value {value}")
        );
        let id = id(&mut vm, controls[1]).unwrap();
        super::super::act(&mut vm, &json!({"id":id,"kind":"click","title":"Change"})).unwrap();
    }
    let root = roots(&mut vm).unwrap();
    assert!(vm.classes[root as usize].statics.len() < 12);
    assert_eq!(vm.native_method(), None);
}
#[test]
fn merged_controls_keep_labels_selection_and_toggle_accessibility() {
    let mut vm = vm();
    let row = new(&mut vm, "Landroid/view/View;").unwrap();
    set(&mut vm, row, "click", JValue::Int(1));
    for (kind, title) in [("choice", ""), ("label", "🌐"), ("label", "Mirror A")] {
        let child = new(&mut vm, "Landroid/view/View;").unwrap();
        string(&mut vm, child, "kind", kind);
        string(&mut vm, child, "text", title);
        set(&mut vm, child, "checked", JValue::Int(1));
        add(&mut vm, row, child).unwrap();
    }
    semantics::finish(&mut vm, row);
    assert_eq!(text(&vm, get(&vm, row, "text")), "Mirror A");
    assert_eq!(get(&vm, row, "checked"), JValue::Int(1));
}

#[test]
fn row_measure_policy_preserves_zero_orientation() {
    let mut vm = vm();
    let c = composer(&mut vm).unwrap();
    let parent = new(&mut vm, "Landroid/view/View;").unwrap();
    set(&mut vm, c, "parent", parent);
    set(&mut vm, parent, "orientation", JValue::Int(1));
    let policy = runtime::dispatch(
        &mut vm,
        "Landroidx/compose/foundation/layout/RowKt;",
        "rowMeasurePolicy",
        "()Landroidx/compose/ui/layout/MeasurePolicy;",
        &[],
    )
    .unwrap();
    runtime::dispatch(
        &mut vm,
        "Landroidx/compose/runtime/Updater;",
        "set-impl",
        "(Landroidx/compose/runtime/Composer;Ljava/lang/Object;Lkotlin/jvm/functions/Function2;)V",
        &[c, policy, JValue::Null],
    )
    .unwrap();
    assert_eq!(get(&vm, parent, "orientation"), JValue::Int(0));
}

#[test]
fn fragment_dismissal_restores_its_previous_screen() {
    let mut vm = vm();
    let previous = new(&mut vm, "Landroid/view/View;").unwrap();
    screen(&mut vm, previous).unwrap();
    let view = new(&mut vm, VIEW).unwrap();
    screen(&mut vm, view).unwrap();
    let fragment = new(&mut vm, "Landroidx/fragment/app/DialogFragment;").unwrap();
    set(&mut vm, fragment, "fragmentView", view);
    vm.invoke_virtual(fragment, "dismissAllowingStateLoss", "()V")
        .unwrap();
    let root = roots(&mut vm).unwrap();
    assert_eq!(vm.classes[root as usize].statics[1], previous);
}
