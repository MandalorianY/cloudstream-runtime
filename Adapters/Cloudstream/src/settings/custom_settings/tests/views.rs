use super::*;

#[test]
fn headless_settings_preserve_layout_rules_and_scope_child_managers() {
    let mut runtime = crate::Runtime::prepare(PACKAGE, crate::bundled_sdk::BUNDLED_SDK).unwrap();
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
    let mut runtime = crate::Runtime::prepare(PACKAGE, crate::bundled_sdk::BUNDLED_SDK).unwrap();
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
fn property_animations_commit_only_the_requested_final_values() {
    let mut runtime = crate::Runtime::prepare(PACKAGE, crate::bundled_sdk::BUNDLED_SDK).unwrap();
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
    let mut runtime = crate::Runtime::prepare(PACKAGE, crate::bundled_sdk::BUNDLED_SDK).unwrap();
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
fn horizontal_scroll_fading_flags_are_independent_and_per_view() {
    let mut runtime = crate::Runtime::prepare(PACKAGE, crate::bundled_sdk::BUNDLED_SDK).unwrap();
    let vm = runtime.context.vm();
    install(vm).unwrap();
    let view = new(vm, "Landroid/widget/HorizontalScrollView;").unwrap();
    let other = new(vm, "Landroid/widget/HorizontalScrollView;").unwrap();
    let horizontal = |vm: &mut Vm, view| {
        invoke(vm, view, "isHorizontalFadingEdgeEnabled", "()Z", vec![]).unwrap()
    };
    assert_eq!(horizontal(vm, view), JValue::Int(0));
    invoke(
        vm,
        view,
        "setHorizontalFadingEdgeEnabled",
        "(Z)V",
        vec![JValue::Int(1)],
    )
    .unwrap();
    assert_eq!(horizontal(vm, view), JValue::Int(1));
    assert_eq!(horizontal(vm, other), JValue::Int(0));
    assert_eq!(
        invoke(vm, view, "isVerticalFadingEdgeEnabled", "()Z", vec![]).unwrap(),
        JValue::Int(0)
    );
    invoke(
        vm,
        view,
        "setHorizontalFadingEdgeEnabled",
        "(Z)V",
        vec![JValue::Int(0)],
    )
    .unwrap();
    assert_eq!(horizontal(vm, view), JValue::Int(0));
}

#[test]
fn provider_text_views_accept_typefaces_without_installing_settings() {
    let mut runtime = crate::Runtime::prepare(PACKAGE, crate::bundled_sdk::BUNDLED_SDK).unwrap();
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
