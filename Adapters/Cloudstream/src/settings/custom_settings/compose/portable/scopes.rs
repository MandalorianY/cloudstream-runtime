//! Parent data is carried by the child modifier; a measure policy instead
//! describes the containing layout. No pixel measurement happens in the VM.
use super::*;
use JValue::{Float, Int};

const MOD: &str = "Landroidx/compose/ui/Modifier;";
const POLICY: &str = "Landroidx/compose/ui/layout/MeasurePolicy;";

pub(super) fn available(class: &str) -> bool {
    matches!(
        class,
        "foundation/layout/RowScope;"
            | "foundation/layout/RowScopeInstance;"
            | "foundation/layout/ColumnScope;"
            | "foundation/layout/ColumnScopeInstance;"
            | "foundation/layout/BoxScope;"
            | "foundation/layout/BoxScopeInstance;"
            | "foundation/layout/BoxKt;"
            | "foundation/layout/SpacerKt;"
            | "foundation/layout/RowKt;"
            | "foundation/layout/ColumnKt;"
            | "ui/layout/MeasurePolicy;"
    )
}

const COLUMN: &str = "(Landroidx/compose/foundation/layout/Arrangement$Vertical;Landroidx/compose/ui/Alignment$Horizontal;Landroidx/compose/runtime/Composer;I)Landroidx/compose/ui/layout/MeasurePolicy;";
const ROW: &str = "(Landroidx/compose/foundation/layout/Arrangement$Horizontal;Landroidx/compose/ui/Alignment$Vertical;Landroidx/compose/runtime/Composer;I)Landroidx/compose/ui/layout/MeasurePolicy;";

