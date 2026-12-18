//! Layout parameters and container-specific Android View APIs.
use super::*;

pub(super) fn params(vm: &mut Vm, a: &[JValue]) -> R {
    set(vm, a[0], "params", a[1]);
    Ok(JValue::Null)
}
fn init_layout_params(vm: &mut Vm, a: &[JValue]) -> R {
    let object = a[0].as_obj();
    vm.instance_field_set(object, "width", a[1]);
    vm.instance_field_set(object, "height", a[2]);
    match a.get(3) {
        Some(value @ JValue::Float(_)) => vm.instance_field_set(object, "weight", *value),
        Some(value @ JValue::Int(_)) => vm.instance_field_set(object, "gravity", *value),
        _ => false,
    };
    Ok(JValue::Null)
}
fn relative_rule(vm: &mut Vm, a: &[JValue]) -> R {
    let verb = a[1].as_int();
    if !(0..=21).contains(&verb) {
        return Err(failure(vm, "invalid relative layout rule"));
    }
    set(
        vm,
        a[0],
        &format!("rule:{verb}"),
        a.get(2).copied().unwrap_or(JValue::Int(-1)),
    );
    Ok(JValue::Null)
}

fn set_margins(vm: &mut Vm, a: &[JValue]) -> R {
    for (field, value) in ["leftMargin", "topMargin", "rightMargin", "bottomMargin"]
        .into_iter()
        .zip(&a[1..])
    {
        vm.instance_field_set(a[0].as_obj(), field, *value);
    }
    Ok(JValue::Null)
}
pub(super) fn get_params(vm: &mut Vm, a: &[JValue]) -> R {
    let value = get(vm, a[0], "params");
    if value.is_null_ref() {
        let value = allocate(vm, "Landroid/widget/LinearLayout$LayoutParams;")?;
        set(vm, a[0], "params", value);
        Ok(value)
    } else {
        Ok(value)
    }
}
pub(super) fn install_containers(vm: &mut Vm) -> Result<(), String> {
    for sig in [
        "(Landroid/view/View;I)V",
        "(Landroid/view/View;ILandroid/view/ViewGroup$LayoutParams;)V",
    ] {
        register(
            vm,
            "Landroid/view/ViewGroup;",
            "addView",
            sig,
            true,
            add_indexed,
        )?;
    }
    for sig in [
        "(Landroid/view/View;)V",
        "(Landroid/view/View;Landroid/view/ViewGroup$LayoutParams;)V",
        "(Landroid/view/View;II)V",
    ] {
        register(
            vm,
            "Landroid/view/ViewGroup;",
            "addView",
            sig,
            true,
            add_view,
        )?;
    }
    for (name, sig, f) in [
        (
            "getChildCount",
            "()I",
            child_count as fn(&mut Vm, &[JValue]) -> R,
        ),
        ("getChildAt", "(I)Landroid/view/View;", child_at),
        ("indexOfChild", "(Landroid/view/View;)I", child_index),
        ("removeViewAt", "(I)V", remove_at),
        ("removeViews", "(II)V", remove_children),
        ("setClipChildren", "(Z)V", |vm, a| {
            set(
                vm,
                a[0],
                "clipChildren",
                JValue::Int(i32::from(a[1].as_int() != 0)),
            );
            Ok(JValue::Null)
        }),
        ("getClipChildren", "()Z", |vm, a| {
            Ok(JValue::Int(i32::from(
                get(vm, a[0], "clipChildren") != JValue::Int(0),
            )))
        }),
    ] {
        register(vm, "Landroid/view/ViewGroup;", name, sig, true, f)?;
    }
    let params = "Landroid/widget/RelativeLayout$LayoutParams;";
    for signature in ["(I)V", "(II)V"] {
        register(vm, params, "addRule", signature, true, relative_rule)?;
    }
    register(vm, params, "removeRule", "(I)V", true, |vm, a| {
        relative_rule(vm, &[a[0], a[1], JValue::Int(0)])
    })?;
    register(vm, params, "getRule", "(I)I", true, |vm, a| {
        Ok(match get(vm, a[0], &format!("rule:{}", a[1].as_int())) {
            value @ JValue::Int(_) => value,
            _ => JValue::Int(0),
        })
    })?;
    let nested = "Landroidx/core/widget/NestedScrollView;";
    register(vm, nested, "setFillViewport", "(Z)V", true, |vm, a| {
        set(vm, a[0], "fillViewport", a[1]);
        Ok(JValue::Null)
    })?;
    register(vm, nested, "isFillViewport", "()Z", true, |vm, a| {
        Ok(JValue::Int(i32::from(
            get(vm, a[0], "fillViewport") == JValue::Int(1),
        )))
    })?;
    for class in [
        "Landroid/widget/ScrollView;",
        "Landroid/widget/HorizontalScrollView;",
    ] {
        register(vm, class, "setFillViewport", "(Z)V", true, noop)?;
    }
    register(
        vm,
        "Landroid/view/ViewGroup;",
        "removeAllViews",
        "()V",
        true,
        clear,
    )?;
    register_methods(vm, "Landroid/view/View;", true, &[
        ("setLayoutDirection", "(I)V", set_direction),
        ("getLayoutDirection", "()I", direction),
    ])?;
    for name in ["setOrientation", "setGravity"] {
        register(
            vm,
            "Landroid/widget/LinearLayout;",
            name,
            "(I)V",
            true,
            noop,
        )?;
    }
    register_methods(vm, "Landroid/widget/LinearLayout;", true, &[
        ("setWeightSum", "(F)V", noop),
        ("setOrientation", "(I)V", orientation),
    ])?;
    register_methods(vm, "Landroid/widget/CompoundButton;", true, &[
        ("setChecked", "(Z)V", checked),
        ("isChecked", "()Z", is_checked),
        (
            "setOnCheckedChangeListener",
            "(Landroid/widget/CompoundButton$OnCheckedChangeListener;)V",
            checked_listener,
        ),
        ("setButtonTintList", "(Landroid/content/res/ColorStateList;)V", noop),
    ])?;
    install_layout_params(vm)?;
    register(
        vm,
        "Landroid/view/ViewGroup;",
        "setDescendantFocusability",
        "(I)V",
        true,
        |vm, a| {
            set(vm, a[0], "descendantFocusability", a[1]);
            Ok(JValue::Null)
        },
    )?;
    Ok(())
}

