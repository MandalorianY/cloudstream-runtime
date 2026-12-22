//! Immutable AndroidX inset values. The mutable builder owns a separate snapshot.
use super::*;
use JValue::{Int, Null};
use widget_state::{read, store};
const WINDOW: &str = "Landroidx/core/view/WindowInsetsCompat;";
const EDGES: [&str; 4] = ["left", "top", "right", "bottom"];
const TYPES: [&str; 9] = [
    "status",
    "navigation",
    "caption",
    "ime",
    "gestures",
    "mandatory",
    "tappable",
    "cutout",
    "overlay",
];

pub(super) fn of(vm: &mut Vm, a: &[JValue]) -> R {
    let obj = opaque_object(vm, "Landroidx/core/graphics/Insets;")?;
    for (field, &value) in EDGES.iter().zip(a) {
        store(vm, &[obj, value], field)?;
    }
    Ok(obj)
}
pub(super) fn equals(vm: &mut Vm, a: &[JValue]) -> R {
    if a[1].is_null_ref() || obj_class(vm, a[0].as_obj()) != obj_class(vm, a[1].as_obj()) {
        return Ok(Int(0));
    }
    for field in EDGES {
        if read(vm, a, field)? != read(vm, &a[1..], field)? {
            return Ok(Int(0));
        }
    }
    Ok(Int(1))
}
pub(super) fn hash(vm: &mut Vm, a: &[JValue]) -> R {
    let mut h = 0i32;
    for field in EDGES {
        h = h
            .wrapping_mul(31)
            .wrapping_add(read(vm, a, field)?.as_int());
    }
    Ok(Int(h))
}
pub(super) fn copy(vm: &mut Vm, a: &[JValue]) -> R {
    if !a[1].is_null_ref() {
        for field in TYPES.into_iter().chain(["visible", "unconsumed"]) {
            let v = read(vm, &a[1..], field)?;
            store(vm, &[a[0], v], field)?;
        }
    }
    Ok(Null)
}
pub(super) fn builder(vm: &mut Vm, a: &[JValue]) -> R {
    let obj = opaque_object(vm, WINDOW)?;
    if let Some(source) = a.get(1) {
        copy(vm, &[obj, *source])?;
    }
    store(vm, &[a[0], obj], "snapshot")
}
pub(super) fn build(vm: &mut Vm, a: &[JValue]) -> R {
    let source = read(vm, a, "snapshot")?;
    let obj = opaque_object(vm, WINDOW)?;
    copy(vm, &[obj, source])?;
    Ok(obj)
}
pub(super) fn visible(vm: &mut Vm, a: &[JValue]) -> R {
    let obj = read(vm, a, "snapshot")?;
    let old = read(vm, &[obj], "visible")?.as_int();
    let mask = a[1].as_int();
    let new = if a[2].is_zero() {
        old & !mask
    } else {
        old | mask
    };
    store(vm, &[obj, Int(new)], "visible")?;
    store(vm, &[obj, Int(1)], "unconsumed")?;
    Ok(a[0])
}
pub(super) fn set(vm: &mut Vm, a: &[JValue]) -> R {
    if a[2].is_null_ref() {
        return Err(npe(vm));
    }
    let obj = read(vm, a, "snapshot")?;
    for (i, field) in TYPES.iter().enumerate() {
        if a[1].as_int() & (1 << i) != 0 {
            store(vm, &[obj, a[2]], field)?;
        }
    }
    visible(vm, &[a[0], a[1], Int(1)])
}
pub(super) fn is_visible(vm: &mut Vm, a: &[JValue]) -> R {
    let mask = a[1].as_int();
    Ok(Int((read(vm, a, "visible")?.as_int() & mask == mask).into()))
}
pub(super) fn get(vm: &mut Vm, a: &[JValue]) -> R {
    let mask = a[1].as_int() & read(vm, a, "visible")?.as_int();
    let mut edges = [0; 4];
    for (i, field) in TYPES.iter().enumerate() {
        if mask & (1 << i) == 0 {
            continue;
        }
        let v = read(vm, a, field)?;
        if !v.is_null_ref() {
            for (edge, key) in edges.iter_mut().zip(EDGES) {
                *edge = (*edge).max(read(vm, &[v], key)?.as_int());
            }
        }
    }
    of(vm, &edges.map(Int))
}
