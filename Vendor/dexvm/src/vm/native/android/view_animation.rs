//! View animations are transient drawing transformations, not setters for
//! persistent view properties. Keep their parameters and lifecycle VM-local.
use super::widget_state::{read, store};
use crate::vm::native::*;
use JValue::{Float, Int, Long, Null};

pub(super) fn scalar(v: JValue) -> f32 {
    match v {
        Float(f) => f,
        Int(n) => f32::from_bits(n as u32),
        _ => 0.,
    }
}

fn argb(vm: &mut Vm, a: &[JValue]) -> R {
    let t = scalar(a[1]);
    let (Some(Native::IntBox(start)), Some(Native::IntBox(end))) =
        (payload(vm, a[2]), payload(vm, a[3]))
    else {
        return Err(iae(vm, "ARGB integers required"));
    };
    let mut result = 0u32;
    for shift in [24, 16, 8, 0] {
        let channel = |value: i32| {
            let x = ((value >> shift) & 255) as f32 / 255.;
            if shift == 24 {
                x
            } else {
                x.powf(2.2)
            }
        };
        let x = channel(*start);
        let y = x + t * (channel(*end) - x);
        let encoded = if shift == 24 { y } else { y.powf(1. / 2.2) };
        result |= ((encoded * 255.).round() as u8 as u32) << shift;
    }
    box_value::<i32>(vm, result as i32)
}

fn of_object(vm: &mut Vm, a: &[JValue]) -> R {
    require_payload!(vm,a[1]=>Native::Array(ArrayData::Obj(values)));
    if values.is_empty() || a[0].is_null_ref() {
        return Err(iae(vm, "object evaluator and frames required"));
    }
    let owner = alloc(vm, "Landroid/animation/ValueAnimator;", Native::Opaque)?;
    store(vm, &[owner, a[1]], "objectValues")?;
    store(vm, &[owner, a[0]], "evaluator")?;
    store(vm, &[owner, Long(300)], "duration")?;
    Ok(owner)
}
pub(super) fn evaluate(vm: &mut Vm, a: &[JValue], evaluator: JValue, t: f32) -> R {
    let values = read(vm, a, "objectValues")?;
    require_payload!(vm,values=>Native::Array(ArrayData::Obj(items)));
    let (fraction, first, last) = match items.as_slice() {
        [] => return Err(iae(vm, "empty object frames")),
        [last] => (t, Null, *last),
        _ => {
            let index = t * (items.len() - 1) as f32;
            let i = (index as usize).min(items.len() - 2);
            (index - i as f32, items[i], items[i + 1])
        }
    };
    inv_virt(
        vm,
        evaluator,
        "evaluate",
        "(FLjava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
        &[Float(fraction), first, last],
    )
}

pub(super) fn event(vm: &mut Vm, a: &[JValue], name: &str) -> R {
    let list = read(vm, a, "lifecycle")?;
    if let Some(Native::List(values)) = payload(vm, list) {
        let listeners = values.clone();
        vm.retain_native_values(&listeners);
        for listener in listeners {
            inv_virt(
                vm,
                listener,
                name,
                "(Landroid/animation/Animator;)V",
                &[a[0]],
            )?;
        }
    }
    Ok(Null)
}
pub(super) fn cancel(vm: &mut Vm, a: &[JValue]) -> R {
    if read(vm, a, "running")?.is_zero() {
        return Ok(Null);
    }
    store(vm, &[a[0], Int(0)], "running")?;
    event(vm, a, "onAnimationCancel")?;
    event(vm, a, "onAnimationEnd")
}

fn fields(vm: &mut Vm, a: &[JValue], names: &[&str]) -> R {
    for (name, &value) in names.iter().zip(&a[1..]) {
        let v = if name.ends_with("Type") {
            value
        } else {
            Float(scalar(value))
        };
        store(vm, &[a[0], v], name)?;
    }
    Ok(Null)
}
fn duration(vm: &mut Vm, a: &[JValue]) -> R {
    if a[1].as_long() < 0 {
        return Err(iae(vm, "negative animation duration"));
    }
    store(vm, a, "duration")
}
fn add_child(vm: &mut Vm, a: &[JValue]) -> R {
    if a[1].is_null_ref() || a[1] == a[0] {
        return Err(iae(vm, "invalid animation child"));
    }
    let list = read(vm, a, "children")?;
    let time = read(vm, &a[1..], "duration")?.as_long();
    if read(vm, a, "explicitDuration")?.is_zero() && read(vm, a, "duration")?.as_long() < time {
        store(vm, &[a[0], Long(time)], "duration")?;
    }
    require_payload!(mut vm,list=>Native::List(items));
    if items.len() >= 256 {
        return Err(iae(vm, "animation set limit"));
    }
    items.push(a[1]);
    Ok(Null)
}

