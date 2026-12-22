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

#[test]
fn integer_state_only_invalidates_when_the_value_changes() {
    let mut vm = vm();
    let c = composer(&mut vm).unwrap();
    let state = runtime::dispatch(
        &mut vm,
        "Landroidx/compose/runtime/SnapshotIntStateKt;",
        "mutableIntStateOf",
        "(I)Landroidx/compose/runtime/MutableIntState;",
        &[JValue::Int(7)],
    )
    .unwrap();
    for (value, dirty) in [(7, false), (-2, true)] {
        runtime::dispatch(
            &mut vm,
            "Landroidx/compose/runtime/MutableIntState;",
            "setIntValue",
            "(I)V",
            &[state, JValue::Int(value)],
        )
        .unwrap();
        assert_eq!(get(&vm, c, "dirty").truthy(), dirty);
        assert_eq!(
            runtime::dispatch(
                &mut vm,
                "Landroidx/compose/runtime/IntState;",
                "getIntValue",
                "()I",
                &[state]
            )
            .unwrap(),
            JValue::Int(value)
        );
    }
}

#[test]
fn secondary_dex_compose_method_links_and_executes_in_both_modes() {
    const SOURCE: &str = "Landroidx/compose/foundation/interaction/InteractionSourceKt;";
    const RESULT: &str = "Landroidx/compose/foundation/interaction/MutableInteractionSource;";
    let primary = dexvm::dex::DexFile::parse(include_bytes!(
        "../../../../../../Tests/Fixtures/runtime-fixture.dex"
    ))
    .unwrap();
    // Model a Compose reference exclusive to classes2.dex using the fixture's
    // existing no-argument object-returning method and immutable DEX tables.
    let mut second = primary.clone();
    let (index, method) = second
        .methods
        .iter()
        .enumerate()
        .find(|(_, m)| {
            let proto = second.protos.at(m.proto as usize);
            proto.params.is_empty()
                && second.type_descriptor(proto.return_type) == "Ljava/lang/String;"
                && second.type_descriptor(m.class) == "Ljava/lang/StringBuilder;"
        })
        .unwrap();
    let result = second.protos.at(method.proto as usize).return_type;
    for (ty, desc) in [(method.class, SOURCE), (result, RESULT)] {
        second.types[ty as usize] = second.strings.len() as u32;
        second.strings.push(desc.into());
    }
    second
        .strings
        .replace(method.name as usize, "MutableInteractionSource".into());
    let mut prompt = Vm::new(
        vec![primary.clone(), second.clone()],
        Box::new(std::io::sink()),
    )
    .unwrap();
    super::super::install_prompt_styles(&mut prompt).unwrap();
    let prompt_source = prompt
        .invoke_static(
            SOURCE,
            "MutableInteractionSource",
            &format!("(){RESULT}"),
            vec![],
        )
        .unwrap();
    assert_eq!(
        prompt.object_class(prompt_source),
        Some(prompt.check_class_linkage(RESULT).unwrap())
    );
    assert!(installed_activity(&mut prompt).is_none());
    assert!(prompt.check_class_linkage(VIEW).is_err());
    let mut vm = Vm::new(vec![primary, second], Box::new(std::io::sink())).unwrap();
    super::super::install(&mut vm).unwrap();
    let owner = vm.check_class_linkage(SOURCE).unwrap();
    let method = vm.method_ref(1, index as u32).unwrap();
    assert!(vm
        .inspect_method_linkage(owner, &method)
        .unwrap()
        .is_native());
    let source = vm
        .invoke_static(
            SOURCE,
            "MutableInteractionSource",
            &format!("(){RESULT}"),
            vec![],
        )
        .unwrap();
    assert_eq!(
        vm.object_class(source),
        Some(vm.check_class_linkage(RESULT).unwrap())
    );
}

