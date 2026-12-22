//! Shared AndroidX fragment callbacks. The manager owns the child relationship;
//! the outermost activity, not the parent fragment, supplies the Context.
use super::*;

const CONTEXT: &str = "(Landroid/content/Context;)V";
const CHANGE: &str = "(Landroid/content/res/Configuration;)V";

pub(super) fn host(vm: &mut Vm, mut manager: JValue, fragment: JValue) -> R {
    for _ in 0..32 {
        let owner = get(vm, manager, "owner");
        if owner == fragment {
            return Err(failure(vm, "cyclic fragment hierarchy"));
        }
        if owner.is_null_ref() {
            return installed_activity(vm).ok_or_else(|| failure(vm, "missing fragment host"));
        }
        let parent = get(vm, owner, "parentFragmentManager");
        if parent.is_null_ref() {
            let class = vm
                .object_class(owner)
                .ok_or_else(|| failure(vm, "invalid fragment owner"))?;
            let context = vm
                .ensure_class_by_desc("Landroid/content/Context;")
                .map_err(NatErr::Fatal)?;
            if vm.is_assignable(class, context).map_err(NatErr::Fatal)? {
                return Ok(owner);
            }
            return installed_activity(vm).ok_or_else(|| failure(vm, "unattached fragment parent"));
        }
        manager = parent;
    }
    Err(failure(vm, "fragment nesting limit"))
}

pub(super) fn dispatch(vm: &mut Vm, fragment: JValue, context: JValue) -> R {
    // The host is available from getContext during the guest override, including
    // before super.onAttach is called.
    set(vm, fragment, "attachedContext", context);
    invoke(vm, fragment, "onAttach", CONTEXT, vec![context])
}

fn on_attach(vm: &mut Vm, a: &[JValue]) -> R {
    if a[1].is_null_ref() {
        return Err(failure(vm, "null fragment context"));
    }
    let current = get(vm, a[0], "attachedContext");
    if !current.is_null_ref() && current != a[1] {
        return Err(failure(vm, "fragment attached to another host"));
    }
    set(vm, a[0], "attachedContext", a[1]);
    Ok(JValue::Null)
}

fn changed(vm: &mut Vm, a: &[JValue]) -> R {
    if a[1].is_null_ref() {
        return Err(failure(vm, "null fragment configuration"));
    }
    if let Some(host) = installed_activity(vm) {
        set(vm, host, "configuration", a[1]);
    }
    // Snapshot the list, but a preceding callback can detach another child.
    let manager = get(vm, a[0], "fragmentManager");
    for child in list(vm, get(vm, manager, "activeFragments")) {
        if get(vm, child, "parentFragmentManager") == manager {
            invoke(vm, child, "onConfigurationChanged", CHANGE, vec![a[1]])?;
        }
    }
    Ok(JValue::Null)
}

pub(super) fn install(vm: &mut Vm) -> Result<(), String> {
    register_methods(
        vm,
        "Landroidx/fragment/app/Fragment;",
        true,
        &[
            ("onAttach", CONTEXT, on_attach),
            ("onConfigurationChanged", CHANGE, changed),
        ],
    )
}
