//! Android packed size specs and guest view bounds. Host layout remains independent.
use super::*;
use JValue::{Int, Null};

const MODE: i32 = 0xc0000000u32 as i32;
const EXACT: i32 = 0x40000000;
const AT_MOST: i32 = i32::MIN;
const STATE: i32 = 0xff000000u32 as i32;
const TOO_SMALL: i32 = 0x01000000;

pub(super) fn resolve_size(_: &mut Vm, a: &[JValue]) -> R {
    let desired = a[0].as_int();
    let spec = a[1].as_int();
    let size = spec & !MODE;
    let resolved = match spec & MODE {
        EXACT => size,
        AT_MOST if desired > size => size | TOO_SMALL,
        _ => desired,
    };
    Ok(Int(if let Some(child) = a.get(2) {
        resolved | (child.as_int() & STATE)
    } else {
        resolved & !STATE
    }))
}

pub(super) fn measure(vm: &mut Vm, a: &[JValue]) -> R {
    inv_virt(vm, a[0], "onMeasure", "(II)V", &a[1..])
}

pub(super) fn default_measure(vm: &mut Vm, a: &[JValue]) -> R {
    let state = properties(vm, a[0])?;
    for (i, spec) in a[1..].iter().enumerate() {
        let spec = spec.as_int();
        state.measured[i] = match spec & MODE {
            EXACT | AT_MOST => spec & !MODE,
            _ => state.minimum[i].max(0),
        };
    }
    Ok(Null)
}

pub(super) fn layout_params(vm: &mut Vm, a: &[JValue]) -> R {
    let fields = ["width", "height"];
    let sizes = if a.len() == 2 {
        if a[1].is_null_ref() {
            return Err(npe(vm));
        }
        [
            widget_state::read(vm, &a[1..], "width")?,
            widget_state::read(vm, &a[1..], "height")?,
        ]
    } else {
        [a[1], a[2]]
    };
    set_pair(vm, a[0], fields, sizes)?;
    if let Some(weight) = a.get(3) {
        widget_state::store(vm, &[a[0], *weight], "weight")?;
    }
    Ok(Null)
}

fn child_spec(parent: i32, used: i32, size: i32) -> i32 {
    let available = (parent & !MODE).saturating_sub(used).clamp(0, !MODE);
    if size >= 0 {
        return EXACT | size.min(!MODE);
    }
    match parent & MODE {
        EXACT if size == -1 => EXACT | available,
        EXACT | AT_MOST => AT_MOST | available,
        _ => available,
    }
}
pub(super) fn measure_child<const MARGINS: bool>(vm: &mut Vm, a: &[JValue]) -> R {
    let pad = properties(vm, a[0])?.padding;
    let params = properties(vm, a[1])?.layout;
    let fields = [
        "width",
        "height",
        "leftMargin",
        "topMargin",
        "rightMargin",
        "bottomMargin",
    ];
    let mut specs = [Int(0); 2];
    for axis in 0..2 {
        let field = |idx, default| {
            if params.is_null_ref() {
                default
            } else {
                vm.instance_field(params.as_obj(), fields[idx])
                    .map_or(default, |v| v.as_int())
            }
        };
        let spec = 2 + axis * (1 + usize::from(MARGINS));
        let mut used = pad[axis].saturating_add(pad[axis + 2]);
        if MARGINS {
            used = used
                .saturating_add(field(axis + 2, 0))
                .saturating_add(field(axis + 4, 0))
                .saturating_add(a[spec + 1].as_int());
        }
        specs[axis] = Int(child_spec(a[spec].as_int(), used, field(axis, -2)));
    }
    inv_virt(vm, a[1], "measure", "(II)V", &specs)
}