#[test]
fn password_input_is_not_exposed_in_parent_semantics_or_snapshots() {
    let mut vm = vm();
    let c = composer(&mut vm).unwrap();
    let root = new(&mut vm, "Landroid/view/View;").unwrap();
    set(&mut vm, c, "parent", root);
    set(&mut vm, root, "click", root);
    let visual = opaque(
        &mut vm,
        "Landroidx/compose/ui/text/input/PasswordVisualTransformation;",
    )
    .unwrap();
    let secret = vm.alloc_string("do-not-serialize");
    let value = vm.alloc_string("onChange");
    let sig = "(Ljava/lang/String;Lkotlin/jvm/functions/Function1;Landroidx/compose/ui/Modifier;ZZLandroidx/compose/ui/text/input/VisualTransformation;Landroidx/compose/foundation/text/KeyboardOptions;Landroidx/compose/runtime/Composer;II)V";
    runtime::dispatch(
        &mut vm,
        "Landroidx/compose/material3/OutlinedTextFieldKt;",
        "OutlinedTextField",
        sig,
        &[
            secret,
            value,
            JValue::Null,
            JValue::Int(1),
            JValue::Int(0),
            visual,
            JValue::Null,
            c,
            JValue::Int(0),
            JValue::Int(0),
        ],
    )
    .unwrap();
    semantics::finish(&mut vm, root);
    let tree = node(&mut vm, root, 0, &mut Default::default(), &mut 0).unwrap();
    assert_eq!(tree["children"][0]["kind"], "password");
    assert!(!tree.to_string().contains("do-not-serialize"));
}

fn bind(vm: &mut Vm, class: &str, name: &str, sig: &str) {
    assert!(portable::available(class));
    vm.define_host_class(class).unwrap();
    let (instance, f) = portable::binding(class, name, sig).unwrap();
    vm.register_platform_method(class, name, sig, instance, f)
        .unwrap();
}

#[test]
fn discovery_converts_android_key_events_and_boxes_focus_direction_without_a_settings_host() {
    const FOCUS: &str = "Landroidx/compose/ui/focus/FocusDirection;";
    const KEYS: &str = "Landroidx/compose/ui/input/key/KeyEvent_androidKt;";
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    super::super::install_prompt_styles(&mut vm).unwrap();
    bind(
        &mut vm,
        FOCUS,
        "box-impl",
        "(I)Landroidx/compose/ui/focus/FocusDirection;",
    );
    bind(&mut vm, FOCUS, "unbox-impl", "()I");
    assert!(portable::binding(FOCUS, "unbox-impl", "()J").is_none());
    let boxed = vm
        .invoke_static(
            FOCUS,
            "box-impl",
            "(I)Landroidx/compose/ui/focus/FocusDirection;",
            vec![JValue::Int(6)],
        )
        .unwrap();
    assert_eq!(
        invoke(&mut vm, boxed, "unbox-impl", "()I", vec![]).unwrap(),
        JValue::Int(6)
    );
    bind(
        &mut vm,
        KEYS,
        "getKey-ZmokQxo",
        "(Landroid/view/KeyEvent;)J",
    );
    bind(
        &mut vm,
        KEYS,
        "getType-ZmokQxo",
        "(Landroid/view/KeyEvent;)I",
    );
    for (action, ty) in [(0, 2), (1, 1), (2, 0)] {
        let event = allocate(&mut vm, "Landroid/view/KeyEvent;").unwrap();
        invoke(
            &mut vm,
            event,
            "<init>",
            "(II)V",
            vec![JValue::Int(action), JValue::Int(66)],
        )
        .unwrap();
        assert_eq!(
            vm.invoke_static(
                KEYS,
                "getKey-ZmokQxo",
                "(Landroid/view/KeyEvent;)J",
                vec![event]
            )
            .unwrap(),
            JValue::Long(66_i64 << 32)
        );
        assert_eq!(
            vm.invoke_static(
                KEYS,
                "getType-ZmokQxo",
                "(Landroid/view/KeyEvent;)I",
                vec![event]
            )
            .unwrap(),
            JValue::Int(ty)
        );
    }
    assert!(installed_activity(&mut vm).is_none());
}

