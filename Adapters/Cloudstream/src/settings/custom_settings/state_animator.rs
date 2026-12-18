//! Resolve Android state lists in declaration order. The guest animator owns
//! its update callbacks, and the host renders only the resulting control state.
use super::*;

const CLASS: &str = "Landroid/animation/StateListAnimator;";
const ENABLED: i32 = 16842910;
const CHECKED: i32 = 16842912;
const ACTIVATED: i32 = 16843518;

fn init(vm: &mut Vm, a: &[JValue]) -> R {
    let rules = array(vm, Vec::new())?;
    set(vm, a[0], "rules", rules);
    Ok(JValue::Null)
}

fn add_state(vm: &mut Vm, a: &[JValue]) -> R {
    if color_states::ints(vm, a[1]).is_none() || a[2].is_null_ref() {
        return Err(failure(vm, "invalid animator state"));
    }
    let rules = get(vm, a[0], "rules");
    if let JValue::Obj(id) = rules {
        if let Some(Native::List(values)) = &mut vm.arena.objects[id as usize].native {
            values.extend_from_slice(&a[1..3]);
            return Ok(JValue::Null);
        }
    }
    Err(failure(vm, "uninitialized state list"))
}

pub(super) fn refresh(vm: &mut Vm, view: JValue) -> R {
    let animator = get(vm, view, "stateListAnimator");
    if animator.is_null_ref() {
        return Ok(JValue::Null);
    }
    let active = [
        (ENABLED, get(vm, view, "enabled") != JValue::Int(0)),
        (CHECKED, get(vm, view, "checked") == JValue::Int(1)),
        (ACTIVATED, get(vm, view, "activated") == JValue::Int(1)),
    ]
    .into_iter()
    .filter_map(|(id, enabled)| enabled.then_some(id))
    .collect::<Vec<_>>();
    let rules = list(vm, get(vm, animator, "rules"));
    let next = rules
        .chunks_exact(2)
        .find_map(|pair| {
            let spec = color_states::ints(vm, pair[0])?;
            color_states::matches_state(spec, &active).then_some(pair[1])
        })
        .unwrap_or(JValue::Null);
    let old = get(vm, animator, "current");
    if old != next {
        set(vm, animator, "current", next);
        if !old.is_null_ref() && !invoke(vm, old, "isRunning", "()Z", vec![])?.is_zero() {
            invoke(vm, old, "cancel", "()V", vec![])?;
        }
        if !next.is_null_ref() {
            invoke(vm, next, "start", "()V", vec![])?;
        }
    }
    Ok(JValue::Null)
}

pub(super) fn install(vm: &mut Vm) -> Result<(), String> {
    register(vm, CLASS, "<init>", "()V", true, init)?;
    register(
        vm,
        CLASS,
        "addState",
        "([ILandroid/animation/Animator;)V",
        true,
        add_state,
    )?;
    register(
        vm,
        "Landroid/view/View;",
        "getStateListAnimator",
        "()Landroid/animation/StateListAnimator;",
        true,
        |vm, a| Ok(get(vm, a[0], "stateListAnimator")),
    )?;
    Ok(())
}

#[test]
fn checked_state_selects_a_different_animation_than_wildcard() {
    use dexvm::vm::object::ArrayData;
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let rules = allocate(&mut vm, CLASS).unwrap();
    init(&mut vm, &[rules]).unwrap();
    let view = allocate(&mut vm, "Landroid/view/View;").unwrap();
    set(&mut vm, view, "stateListAnimator", rules);
    for (state, target) in [(vec![CHECKED], 2.0), (vec![], 1.0)] {
        let spec = vm
            .alloc_native("[I", Native::Array(ArrayData::Int(state)))
            .unwrap();
        let values = vm
            .alloc_native("[F", Native::Array(ArrayData::Float(vec![target])))
            .unwrap();
        let item = vm
            .invoke_static(
                "Landroid/animation/ValueAnimator;",
                "ofFloat",
                "([F)Landroid/animation/ValueAnimator;",
                vec![values],
            )
            .unwrap();
        add_state(&mut vm, &[rules, spec, item]).unwrap();
    }
    for (checked, expected) in [(0, 1.0), (1, 2.0), (0, 1.0)] {
        set(&mut vm, view, "checked", JValue::Int(checked));
        refresh(&mut vm, view).unwrap();
        let current = get(&vm, rules, "current");
        assert_eq!(
            vm.instance_field(current.as_obj(), "current"),
            Some(JValue::Float(expected))
        );
    }
}
