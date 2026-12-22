//! Keep callbacks on the dialog's dispatcher, separate from visible controls.
use super::*;

const DISPATCHER: &str = "Landroidx/activity/OnBackPressedDispatcher;";
const CALLBACK: &str = "Landroidx/activity/OnBackPressedCallback;";

fn current(vm: &Vm, dialog: JValue) -> JValue {
    if let JValue::Obj(id) = dialog {
        if let Some(Native::AndroidDialog(state)) = &vm.arena.objects[id as usize].native {
            return state.back_dispatcher;
        }
    }
    get(vm, dialog, "backDispatcher")
}

fn dispatcher(vm: &mut Vm, a: &[JValue]) -> R {
    let existing = current(vm, a[0]);
    if !existing.is_null_ref() {
        return Ok(existing);
    }
    let value = allocate(vm, DISPATCHER)?;
    set(vm, value, "dialog", a[0]);
    if let Some(Native::AndroidDialog(state)) = &mut vm.arena.objects[a[0].as_obj() as usize].native
    {
        state.back_dispatcher = value;
    } else {
        set(vm, a[0], "backDispatcher", value);
    }
    Ok(value)
}

fn active(vm: &Vm, owner: JValue) -> Option<JValue> {
    list(vm, get(vm, owner, "children"))
        .into_iter()
        .rev()
        .find(|callback| get(vm, *callback, "backEnabled") == JValue::Int(1))
}

pub(in crate::custom_settings) fn available(vm: &Vm, dialog: JValue) -> bool {
    !get(vm, dialog, "backHandler").is_null_ref()
        || !get(vm, dialog, "previous").is_null_ref()
        || active(vm, current(vm, dialog)).is_some()
}

pub(in crate::custom_settings) fn handle(vm: &mut Vm, dialog: JValue) -> R {
    if let Some(callback) = active(vm, current(vm, dialog)) {
        return invoke(vm, callback, "handleOnBackPressed", "()V", vec![]);
    }
    if let JValue::Obj(id) = dialog {
        if matches!(
            vm.arena.objects[id as usize].native,
            Some(Native::AndroidDialog(_))
        ) {
            return invoke(vm, dialog, "dismiss", "()V", vec![]);
        }
    }
    dismiss(vm, &[dialog])
}

fn attach(vm: &mut Vm, a: &[JValue]) -> R {
    let mut owners = list(vm, get(vm, a[1], "dispatchers"));
    if !owners.contains(&a[0]) {
        if owners.len() >= 512 {
            return Err(failure(vm, "callback dispatcher limit"));
        }
        owners.push(a[0]);
        let value = array(vm, owners)?;
        set(vm, a[1], "dispatchers", value);
    }
    append_child(vm, a[0], a[1])
}

fn remove(vm: &mut Vm, a: &[JValue]) -> R {
    for owner in list(vm, get(vm, a[0], "dispatchers")) {
        if let JValue::Obj(id) = get(vm, owner, "children") {
            if let Some(Native::List(values)) = &mut vm.arena.objects[id as usize].native {
                values.retain(|v| *v != a[0]);
            }
        }
    }
    set(vm, a[0], "dispatchers", JValue::Null);
    Ok(JValue::Null)
}

fn enable(vm: &mut Vm, a: &[JValue]) -> R {
    set(vm, a[0], "backEnabled", a[1]);
    Ok(JValue::Null)
}

pub(in crate::custom_settings) fn install(vm: &mut Vm) -> Result<(), String> {
    register_methods(
        vm,
        CALLBACK,
        true,
        &[
            ("<init>", "(Z)V", enable),
            ("setEnabled", "(Z)V", enable),
            ("remove", "()V", remove),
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
                attach,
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