#[test]
fn slider_uses_the_range_snaps_steps_and_does_not_invoke_on_invalid_input() {
    use JValue::{Float as F, Int as I, Null};
    let mut vm = vm();
    let c = composer(&mut vm).unwrap();
    let parent = opaque(&mut vm, VIEW).unwrap();
    set(&mut vm, c, "parent", parent);
    const LISTENER: &str = "Ldexvm/internal/SliderObserver;";
    register(
        &mut vm,
        LISTENER,
        "invoke",
        "(Ljava/lang/Object;)Ljava/lang/Object;",
        true,
        |vm, a| {
            let n = invoke(vm, a[1], "floatValue", "()F", vec![])?;
            set(vm, a[0], "last", n);
            Ok(Null)
        },
    )
    .unwrap();
    register(
        &mut vm,
        LISTENER,
        "invoke",
        "()Ljava/lang/Object;",
        true,
        |vm, a| {
            set(vm, a[0], "count", I(1 + get(vm, a[0], "count").as_int()));
            Ok(Null)
        },
    )
    .unwrap();
    let listener = allocate(&mut vm, LISTENER).unwrap();
    let range = vm
        .invoke_static(
            "Lkotlin/ranges/RangesKt;",
            "rangeTo",
            "(FF)Lkotlin/ranges/ClosedFloatingPointRange;",
            vec![F(2.), F(10.)],
        )
        .unwrap();
    runtime::dispatch(
        &mut vm,
        "Landroidx/compose/material3/SliderKt;",
        "Slider",
        slider::SIGNATURE,
        &[
            F(2.),
            listener,
            Null,
            I(1),
            range,
            I(3),
            listener,
            Null,
            Null,
            c,
            I(0),
            I(0),
        ],
    )
    .unwrap();
    let control = list(&vm, get(&vm, parent, "children"))[0];
    for invalid in ["NaN", "-1", "12"] {
        assert!(act(&mut vm, control, &json!({"kind":"text","text":invalid})).is_err());
    }
    assert!(get(&vm, listener, "last").is_null_ref());
    act(&mut vm, control, &json!({"kind":"text","text":"5.3"})).unwrap();
    assert_eq!(get(&vm, listener, "last"), F(6.));
    assert_eq!(get(&vm, listener, "count"), I(1));
}

#[test]
fn portable_interaction_source_is_per_instance_and_non_replaying() {
    const FACTORY: &str = "Landroidx/compose/foundation/interaction/InteractionSourceKt;";
    const MAKE: &str = "()Landroidx/compose/foundation/interaction/MutableInteractionSource;";
    const SOURCE: &str = "Landroidx/compose/foundation/interaction/MutableInteractionSource;";
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    bind(&mut vm, FACTORY, "MutableInteractionSource", MAKE);
    bind(
        &mut vm,
        SOURCE,
        "getInteractions",
        "()Lkotlinx/coroutines/flow/Flow;",
    );
    let source = vm
        .invoke_static(FACTORY, "MutableInteractionSource", MAKE, vec![])
        .unwrap();
    let other = vm
        .invoke_static(FACTORY, "MutableInteractionSource", MAKE, vec![])
        .unwrap();
    let stream = |vm: &mut Vm, source| {
        invoke(
            vm,
            source,
            "getInteractions",
            "()Lkotlinx/coroutines/flow/Flow;",
            vec![],
        )
        .unwrap()
    };
    let flow = stream(&mut vm, source);
    assert_eq!(stream(&mut vm, source), flow);
    assert_ne!(stream(&mut vm, other), flow);
    portable::press(&mut vm, source, |_| Ok(JValue::Null)).unwrap();
    let replay = invoke(
        &mut vm,
        flow,
        "getReplayCache",
        "()Ljava/util/List;",
        vec![],
    )
    .unwrap();
    assert_eq!(
        invoke(&mut vm, replay, "size", "()I", vec![]).unwrap(),
        JValue::Int(0)
    );
}

#[test]
fn discovery_color_copy_keeps_masked_channels_and_text_units_reject_unspecified_arithmetic() {
    use JValue::{Float as F, Int as I, Long as J, Null};
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    const COLOR: &str = "Landroidx/compose/ui/graphics/Color;";
    const COPY: &str = "(JFFFFILjava/lang/Object;)J";
    const COLORS: &str = "Landroidx/compose/ui/graphics/ColorKt;";
    const TEXT: &str = "Landroidx/compose/ui/unit/TextUnitKt;";
    bind(&mut vm, COLOR, "copy-wmQWz5c$default", COPY);
    bind(&mut vm, COLORS, "toArgb-8_81llA", "(J)I");
    bind(&mut vm, COLORS, "luminance-8_81llA", "(J)F");
    let red = J(0xffff0000_i64 << 32);
    let half = vm
        .invoke_static(
            COLOR,
            "copy-wmQWz5c$default",
            COPY,
            vec![red, F(0.5), F(0.), F(0.), F(0.), I(14), Null],
        )
        .unwrap();
    assert_eq!(
        vm.invoke_static(COLORS, "toArgb-8_81llA", "(J)I", vec![half])
            .unwrap(),
        I(0x80ff0000u32 as i32)
    );
    assert_eq!(
        vm.invoke_static(COLORS, "luminance-8_81llA", "(J)F", vec![red])
            .unwrap(),
        F(0.2126)
    );
    bind(&mut vm, TEXT, "getSp", "(I)J");
    bind(&mut vm, TEXT, "checkArithmetic--R2X_6o", "(J)V");
    let sp = vm
        .invoke_static(TEXT, "getSp", "(I)J", vec![I(12)])
        .unwrap();
    assert_eq!(sp, J((1_i64 << 32) | i64::from(12_f32.to_bits())));
    vm.invoke_static(TEXT, "checkArithmetic--R2X_6o", "(J)V", vec![sp])
        .unwrap();
    assert!(vm
        .invoke_static(TEXT, "checkArithmetic--R2X_6o", "(J)V", vec![J(0)])
        .is_err());
}

