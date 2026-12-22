//! Geometry stays in guest pixels. Only explicit guest layout establishes bounds.
use super::*;
use JValue::{Int, Null};

pub(super) fn layout(vm: &mut Vm, a: &[JValue]) -> R {
    let view = a[0];
    let bounds = std::array::from_fn(|i| a[i + 1].as_int());
    let state = properties(vm, view)?;
    let old = state.frame.unwrap_or_default();
    let changed = state.frame != Some(bounds) || state.layout_requested;
    state.frame = Some(bounds);
    state.laid_out = true;
    state.layout_requested = false;
    if !changed {
        return Ok(Null);
    }
    let extent = |b: [i32; 4]| [b[2].saturating_sub(b[0]), b[3].saturating_sub(b[1])];
    let [w, h] = extent(bounds);
    let [ow, oh] = extent(old);
    if [w, h] != [ow, oh] {
        inv_virt(
            vm,
            view,
            "onSizeChanged",
            "(IIII)V",
            &[Int(w), Int(h), Int(ow), Int(oh)],
        )?;
    }
    let listeners = properties(vm, view)?.layout_changes;
    let mut args = vec![view];
    args.extend(bounds.into_iter().chain(old).map(Int));
    notify(
        vm,
        listeners,
        "onLayoutChange",
        "(Landroid/view/View;IIIIIIII)V",
        &args,
    )
}

pub(super) fn resized(vm: &mut Vm, a: &[JValue]) -> R {
    // Invalidate any previous clipping when the viewport changes.
    let p = properties(vm, a[0])?;
    if let Some(frame) = &mut p.frame {
        frame[2] = frame[0].saturating_add(a[1].as_int());
        frame[3] = frame[1].saturating_add(a[2].as_int());
    }
    if p.scroll != [0, 0] {
        let [x, y] = p.scroll;
        inv_virt(vm, a[0], "scrollTo", "(II)V", &[Int(x), Int(y)])?;
    }
    Ok(Null)
}

pub(super) fn change<const ADD: bool, const LAYOUT: bool>(vm: &mut Vm, a: &[JValue]) -> R {
    let state = properties(vm, a[0])?;
    let list = if LAYOUT {
        state.layout_changes
    } else {
        state.attach_changes
    };
    let list = if list.is_null_ref() && ADD {
        let list = alloc(vm, "Ljava/util/ArrayList;", Native::List(vec![]))?;
        let state = properties(vm, a[0])?;
        if LAYOUT {
            state.layout_changes = list;
        } else {
            state.attach_changes = list;
        }
        list
    } else {
        list
    };
    update(vm, list, a[1], ADD)
}
fn update(vm: &mut Vm, list: JValue, value: JValue, add: bool) -> R {
    if list.is_null_ref() {
        return Ok(Null);
    }
    require_payload!(mut vm, list => Native::List(items));
    if add {
        if value.is_null_ref() || items.len() >= 32 {
            return Err(iae(vm, "invalid view listener"));
        }
        if !items.contains(&value) {
            items.push(value);
        }
    } else {
        items.retain(|v| *v != value);
    }
    Ok(Null)
}
fn notify(vm: &mut Vm, list: JValue, name: &str, sig: &str, args: &[JValue]) -> R {
    let Some(Native::List(items)) = payload(vm, list) else {
        return Ok(Null);
    };
    let items = items.clone();
    vm.with_native_roots(&items, |vm, items| {
        for &listener in items {
            inv_virt(vm, listener, name, sig, args)?;
        }
        Ok(Null)
    })
}
pub(super) fn alive(vm: &mut Vm, a: &[JValue]) -> R {
    Ok(Int((!widget_state::read(vm, a, "dead")?.truthy()).into()))
}
pub(super) fn observe<const ADD: bool, const WINDOW: bool>(vm: &mut Vm, a: &[JValue]) -> R {
    if !alive(vm, a)?.truthy() {
        return Err(guest_exception(
            vm,
            "Ljava/lang/IllegalStateException;",
            "dead view observer",
        ));
    }
    let field = if WINDOW { "windowFocus" } else { "globalFocus" };
    let mut list = widget_state::read(vm, a, field)?;
    if list.is_null_ref() && ADD {
        list = alloc(vm, "Ljava/util/ArrayList;", Native::List(vec![]))?;
        widget_state::store(vm, &[a[0], list], field)?;
    }
    update(vm, list, a[1], ADD)
}
pub(super) fn focus_change(vm: &mut Vm, old: JValue, new: JValue) -> R {
    let mut current = if new.is_null_ref() { old } else { new };
    for _ in 0..256 {
        if current.is_null_ref() {
            return Ok(Null);
        }
        let observer = properties(vm, current)?.observer;
        if !observer.is_null_ref() {
            let list = widget_state::read(vm, &[observer], "globalFocus")?;
            notify(
                vm,
                list,
                "onGlobalFocusChanged",
                "(Landroid/view/View;Landroid/view/View;)V",
                &[old, new],
            )?;
        }
        current = parent_of(vm, current);
    }
    Err(iae(vm, "focus hierarchy limit"))
}
pub(super) fn lifecycle<const ATTACH: bool>(vm: &mut Vm, a: &[JValue]) -> R {
    let p = properties(vm, a[0])?;
    p.attached = ATTACH;
    if !ATTACH {
        p.laid_out = false;
        p.pressed = false;
    }
    Ok(Null)
}
pub(super) fn attachment(vm: &mut Vm, root: JValue, attached: bool) -> R {
    let mut nodes = vec![root];
    let mut i = 0;
    while i < nodes.len() {
        if nodes.len() > 256 {
            return Err(iae(vm, "view tree limit"));
        }
        if let Some(Native::AndroidView { children, .. }) = payload(vm, nodes[i]) {
            nodes.extend(children);
        }
        i += 1;
    }
    vm.with_native_roots(&nodes, |vm, nodes| {
        for &node in nodes {
            let state = properties(vm, node)?;
            let observer = state.observer;
            let listeners = state.attach_changes;
            let (method, event) = if attached {
                ("onAttachedToWindow", "onViewAttachedToWindow")
            } else {
                ("onDetachedFromWindow", "onViewDetachedFromWindow")
            };
            inv_virt(vm, node, method, "()V", &[])?;
            notify(vm, listeners, event, "(Landroid/view/View;)V", &[node])?;
            if !observer.is_null_ref() {
                let list = widget_state::read(vm, &[observer], "windowFocus")?;
                notify(
                    vm,
                    list,
                    "onWindowFocusChanged",
                    "(Z)V",
                    &[Int(attached.into())],
                )?;
                if !attached {
                    widget_state::store(vm, &[observer, Int(1)], "dead")?;
                    properties(vm, node)?.observer = Null;
                }
            }
        }
        Ok(Null)
    })
}
