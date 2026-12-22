//! Deterministic headless animation. No sleeping or host frame timers:
//! deliver boundary samples, plus any fractions explicitly set by guest code.
use super::view_animation as extra;
use super::widget_state::{read, store};
use crate::vm::native::*;

const VIEW: &str = "Landroid/view/View;";
const PROPERTY: &str = "Landroid/view/ViewPropertyAnimator;";
const VALUE: &str = "Landroid/animation/ValueAnimator;";
const DECEL: &str = "Landroid/view/animation/DecelerateInterpolator;";

fn scale(vm: &mut Vm, a: &[JValue], axis: &str, flag: &str) -> R {
    store(vm, a, axis)?;
    store(vm, &[a[0], JValue::Int(1)], flag)
}
fn get_scale(vm: &mut Vm, a: &[JValue], axis: &str, flag: &str) -> R {
    if read(vm, a, flag)?.is_zero() {
        return Ok(JValue::Float(1.0));
    }
    read(vm, a, axis)
}
pub(super) fn commit_scale(vm: &mut Vm, animator: JValue, owner: JValue) -> R {
    if !owner.is_null_ref() {
        for (axis, flag) in [("scaleX", "hasScaleX"), ("scaleY", "hasScaleY")] {
            if !read(vm, &[animator], flag)?.is_zero() {
                let value = read(vm, &[animator], axis)?;
                scale(vm, &[owner, value], axis, flag)?;
                store(vm, &[animator, JValue::Int(0)], flag)?;
            }
        }
    }
    Ok(JValue::Null)
}

fn set_interpolator(vm: &mut Vm, a: &[JValue]) -> R {
    store(vm, a, "interpolator")?;
    Ok(a[0])
}

fn of_float(vm: &mut Vm, a: &[JValue]) -> R {
    require_payload!(vm, a[0] => Native::Array(ArrayData::Float(values)));
    if values.is_empty() {
        return Err(iae(vm, "at least one keyframe required"));
    }
    let animator = alloc(vm, VALUE, Native::Opaque)?;
    store(vm, &[animator, a[0]], "values")?;
    store(vm, &[animator, JValue::Long(300)], "duration")?;
    Ok(animator)
}

fn add_listener(vm: &mut Vm, a: &[JValue]) -> R {
    listen(vm, a, "listeners")
}
pub(super) fn listen(vm: &mut Vm, a: &[JValue], field: &str) -> R {
    if a[1].is_null_ref() {
        return Err(npe(vm));
    }
    let mut list = read(vm, a, field)?;
    if list.is_null_ref() {
        list = alloc(vm, "Ljava/util/ArrayList;", Native::List(Vec::new()))?;
        store(vm, &[a[0], list], field)?;
    }
    require_payload!(mut vm, list => Native::List(items));
    if items.len() >= 256 {
        return Err(iae(vm, "animator listener limit"));
    }
    items.push(a[1]);
    Ok(JValue::Null)
}

fn sample(vm: &mut Vm, a: &[JValue]) -> R {
    let fraction = extra::scalar(a[1]).clamp(0.0, 1.0);
    let interpolator = read(vm, a, "interpolator")?;
    let t = if interpolator.is_null_ref() {
        fraction
    } else {
        let v = inv_virt(
            vm,
            interpolator,
            "getInterpolation",
            "(F)F",
            &[JValue::Float(fraction)],
        )?;
        float_of(vm, v)
    };
    store(vm, &[a[0], JValue::Float(t)], "fraction")?;
    let evaluator = read(vm, a, "evaluator")?;
    if !evaluator.is_null_ref() {
        let value = extra::evaluate(vm, a, evaluator, t)?;
        store(vm, &[a[0], value], "currentObject")?;
    } else {
        let array = read(vm, a, "values")?;
        let Some(Native::Array(ArrayData::Float(values))) = payload(vm, array) else {
            return Err(iae(vm, "no keyframes"));
        };
        let value = match values.as_slice() {
            [] => return Err(iae(vm, "empty keyframes")),
            [end] => t * end,
            _ => {
                let at = t * (values.len() - 1) as f32;
                let index = (at as usize).min(values.len() - 2);
                values[index] + (at - index as f32) * (values[index + 1] - values[index])
            }
        };

        store(vm, &[a[0], JValue::Float(value)], "current")?;
    }
    let list = read(vm, a, "listeners")?;
    if let Some(Native::List(items)) = payload(vm, list) {
        let listeners = items.clone();
        vm.retain_native_values(&listeners);
        for listener in listeners {
            inv_virt(
                vm,
                listener,
                "onAnimationUpdate",
                "(Landroid/animation/ValueAnimator;)V",
                &[a[0]],
            )?;
        }
    }
    Ok(JValue::Null)
}