pub(super) fn binding(class: &str, name: &str, sig: &str) -> Option<Binding> {
    let owner = class.strip_prefix("foundation/layout/")?;
    if matches!((owner, name), ("BoxKt;", "Box") | ("SpacerKt;", "Spacer"))
        && sig == "(Landroidx/compose/ui/Modifier;Landroidx/compose/runtime/Composer;I)V"
    {
        return Some((false, leaf));
    }
    let axis = match owner {
        "RowScope;" | "RowScopeInstance;" => "Alignment$Vertical",
        "ColumnScope;" | "ColumnScopeInstance;" => "Alignment$Horizontal",
        "BoxScope;" | "BoxScopeInstance;" => "Alignment",
        "BoxKt;"
            if name == "maybeCachedBoxMeasurePolicy"
                && sig == format!("(Landroidx/compose/ui/Alignment;Z){POLICY}") =>
        {
            return Some((false, box_policy))
        }
        "ColumnKt;" if name == "columnMeasurePolicy" && sig == COLUMN => {
            return Some((false, |vm, a| linear_policy(vm, a, 1)))
        }
        "RowKt;" if name == "rowMeasurePolicy" && sig == ROW => {
            return Some((false, |vm, a| linear_policy(vm, a, 0)))
        }
        _ => return None,
    };
    match name {
        "align" if sig == format!("({MOD}Landroidx/compose/ui/{axis};){MOD}") => {
            Some((true, |vm, a| {
                let out = child(vm, a[1])?;
                set(vm, out, "alignment", a[2]);
                Ok(out)
            }))
        }
        "weight" if axis != "Alignment" && sig == format!("({MOD}FZ){MOD}") => Some((true, weight)),
        "matchParentSize" if axis == "Alignment" && sig == format!("({MOD}){MOD}") => {
            Some((true, |vm, a| {
                let out = child(vm, a[1])?;
                set(vm, out, "matchParentSize", Int(1));
                Ok(out)
            }))
        }
        _ => None,
    }
}
// Empty layout nodes may still carry input handlers or parent constraints.
fn leaf(vm: &mut Vm, a: &[JValue]) -> R {
    let parent = get(vm, a[1], "parent");
    if parent.is_null_ref() {
        return Err(failure(vm, "missing layout parent"));
    }
    let node = if installed_activity(vm).is_some() {
        new(vm, "Landroid/view/View;")?
    } else {
        opaque(vm, "Landroid/view/View;")?
    };
    string(vm, node, "kind", "group");
    set(vm, node, "composeView", get(vm, a[1], "view"));
    set(vm, node, "modifier", a[0]);
    for key in runtime::CONTROL_PROPERTIES {
        let v = get(vm, a[0], key);
        if !v.is_null_ref() {
            set(vm, node, key, v);
        }
    }
    add(vm, parent, node)
}
fn child(vm: &mut Vm, previous: JValue) -> R {
    let out = opaque(vm, MOD)?;
    for key in runtime::CONTROL_PROPERTIES {
        let value = get(vm, previous, key);
        if !value.is_null_ref() {
            set(vm, out, key, value);
        }
    }
    set(vm, out, "previous", previous);
    Ok(out)
}
fn weight(vm: &mut Vm, a: &[JValue]) -> R {
    let w = match a[2] {
        Float(f) => f,
        Int(i) => f32::from_bits(i as u32),
        _ => f32::NAN,
    };
    if w.is_nan() || w <= 0. {
        return Err(failure(vm, "weight must be positive"));
    }
    let out = child(vm, a[1])?;
    set(vm, out, "weight", Float(w.min(f32::MAX)));
    set(vm, out, "fill", a[3]);
    Ok(out)
}
fn box_policy(vm: &mut Vm, a: &[JValue]) -> R {
    let out = opaque(vm, POLICY)?;
    set(vm, out, "alignment", a[0]);
    set(vm, out, "propagateMinConstraints", a[1]);
    Ok(out)
}
fn linear_policy(vm: &mut Vm, a: &[JValue], orientation: i32) -> R {
    let out = opaque(vm, POLICY)?;
    set(vm, out, "orientation", Int(orientation));
    set(vm, out, "arrangement", a[0]);
    set(vm, out, "alignment", a[1]);
    Ok(out)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn weight_is_immutable_and_preserves_input_callbacks() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let input = opaque(&mut vm, MOD).unwrap();
        set(&mut vm, input, "click", input);
        let out = weight(
            &mut vm,
            &[JValue::Null, input, Int(2f32.to_bits() as i32), Int(0)],
        )
        .unwrap();
        assert_eq!(get(&vm, out, "weight"), Float(2.));
        assert_eq!(get(&vm, out, "fill"), Int(0));
        assert_eq!(get(&vm, out, "click"), input);
        assert_eq!(get(&vm, input, "weight"), JValue::Null);
        for invalid in [0., -1., f32::NAN] {
            assert!(weight(&mut vm, &[JValue::Null, input, Float(invalid), Int(1)]).is_err());
        }
    }
    #[test]
    fn policy_data_distinguishes_linear_and_box() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let row = linear_policy(&mut vm, &[Int(3), Int(4)], 0).unwrap();
        let b = box_policy(&mut vm, &[Int(4), Int(1)]).unwrap();
        assert_eq!(get(&vm, row, "arrangement"), Int(3));
        assert_eq!(get(&vm, row, "orientation"), Int(0));
        assert_eq!(get(&vm, b, "orientation"), JValue::Null);
        assert_eq!(get(&vm, b, "propagateMinConstraints"), Int(1));
    }
}

#[test]
fn leaf_keeps_input_and_parent_without_a_settings_host() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let modifier = opaque(&mut vm, MOD).unwrap();
    let parent = opaque(&mut vm, "Landroid/view/View;").unwrap();
    let composer = opaque(&mut vm, COMPOSER).unwrap();
    set(&mut vm, composer, "parent", parent);
    set(&mut vm, modifier, "click", modifier);
    for (class, name) in [
        ("foundation/layout/BoxKt;", "Box"),
        ("foundation/layout/SpacerKt;", "Spacer"),
    ] {
        let (_, f) = binding(
            class,
            name,
            "(Landroidx/compose/ui/Modifier;Landroidx/compose/runtime/Composer;I)V",
        )
        .unwrap();
        f(&mut vm, &[modifier, composer, Int(0)]).unwrap();
    }
    let children = list(&vm, get(&vm, parent, "children"));
    assert_eq!(children.len(), 2);
    for node in children {
        assert_eq!(get(&vm, node, "click"), modifier);
        assert_eq!(get(&vm, node, "viewParent"), parent);
    }
}
