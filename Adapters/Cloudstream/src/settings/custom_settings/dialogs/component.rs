//! ComponentDialog context and window attributes used by the settings renderer.
use super::*;

pub(super) fn component_init(vm: &mut Vm, a: &[JValue]) -> R {
    init(vm, a)?;
    set(vm, a[0], "context", a[1]);
    Ok(JValue::Null)
}
pub(super) fn component_window(vm: &mut Vm, a: &[JValue]) -> R {
    let existing = get(vm, a[0], "window");
    let context = get(vm, a[0], "context");
    if !existing.is_null_ref() || context.is_null_ref() {
        return Ok(existing);
    }
    let window = vm.new_dialog_window(context)?;
    set(vm, a[0], "window", window);
    Ok(window)
}
// Keep the dialog's guest ARGB values; the renderer owns actual system bars.
pub(super) fn window_bar_color<const BAR: usize>(vm: &mut Vm, a: &[JValue]) -> R {
    let JValue::Obj(id) = a[0] else {
        return Err(failure(vm, "invalid settings window"));
    };
    let Some(Native::AndroidWindow { bar_colors, .. }) =
        vm.arena.get_mut(id).and_then(|object| object.native.as_mut())
    else {
        return Err(failure(vm, "invalid settings window"));
    };
    if let Some(color) = a.get(1) {
        bar_colors[BAR] = color.as_int();
        Ok(JValue::Null)
    } else {
        Ok(JValue::Int(bar_colors[BAR]))
    }
}
pub(super) fn component_context(vm: &mut Vm, a: &[JValue]) -> R {
    Ok(get(vm, a[0], "context"))
}
pub(super) fn component_listener(vm: &mut Vm, a: &[JValue]) -> R {
    set(vm, a[0], "onDismiss", a[1]);
    Ok(JValue::Null)
}
pub(super) fn is_showing(vm: &mut Vm, a: &[JValue]) -> R {
    let root = roots(vm)?;
    let mut current = vm.classes[root as usize].statics[1];
    for _ in 0..20 {
        if current == a[0] {
            return Ok(JValue::Int(1));
        }
        if current.is_null_ref() {
            break;
        }
        current = get(vm, current, "previous");
    }
    Ok(JValue::Int(0))
}
pub(super) fn component_dismiss(vm: &mut Vm, a: &[JValue]) -> R {
    let root = roots(vm)?;
    let active = vm.classes[root as usize].statics[1];
    dismiss(vm, a)?;
    if active == a[0] {
        invoke(
            vm,
            get(vm, a[0], "onDismiss"),
            "onDismiss",
            "(Landroid/content/DialogInterface;)V",
            vec![a[0]],
        )?;
    }
    Ok(JValue::Null)
}

pub(super) fn install(vm: &mut Vm) -> Result<(), String> {
    // The host renderer owns system-bar appearance. Keep the compatibility
    // facade separate from the framework's WindowInsetsController class.
    let compat = "Landroidx/core/view/WindowCompat;";
    let controller = "Landroidx/core/view/WindowInsetsControllerCompat;";
    register_methods(vm, compat, false, &[
        ("setDecorFitsSystemWindows", "(Landroid/view/Window;Z)V", noop),
        (
            "getInsetsController",
            "(Landroid/view/Window;Landroid/view/View;)Landroidx/core/view/WindowInsetsControllerCompat;",
            |vm, _| allocate(vm, "Landroidx/core/view/WindowInsetsControllerCompat;"),
        ),
    ])?;
    for name in [
        "setAppearanceLightStatusBars",
        "setAppearanceLightNavigationBars",
    ] {
        register(vm, controller, name, "(Z)V", true, noop)?;
    }
    let component_dialog = "Landroidx/activity/ComponentDialog;";
    let dialog = vm
        .ensure_class_by_desc("Landroid/app/Dialog;")
        .map_err(|e| e.to_string())?;
    let component = vm
        .define_host_class(component_dialog)
        .map_err(|e| e.to_string())?;
    vm.classes[component as usize].superclass = Some(dialog);
    register_methods(vm, component_dialog, true, &[
        (
            "<init>",
            "(Landroid/content/Context;IILkotlin/jvm/internal/DefaultConstructorMarker;)V",
            component_init,
        ),
        ("<init>", "(Landroid/content/Context;I)V", component_init),
        ("<init>", "(Landroid/content/Context;)V", component_init),
        ("getContext", "()Landroid/content/Context;", component_context),
        ("setContentView", "(Landroid/view/View;)V", set_content_view),
        ("requestWindowFeature", "(I)Z", request_window_feature),
    ])?;
    register(
        vm,
        "Landroidx/appcompat/app/AppCompatDialog;",
        "supportRequestWindowFeature",
        "(I)Z",
        true,
        request_window_feature,
    )?;
    register_methods(vm, component_dialog, true, &[
        (
            "setOnDismissListener",
            "(Landroid/content/DialogInterface$OnDismissListener;)V",
            component_listener,
        ),
        ("dismiss", "()V", component_dismiss),
    ])?;
    Ok(())
}