fn play(vm: &mut Vm, a: &[JValue]) -> R {
    if a[1].is_null_ref() {
        return Err(npe(vm));
    }
    store(vm, a, "viewAnimation")?;
    let mut queue = vec![a[1]];
    let mut visited = 0;
    while let Some(animation) = queue.pop() {
        visited += 1;
        if visited > 512 {
            return Err(iae(vm, "animation hierarchy limit"));
        }
        let args = &[animation];
        store(vm, &[animation, Int(1)], "started")?;
        if let Some(list) = vm.instance_field(animation.as_obj(), "children") {
            if let Some(Native::List(values)) = payload(vm, list) {
                let children = values.clone();
                let shared = !read(vm, args, "share")?.is_zero();
                let explicit = !read(vm, args, "explicitDuration")?.is_zero();
                for child in children {
                    if explicit {
                        let time = read(vm, args, "duration")?;
                        store(vm, &[child, time], "duration")?;
                    }
                    if shared {
                        let curve = read(vm, args, "interpolator")?;
                        store(vm, &[child, curve], "interpolator")?;
                    }
                    queue.push(child);
                }
            }
        }
        store(vm, &[animation, Int(1)], "ended")?;
    }
    Ok(Null)
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Landroid/animation/ArgbEvaluator;"]
        instance "<init>" "()V" => return_void;
        instance "evaluate" "(FLjava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;" => argb;
    ["Landroid/animation/AnimatorListenerAdapter;"]
        instance "<init>" "()V" => return_void;
        instance "onAnimationStart" "(Landroid/animation/Animator;)V" => return_void;
        instance "onAnimationRepeat" "(Landroid/animation/Animator;)V" => return_void;
        instance "onAnimationCancel" "(Landroid/animation/Animator;)V" => return_void;
        instance "onAnimationEnd" "(Landroid/animation/Animator;)V" => return_void;
    ["Landroid/animation/ValueAnimator;"]
        static "ofObject" "(Landroid/animation/TypeEvaluator;[Ljava/lang/Object;)Landroid/animation/ValueAnimator;" => of_object;
        instance "addListener" "(Landroid/animation/Animator$AnimatorListener;)V" => |vm,a|super::animation::listen(vm,a,"lifecycle");
        instance "setRepeatCount" "(I)V" => |vm,a|{
            if !(-1..=1024).contains(&a[1].as_int()){return Err(iae(vm,"unsupported repeat count"));}
            store(vm,a,"repeatCount")
        };
        instance "getRepeatCount" "()I" => |vm,a|read(vm,a,"repeatCount");
        instance "setRepeatMode" "(I)V" => |vm,a|store(vm,a,"repeatMode");
        instance "getRepeatMode" "()I" => |vm,a|Ok(Int(read(vm,a,"repeatMode")?.as_int().max(1)));
    ["Landroid/view/animation/Animation;"]
        instance "setDuration" "(J)V" => duration;
        instance "getDuration" "()J" => |vm,a|read(vm,a,"duration");
        instance "setInterpolator" "(Landroid/view/animation/Interpolator;)V" => |vm,a|store(vm,a,"interpolator");
        instance "getInterpolator" "()Landroid/view/animation/Interpolator;" => |vm,a|read(vm,a,"interpolator");
        instance "hasStarted" "()Z" => |vm,a|read(vm,a,"started");
        instance "hasEnded" "()Z" => |vm,a|read(vm,a,"ended");
    ["Landroid/view/animation/AnimationSet;"]
        instance "<init>" "(Z)V" => |vm,a|{
            store(vm,a,"share")?;
            let children=alloc(vm,"Ljava/util/ArrayList;",Native::List(vec![]))?;
            store(vm,&[a[0],children],"children")
        };
        instance "setDuration" "(J)V" => |vm,a|{
            duration(vm,a)?;
            store(vm,&[a[0],Int(1)],"explicitDuration")
        };
        instance "addAnimation" "(Landroid/view/animation/Animation;)V" => add_child;
        instance "getAnimations" "()Ljava/util/List;" => |vm,a|read(vm,a,"children");
    ["Landroid/view/animation/AlphaAnimation;"]
        instance "<init>" "(FF)V" => |vm,a|fields(vm,a,&["fromAlpha","toAlpha"]);
    ["Landroid/view/animation/ScaleAnimation;"]
        instance "<init>" "(FFFFIFIF)V" => |vm,a|fields(vm,a,&["fromX","toX","fromY","toY","pivotXType","pivotX","pivotYType","pivotY"]);
    ["Landroid/view/animation/TranslateAnimation;"]
        instance "<init>" "(FFFF)V" => |vm,a|fields(vm,a,&["fromX","toX","fromY","toY"]);
        instance "<init>" "(IFIFIFIF)V" => |vm,a|fields(vm,a,&["fromXType","fromX","toXType","toX","fromYType","fromY","toYType","toY"]);
    ["Landroid/view/View;"]
        instance "startAnimation" "(Landroid/view/animation/Animation;)V" => play;
        instance "getAnimation" "()Landroid/view/animation/Animation;" => |vm,a|read(vm,a,"viewAnimation");
        instance "clearAnimation" "()V" => |vm,a|store(vm,&[a[0],Null],"viewAnimation");
};