pub(in crate::custom_settings) fn install_layout_params(vm: &mut Vm) -> Result<(), String> {
    for (class, sig) in [
        ("Landroid/view/ViewGroup$LayoutParams;", "(II)V"),
        ("Landroid/widget/LinearLayout$LayoutParams;", "(IIF)V"),
        ("Landroid/widget/LinearLayout$LayoutParams;", "(II)V"),
        ("Landroid/widget/FrameLayout$LayoutParams;", "(II)V"),
        ("Landroid/widget/RelativeLayout$LayoutParams;", "(II)V"),
        ("Landroid/widget/FrameLayout$LayoutParams;", "(III)V"),
    ] {
        register(vm, class, "<init>", sig, true, init_layout_params)?;
    }
    let margin = "Landroid/view/ViewGroup$MarginLayoutParams;";
    register(vm, margin, "setMarginStart", "(I)V", true, |vm, a| {
        set(vm, a[0], "start", a[1]);
        Ok(JValue::Null)
    })?;
    register(vm, margin, "setMarginEnd", "(I)V", true, |vm, a| {
        set(vm, a[0], "end", a[1]);
        Ok(JValue::Null)
    })?;
    register(vm, margin, "getMarginStart", "()I", true, |vm, a| {
        Ok(JValue::Int(get(vm, a[0], "start").as_int()))
    })?;
    register(vm, margin, "getMarginEnd", "()I", true, |vm, a| {
        Ok(JValue::Int(get(vm, a[0], "end").as_int()))
    })?;
    register(
        vm,
        "Landroid/view/ViewGroup$MarginLayoutParams;",
        "setMargins",
        "(IIII)V",
        true,
        set_margins,
    )?;
    Ok(())
}