#[test]
fn remembered_composable_lambda_updates_its_capture_without_changing_identity() {
    let mut vm = vm();
    let c = composer(&mut vm).unwrap();
    portable::install_lambda(&mut vm).unwrap();
    const CLASS: &str = "Landroidx/compose/runtime/internal/ComposableLambdaKt;";
    const SIG:&str="(IZLjava/lang/Object;Landroidx/compose/runtime/Composer;I)Landroidx/compose/runtime/internal/ComposableLambda;";
    bind(&mut vm, CLASS, "rememberComposableLambda", SIG);
    let block = "Ldexvm/internal/RememberTest;";
    vm.define_host_class(block).unwrap();
    vm.register_platform_method(
        block,
        "invoke",
        "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
        true,
        |_, a| Ok(a[0]),
    )
    .unwrap();
    let mut previous = None;
    for _ in 0..2 {
        slots::reset(&mut vm, c).unwrap();
        let value = opaque(&mut vm, block).unwrap();
        let lambda = vm
            .invoke_static(
                CLASS,
                "rememberComposableLambda",
                SIG,
                vec![JValue::Int(42), JValue::Int(1), value, c, JValue::Int(0)],
            )
            .unwrap();
        assert_eq!(previous.unwrap_or(lambda), lambda);
        previous = Some(lambda);
        assert_eq!(
            callback(&mut vm, lambda, vec![c, JValue::Null]).unwrap(),
            value
        );
    }
}
#[test]
fn remembered_scroll_reports_consumed_distance_and_preserves_position() {
    use JValue::{Int as I, Null};
    let mut vm = vm();
    let c = composer(&mut vm).unwrap();
    const KT: &str = "Landroidx/compose/foundation/ScrollKt;";
    const STATE: &str = "Landroidx/compose/foundation/ScrollState;";
    const REMEMBER: &str =
        "(ILandroidx/compose/runtime/Composer;II)Landroidx/compose/foundation/ScrollState;";
    const SCROLL: &str = "(ILkotlin/coroutines/Continuation;)Ljava/lang/Object;";
    bind(&mut vm, KT, "rememberScrollState", REMEMBER);
    bind(&mut vm, STATE, "getValue", "()I");
    bind(&mut vm, STATE, "scrollTo", SCROLL);
    slots::reset(&mut vm, c).unwrap();
    let state = vm
        .invoke_static(
            KT,
            "rememberScrollState",
            REMEMBER,
            vec![I(12), c, I(0), I(0)],
        )
        .unwrap();
    let consumed = invoke(&mut vm, state, "scrollTo", SCROLL, vec![I(-4), Null]).unwrap();
    assert_eq!(
        invoke(&mut vm, consumed, "floatValue", "()F", vec![]).unwrap(),
        JValue::Float(-12.0)
    );
    slots::reset(&mut vm, c).unwrap();
    let again = vm
        .invoke_static(
            KT,
            "rememberScrollState",
            REMEMBER,
            vec![I(35), c, I(0), I(0)],
        )
        .unwrap();
    assert_eq!(state, again);
    assert_eq!(
        invoke(&mut vm, state, "getValue", "()I", vec![]).unwrap(),
        I(0)
    );
}