fn start(vm: &mut Vm, a: &[JValue]) -> R {
    if !read(vm, a, "running")?.is_zero() {
        return Ok(JValue::Null);
    }
    store(vm, &[a[0], JValue::Int(1)], "running")?;
    let result = run(vm, a);
    if result.is_err() {
        store(vm, &[a[0], JValue::Int(0)], "running")?;
    }
    result
}

fn run(vm: &mut Vm, a: &[JValue]) -> R {
    let count = read(vm, a, "repeatCount")?.as_int();
    let reverse = read(vm, a, "repeatMode")?.as_int() == 2;
    extra::event(vm, a, "onAnimationStart")?;
    // Infinite runs stay active until cancellation, without spinning a guest thread.
    for i in 0..=count.max(0) {
        if read(vm, a, "running")?.is_zero() {
            return Ok(JValue::Null);
        }
        if i > 0 {
            extra::event(vm, a, "onAnimationRepeat")?;
        }
        let backward = reverse && i % 2 == 1;
        for t in if backward { [1., 0.] } else { [0., 1.] } {
            if read(vm, a, "running")?.is_zero() {
                return Ok(JValue::Null);
            }
            sample(vm, &[a[0], JValue::Float(t)])?;
        }
    }
    if count < 0 || read(vm, a, "running")?.is_zero() {
        return Ok(JValue::Null);
    }
    store(vm, &[a[0], JValue::Int(0)], "running")?;
    extra::event(vm, a, "onAnimationEnd")
}