#[test]
fn headless_animation_argb_repeat_and_cancel() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let vm = &mut vm;
    let evaluator = opaque_object(vm, "Landroid/animation/ArgbEvaluator;").unwrap();
    let black = box_value::<i32>(vm, 0xff000000u32 as i32).unwrap();
    let white = box_value::<i32>(vm, -1).unwrap();
    let frames = object_array(vm, "Ljava/lang/Object;", vec![black, white]).unwrap();
    let value = of_object(vm, &[evaluator, frames]).unwrap();
    inv_virt(vm, value, "setCurrentFraction", "(F)V", &[Float(0.5)]).unwrap();
    let mid = inv_virt(vm, value, "getAnimatedValue", "()Ljava/lang/Object;", &[]).unwrap();
    assert_eq!(int_of(vm, mid) as u32, 0xffbababa);
    let listener = opaque_object(vm, "Landroid/animation/AnimatorListenerAdapter;").unwrap();
    inv_virt(
        vm,
        value,
        "addListener",
        "(Landroid/animation/Animator$AnimatorListener;)V",
        &[listener],
    )
    .unwrap();
    inv_virt(vm, value, "setRepeatCount", "(I)V", &[Int(1)]).unwrap();
    inv_virt(vm, value, "setRepeatMode", "(I)V", &[Int(2)]).unwrap();
    assert_eq!(
        inv_virt(vm, value, "getTotalDuration", "()J", &[]).unwrap(),
        Long(600)
    );
    inv_virt(vm, value, "start", "()V", &[]).unwrap();
    let last = inv_virt(vm, value, "getAnimatedValue", "()Ljava/lang/Object;", &[]).unwrap();
    assert_eq!(int_of(vm, last) as u32, 0xff000000);
    inv_virt(vm, value, "setRepeatCount", "(I)V", &[Int(-1)]).unwrap();
    inv_virt(vm, value, "start", "()V", &[]).unwrap();
    assert_eq!(read(vm, &[value], "running").unwrap(), Int(1));
    inv_virt(vm, value, "cancel", "()V", &[]).unwrap();
    assert_eq!(read(vm, &[value], "running").unwrap(), Int(0));
}

#[test]
fn headless_animation_set_propagates_and_detaches() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let vm = &mut vm;
    let set = opaque_object(vm, "Landroid/view/animation/AnimationSet;").unwrap();
    let alpha = opaque_object(vm, "Landroid/view/animation/AlphaAnimation;").unwrap();
    let text = opaque_object(vm, "Landroid/widget/TextView;").unwrap();
    inv_virt(vm, set, "<init>", "(Z)V", &[Int(1)]).unwrap();
    inv_virt(vm, alpha, "<init>", "(FF)V", &[Float(0.), Float(1.)]).unwrap();
    inv_virt(
        vm,
        set,
        "addAnimation",
        "(Landroid/view/animation/Animation;)V",
        &[alpha],
    )
    .unwrap();
    inv_virt(vm, set, "setDuration", "(J)V", &[Long(250)]).unwrap();
    inv_virt(
        vm,
        text,
        "startAnimation",
        "(Landroid/view/animation/Animation;)V",
        &[set],
    )
    .unwrap();
    assert_eq!(read(vm, &[alpha], "duration").unwrap(), Long(250));
    assert_eq!(read(vm, &[alpha], "ended").unwrap(), Int(1));
    assert_eq!(read(vm, &[text], "viewAnimation").unwrap(), set);
    inv_virt(vm, text, "clearAnimation", "()V", &[]).unwrap();
    assert_eq!(read(vm, &[text], "viewAnimation").unwrap(), Null);
}
