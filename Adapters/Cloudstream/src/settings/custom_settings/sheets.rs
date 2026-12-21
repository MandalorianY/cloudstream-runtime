//! Material sheet state is owned by the dialog, not by the VM or provider.
//! The injected browser renderer owns presentation and physical dimensions.
use super::*;

const SHEET: &str = "Lcom/google/android/material/bottomsheet/BottomSheetDialog;";
const BEHAVIOR: &str = "Lcom/google/android/material/bottomsheet/BottomSheetBehavior;";
const FRAGMENT: &str = "Lcom/google/android/material/bottomsheet/BottomSheetDialogFragment;";

fn behavior(vm: &mut Vm, a: &[JValue]) -> R {
    let dialog = a[0];
    let id = dialog.as_obj() as usize;
    let existing = match &vm.arena.objects[id].native {
        Some(Native::AndroidDialog(d)) => d.sheet_behavior,
        Some(Native::Map(_)) => get(vm, dialog, "behavior"),
        _ => return Err(failure(vm, "uninitialized sheet")),
    };
    if !existing.is_null_ref() {
        return Ok(existing);
    }
    let value = allocate(vm, BEHAVIOR)?;
    set(vm, value, "dialog", dialog);
    set(vm, value, "state", JValue::Int(4));
    set(vm, value, "peek", JValue::Int(-1));
    set(vm, value, "skip", JValue::Int(0));
    if let Some(Native::AndroidDialog(d)) = &mut vm.arena.objects[id].native {
        d.sheet_behavior = value;
    } else {
        set(vm, dialog, "behavior", value);
    }
    Ok(value)
}

fn state(vm: &mut Vm, a: &[JValue]) -> R {
    let value = a[1].as_int();
    if !(3..=6).contains(&value) {
        return Err(failure(vm, "expected a stable bottom sheet state"));
    }
    let dialog = get(vm, a[0], "dialog");
    if dialog.is_null_ref() {
        return Err(failure(vm, "uninitialized behavior"));
    }
    if value == 5 {
        if get(vm, a[0], "hideable") == JValue::Int(0) {
            return Ok(JValue::Null);
        }
        if let Some(Native::AndroidDialog(d)) = &vm.arena.objects[dialog.as_obj() as usize].native {
            if !d.cancelable {
                return Ok(JValue::Null);
            }
        }
        invoke(vm, dialog, "dismiss", "()V", vec![])?;
    }
    set(vm, a[0], "state", a[1]);
    Ok(JValue::Null)
}

pub(super) fn install(vm: &mut Vm) -> Result<(), String> {
    for (child, parent) in [
        (SHEET, "Landroid/app/Dialog;"),
        (FRAGMENT, "Landroidx/fragment/app/DialogFragment;"),
    ] {
        let base = vm.ensure_class_by_desc(parent).map_err(|e| e.to_string())?;
        let class = vm.define_host_class(child).map_err(|e| e.to_string())?;
        vm.classes[class as usize].superclass = Some(base);
    }
    vm.define_host_class(BEHAVIOR).map_err(|e| e.to_string())?;
    register(vm, FRAGMENT, "<init>", "()V", true, |_, _| Ok(JValue::Null))?;
    register(
        vm,
        FRAGMENT,
        "onCreateDialog",
        "(Landroid/os/Bundle;)Landroid/app/Dialog;",
        true,
        |vm, a| prompt_fragments::create_dialog(vm, a, SHEET),
    )?;
    register(
        vm,
        SHEET,
        "getBehavior",
        "()Lcom/google/android/material/bottomsheet/BottomSheetBehavior;",
        true,
        behavior,
    )?;
    register(
        vm,
        SHEET,
        "setDismissWithAnimation",
        "(Z)V",
        true,
        |vm, a| {
            let owner = behavior(vm, a)?;
            set(vm, owner, "animateDismiss", a[1]);
            Ok(JValue::Null)
        },
    )?;
    register(
        vm,
        SHEET,
        "getDismissWithAnimation",
        "()Z",
        true,
        |vm, a| {
            let owner = behavior(vm, a)?;
            Ok(JValue::Int(get(vm, owner, "animateDismiss").as_int()))
        },
    )?;
    register(vm, BEHAVIOR, "setDraggable", "(Z)V", true, |vm, a| {
        set(vm, a[0], "draggable", a[1]);
        Ok(JValue::Null)
    })?;
    register(vm, BEHAVIOR, "isDraggable", "()Z", true, |vm, a| {
        Ok(JValue::Int(i32::from(
            get(vm, a[0], "draggable") != JValue::Int(0),
        )))
    })?;
    register(vm, BEHAVIOR, "setHideable", "(Z)V", true, |vm, a| {
        set(vm, a[0], "hideable", a[1]);
        Ok(JValue::Null)
    })?;
    register(vm, BEHAVIOR, "isHideable", "()Z", true, |vm, a| {
        Ok(JValue::Int(i32::from(
            get(vm, a[0], "hideable") != JValue::Int(0),
        )))
    })?;
    register(vm, BEHAVIOR, "setMaxWidth", "(I)V", true, |vm, a| {
        set(vm, a[0], "maxWidth", a[1]);
        Ok(JValue::Null)
    })?;
    register(vm, BEHAVIOR, "getMaxWidth", "()I", true, |vm, a| {
        Ok(match get(vm, a[0], "maxWidth") {
            JValue::Null => JValue::Int(-1),
            v => v,
        })
    })?;
    register(vm, BEHAVIOR, "setState", "(I)V", true, state)?;
    register(vm, BEHAVIOR, "getState", "()I", true, |vm, a| {
        Ok(get(vm, a[0], "state"))
    })?;
    register(vm, BEHAVIOR, "setPeekHeight", "(I)V", true, |vm, a| {
        set(vm, a[0], "peek", JValue::Int(a[1].as_int().max(-1)));
        Ok(JValue::Null)
    })?;
    register(vm, BEHAVIOR, "getPeekHeight", "()I", true, |vm, a| {
        Ok(get(vm, a[0], "peek"))
    })?;
    register(vm, BEHAVIOR, "setSkipCollapsed", "(Z)V", true, |vm, a| {
        set(vm, a[0], "skip", a[1]);
        Ok(JValue::Null)
    })?;
    register(vm, BEHAVIOR, "getSkipCollapsed", "()Z", true, |vm, a| {
        Ok(get(vm, a[0], "skip"))
    })
}
