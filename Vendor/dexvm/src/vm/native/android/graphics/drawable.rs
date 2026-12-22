//! Bounds belong to the drawable. Bitmap drawables created from the same
//! ConstantState share the backing bitmap even after mutation detaches state.
use super::super::widget_state::{read, store};
use super::*;

pub(super) const BITMAP: &str = "Landroid/graphics/drawable/BitmapDrawable;";
pub(super) const STATE: &str = "Landroid/graphics/drawable/BitmapDrawable$BitmapState;";

pub(super) fn bounds(vm: &mut Vm, a: &[JValue]) -> R {
    let old = read(vm, a, "drawableBounds")?;
    if !old.is_null_ref() {
        return Ok(old);
    }
    let rect = alloc(vm, "Landroid/graphics/Rect;", Native::Opaque)?;
    store(vm, &[a[0], rect], "drawableBounds")?;
    Ok(rect)
}

pub(super) fn set_bounds(vm: &mut Vm, a: &[JValue]) -> R {
    if let Some(selected) = vm
        .instance_field(a[0].as_obj(), "selectedDrawable")
        .or_else(|| vm.instance_field(a[0].as_obj(), "child"))
    {
        check_child(vm, a[0], selected)?;
    }
    let rect = bounds(vm, a)?;
    let previous = rect_values(vm, rect);
    let mut args = a.to_vec();
    args[0] = rect;
    rect_set(vm, &args)?;
    if rect_values(vm, rect) != previous {
        inv_virt(
            vm,
            a[0],
            "onBoundsChange",
            "(Landroid/graphics/Rect;)V",
            &[rect],
        )?;
    }
    Ok(JValue::Null)
}

fn bitmap_state(vm: &mut Vm, bitmap: JValue) -> R {
    let state = alloc(vm, STATE, Native::Opaque)?;
    store(vm, &[state, bitmap], "bitmap")?;
    Ok(state)
}

pub(super) fn init(vm: &mut Vm, a: &[JValue]) -> R {
    let bitmap = a[a.len() - 1];
    let state = bitmap_state(vm, bitmap)?;
    store(vm, &[a[0], bitmap], "bitmap")?;
    store(vm, &[a[0], state], "constantState")
}

pub(super) fn new_drawable(vm: &mut Vm, a: &[JValue]) -> R {
    let bitmap = read(vm, a, "bitmap")?;
    let drawable = alloc(vm, BITMAP, Native::Opaque)?;
    store(vm, &[drawable, bitmap], "bitmap")?;
    store(vm, &[drawable, a[0]], "constantState")?;
    Ok(drawable)
}

pub(super) fn mutate(vm: &mut Vm, a: &[JValue]) -> R {
    let state = read(vm, a, "constantState")?;
    // The base Drawable has no shareable state; objects with independent
    // guest properties keep their identity and any guest overrides.
    if !state.is_null_ref() && read(vm, a, "drawableMutated")?.is_zero() {
        let bitmap = read(vm, &[state], "bitmap")?;
        let detached = bitmap_state(vm, bitmap)?;
        store(vm, &[a[0], detached], "constantState")?;
        store(vm, &[a[0], JValue::Int(1)], "drawableMutated")?;
    }
    Ok(a[0])
}

// Bounds changes dispatch through wrappers synchronously. Check the active
// chain before linking a child so cycles cannot recurse on the native stack.
fn check_child(vm: &mut Vm, owner: JValue, mut child: JValue) -> Result<(), NatErr> {
    for _ in 0..32 {
        if child.is_null_ref() {
            return Ok(());
        }
        if child == owner {
            return Err(iae(vm, "cyclic drawable"));
        }
        let JValue::Obj(id) = child else {
            return Err(iae(vm, "invalid drawable"));
        };
        child = vm
            .instance_field(id, "selectedDrawable")
            .or_else(|| vm.instance_field(id, "child"))
            .unwrap_or(JValue::Null);
    }
    Err(iae(vm, "drawable nesting limit"))
}