#[test]
fn provided_value_is_scoped_to_the_callback_and_restored_on_failure() {
    let mut vm = vm();
    let c = composer(&mut vm).unwrap();
    const KT: &str = "Landroidx/compose/runtime/CompositionLocalKt;";
    const SIG:&str="(Landroidx/compose/runtime/ProvidedValue;Lkotlin/jvm/functions/Function2;Landroidx/compose/runtime/Composer;I)V";
    bind(&mut vm, KT, "CompositionLocalProvider", SIG);
    let local = opaque(
        &mut vm,
        "Landroidx/compose/runtime/ProvidableCompositionLocal;",
    )
    .unwrap();
    let provided = opaque(&mut vm, "Landroidx/compose/runtime/ProvidedValue;").unwrap();
    set(&mut vm, local, "provided", JValue::Int(7));
    set(&mut vm, provided, "local", local);
    set(&mut vm, provided, "value", JValue::Int(99));
    let block = "Ldexvm/internal/ProviderTest;";
    let content = opaque(&mut vm, block).unwrap();
    set(&mut vm, content, "local", local);
    vm.register_platform_method(
        block,
        "invoke",
        "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
        true,
        |vm, a| {
            let local = get(vm, a[0], "local");
            set(vm, a[0], "seen", get(vm, local, "provided"));
            Err(failure(vm, "callback failed"))
        },
    )
    .unwrap();
    assert!(vm
        .invoke_static(
            KT,
            "CompositionLocalProvider",
            SIG,
            vec![provided, content, c, JValue::Int(0)]
        )
        .is_err());
    assert_eq!(get(&vm, content, "seen"), JValue::Int(99));
    assert_eq!(get(&vm, local, "provided"), JValue::Int(7));
}

#[test]
fn material_type_scale_supports_guest_line_height_arithmetic() {
    let mut vm = vm();
    const STYLE: &str = "Landroidx/compose/ui/text/TextStyle;";
    const TYPO: &str = "Landroidx/compose/material3/Typography;";
    const UNIT: &str = "Landroidx/compose/ui/unit/TextUnit;";
    const OPS: &str = "Landroidx/compose/ui/unit/TextUnitKt;";
    bind(&mut vm, OPS, "checkArithmetic--R2X_6o", "(J)V");
    bind(&mut vm, OPS, "pack", "(JF)J");
    bind(&mut vm, UNIT, "getRawType-impl", "(J)J");
    bind(&mut vm, UNIT, "getValue-impl", "(J)F");
    for (sig, raw) in [
        ("(D)J", JValue::Long(20.8_f64.to_bits() as i64)),
        ("(F)J", JValue::Int(20.8_f32.to_bits() as i32)),
    ] {
        bind(&mut vm, OPS, "getSp", sig);
        assert_eq!(
            vm.invoke_static(OPS, "getSp", sig, vec![raw]).unwrap(),
            JValue::Long((1_i64 << 32) | i64::from(20.8_f32.to_bits()))
        );
    }
    let typography = opaque(&mut vm, TYPO).unwrap();
    for (role, expected) in [("getHeadlineSmall", 24.), ("getBodyMedium", 14.)] {
        let style =
            runtime::dispatch(&mut vm, TYPO, role, &format!("(){STYLE}"), &[typography]).unwrap();
        let size =
            runtime::dispatch(&mut vm, STYLE, "getFontSize-XSAIIZE", "()J", &[style]).unwrap();
        vm.invoke_static(OPS, "checkArithmetic--R2X_6o", "(J)V", vec![size])
            .unwrap();
        let kind = vm
            .invoke_static(UNIT, "getRawType-impl", "(J)J", vec![size])
            .unwrap();
        let value = vm
            .invoke_static(UNIT, "getValue-impl", "(J)F", vec![size])
            .unwrap();
        assert_eq!(value, JValue::Float(expected));
        let height = vm
            .invoke_static(
                OPS,
                "pack",
                "(JF)J",
                vec![kind, JValue::Float(expected * 1.3)],
            )
            .unwrap();
        assert_eq!(
            height,
            JValue::Long((1_i64 << 32) | i64::from((expected * 1.3).to_bits()))
        );
    }
}

