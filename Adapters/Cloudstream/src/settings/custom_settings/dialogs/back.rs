//! Keep callbacks on the dialog's dispatcher, separate from visible controls.
use super::*;

const DISPATCHER: &str = "Landroidx/activity/OnBackPressedDispatcher;";
const CALLBACK: &str = "Landroidx/activity/OnBackPressedCallback;";

fn dispatcher(vm: &mut Vm, a: &[JValue]) -> R {
    let existing = get(vm, a[0], "backDispatcher");
    if !existing.is_null_ref() {
        return Ok(existing);
    }
    let value = allocate(vm, DISPATCHER)?;
    set(vm, value, "dialog", a[0]);
    set(vm, a[0], "backDispatcher", value);
    Ok(value)
}

fn active(vm: &Vm, owner: JValue) -> Option<JValue> {
    list(vm, get(vm, owner, "children"))
        .into_iter()
        .rev()
        .find(|callback| get(vm, *callback, "backEnabled") == JValue::Int(1))
}

pub(in crate::custom_settings) fn available(vm: &Vm, dialog: JValue) -> bool {
    !get(vm, dialog, "previous").is_null_ref()
        || active(vm, get(vm, dialog, "backDispatcher")).is_some()
}

pub(in crate::custom_settings) fn handle(vm: &mut Vm, dialog: JValue) -> R {
    if let Some(callback) = active(vm, get(vm, dialog, "backDispatcher")) {
        return invoke(vm, callback, "handleOnBackPressed", "()V", vec![]);
    }
    dismiss(vm, &[dialog])
}

fn enable(vm: &mut Vm, a: &[JValue]) -> R {
    set(vm, a[0], "backEnabled", a[1]);
    Ok(JValue::Null)
}

pub(super) fn install(vm: &mut Vm) -> Result<(), String> {
    register_methods(
        vm,
        CALLBACK,
        true,
        &[
            ("<init>", "(Z)V", enable),
            ("setEnabled", "(Z)V", enable),
            ("isEnabled", "()Z", |vm, a| Ok(get(vm, a[0], "backEnabled"))),
        ],
    )?;
    register_methods(
        vm,
        DISPATCHER,
        true,
        &[
            (
                "addCallback",
                "(Landroidx/activity/OnBackPressedCallback;)V",
                |vm, a| append_child(vm, a[0], a[1]),
            ),
            ("onBackPressed", "()V", |vm, a| {
                handle(vm, get(vm, a[0], "dialog"))
            }),
        ],
    )?;
    for owner in [
        "Landroidx/activity/ComponentDialog;",
        "Lcom/google/android/material/bottomsheet/BottomSheetDialog;",
    ] {
        register(
            vm,
            owner,
            "getOnBackPressedDispatcher",
            "()Landroidx/activity/OnBackPressedDispatcher;",
            true,
            dispatcher,
        )?;
    }
    Ok(())
}