pub(super) fn inset(vm: &mut Vm, a: &[JValue]) -> R {
    check_child(vm, a[0], a[1])?;
    let offsets = alloc(vm, "Landroid/graphics/Rect;", Native::Opaque)?;
    rect_set(vm, &[offsets, a[2], a[3], a[4], a[5]])?;
    store(vm, &[a[0], offsets], "insets")?;
    store(vm, a, "child")
}

pub(super) fn inset_bounds(vm: &mut Vm, a: &[JValue]) -> R {
    let child = read(vm, a, "child")?;
    if child.is_null_ref() {
        return Ok(JValue::Null);
    }
    let offsets = read(vm, a, "insets")?;
    let [l, t, r, b] = rect_values(vm, a[1]);
    let [dl, dt, dr, db] = rect_values(vm, offsets);
    let edges = [
        l.wrapping_add(dl),
        t.wrapping_add(dt),
        r.wrapping_sub(dr),
        b.wrapping_sub(db),
    ];
    inv_virt(vm, child, "setBounds", "(IIII)V", &edges.map(JValue::Int))
}

pub(super) fn init_states(vm: &mut Vm, a: &[JValue]) -> R {
    let active = alloc_arr(vm, "I", 0, || ArrayData::Int(vec![]))?;
    store(vm, &[a[0], active], "activeState")?;
    let entries = object_array(vm, "Ljava/lang/Object;", vec![])?;
    store(vm, &[a[0], entries], "stateEntries")
}

fn ids(vm: &Vm, array: JValue) -> Option<&[i32]> {
    match payload(vm, array) {
        Some(Native::Array(ArrayData::Int(ids))) if ids.len() <= 256 => Some(ids),
        _ => None,
    }
}

pub(super) fn add_state(vm: &mut Vm, a: &[JValue]) -> R {
    if a[2].is_null_ref() {
        return Ok(JValue::Null);
    }
    check_child(vm, a[0], a[2])?;
    if ids(vm, a[1]).is_none() {
        return Err(iae(vm, "invalid drawable state"));
    }
    let table = read(vm, a, "stateEntries")?;
    require_payload!(vm, table => Native::Array(ArrayData::Obj(entries)));
    if entries.len() >= 256 {
        return Err(iae(vm, "drawable state limit"));
    }
    let mut copy = entries.clone();
    copy.extend_from_slice(&a[1..3]);
    let table = object_array(vm, "Ljava/lang/Object;", copy)?;
    store(vm, &[a[0], table], "stateEntries")?;
    let active = read(vm, a, "activeState")?;
    select(vm, &[a[0], active])?;
    Ok(JValue::Null)
}

pub(super) fn select(vm: &mut Vm, a: &[JValue]) -> R {
    let table = read(vm, a, "stateEntries")?;
    require_payload!(vm, table => Native::Array(ArrayData::Obj(entries)));
    let Some(active) = ids(vm, a[1]) else {
        return Err(iae(vm, "invalid active state"));
    };
    // android.util.StateSet: positive IDs required, negative IDs forbidden;
    // a zero terminates a specification, and first matching entry wins.
    let selected = entries
        .chunks_exact(2)
        .find_map(|pair| {
            let matches = ids(vm, pair[0])?
                .iter()
                .take_while(|&&id| id != 0)
                .all(|&id| {
                    active
                        .iter()
                        .take_while(|&&v| v != 0)
                        .any(|&v| v == id.saturating_abs())
                        == (id > 0)
                });
            matches.then_some(pair[1])
        })
        .unwrap_or(JValue::Null);
    check_child(vm, a[0], selected)?;
    store(vm, a, "activeState")?;
    if read(vm, a, "selectedDrawable")? == selected {
        return Ok(JValue::Int(0));
    }
    store(vm, &[a[0], selected], "selectedDrawable")?;
    let rect = bounds(vm, a)?;
    state_bounds(vm, &[a[0], rect])?;
    Ok(JValue::Int(1))
}

pub(super) fn state_bounds(vm: &mut Vm, a: &[JValue]) -> R {
    let child = read(vm, a, "selectedDrawable")?;
    if child.is_null_ref() {
        return Ok(JValue::Null);
    }
    inv_virt(
        vm,
        child,
        "setBounds",
        "(Landroid/graphics/Rect;)V",
        &[a[1]],
    )
}
