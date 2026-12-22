//! Browsing uses the injected Android dialog host, never the settings view tree.
use super::*;

const FRAGMENT: &str = "Landroidx/fragment/app/Fragment;";
const DIALOG: &str = "Landroidx/fragment/app/DialogFragment;";

fn context(vm: &mut Vm, a: &[JValue]) -> R {
    Ok(get(vm, a[0], "attachedContext"))
}

fn require_context(vm: &mut Vm, a: &[JValue]) -> R {
    let owner = context(vm, a)?;
    if owner.is_null_ref() {
        return Err(failure(vm, "fragment not attached"));
    }
    Ok(owner)
}

fn fragment_resources(vm: &mut Vm, a: &[JValue]) -> R {
    let owner = require_context(vm, a)?;
    invoke(
        vm,
        owner,
        "getResources",
        "()Landroid/content/res/Resources;",
        vec![],
    )
}

fn create(vm: &mut Vm, a: &[JValue]) -> R {
    create_dialog(vm, a, "Landroid/app/Dialog;")
}

pub(super) fn create_dialog(vm: &mut Vm, a: &[JValue], descriptor: &str) -> R {
    let owner = require_context(vm, a)?;
    let class = vm.ensure_class_by_desc(descriptor).map_err(NatErr::Fatal)?;
    let dialog = JValue::Obj(vm.alloc_instance(class).map_err(NatErr::Fatal)?);
    invoke(
        vm,
        dialog,
        "<init>",
        "(Landroid/content/Context;)V",
        vec![owner],
    )?;
    Ok(dialog)
}

fn show(vm: &mut Vm, a: &[JValue]) -> R {
    let fragment = a[0];
    transactions::attach(vm, a[1], fragment, a[2])?;
    let result = (|| {
        invoke(
            vm,
            fragment,
            "onCreate",
            "(Landroid/os/Bundle;)V",
            vec![JValue::Null],
        )?;
        let dialog = if get(vm, fragment, "showsDialog") == JValue::Int(0) {
            JValue::Null
        } else {
            let value = invoke(
                vm,
                fragment,
                "onCreateDialog",
                "(Landroid/os/Bundle;)Landroid/app/Dialog;",
                vec![JValue::Null],
            )?;
            if value.is_null_ref() {
                return Err(failure(vm, "fragment did not create a dialog"));
            }
            value
        };
        set(vm, fragment, "dialogInstance", dialog);
        let inflater = allocate(vm, "Landroid/view/LayoutInflater;")?;
        let root = invoke(vm, fragment, "onCreateView",
            "(Landroid/view/LayoutInflater;Landroid/view/ViewGroup;Landroid/os/Bundle;)Landroid/view/View;",
            vec![inflater, JValue::Null, JValue::Null])?;
        if !root.is_null_ref() {
            set(vm, fragment, "fragmentView", root);
            invoke(
                vm,
                dialog,
                "setContentView",
                "(Landroid/view/View;)V",
                vec![root],
            )?;
            invoke(
                vm,
                fragment,
                "onViewCreated",
                "(Landroid/view/View;Landroid/os/Bundle;)V",
                vec![root, JValue::Null],
            )?;
            transactions::created(vm, fragment, root)?;
        }
        invoke(vm, dialog, "show", "()V", vec![])?;
        transactions::resume(vm, fragment)
    })();
    if let Err(error) = result {
        // A host without a renderer must not report a visible or attached dialog.
        let dialog = get(vm, fragment, "dialogInstance");
        if !dialog.is_null_ref() {
            let _ = invoke(vm, dialog, "dismiss", "()V", vec![]);
        }
        set(vm, fragment, "dialogInstance", JValue::Null);
        if !get(vm, fragment, "fragmentView").is_null_ref() {
            let _ = invoke(vm, fragment, "onDestroyView", "()V", vec![]);
            set(vm, fragment, "fragmentView", JValue::Null);
        }
        transactions::detach(vm, fragment)?;
        return Err(error);
    }
    result
}

