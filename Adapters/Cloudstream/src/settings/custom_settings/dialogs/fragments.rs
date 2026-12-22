//! AndroidX dialog-fragment ownership, lifecycle and fragment-manager bindings.
use super::*;

pub(in crate::custom_settings) fn install_manager(vm: &mut Vm) -> Result<(), String> {
    let fragment = "Landroidx/fragment/app/Fragment;";
    let contract = vm
        .ensure_class_by_desc("Landroidx/lifecycle/ViewModelStoreOwner;")
        .map_err(|e| e.to_string())?;
    for owner in [fragment, "Landroidx/fragment/app/FragmentActivity;"] {
        let class = vm
            .ensure_class_by_desc(owner)
            .or_else(|_| vm.define_host_class(owner))
            .map_err(|e| e.to_string())?;
        let interfaces = &mut vm.classes[class as usize].interfaces;
        if !interfaces.contains(&contract) {
            interfaces.push(contract);
        }
        register(
            vm,
            owner,
            "getViewModelStore",
            "()Landroidx/lifecycle/ViewModelStore;",
            true,
            |vm, a| {
                let previous = get(vm, a[0], "modelStore");
                if !previous.is_null_ref() {
                    return Ok(previous);
                }
                let store = allocate(vm, "Landroidx/lifecycle/ViewModelStore;")?;
                invoke(vm, store, "<init>", "()V", vec![])?;
                set(vm, a[0], "modelStore", store);
                Ok(store)
            },
        )?;
    }
    register_methods(
        vm,
        fragment,
        true,
        &[
            (
                "getChildFragmentManager",
                "()Landroidx/fragment/app/FragmentManager;",
                fragment_manager,
            ),
            ("requireView", "()Landroid/view/View;", |vm, a| {
                let root = get(vm, a[0], "fragmentView");
                if root.is_null_ref() {
                    return Err(failure(vm, "fragment has no view"));
                }
                Ok(root)
            }),
            (
                "getParentFragmentManager",
                "()Landroidx/fragment/app/FragmentManager;",
                |vm, a| {
                    let manager = get(vm, a[0], "parentFragmentManager");
                    if manager.is_null_ref() {
                        return Err(failure(vm, "fragment is not attached"));
                    }
                    Ok(manager)
                },
            ),
            (
                "getParentFragment",
                "()Landroidx/fragment/app/Fragment;",
                |vm, a| {
                    let manager = get(vm, a[0], "parentFragmentManager");
                    let parent = get(vm, manager, "owner");
                    if parent.is_null_ref() {
                        return Ok(JValue::Null);
                    }
                    let class = vm.arena.objects[parent.as_obj() as usize].class;
                    let base = vm
                        .ensure_class_by_desc("Landroidx/fragment/app/Fragment;")
                        .map_err(NatErr::Fatal)?;
                    Ok(if vm.is_assignable(class, base).map_err(NatErr::Fatal)? {
                        parent
                    } else {
                        JValue::Null
                    })
                },
            ),
        ],
    )?;
    register_methods(
        vm,
        "Landroidx/fragment/app/Fragment;",
        true,
        &[
            ("onCreate", "(Landroid/os/Bundle;)V", |vm, a| {
                set(vm, a[0], "savedInstanceState", a[1]);
                set(vm, a[0], "created", JValue::Int(1));
                Ok(JValue::Null)
            }),
            ("startActivity", "(Landroid/content/Intent;)V", |vm, a| {
                let owner = invoke(
                    vm,
                    a[0],
                    "requireContext",
                    "()Landroid/content/Context;",
                    vec![],
                )?;
                if owner.is_null_ref() {
                    return Err(failure(vm, "fragment has no activity"));
                }
                invoke(
                    vm,
                    owner,
                    "startActivity",
                    "(Landroid/content/Intent;)V",
                    vec![a[1]],
                )
            }),
        ],
    )?;
    register(
        vm,
        "Landroidx/fragment/app/FragmentActivity;",
        "getSupportFragmentManager",
        "()Landroidx/fragment/app/FragmentManager;",
        true,
        fragment_manager,
    )
}

