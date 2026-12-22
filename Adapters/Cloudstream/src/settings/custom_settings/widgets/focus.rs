//! Focus within a guest settings session, not a request for the platform keyboard.
use super::*;
use JValue::{Int, Null};

fn current(vm: &mut Vm) -> R {
    let host = activity(vm, &[])?;
    Ok(get(vm, host, "focusedView"))
}

fn find(vm: &mut Vm, a: &[JValue]) -> R {
    let focused = current(vm)?;
    let mut node = focused;
    for _ in 0..256 {
        if node.is_null_ref() {
            return Ok(Null);
        }
        if node == a[0] {
            return Ok(focused);
        }
        node = get(vm, node, "viewParent");
    }
    Err(failure(vm, "focus tree limit"))
}

fn notify(vm: &mut Vm, view: JValue, gained: bool) -> R {
    if view.is_null_ref() {
        return Ok(Null);
    }
    if gained && get(vm, view, "selectAllOnFocus").truthy() {
        let end = text(vm, get(vm, view, "text")).encode_utf16().count();
        text_input::select_text(vm, &[view, Int(0), Int(end as i32)])?;
    }
    let cb = invoke(
        vm,
        view,
        "getOnFocusChangeListener",
        "()Landroid/view/View$OnFocusChangeListener;",
        vec![],
    )?;
    invoke(
        vm,
        cb,
        "onFocusChange",
        "(Landroid/view/View;Z)V",
        vec![view, Int(gained.into())],
    )
}

fn request(vm: &mut Vm, a: &[JValue]) -> R {
    let mut node = a[0];
    for _ in 0..256 {
        if node.is_null_ref() {
            break;
        }
        if get(vm, node, "visibility").as_int() != 0
            || (node != a[0] && get(vm, node, "descendantFocusability") == Int(0x60000))
        {
            return Ok(Int(0));
        }
        node = get(vm, node, "viewParent");
    }
    if !node.is_null_ref() {
        return Err(failure(vm, "focus tree limit"));
    }
    let host = activity(vm, a)?;
    let old = current(vm)?;
    if old != a[0] {
        set(vm, host, "focusedView", a[0]);
        notify(vm, old, false)?;
        if current(vm)? == a[0] {
            notify(vm, a[0], true)?;
        }
    }
    Ok(Int((current(vm)? == a[0]).into()))
}

fn clear(vm: &mut Vm, a: &[JValue]) -> R {
    let old = find(vm, a)?;
    if !old.is_null_ref() {
        let host = activity(vm, a)?;
        set(vm, host, "focusedView", Null);
        notify(vm, old, false)?;
    }
    Ok(Null)
}

pub(super) fn install(vm: &mut Vm) -> Result<(), String> {
    register(
        vm,
        "Landroid/app/Activity;",
        "getCurrentFocus",
        "()Landroid/view/View;",
        true,
        |vm, _| current(vm),
    )?;
    register_methods(
        vm,
        "Landroid/view/View;",
        true,
        &[
            ("requestFocus", "()Z", request),
            ("findFocus", "()Landroid/view/View;", find),
            ("clearFocus", "()V", clear),
            ("hasFocus", "()Z", |vm, a| {
                Ok(Int((!find(vm, a)?.is_null_ref()).into()))
            }),
            ("isFocused", "()Z", |vm, a| {
                Ok(Int((current(vm)? == a[0]).into()))
            }),
        ],
    )?;
    register(
        vm,
        "Landroid/widget/TextView;",
        "setSelectAllOnFocus",
        "(Z)V",
        true,
        |vm, a| {
            set(vm, a[0], "selectAllOnFocus", a[1]);
            Ok(Null)
        },
    )
}
