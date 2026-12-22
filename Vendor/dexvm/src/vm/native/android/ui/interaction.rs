//! Headless guest focus and listener dispatch. No host keyboard is requested.
use super::*;
use JValue::{Int, Null};

pub(super) fn focus(vm: &mut Vm, args: &[JValue]) -> R {
    let mut parent = parent_of(vm, args[0]);
    for _ in 0..256 {
        if parent.is_null_ref() {
            break;
        }
        if properties(vm, parent)?.descendant_focusability == BLOCK_DESCENDANTS {
            return Ok(JValue::Int(0));
        }
        parent = parent_of(vm, parent);
    }
    if !parent.is_null_ref() {
        return Err(iae(vm, "view tree limit"));
    }
    let activity = context(vm, args)?;
    if let Some(Native::Activity { focused_view, .. }) = payload_mut(vm, activity) {
        let old = std::mem::replace(focused_view, args[0]);
        if old != args[0] {
            vm.retain_native_values(&[old, args[0]]);
            geometry::focus_change(vm, old, args[0])?;
            for (view, focused) in [(old, 0), (args[0], 1)] {
                if view.is_null_ref() {
                    continue;
                }
                if focused == 1 && find_focus(vm, args)? != args[0] {
                    break;
                }
                if let Some(listener) = vm
                    .instance_field(view.as_obj(), "focusListener")
                    .filter(|v| !v.is_null_ref())
                {
                    inv_virt(
                        vm,
                        listener,
                        "onFocusChange",
                        "(Landroid/view/View;Z)V",
                        &[view, JValue::Int(focused)],
                    )?;
                }
            }
        }
        return Ok(JValue::Int(1));
    }
    Ok(JValue::Int(0))
}
pub(super) fn find_focus(vm: &mut Vm, a: &[JValue]) -> R {
    let host = context(vm, a)?;
    let Some(Native::Activity { focused_view, .. }) = payload(vm, host) else {
        return Ok(Null);
    };
    let mut node = *focused_view;
    for _ in 0..256 {
        if node.is_null_ref() {
            return Ok(Null);
        }
        if node == a[0] {
            return Ok(*focused_view);
        }
        node = parent_of(vm, node);
    }
    Err(iae(vm, "view tree limit"))
}

pub(super) fn clear_focus(vm: &mut Vm, a: &[JValue]) -> R {
    let old = find_focus(vm, a)?;
    if old.is_null_ref() {
        return Ok(Null);
    }
    let host = context(vm, a)?;
    vm.retain_native_values(&[old]);
    if let Some(Native::Activity { focused_view, .. }) = payload_mut(vm, host) {
        *focused_view = Null;
    }
    geometry::focus_change(vm, old, Null)?;
    let cb = widget_state::read(vm, &[old], "focusListener")?;
    if !cb.is_null_ref() {
        inv_virt(
            vm,
            cb,
            "onFocusChange",
            "(Landroid/view/View;Z)V",
            &[old, Int(0)],
        )?;
    }
    Ok(Null)
}

pub(super) fn is_shown(vm: &mut Vm, a: &[JValue]) -> R {
    let mut node = a[0];
    let mut attached = false;
    for _ in 0..256 {
        let Some(p) = window_state(vm, node) else {
            return Ok(Int(0));
        };
        if p.visibility != 0 {
            return Ok(Int(0));
        }
        attached |= p.attached;
        node = parent_of(vm, node);
        if node.is_null_ref() {
            return Ok(Int(attached.into()));
        }
    }
    Err(iae(vm, "view tree limit"))
}

pub(super) fn long_click(vm: &mut Vm, a: &[JValue]) -> R {
    let callback = widget_state::read(vm, a, "longClick")?;
    if callback.is_null_ref() {
        return Ok(Int(0));
    }
    inv_virt(vm, callback, "onLongClick", "(Landroid/view/View;)Z", a)
}