fn dismiss(vm: &mut Vm, a: &[JValue]) -> R {
    let dialog = get(vm, a[0], "dialogInstance");
    if dialog.is_null_ref()
        && get(vm, a[0], "showsDialog") == JValue::Int(0)
        && !get(vm, a[0], "parentFragmentManager").is_null_ref()
    {
        let has_view = !get(vm, a[0], "fragmentView").is_null_ref();
        transactions::detach(vm, a[0])?;
        if has_view {
            invoke(vm, a[0], "onDestroyView", "()V", vec![])?;
        }
        invoke(vm, a[0], "onDestroy", "()V", vec![])?;
    } else if !dialog.is_null_ref() {
        set(vm, a[0], "dialogInstance", JValue::Null);
        transactions::detach(vm, a[0])?;
        invoke(vm, dialog, "dismiss", "()V", vec![])?;
        invoke(
            vm,
            a[0],
            "onDismiss",
            "(Landroid/content/DialogInterface;)V",
            vec![dialog],
        )?;
        let destroyed = invoke(vm, a[0], "onDestroyView", "()V", vec![]);
        set(vm, a[0], "fragmentView", JValue::Null);
        destroyed?;
        invoke(vm, a[0], "onDestroy", "()V", vec![])?;
    }
    Ok(JValue::Null)
}

pub(super) fn install(vm: &mut Vm) -> Result<(), String> {
    register(
        vm,
        "Landroid/app/Dialog;",
        "requestWindowFeature",
        "(I)Z",
        true,
        dialogs::request_window_feature,
    )?;
    let fragment = vm
        .ensure_class_by_desc(FRAGMENT)
        .map_err(|e| e.to_string())?;
    let dialog = vm.define_host_class(DIALOG).map_err(|e| e.to_string())?;
    vm.classes[dialog as usize].superclass = Some(fragment);
    vm.define_host_class("Landroid/view/LayoutInflater;")
        .map_err(|e| e.to_string())?;
    register(vm, FRAGMENT, "onCreateView", "(Landroid/view/LayoutInflater;Landroid/view/ViewGroup;Landroid/os/Bundle;)Landroid/view/View;", true, |_, _| Ok(JValue::Null))?;
    register(
        vm,
        FRAGMENT,
        "onViewCreated",
        "(Landroid/view/View;Landroid/os/Bundle;)V",
        true,
        |_, _| Ok(JValue::Null),
    )?;
    register(
        vm,
        FRAGMENT,
        "getView",
        "()Landroid/view/View;",
        true,
        |vm, a| Ok(get(vm, a[0], "fragmentView")),
    )?;
    for name in ["<init>", "onStart", "onDestroyView", "onDestroy"] {
        register(vm, FRAGMENT, name, "()V", true, |_, _| Ok(JValue::Null))?;
    }
    register(
        vm,
        FRAGMENT,
        "getContext",
        "()Landroid/content/Context;",
        true,
        context,
    )?;
    register(
        vm,
        FRAGMENT,
        "requireContext",
        "()Landroid/content/Context;",
        true,
        require_context,
    )?;
    register(
        vm,
        FRAGMENT,
        "getResources",
        "()Landroid/content/res/Resources;",
        true,
        fragment_resources,
    )?;
    register(
        vm,
        FRAGMENT,
        "getActivity",
        "()Landroidx/fragment/app/FragmentActivity;",
        true,
        context,
    )?;
    register(
        vm,
        FRAGMENT,
        "requireActivity",
        "()Landroidx/fragment/app/FragmentActivity;",
        true,
        require_context,
    )?;
    register(vm, DIALOG, "<init>", "()V", true, |_, _| Ok(JValue::Null))?;
    register(
        vm,
        DIALOG,
        "onCreateDialog",
        "(Landroid/os/Bundle;)Landroid/app/Dialog;",
        true,
        create,
    )?;
    register(
        vm,
        DIALOG,
        "getDialog",
        "()Landroid/app/Dialog;",
        true,
        |vm, a| Ok(get(vm, a[0], "dialogInstance")),
    )?;
    register(
        vm,
        DIALOG,
        "onDismiss",
        "(Landroid/content/DialogInterface;)V",
        true,
        |_, _| Ok(JValue::Null),
    )?;
    register(
        vm,
        DIALOG,
        "show",
        "(Landroidx/fragment/app/FragmentManager;Ljava/lang/String;)V",
        true,
        show,
    )?;
    for method in ["dismiss", "dismissAllowingStateLoss"] {
        register(vm, DIALOG, method, "()V", true, dismiss)?;
    }
    Ok(())
}
