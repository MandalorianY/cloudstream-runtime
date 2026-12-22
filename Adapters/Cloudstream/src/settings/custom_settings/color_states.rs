//! Shared value semantics for settings and browser-backed prompt controls.
use super::*;
use dexvm::vm::object::ArrayData;
const COLORS: &str = "Landroid/content/res/ColorStateList;";

pub(super) fn ints(vm: &Vm, v: JValue) -> Option<&[i32]> {
    let JValue::Obj(id) = v else { return None };
    match &vm.arena.objects[id as usize].native {
        Some(Native::Array(ArrayData::Int(values))) => Some(values),
        _ => None,
    }
}

fn init(vm: &mut Vm, a: &[JValue]) -> R {
    let states = list(vm, a[1]);
    let Some(colors) = ints(vm, a[2]) else {
        return Err(failure(vm, "expected color array"));
    };
    if states.len() != colors.len() || states.is_empty() || states.len() > 1024 {
        return Err(failure(vm, "invalid color table dimensions"));
    }
    let mut default = colors[0];
    for (&spec, &color) in states.iter().zip(colors) {
        let Some(ids) = ints(vm, spec) else {
            return Err(failure(vm, "expected state array"));
        };
        if ids.len() > 256 {
            return Err(failure(vm, "too many states"));
        }
        if ids.is_empty() {
            default = color;
        }
    }
    set(vm, a[0], "defaultColor", JValue::Int(default));
    set(vm, a[0], "states", a[1]);
    set(vm, a[0], "colors", a[2]);
    Ok(JValue::Null)
}

pub(super) fn matches_state(spec: &[i32], active: &[i32]) -> bool {
    spec.iter().take_while(|&&id| id != 0).all(|&id| {
        let present = active
            .iter()
            .take_while(|&&x| x != 0)
            .any(|&v| v == id.saturating_abs());
        present == (id > 0)
    })
}

fn resolve(vm: &mut Vm, a: &[JValue]) -> R {
    let specs = get(vm, a[0], "states");
    if specs.is_null_ref() {
        return Ok(get(vm, a[0], "defaultColor"));
    }
    let active = ints(vm, a[1]).unwrap_or_default();
    if active.len() > 1024 {
        return Err(failure(vm, "too many active states"));
    }
    let Some(colors) = ints(vm, get(vm, a[0], "colors")) else {
        return Err(failure(vm, "missing colors"));
    };
    for (spec, &color) in list(vm, specs).into_iter().zip(colors) {
        vm.execution.check().map_err(NatErr::Fatal)?;
        if let Some(ids) = ints(vm, spec) {
            if ids.len() <= 256 && matches_state(ids, active) {
                return Ok(JValue::Int(color));
            }
        }
    }
    Ok(a[2])
}

fn solid(vm: &mut Vm, color: JValue) -> R {
    let colors = allocate(vm, COLORS)?;
    set(vm, colors, "defaultColor", color);
    Ok(colors)
}

// Guest fields work with both prompt-native and map-backed settings views.
// Never replace a live native view payload with a settings map.
fn assign(vm: &mut Vm, view: JValue, colors: JValue) -> R {
    if colors.is_null_ref() || !vm.instance_field_set(view.as_obj(), "textColors", colors) {
        return Err(NatErr::Throw(vm.err_iae("invalid text colors")));
    }
    Ok(JValue::Null)
}

fn colors(vm: &mut Vm, a: &[JValue]) -> R {
    if let Some(value) = vm
        .instance_field(a[0].as_obj(), "textColors")
        .filter(|v| !v.is_null_ref())
    {
        return Ok(value);
    }
    let value = solid(vm, JValue::Int(0xff00_0000u32 as i32))?;
    assign(vm, a[0], value)?;
    Ok(value)
}

pub(super) fn install(vm: &mut Vm) -> Result<(), String> {
    register(vm, COLORS, "<init>", "([[I[I)V", true, init)?;
    register(vm, COLORS, "getDefaultColor", "()I", true, |vm, a| {
        Ok(get(vm, a[0], "defaultColor"))
    })?;
    register(vm, COLORS, "getColorForState", "([II)I", true, resolve)?;
    register(vm, COLORS, "isStateful", "()Z", true, |vm, a| {
        let first = list(vm, get(vm, a[0], "states")).first().copied();
        Ok(JValue::Int(
            first
                .and_then(|v| ints(vm, v))
                .is_some_and(|ids| !ids.is_empty())
                .into(),
        ))
    })?;
    register(
        vm,
        COLORS,
        "valueOf",
        "(I)Landroid/content/res/ColorStateList;",
        false,
        |vm, a| solid(vm, a[0]),
    )?;
    register_methods(
        vm,
        "Landroid/widget/TextView;",
        true,
        &[
            (
                "getTextColors",
                "()Landroid/content/res/ColorStateList;",
                colors,
            ),
            ("setTextColor", "(I)V", |vm, a| {
                let value = solid(vm, a[1])?;
                assign(vm, a[0], value)
            }),
            (
                "setTextColor",
                "(Landroid/content/res/ColorStateList;)V",
                |vm, a| assign(vm, a[0], a[1]),
            ),
            ("getCurrentTextColor", "()I", |vm, a| {
                let value = colors(vm, a)?;
                Ok(get(vm, value, "defaultColor"))
            }),
        ],
    )
}

#[test]
fn positive_negative_and_wildcard_states() {
    assert!(matches_state(&[4, -5], &[3, 4]));
    assert!(!matches_state(&[4, -5], &[4, 5]));
    assert!(!matches_state(&[4], &[3, 0, 4]));
    assert!(matches_state(&[0, 4], &[]));
    assert!(matches_state(&[], &[4]));
}
