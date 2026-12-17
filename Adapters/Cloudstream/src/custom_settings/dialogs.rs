use super::*;
fn init(vm: &mut Vm, a: &[JValue]) -> R {
    retain(vm, a[0])?;
    string(vm, a[0], "kind", "group");
    Ok(JValue::Null)
}
fn title(vm: &mut Vm, a: &[JValue]) -> R {
    let value = resources::resolve_text(vm, a[1]);
    set(vm, a[0], "text", value);
    Ok(a[0])
}
fn message(vm: &mut Vm, a: &[JValue]) -> R {
    let label = new(vm, "Landroid/widget/TextView;")?;
    let value = resources::resolve_text(vm, a[1]);
    set(vm, label, "text", value);
    add(vm, a[0], label)?;
    Ok(a[0])
}
fn view(vm: &mut Vm, a: &[JValue]) -> R {
    add(vm, a[0], a[1])?;
    Ok(a[0])
}
fn set_content_view(vm: &mut Vm, a: &[JValue]) -> R {
    if let Some(&params) = a.get(2) {
        set(vm, a[1], "params", params);
    }
    set(vm, a[0], "children", JValue::Null);
    add(vm, a[0], a[1])
}
pub(super) fn request_window_feature(_: &mut Vm, _: &[JValue]) -> R {
    // The host renderer controls window chrome.
    Ok(JValue::Int(0))
}
fn component_init(vm: &mut Vm, a: &[JValue]) -> R {
    init(vm, a)?;
    set(vm, a[0], "context", a[1]);
    Ok(JValue::Null)
}
fn component_window(vm: &mut Vm, a: &[JValue]) -> R {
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
fn window_bar_color<const BAR: usize>(vm: &mut Vm, a: &[JValue]) -> R {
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
fn component_context(vm: &mut Vm, a: &[JValue]) -> R {
    Ok(get(vm, a[0], "context"))
}
fn component_listener(vm: &mut Vm, a: &[JValue]) -> R {
    set(vm, a[0], "onDismiss", a[1]);
    Ok(JValue::Null)
}
fn is_showing(vm: &mut Vm, a: &[JValue]) -> R {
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
fn component_dismiss(vm: &mut Vm, a: &[JValue]) -> R {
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
fn show(vm: &mut Vm, a: &[JValue]) -> R {
    let value = if vm
        .class_desc_str(vm.arena.objects[a[0].as_obj() as usize].class)
        .ends_with("$Builder")
    {
        create(vm, a)?
    } else {
        a[0]
    };
    if get(vm, value, "created") != JValue::Int(1) {
        set(vm, value, "created", JValue::Int(1));
        if let Err(error) = invoke(
            vm,
            value,
            "onCreate",
            "(Landroid/os/Bundle;)V",
            vec![JValue::Null],
        ) {
            set(vm, value, "created", JValue::Int(0));
            return Err(error);
        }
    }
    screen(vm, value)?;
    if get(vm, value, "shown") != JValue::Int(1) {
        set(vm, value, "shown", JValue::Int(1));
        invoke(
            vm,
            get(vm, value, "onShow"),
            "onShow",
            "(Landroid/content/DialogInterface;)V",
            vec![value],
        )?;
    }
    Ok(value)
}
fn create(vm: &mut Vm, a: &[JValue]) -> R {
    let cid = vm.arena.objects[a[0].as_obj() as usize].class;
    let class = vm
        .str_of(vm.classes[cid as usize].descriptor)
        .replace("$Builder", "");
    let value = new(vm, &class)?;
    vm.arena.objects[value.as_obj() as usize].native =
        vm.arena.objects[a[0].as_obj() as usize].native.clone();
    for child in list(vm, get(vm, value, "children")) {
        if get(vm, child, "dialog") == a[0] {
            set(vm, child, "dialog", value);
        }
    }
    Ok(value)
}
pub fn dismiss(vm: &mut Vm, a: &[JValue]) -> R {
    super::transactions::detach(vm, a[0])?;
    let root = roots(vm)?;
    let view = get(vm, a[0], "fragmentView");
    let dialog = get(vm, a[0], "dialogInstance");
    let target = if !view.is_null_ref() {
        view
    } else if !dialog.is_null_ref() {
        dialog
    } else {
        a[0]
    };
    set(vm, target, "shown", JValue::Int(0));
    super::transactions::detach(vm, get(vm, target, "fragmentOwner"))?;
    let previous = get(vm, target, "previous");
    let active = vm.classes[root as usize].statics[1];
    if active == target {
        vm.classes[root as usize].statics[1] = previous;
    } else {
        // An item callback may have pushed another dialog before this one
        // was dismissed. Unlink it without closing the new top dialog.
        let mut current = active;
        for _ in 0..20 {
            if current.is_null_ref() {
                break;
            }
            let parent = get(vm, current, "previous");
            if parent == target {
                set(vm, current, "previous", previous);
                break;
            }
            current = parent;
        }
    }
    Ok(JValue::Null)
}
fn button(vm: &mut Vm, a: &[JValue], which: i32) -> R {
    let b = new(vm, "Landroid/widget/Button;")?;
    let label = resources::resolve_text(vm, a[1]);
    set(vm, b, "text", label);
    string(vm, b, "kind", "button");
    set(vm, b, "dialog", a[0]);
    set(vm, b, "callback", a[2]);
    set(vm, b, "which", JValue::Int(which));
    add(vm, a[0], b)?;
    set(vm, a[0], &which.to_string(), b);
    Ok(a[0])
}
fn positive(vm: &mut Vm, a: &[JValue]) -> R {
    button(vm, a, -1)
}
fn negative(vm: &mut Vm, a: &[JValue]) -> R {
    button(vm, a, -2)
}
fn neutral(vm: &mut Vm, a: &[JValue]) -> R {
    button(vm, a, -3)
}
fn get_button(vm: &mut Vm, a: &[JValue]) -> R {
    Ok(get(vm, a[0], &a[1].as_int().to_string()))
}
fn multi_choices(vm: &mut Vm, a: &[JValue]) -> R {
    let labels = list(vm, a[1]);
    if labels.len() > 512 {
        return Err(failure(vm, "choice limit"));
    }
    for (i, label) in labels.into_iter().enumerate() {
        let checked = if let JValue::Obj(id) = a[2] {
            match &vm.arena.objects[id as usize].native {
                Some(Native::Array(dexvm::vm::object::ArrayData::Bool(items))) => {
                    items.get(i).copied().unwrap_or(false)
                }
                _ => false,
            }
        } else {
            false
        };
        let b = new(vm, "Landroid/widget/CheckBox;")?;
        string(vm, b, "kind", "toggle");
        set(vm, b, "text", label);
        set(vm, b, "dialog", a[0]);
        set(vm, b, "items", a[2]);
        set(vm, b, "callback", a[3]);
        set(vm, b, "multi", JValue::Int(1));
        set(vm, b, "which", JValue::Int(i as i32));
        set(vm, b, "checked", JValue::Int(i32::from(checked)));
        add(vm, a[0], b)?;
    }
    Ok(a[0])
}

pub(super) fn multi_checked(vm: &mut Vm, a: &[JValue]) -> R {
    if get(vm, a[0], "checked") == a[1] {
        return Ok(JValue::Null);
    }
    let index = get(vm, a[0], "which");
    if let JValue::Obj(id) = get(vm, a[0], "items") {
        if let Some(Native::Array(dexvm::vm::object::ArrayData::Bool(items))) =
            &mut vm.arena.objects[id as usize].native
        {
            if let Some(entry) = items.get_mut(index.as_int() as usize) {
                *entry = a[1] == JValue::Int(1);
            }
        }
    }
    set(vm, a[0], "checked", a[1]);
    invoke(
        vm,
        get(vm, a[0], "callback"),
        "onClick",
        "(Landroid/content/DialogInterface;IZ)V",
        vec![get(vm, a[0], "dialog"), index, a[1]],
    )
}

pub(super) fn choice_rows(
    vm: &mut Vm,
    builder: JValue,
    items: JValue,
    callback: JValue,
    checked: Option<i32>,
) -> R {
    let labels = list(vm, items);
    if labels.len() > 512 {
        return Err(failure(vm, "choice limit"));
    }
    for (i, label) in labels.into_iter().enumerate() {
        let b = new(vm, "Landroid/widget/Button;")?;
        set(vm, b, "text", label);
        set(vm, b, "dialog", builder);
        set(vm, b, "callback", callback);
        set(vm, b, "which", JValue::Int(i as i32));
        if let Some(selected) = checked {
            string(vm, b, "kind", "choice");
            set(
                vm,
                b,
                "checked",
                JValue::Int(i32::from(selected == i as i32)),
            );
        } else {
            string(vm, b, "kind", "button");
            string(vm, b, "mode", "item");
        }
        add(vm, builder, b)?;
    }
    Ok(builder)
}

fn choices(vm: &mut Vm, a: &[JValue]) -> R {
    choice_rows(vm, a[0], a[1], a[3], Some(a[2].as_int()))
}

fn plain_items(vm: &mut Vm, a: &[JValue]) -> R {
    choice_rows(vm, a[0], a[1], a[2], None)
}

pub fn button_click(vm: &mut Vm, b: JValue) -> R {
    let dialog = get(vm, b, "dialog");
    let callback = get(vm, b, "callback");
    let which = get(vm, b, "which");
    let mode = text(vm, get(vm, b, "mode"));
    if mode == "single" {
        dismiss(vm, &[dialog])?;
        let boxed = new(vm, "Ljava/lang/Integer;")?;
        vm.arena.objects[boxed.as_obj() as usize].native = Some(Native::IntBox(which.as_int()));
        invoke(
            vm,
            callback,
            "invoke",
            "(Ljava/lang/Object;)Ljava/lang/Object;",
            vec![boxed],
        )?;
    } else if mode == "text" {
        let input = get(vm, b, "input");
        let value = get(vm, input, "text");
        dismiss(vm, &[dialog])?;
        invoke(
            vm,
            callback,
            "invoke",
            "(Ljava/lang/Object;)Ljava/lang/Object;",
            vec![value],
        )?;
    } else if mode == "multiple" {
        let mut selected = vec![];
        for (i, child) in list(vm, get(vm, dialog, "children"))
            .into_iter()
            .enumerate()
        {
            if get(vm, child, "checked") == JValue::Int(1) {
                let v = new(vm, "Ljava/lang/Integer;")?;
                vm.arena.objects[v.as_obj() as usize].native = Some(Native::IntBox(i as i32));
                selected.push(v);
            }
        }
        let selected = array(vm, selected)?;
        dismiss(vm, &[dialog])?;
        invoke(
            vm,
            callback,
            "invoke",
            "(Ljava/lang/Object;)Ljava/lang/Object;",
            vec![selected],
        )?;
    } else {
        invoke(
            vm,
            callback,
            "onClick",
            "(Landroid/content/DialogInterface;I)V",
            vec![dialog, which],
        )?;
        if mode == "item" || which.as_int() < 0 {
            dismiss(vm, &[dialog])?;
        }
    }
    Ok(JValue::Null)
}
fn helper_single(vm: &mut Vm, a: &[JValue]) -> R {
    let dialog = new(vm, "Landroid/app/Dialog;")?;
    set(vm, dialog, "text", a[4]);
    for (i, label) in list(vm, a[2]).into_iter().enumerate() {
        let b = new(vm, "Landroid/widget/Button;")?;
        set(vm, b, "text", label);
        string(vm, b, "kind", "button");
        string(vm, b, "mode", "single");
        set(vm, b, "callback", a[7]);
        set(vm, b, "dialog", dialog);
        set(vm, b, "which", JValue::Int(i as i32));
        add(vm, dialog, b)?;
    }
    screen(vm, dialog)?;
    Ok(JValue::Null)
}
fn helper_multiple(vm: &mut Vm, a: &[JValue]) -> R {
    let dialog = new(vm, "Landroid/app/Dialog;")?;
    set(vm, dialog, "text", a[4]);
    let selected = list(vm, a[3])
        .into_iter()
        .filter_map(|v| match v {
            JValue::Obj(id) => match vm.arena.objects[id as usize].native {
                Some(Native::IntBox(i)) => Some(i),
                _ => None,
            },
            _ => None,
        })
        .collect::<Vec<_>>();
    for (i, label) in list(vm, a[2]).into_iter().enumerate() {
        let b = new(vm, "Landroid/widget/CheckBox;")?;
        set(vm, b, "text", label);
        string(vm, b, "kind", "toggle");
        set(
            vm,
            b,
            "checked",
            JValue::Int(i32::from(selected.contains(&(i as i32)))),
        );
        add(vm, dialog, b)?;
    }
    let b = new(vm, "Landroid/widget/Button;")?;
    string(vm, b, "text", "Apply");
    string(vm, b, "kind", "button");
    string(vm, b, "mode", "multiple");
    set(vm, b, "callback", a[6]);
    set(vm, b, "dialog", dialog);
    add(vm, dialog, b)?;
    screen(vm, dialog)?;
    Ok(JValue::Null)
}
fn helper_input(vm: &mut Vm, a: &[JValue]) -> R {
    let dialog = new(vm, "Landroid/app/Dialog;")?;
    set(vm, dialog, "text", a[2]);
    let input = new(vm, "Landroid/widget/EditText;")?;
    string(vm, input, "kind", "text");
    set(vm, input, "text", a[3]);
    add(vm, dialog, input)?;
    let b = new(vm, "Landroid/widget/Button;")?;
    string(vm, b, "text", "Save");
    string(vm, b, "kind", "button");
    string(vm, b, "mode", "text");
    set(vm, b, "callback", a[6]);
    set(vm, b, "input", input);
    set(vm, b, "dialog", dialog);
    add(vm, dialog, b)?;
    screen(vm, dialog)?;
    Ok(JValue::Null)
}
pub(super) fn install_manager(vm: &mut Vm) -> Result<(), String> {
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
    register_methods(vm, fragment, true, &[
        ("requireView", "()Landroid/view/View;", |vm, a| {
            let root = get(vm, a[0], "fragmentView");
            if root.is_null_ref() {
                return Err(failure(vm, "fragment has no view"));
            }
            Ok(root)
        }),
        ("getParentFragmentManager", "()Landroidx/fragment/app/FragmentManager;", |vm, a| {
            let manager = get(vm, a[0], "parentFragmentManager");
            if manager.is_null_ref() {
                return Err(failure(vm, "fragment is not attached"));
            }
            Ok(manager)
        }),
        ("getParentFragment", "()Landroidx/fragment/app/Fragment;", |vm, a| {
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
        }),
    ])?;
    register_methods(vm, "Landroidx/fragment/app/Fragment;", true, &[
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
    ])?;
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
    let manager = new(vm, "Landroidx/fragment/app/FragmentManager;")?;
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
    let dialog = invoke(
        vm,
        fragment,
        "onCreateDialog",
        "(Landroid/os/Bundle;)Landroid/app/Dialog;",
        vec![JValue::Null],
    )?;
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
    invoke(vm, fragment, "onStart", "()V", vec![])?;
    Ok(JValue::Null)
}

fn noop(_: &mut Vm, _: &[JValue]) -> R {
    Ok(JValue::Null)
}
fn toast(vm: &mut Vm, a: &[JValue]) -> R {
    let value = new(vm, "Landroid/widget/Toast;")?;
    let text = resources::resolve_text(vm, a[1]);
    set(vm, value, "text", text);
    Ok(value)
}
fn toast_show(vm: &mut Vm, a: &[JValue]) -> R {
    let root = roots(vm)?;
    let current = vm.classes[root as usize].statics[1];
    if current.is_null_ref() {
        let dialog = new(vm, "Landroid/app/Dialog;")?;
        let label = new(vm, "Landroid/widget/TextView;")?;
        set(vm, label, "text", get(vm, a[0], "text"));
        add(vm, dialog, label)?;
        let title = vm.alloc_string("OK");
        button(vm, &[dialog, title, JValue::Null], -1)?;
        screen(vm, dialog)?;
    } else {
        set(vm, current, "error", get(vm, a[0], "text"));
    }
    Ok(JValue::Null)
}
pub fn install(vm: &mut Vm) -> Result<(), String> {
    let sheet = "Lcom/google/android/material/bottomsheet/BottomSheetDialog;";
    let sheet_class = vm.define_host_class(sheet).map_err(|e| e.to_string())?;
    let base = vm
        .ensure_class_by_desc("Landroid/app/Dialog;")
        .map_err(|e| e.to_string())?;
    vm.classes[sheet_class as usize].superclass = Some(base);
    for signature in [
        "(Landroid/content/Context;)V",
        "(Landroid/content/Context;I)V",
    ] {
        register(vm, sheet, "<init>", signature, true, component_init)?;
    }
    register(
        vm,
        "Landroid/app/Dialog;",
        "findViewById",
        "(I)Landroid/view/View;",
        true,
        widgets::find,
    )?;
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

    register_methods(vm, "Landroidx/fragment/app/DialogFragment;", true, &[
        ("getDialog", "()Landroid/app/Dialog;", |vm, a| Ok(get(vm, a[0], "dialogInstance"))),
        ("<init>", "()V", noop),
        ("dismiss", "()V", dismiss),
        ("dismissAllowingStateLoss", "()V", dismiss),
        ("show", "(Landroidx/fragment/app/FragmentManager;Ljava/lang/String;)V", fragment_show),
    ])?;
    register(
        vm,
        "Landroidx/fragment/app/Fragment;",
        "requireContext",
        "()Landroid/content/Context;",
        true,
        activity,
    )?;
    register_methods(vm, "Landroid/widget/Toast;", false, &[
        (
            "makeText",
            "(Landroid/content/Context;Ljava/lang/CharSequence;I)Landroid/widget/Toast;",
            toast,
        ),
        ("makeText", "(Landroid/content/Context;II)Landroid/widget/Toast;", toast),
    ])?;
    register(
        vm,
        "Landroid/widget/Toast;",
        "show",
        "()V",
        true,
        toast_show,
    )?;
    for (class, parent) in [
        ("Landroid/app/AlertDialog$Builder;", "Ljava/lang/Object;"),
        (
            "Landroidx/appcompat/app/AlertDialog$Builder;",
            "Ljava/lang/Object;",
        ),
        (
            "Landroidx/appcompat/app/AppCompatDialog;",
            "Landroidx/activity/ComponentDialog;",
        ),
        ("Landroid/app/AlertDialog;", "Landroid/app/Dialog;"),
        (
            "Landroidx/appcompat/app/AlertDialog;",
            "Landroidx/appcompat/app/AppCompatDialog;",
        ),
        (
            "Lcom/google/android/material/bottomsheet/BottomSheetDialogFragment;",
            "Landroidx/fragment/app/DialogFragment;",
        ),
    ] {
        let p = vm.ensure_class_by_desc(parent).map_err(|e| e.to_string())?;
        let c = vm.ensure_class_by_desc(class).map_err(|e| e.to_string())?;
        vm.classes[c as usize].superclass = Some(p);
    }
    macro_rules! builder {
        ($class:literal, $dialog:literal) => {{
            register_methods(vm, $class, true, &[
                ("<init>", "(Landroid/content/Context;)V", init),
                ("<init>", "(Landroid/content/Context;I)V", |vm,a| {
                    component_init(vm,a)?;
                    set(vm,a[0],"themeId",a[2]); Ok(JValue::Null)
                }),
                ("setTitle", concat!("(Ljava/lang/CharSequence;)", $class), title),
                ("setCancelable", concat!("(Z)", $class), |vm,a| {
                    set(vm,a[0],"cancelable",a[1]);
                    Ok(a[0])
                }),
                ("setTitle", concat!("(I)", $class), title),
                ("setMessage", concat!("(Ljava/lang/CharSequence;)", $class), message),
                ("setView", concat!("(Landroid/view/View;)", $class), view),
            ])?;
            let buttons: [(&str, NativeFn); 3] = [
                ("setPositiveButton", positive),
                ("setNegativeButton", negative),
                ("setNeutralButton", neutral),
            ];
            for sig in [
                concat!(
                    "(Ljava/lang/CharSequence;Landroid/content/DialogInterface$OnClickListener;)",
                    $class
                ),
                concat!("(ILandroid/content/DialogInterface$OnClickListener;)", $class),
            ] {
                for (name, handler) in buttons {
                    register(vm, $class, name, sig, true, handler)?;
                }
            }
            register_methods(vm, $class, true, &[
                (
                    "setItems",
                    concat!(
                        "([Ljava/lang/CharSequence;Landroid/content/DialogInterface$OnClickListener;)",
                        $class
                    ),
                    plain_items,
                ),
                (
                    "setSingleChoiceItems",
                    concat!(
                        "([Ljava/lang/CharSequence;ILandroid/content/DialogInterface$OnClickListener;)",
                        $class
                    ),
                    choices,
                ),
                (
                    "setMultiChoiceItems",
                    concat!("([Ljava/lang/CharSequence;[ZLandroid/content/DialogInterface$OnMultiChoiceClickListener;)", $class),
                    multi_choices,
                ),
                ("create", concat!("()", $dialog), create),
                ("show", concat!("()", $dialog), show),
            ])?;
            register(
                vm,
                $dialog,
                "getButton",
                "(I)Landroid/widget/Button;",
                true,
                get_button,
            )?;
        }};
    }
    builder!(
        "Landroid/app/AlertDialog$Builder;",
        "Landroid/app/AlertDialog;"
    );
    builder!(
        "Landroidx/appcompat/app/AlertDialog$Builder;",
        "Landroidx/appcompat/app/AlertDialog;"
    );
    register_methods(vm, "Landroid/view/Window;", true, &[
        ("setStatusBarColor", "(I)V", window_bar_color::<0>),
        ("getStatusBarColor", "()I", window_bar_color::<0>),
        ("setNavigationBarColor", "(I)V", window_bar_color::<1>),
        ("getNavigationBarColor", "()I", window_bar_color::<1>),
    ])?;
    let dialog = "Landroid/app/Dialog;";
    register_methods(vm, dialog, true, &[
        ("getWindow", "()Landroid/view/Window;", component_window),
        ("requestWindowFeature", "(I)Z", request_window_feature),
    ])?;
    for sig in [
        "(Landroid/content/Context;)V",
        "(Landroid/content/Context;I)V",
    ] {
        register(vm, dialog, "<init>", sig, true, component_init)?;
    }
    register_methods(vm, dialog, true, &[
        ("getContext", "()Landroid/content/Context;", component_context),
        ("onCreate", "(Landroid/os/Bundle;)V", |vm, a| {
            set(vm, a[0], "savedInstanceState", a[1]);
            Ok(JValue::Null)
        }),
    ])?;
    for alert in [
        "Landroid/app/AlertDialog;",
        "Landroidx/appcompat/app/AlertDialog;",
    ] {
        register(
            vm,
            alert,
            "setView",
            "(Landroid/view/View;)V",
            true,
            set_content_view,
        )?;
    }
    register_methods(vm, dialog, true, &[
        ("setContentView", "(Landroid/view/View;)V", set_content_view),
        (
            "setContentView",
            "(Landroid/view/View;Landroid/view/ViewGroup$LayoutParams;)V",
            set_content_view,
        ),
        ("setTitle", "(Ljava/lang/CharSequence;)V", title),
        ("isShowing", "()Z", is_showing),
        ("setOnShowListener", "(Landroid/content/DialogInterface$OnShowListener;)V", |vm, a| {
            set(vm, a[0], "onShow", a[1]);
            Ok(JValue::Null)
        }),
    ])?;

    // Settings dialogs use map-backed state, not the native Android window payload.
    register_methods(vm, dialog, true, &[
        ("setCanceledOnTouchOutside", "(Z)V", |vm, a| {
            set(vm, a[0], "outsideCancel", a[1]);
            if a[1].as_int() != 0 {
                set(vm, a[0], "cancelable", JValue::Int(1));
            }
            Ok(JValue::Null)
        }),
        ("setOnKeyListener", "(Landroid/content/DialogInterface$OnKeyListener;)V", |vm, a| {
            set(vm, a[0], "onKey", a[1]);
            Ok(JValue::Null)
        }),
        ("show", "()V", show),
        ("dismiss", "()V", component_dismiss),
        (
            "setOnDismissListener",
            "(Landroid/content/DialogInterface$OnDismissListener;)V",
            component_listener,
        ),
    ])?;
    install_manager(vm)?;
    register_methods(vm, "Landroidx/fragment/app/Fragment;", true, &[
        ("getChildFragmentManager", "()Landroidx/fragment/app/FragmentManager;", fragment_manager),
        ("getActivity", "()Landroidx/fragment/app/FragmentActivity;", activity),
        ("getContext", "()Landroid/content/Context;", activity),
        ("onViewCreated", "(Landroid/view/View;Landroid/os/Bundle;)V", noop),
    ])?;
    register_methods(vm, "Lcom/google/android/material/bottomsheet/BottomSheetDialogFragment;", true, &[
        ("<init>", "()V", noop),
        ("show", "(Landroidx/fragment/app/FragmentManager;Ljava/lang/String;)V", fragment_show),
    ])?;
    let helper = "Lcom/lagradost/cloudstream3/utils/SingleSelectionHelper;";
    register(vm,helper,"showDialog","(Landroid/app/Activity;Ljava/util/List;ILjava/lang/String;ZLkotlin/jvm/functions/Function0;Lkotlin/jvm/functions/Function1;)V",true,helper_single)?;
    register(vm,helper,"showMultiDialog","(Landroid/app/Activity;Ljava/util/List;Ljava/util/List;Ljava/lang/String;Lkotlin/jvm/functions/Function0;Lkotlin/jvm/functions/Function1;)V",true,helper_multiple)?;
    register(vm,helper,"showNginxTextInputDialog","(Landroid/app/Activity;Ljava/lang/String;Ljava/lang/String;Ljava/lang/Integer;Lkotlin/jvm/functions/Function0;Lkotlin/jvm/functions/Function1;)V",true,helper_input)?;
    Ok(())
}

#[test]
fn settings_dialog_owns_a_stable_window_without_losing_its_content() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    super::install(&mut vm).unwrap();
    let context = new(&mut vm, "Landroid/content/Context;").unwrap();
    let content = new(&mut vm, "Landroid/view/View;").unwrap();
    let dialog = new(&mut vm, "Landroidx/activity/ComponentDialog;").unwrap();
    component_init(&mut vm, &[dialog, context]).unwrap();
    set_content_view(&mut vm, &[dialog, content]).unwrap();
    let window = |vm: &mut Vm, owner| {
        vm.invoke_virtual_args(owner, "getWindow", "()Landroid/view/Window;", vec![])
            .unwrap()
    };
    let first = window(&mut vm, dialog);
    assert!(!first.is_null_ref());
    vm.invoke_virtual_args(
        first,
        "setLayout",
        "(II)V",
        vec![JValue::Int(-1), JValue::Int(-1)],
    )
    .unwrap();
    assert_eq!(window(&mut vm, dialog), first);
    assert_eq!(get(&vm, dialog, "context"), context);
    assert!(!get(&vm, dialog, "children").is_null_ref());
    let other = new(&mut vm, "Landroid/app/Dialog;").unwrap();
    component_init(&mut vm, &[other, context]).unwrap();
    assert_ne!(window(&mut vm, other), first);
}

#[test]
fn settings_dialog_can_retain_and_clear_a_key_listener() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    super::install(&mut vm).unwrap();
    let dialog = new(&mut vm, "Landroid/app/Dialog;").unwrap();
    let listener = new(&mut vm, "Ljava/lang/Object;").unwrap();
    for value in [listener, JValue::Null] {
        vm.invoke_virtual_args(
            dialog,
            "setOnKeyListener",
            "(Landroid/content/DialogInterface$OnKeyListener;)V",
            vec![value],
        ).unwrap();
        assert_eq!(get(&vm, dialog, "onKey"), value);
    }
}

#[test]
fn plain_alert_items_call_the_guest_and_dismiss_the_dialog() {
    fn on_click(vm: &mut Vm, args: &[JValue]) -> R {
        let root = roots(vm)?;
        assert_eq!(vm.classes[root as usize].statics[1], args[1]);
        set(vm, args[0], "selected", args[2]);
        Ok(JValue::Null)
    }

    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    super::install(&mut vm).unwrap();
    let class = "Lruntime/AlertItemTestListener;";
    vm.define_host_class(class).unwrap();
    register(
        &mut vm,
        class,
        "onClick",
        "(Landroid/content/DialogInterface;I)V",
        true,
        on_click,
    )
    .unwrap();
    let owner = new(&mut vm, "Landroid/widget/LinearLayout;").unwrap();
    screen(&mut vm, owner).unwrap();
    let listener = new(&mut vm, class).unwrap();
    let first = vm.alloc_string("First");
    let second = vm.alloc_string("Second");
    let labels = array(&mut vm, vec![first, second]).unwrap();
    let builder = new(&mut vm, "Landroidx/appcompat/app/AlertDialog$Builder;").unwrap();
    let context = new(&mut vm, "Landroid/content/Context;").unwrap();
    vm.invoke_virtual_args(
        builder,
        "<init>",
        "(Landroid/content/Context;)V",
        vec![context],
    )
    .unwrap();
    assert_eq!(
        vm.invoke_virtual_args(builder, "setItems", "([Ljava/lang/CharSequence;Landroid/content/DialogInterface$OnClickListener;)Landroidx/appcompat/app/AlertDialog$Builder;", vec![labels, listener]).unwrap(),
        builder,
    );
    let dialog = vm
        .invoke_virtual_args(
            builder,
            "show",
            "()Landroidx/appcompat/app/AlertDialog;",
            vec![],
        )
        .unwrap();
    let rows = list(&vm, get(&vm, dialog, "children"));
    assert_eq!(rows.len(), 2);
    assert_eq!(get(&vm, rows[1], "text"), second);
    assert_eq!(text(&vm, get(&vm, rows[1], "kind")), "button");
    button_click(&mut vm, rows[1]).unwrap();
    assert_eq!(get(&vm, listener, "selected"), JValue::Int(1));
    let root = roots(&mut vm).unwrap();
    assert_eq!(vm.classes[root as usize].statics[1], owner);
}


#[test]
fn closing_the_dialog_below_the_active_one_does_not_restore_it_later() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    super::install(&mut vm).unwrap();
    let owner = new(&mut vm, "Landroid/widget/LinearLayout;").unwrap();
    let menu = new(&mut vm, "Landroid/app/Dialog;").unwrap();
    let submenu = new(&mut vm, "Landroid/app/Dialog;").unwrap();
    screen(&mut vm, owner).unwrap();
    screen(&mut vm, menu).unwrap();
    screen(&mut vm, submenu).unwrap();
    dismiss(&mut vm, &[menu]).unwrap();
    let root = roots(&mut vm).unwrap();
    assert_eq!(vm.classes[root as usize].statics[1], submenu);
    assert_eq!(is_showing(&mut vm, &[menu]).unwrap(), JValue::Int(0));
    dismiss(&mut vm, &[submenu]).unwrap();
    assert_eq!(vm.classes[root as usize].statics[1], owner);
}
