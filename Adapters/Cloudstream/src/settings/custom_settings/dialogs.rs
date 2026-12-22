use super::*;
pub(super) mod back;
mod component;
mod document_results;
mod fragments;
mod selection_helpers;
use component::{
    component_context, component_dismiss, component_init, component_listener, component_window,
    is_showing, window_bar_color,
};
pub(super) use fragments::install_manager;

fn init(vm: &mut Vm, a: &[JValue]) -> R {
    retain(vm, a[0])?;
    string(vm, a[0], "kind", "group");
    Ok(JValue::Null)
}
fn title(vm: &mut Vm, a: &[JValue]) -> R {
    if get(vm,a[0],"noTitle")==JValue::Int(1){return Ok(a[0])}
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
    for old in list(vm,get(vm,a[0],"children")){
        if get(vm,old,"viewParent")==a[0]{set(vm,old,"viewParent",JValue::Null);}
    }
    set(vm, a[0], "children", JValue::Null);
    add(vm, a[0], a[1])
}
pub(super) fn request_window_feature(vm: &mut Vm, a: &[JValue]) -> R {
    if a[1].as_int()!=1 || get(vm,a[0],"created")==JValue::Int(1){return Ok(JValue::Int(0))}
    set(vm,a[0],"noTitle",JValue::Int(1));
    set(vm,a[0],"text",JValue::Null);
    Ok(JValue::Int(1))
}
fn ensure_created(vm: &mut Vm, a: &[JValue]) -> R {
    let value = a[0];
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
    ensure_created(vm, &[value])?;
    screen(vm, value)?;
    if get(vm, value, "shown") != JValue::Int(1) {
        set(vm, value, "shown", JValue::Int(1));
        if sheets::is_sheet(vm, value)? {
            if let Err(error) = invoke(vm, value, "onAttachedToWindow", "()V", vec![]) {
                let _ = dismiss(vm, &[value]);
                return Err(error);
            }
            if get(vm, value, "shown") != JValue::Int(1) { return Ok(value); }
        }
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
    let custom = get(vm, value, "customTitle");
    if !custom.is_null_ref() {
        let children = list(vm, get(vm, value, "children"));
        set(vm, value, "children", JValue::Null);
        set(vm, value, "text", JValue::Null);
        add(vm, value, custom)?;
        for child in children {
            add(vm, value, child)?;
        }
    }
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
    let was_shown = get(vm, target, "shown") == JValue::Int(1);
    set(vm, target, "shown", JValue::Int(0));
    if was_shown && sheets::is_sheet(vm, target)? {
        invoke(vm, target, "onDetachedFromWindow", "()V", vec![])?;
    }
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
fn noop(_: &mut Vm, _: &[JValue]) -> R {
    Ok(JValue::Null)
}
fn toast(vm: &mut Vm, a: &[JValue]) -> R {
    let value = new(vm, "Landroid/widget/Toast;")?;
    let text = resources::resolve_text(vm, a[1]);
    set(vm, value, "text", text);
    Ok(value)
}
fn toast_cancel(vm: &mut Vm, a: &[JValue]) -> R {
    let dialog = get(vm, a[0], "toastDialog");
    if !dialog.is_null_ref() {
        dismiss(vm, &[dialog])?;
        set(vm, a[0], "toastDialog", JValue::Null);
    }
    let owner = get(vm, a[0], "toastOwner");
    if !owner.is_null_ref() && get(vm, owner, "toast") == a[0] {
        if get(vm, owner, "error") == get(vm, a[0], "text") {
            set(vm, owner, "error", JValue::Null);
        }
        set(vm, owner, "toast", JValue::Null);
    }
    set(vm, a[0], "toastOwner", JValue::Null);
    Ok(JValue::Null)
}
fn toast_show(vm: &mut Vm, a: &[JValue]) -> R {
    toast_cancel(vm, a)?;
    let root = roots(vm)?;
    let current = vm.classes[root as usize].statics[1];
    if current.is_null_ref() {
        let dialog = new(vm, "Landroid/app/Dialog;")?;
        let label = new(vm, "Landroid/widget/TextView;")?;
        set(vm, label, "text", get(vm, a[0], "text"));
        add(vm, dialog, label)?;
        let title = vm.alloc_string("OK");
        button(vm, &[dialog, title, JValue::Null], -1)?;
        set(vm, a[0], "toastDialog", dialog);
        screen(vm, dialog)?;
    } else {
        set(vm, a[0], "toastOwner", current);
        set(vm, current, "toast", a[0]);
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
    component::install(vm)?;
    back::install(vm)?;
    fragments::install_fragment_types(vm)?;
    document_results::install(vm)?;
    register_methods(
        vm,
        "Landroid/widget/Toast;",
        false,
        &[
            (
                "makeText",
                "(Landroid/content/Context;Ljava/lang/CharSequence;I)Landroid/widget/Toast;",
                toast,
            ),
            (
                "makeText",
                "(Landroid/content/Context;II)Landroid/widget/Toast;",
                toast,
            ),
        ],
    )?;
    register(
        vm,
        "Landroid/widget/Toast;",
        "show",
        "()V",
        true,
        toast_show,
    )?;
    register(
        vm,
        "Landroid/widget/Toast;",
        "cancel",
        "()V",
        true,
        toast_cancel,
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
                ("setCustomTitle",concat!("(Landroid/view/View;)", $class),|vm,a|{
                    set(vm,a[0],"customTitle",a[1]); Ok(a[0])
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
        register(vm, "Landroidx/appcompat/app/AppCompatDialog;", "<init>", sig, true, component_init)?;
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
        ("create", "()V", ensure_created),
        ("show", "()V", show),
        ("dismiss", "()V", component_dismiss),
        (
            "setOnDismissListener",
            "(Landroid/content/DialogInterface$OnDismissListener;)V",
            component_listener,
        ),
    ])?;
    fragments::install_fragment_methods(vm)?;
    selection_helpers::install(vm)?;
    Ok(())
}

#[cfg(test)]
mod tests;