fn fragment_manager(vm: &mut Vm, args: &[JValue]) -> R {
    let owner = args[0];
    // Browsing owns a real Activity payload, not the settings renderer's map.
    // Keep the intent/window intact and retain this manager only via its owner.
    if let JValue::Obj(id) = owner {
        if let Some(Native::Activity {
            fragment_manager, ..
        }) = &vm.arena.objects[id as usize].native
        {
            if !fragment_manager.is_null_ref() {
                return Ok(*fragment_manager);
            }
            let manager = allocate(vm, "Landroidx/fragment/app/FragmentManager;")?;
            set(vm, manager, "owner", owner);
            if let Some(Native::Activity {
                fragment_manager, ..
            }) = &mut vm.arena.objects[id as usize].native
            {
                *fragment_manager = manager;
            }
            return Ok(manager);
        }
    }
    let existing = get(vm, owner, "fragmentManager");
    if !existing.is_null_ref() {
        return Ok(existing);
    }
    let manager = allocate(vm, "Landroidx/fragment/app/FragmentManager;")?;
    set(vm, manager, "owner", owner);
    set(vm, owner, "fragmentManager", manager);
    Ok(manager)
}
fn fragment_show(vm: &mut Vm, a: &[JValue]) -> R {
    super::transactions::attach(vm, a[1], a[0], a[2])?;
    let result = present_fragment(vm, a[0]);
    if result.is_err() {
        super::transactions::detach(vm, a[0])?;
    }
    result
}
fn default_fragment_dialog(vm: &mut Vm, _: &[JValue]) -> R {
    let dialog = new(vm, "Landroid/app/Dialog;")?;
    let context = activity(vm, &[])?;
    set(vm, dialog, "context", context);
    Ok(dialog)
}
fn present_fragment(vm: &mut Vm, fragment: JValue) -> R {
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
        invoke(
            vm,
            fragment,
            "onCreateDialog",
            "(Landroid/os/Bundle;)Landroid/app/Dialog;",
            vec![JValue::Null],
        )?
    };
    set(vm, fragment, "dialogInstance", dialog);
    set(vm, dialog, "fragmentOwner", fragment);
    let inflater = new(vm, "Landroid/view/LayoutInflater;")?;
    let root = invoke(vm, fragment, "onCreateView",
        "(Landroid/view/LayoutInflater;Landroid/view/ViewGroup;Landroid/os/Bundle;)Landroid/view/View;",
        vec![inflater, JValue::Null, JValue::Null])?;
    set(vm, fragment, "fragmentView", root);
    if !root.is_null_ref() {
        screen(vm, root)?;
        invoke(
            vm,
            fragment,
            "onViewCreated",
            "(Landroid/view/View;Landroid/os/Bundle;)V",
            vec![root, JValue::Null],
        )?;
        super::transactions::created(vm, fragment, root)?;
    } else if !dialog.is_null_ref() {
        show(vm, &[dialog])?;
    } else {
        return Err(failure(vm, "fragment did not create a dialog or view"));
    }
    transactions::resume(vm, fragment)?;
    Ok(JValue::Null)
}

pub(super) fn install_fragment_types(vm: &mut Vm) -> Result<(), String> {
    let fragment = vm
        .ensure_class_by_desc("Landroidx/fragment/app/Fragment;")
        .map_err(|e| e.to_string())?;
    let dialog = vm
        .define_host_class("Landroidx/fragment/app/DialogFragment;")
        .map_err(|e| e.to_string())?;
    vm.classes[dialog as usize].superclass = Some(fragment);
    super::transactions::install(vm)?;
    register(
        vm,
        "Landroidx/fragment/app/DialogFragment;",
        "onCreateDialog",
        "(Landroid/os/Bundle;)Landroid/app/Dialog;",
        true,
        default_fragment_dialog,
    )?;
    register_methods(vm, "Landroidx/fragment/app/Fragment;", true, &[
        (
            "onCreateView",
            "(Landroid/view/LayoutInflater;Landroid/view/ViewGroup;Landroid/os/Bundle;)Landroid/view/View;",
            noop,
        ),
        ("onStart", "()V", noop),
        ("requireActivity", "()Landroidx/fragment/app/FragmentActivity;", activity),
        ("getView", "()Landroid/view/View;", |vm, a| Ok(get(vm, a[0], "fragmentView"))),
    ])?;

    register_methods(
        vm,
        "Landroidx/fragment/app/DialogFragment;",
        true,
        &[
            ("getTheme", "()I", |vm, a| {
                Ok(JValue::Int(get(vm, a[0], "dialogTheme").as_int()))
            }),
            ("setStyle", "(II)V", |vm, a| {
                // STYLE_NO_FRAME and STYLE_NO_INPUT default to android.R.style.Theme_Panel.
                if a[2].as_int() != 0 {
                    set(vm, a[0], "dialogTheme", a[2]);
                } else if matches!(a[1].as_int(), 2 | 3) {
                    set(vm, a[0], "dialogTheme", JValue::Int(16_973_913));
                }
                Ok(JValue::Null)
            }),
            ("getDialog", "()Landroid/app/Dialog;", |vm, a| {
                Ok(get(vm, a[0], "dialogInstance"))
            }),
            ("<init>", "()V", noop),
            ("dismiss", "()V", dismiss),
            ("dismissAllowingStateLoss", "()V", dismiss),
            (
                "show",
                "(Landroidx/fragment/app/FragmentManager;Ljava/lang/String;)V",
                fragment_show,
            ),
        ],
    )?;
    register(
        vm,
        "Landroidx/fragment/app/Fragment;",
        "requireContext",
        "()Landroid/content/Context;",
        true,
        activity,
    )?;
    Ok(())
}

pub(super) fn install_fragment_methods(vm: &mut Vm) -> Result<(), String> {
    install_manager(vm)?;
    register_methods(
        vm,
        "Landroidx/fragment/app/Fragment;",
        true,
        &[
            (
                "getActivity",
                "()Landroidx/fragment/app/FragmentActivity;",
                activity,
            ),
            ("getContext", "()Landroid/content/Context;", activity),
            (
                "onViewCreated",
                "(Landroid/view/View;Landroid/os/Bundle;)V",
                noop,
            ),
        ],
    )?;
    register_methods(
        vm,
        "Lcom/google/android/material/bottomsheet/BottomSheetDialogFragment;",
        true,
        &[
            ("<init>", "()V", noop),
            (
                "show",
                "(Landroidx/fragment/app/FragmentManager;Ljava/lang/String;)V",
                fragment_show,
            ),
        ],
    )?;
    Ok(())
}