// Register both axes in the original setter/getter order. A scale of zero is
// distinct from an unset scale, so every axis has its own presence flag.
macro_rules! scale_axes {
    ($class:expr, $($axis:literal),+) => {
        &[
            $(ne!($class, concat!("setScale", $axis), "(F)V", true, |vm, a|
                scale(vm, a, concat!("scale", $axis), concat!("hasScale", $axis)))),+,
            $(ne!($class, concat!("getScale", $axis), "()F", true, |vm, a|
                get_scale(vm, a, concat!("scale", $axis), concat!("hasScale", $axis)))),+,
        ]
    };
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    [VIEW]
        family scale_axes ("X", "Y");
    [PROPERTY]
        instance "scaleX" "(F)Landroid/view/ViewPropertyAnimator;" => |vm, a| {
            scale(vm, a, "scaleX", "hasScaleX")?;
            Ok(a[0])
        };
        instance "scaleY" "(F)Landroid/view/ViewPropertyAnimator;" => |vm, a| {
            scale(vm, a, "scaleY", "hasScaleY")?;
            Ok(a[0])
        };
        instance "setInterpolator" "(Landroid/animation/TimeInterpolator;)Landroid/view/ViewPropertyAnimator;" => set_interpolator;
        instance "getInterpolator" "()Landroid/animation/TimeInterpolator;" => |vm, a| read(vm, a, "interpolator");
    [DECEL]
        instance "<init>" "()V" => |vm, a| store(
            vm,
            &[a[0], JValue::Float(1.0)],
            "factor"
        );
        instance "<init>" "(F)V" => |vm, a| store(vm, a, "factor");
        instance "getInterpolation" "(F)F" => |vm, a| {
            let factor = read(vm, a, "factor")?;
            Ok(JValue::Float(
                1.0 - (1.0 - float_of(vm, a[1])).powf(2.0 * float_of(vm, factor)),
            ))
        };
    [VALUE]
        static "ofFloat" "([F)Landroid/animation/ValueAnimator;" => of_float;
        instance "addUpdateListener" "(Landroid/animation/ValueAnimator$AnimatorUpdateListener;)V" => add_listener;
        instance "setInterpolator" "(Landroid/animation/TimeInterpolator;)V" => |vm, a| store(vm, a, "interpolator");
        instance "setDuration" "(J)Landroid/animation/ValueAnimator;" => |vm, a| {
            if matches!(a[1],JValue::Long(n) if n < 0) {
                return Err(iae(vm, "negative duration"));
            }
            store(vm, a, "duration")?;
            Ok(a[0])
        };
        instance "setStartDelay" "(J)V" => |vm, a| {
            store(
                vm,
                &[a[0], JValue::Long(a[1].as_long().max(0))],
                "startDelay",
            )
        };
        instance "getStartDelay" "()J" => |vm, a| read(vm, a, "startDelay");
        instance "getTotalDuration" "()J" => |vm, a| {
            let delay = read(vm, a, "startDelay")?.as_long();
            Ok(JValue::Long(
                {
                    let repeats=read(vm,a,"repeatCount")?.as_int();
                    if repeats<0 {-1} else {delay.saturating_add(read(vm,a,"duration")?.as_long().saturating_mul(i64::from(repeats)+1))}
                },
            ))
        };
        instance "getDuration" "()J" => |vm, a| read(vm, a, "duration");
        instance "setCurrentFraction" "(F)V" => rooted_native!(sample);
        instance "getAnimatedFraction" "()F" => |vm, a| read(vm, a, "fraction");
        instance "getAnimatedValue" "()Ljava/lang/Object;" => |vm, a| {
            if !read(vm,a,"evaluator")?.is_null_ref(){ return read(vm,a,"currentObject"); }
            let value = read(vm, a, "current")?;
            box_value::<f32>(vm, float_of(vm, value))
        };
        instance "start" "()V" => rooted_native!(start);
        instance "isRunning" "()Z" => |vm, a| read(vm, a, "running");
        instance "cancel" "()V" => rooted_native!(extra::cancel);
};

#[test]
fn headless_animation_interpolates_and_commits_scale() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let array = alloc_arr(&mut vm, "F", 3, || ArrayData::Float(vec![0.0, 2.0, 6.0])).unwrap();
    let animator = of_float(&mut vm, &[array]).unwrap();
    vm.invoke_virtual_args(animator, "setStartDelay", "(J)V", vec![JValue::Long(50)])
        .unwrap();
    assert_eq!(
        vm.invoke_virtual_args(animator, "getTotalDuration", "()J", vec![])
            .unwrap(),
        JValue::Long(350)
    );
    sample(&mut vm, &[animator, JValue::Float(0.75)]).unwrap();
    assert_eq!(
        read(&mut vm, &[animator], "current").unwrap(),
        JValue::Float(4.0)
    );
    start(&mut vm, &[animator]).unwrap();
    assert_eq!(
        read(&mut vm, &[animator], "current").unwrap(),
        JValue::Float(6.0)
    );
    let view = alloc(&mut vm, "Landroid/widget/LinearLayout;", Native::Opaque).unwrap();
    let property = vm
        .invoke_virtual_args(
            view,
            "animate",
            "()Landroid/view/ViewPropertyAnimator;",
            vec![],
        )
        .unwrap();
    vm.invoke_virtual_args(
        property,
        "scaleX",
        "(F)Landroid/view/ViewPropertyAnimator;",
        vec![JValue::Float(2.0)],
    )
    .unwrap();
    assert_eq!(
        get_scale(&mut vm, &[view], "scaleX", "hasScaleX").unwrap(),
        JValue::Float(1.0)
    );
    vm.invoke_virtual_args(property, "start", "()V", vec![])
        .unwrap();
    assert_eq!(
        get_scale(&mut vm, &[view], "scaleX", "hasScaleX").unwrap(),
        JValue::Float(2.0)
    );
}