#[test]
fn discovery_keeps_modifier_order_defaults_and_interactions() {
    const PAD: &str = "Landroidx/compose/foundation/layout/PaddingKt;";
    const SIZE: &str = "Landroidx/compose/foundation/layout/SizeKt;";
    const MOD: &str = "Landroidx/compose/ui/Modifier;";
    const SIG: &str =
        "(Landroidx/compose/ui/Modifier;FFILjava/lang/Object;)Landroidx/compose/ui/Modifier;";
    let mut vm = vm();
    vm.define_host_class(MOD).unwrap();
    vm.define_host_class("Landroidx/compose/foundation/layout/PaddingValues;")
        .unwrap();
    let base = opaque(&mut vm, MOD).unwrap();
    set(&mut vm, base, "enabled", JValue::Int(1));
    bind(&mut vm, PAD, "padding-VpY3zN4$default", SIG);
    bind(&mut vm, SIZE, "defaultMinSize-VpY3zN4$default", SIG);
    let args = |v| {
        vec![
            v,
            JValue::Float(8.),
            JValue::Float(99.),
            JValue::Int(2),
            JValue::Null,
        ]
    };
    let padded = vm
        .invoke_static(PAD, "padding-VpY3zN4$default", SIG, args(base))
        .unwrap();
    let sized = vm
        .invoke_static(SIZE, "defaultMinSize-VpY3zN4$default", SIG, args(padded))
        .unwrap();
    bind(&mut vm, SIZE, "widthIn-VpY3zN4$default", SIG);
    let bounded = vm
        .invoke_static(
            SIZE,
            "widthIn-VpY3zN4$default",
            SIG,
            vec![
                sized,
                JValue::Float(0.),
                JValue::Float(42.),
                JValue::Int(1),
                JValue::Null,
            ],
        )
        .unwrap();
    assert_eq!(get(&vm, bounded, "maxWidth"), JValue::Float(42.));
    assert!(matches!(get(&vm,bounded,"minWidth"),JValue::Float(f) if f.is_nan()));
    assert_eq!(get(&vm, sized, "outer"), padded);
    assert_eq!(get(&vm, sized, "enabled"), JValue::Int(1));
    assert_eq!(get(&vm, sized, "minWidth"), JValue::Float(8.));
    let edges = get(&vm, padded, "padding");
    assert_eq!(get(&vm, edges, "start"), JValue::Float(8.));
    assert_eq!(get(&vm, edges, "bottom"), JValue::Float(0.));
    assert_eq!(get(&vm, base, "padding"), JValue::Null);
    assert!(portable::binding(PAD, "padding-3ABfNKs", SIG).is_none());
}

#[test]
fn disposable_runs_after_commit_and_disposes_on_key_change_and_removal() {
    let mut vm = vm();
    let c = composer(&mut vm).unwrap();
    let view = opaque(&mut vm, VIEW).unwrap();
    set(&mut vm, c, "view", view);
    let block = opaque(&mut vm, "Ltest/Resource;").unwrap();
    vm.register_platform_method(
        "Ltest/Resource;",
        "invoke",
        "(Ljava/lang/Object;)Ljava/lang/Object;",
        true,
        |vm, a| {
            let n = get(vm, a[0], "starts").as_int();
            set(vm, a[0], "starts", JValue::Int(n + 1));
            Ok(a[0])
        },
    )
    .unwrap();
    vm.register_platform_method("Ltest/Resource;", "dispose", "()V", true, |vm, a| {
        let n = get(vm, a[0], "stops").as_int();
        set(vm, a[0], "stops", JValue::Int(n + 1));
        Ok(JValue::Null)
    })
    .unwrap();
    for (key, starts, stops) in [("a", 1, 0), ("a", 1, 0), ("b", 2, 1)] {
        slots::reset(&mut vm, c).unwrap();
        let k = vm.alloc_string(key);
        effects::schedule(&mut vm, &[k, block, c, JValue::Int(0)]).unwrap();
        if starts == 1 && get(&vm, view, "disposables").is_null_ref() {
            assert_eq!(get(&vm, block, "starts").as_int(), 0);
        }
        effects::commit(&mut vm, view).unwrap();
        assert_eq!(get(&vm, block, "starts").as_int(), starts);
        assert_eq!(get(&vm, block, "stops").as_int(), stops);
    }
    effects::commit(&mut vm, view).unwrap();
    effects::commit(&mut vm, view).unwrap();
    assert_eq!(get(&vm, block, "stops").as_int(), 2);
}

#[test]
fn producer_starts_before_snapshot_and_cancels_suspended_work() {
    let mut vm = vm();
    let c = composer(&mut vm).unwrap();
    let view = opaque(&mut vm, VIEW).unwrap();
    set(&mut vm, c, "view", view);
    let block = opaque(&mut vm, "Ltest/Ticker;").unwrap();
    vm.register_platform_method(
        "Ltest/Ticker;",
        "invoke",
        "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
        true,
        |vm, a| {
            set(vm, a[1], "value", JValue::Int(7));
            vm.invoke_static(
                "Lkotlinx/coroutines/DelayKt;",
                "delay",
                "(JLkotlin/coroutines/Continuation;)Ljava/lang/Object;",
                vec![JValue::Long(5000), JValue::Null],
            )
            .map_err(NatErr::Fatal)
        },
    )
    .unwrap();
    dexvm::vm::scheduler::run(
        &mut vm,
        std::sync::Arc::new(|_| panic!("unexpected transport")),
        || {},
        move |vm| {
            slots::reset(vm, c)?;
            let state = effects::produce(vm, &[JValue::Int(1), block, c, JValue::Int(0)])?;
            assert_eq!(get(vm, state, "value"), JValue::Int(1));
            effects::launch(vm, view)?;
            assert_eq!(get(vm, state, "value"), JValue::Int(7));
            let job = get(vm, state, "job");
            effects::finish(vm, view)?;
            assert_eq!(
                invoke(vm, job, "isCancelled", "()Z", vec![])?,
                JValue::Int(1)
            );
            Ok(JValue::Null)
        },
    )
    .unwrap();
}

#[test]
fn node_protocol_uses_real_slots_and_modifier_setters() {
    let mut vm = vm();
    let c = composer(&mut vm).unwrap();
    let view = new(&mut vm, VIEW).unwrap();
    let mut last = JValue::Null;
    let companion = opaque(
        &mut vm,
        "Landroidx/compose/ui/node/ComposeUiNode$Companion;",
    )
    .unwrap();
    for pass in 0..2 {
        slots::reset(&mut vm, c).unwrap();
        set(&mut vm, c, "parent", view);
        set(&mut vm, c, "view", view);
        runtime::dispatch(&mut vm, COMPOSER, "startReusableNode", "()V", &[c]).unwrap();
        let inserting = runtime::dispatch(&mut vm, COMPOSER, "getInserting", "()Z", &[c]).unwrap();
        assert_eq!(inserting.truthy(), pass == 0);
        let ty = "Landroidx/compose/ui/node/ComposeUiNode$Companion;";
        let factory = portable::binding(ty, "getConstructor", "()Lkotlin/jvm/functions/Function0;")
            .unwrap()
            .1;
        let constructor = factory(&mut vm, &[companion]).unwrap();
        let group = get(&vm, c, "parent");
        if pass == 0 {
            runtime::dispatch(
                &mut vm,
                COMPOSER,
                "createNode",
                "(Lkotlin/jvm/functions/Function0;)V",
                &[c, constructor],
            )
            .unwrap();
            last = get(&vm, group, "composeNode");
            assert!(!last.is_null_ref());
        } else {
            runtime::dispatch(&mut vm, COMPOSER, "useNode", "()V", &[c]).unwrap();
            assert_eq!(get(&vm, group, "composeNode"), last);
        }
        let sig = "()Lkotlin/jvm/functions/Function2;";
        let method = portable::binding(ty, "getSetModifier", sig).unwrap().1;
        if pass == 0 {
            vm.register_platform_method(ty, "getSetModifier", sig, true, method)
                .unwrap();
        }
        let setter = vm.invoke_virtual(companion, "getSetModifier", sig).unwrap();
        let value = opaque(&mut vm, "Landroidx/compose/ui/Modifier;").unwrap();
        set(&mut vm, value, "enabled", JValue::Int(pass));
        let update=portable::binding("Landroidx/compose/runtime/Updater;","set-impl","(Landroidx/compose/runtime/Composer;Ljava/lang/Object;Lkotlin/jvm/functions/Function2;)V").unwrap().1;
        update(&mut vm, &[c, value, setter]).unwrap();
        assert_eq!(get(&vm, group, "enabled"), JValue::Int(pass));
        runtime::dispatch(&mut vm, COMPOSER, "endNode", "()V", &[c]).unwrap();
        assert_eq!(get(&vm, c, "parent"), view);
    }
}
