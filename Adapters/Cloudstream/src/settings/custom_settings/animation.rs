use super::*;

// ValueAnimator is shared with headless browsing in the VM. Property animations
// continue to project onto the settings adapter's renderer-neutral view tree.
pub(super) fn install(vm: &mut Vm) -> Result<(), String> {
    install_properties(vm)
}

const PROPERTY: &str = "Landroid/view/ViewPropertyAnimator;";
const VIEW: &str = "Landroid/view/View;";
const CURVE: &str = "Landroid/view/animation/PathInterpolator;";
const CHANNELS: [&str; 5] = ["alpha", "scaleX", "scaleY", "translationX", "translationY"];

fn finish_properties(vm: &mut Vm, a: &[JValue]) -> R {
    let owner = get(vm, a[0], "owner");
    for key in CHANNELS {
        let value = get(vm, a[0], key);
        if !matches!(value, JValue::Null) {
            set(vm, owner, key, value);
            set(vm, a[0], key, JValue::Null);
        }
    }
    let callback = get(vm, a[0], "endAction");
    set(vm, a[0], "endAction", JValue::Null);
    invoke(vm, callback, "run", "()V", vec![])
}

fn scalar(value: JValue) -> f32 {
    match value {
        JValue::Float(f) => f,
        JValue::Int(i) => f32::from_bits(i as u32),
        _ => 0.0,
    }
}

fn install_properties(vm: &mut Vm) -> Result<(), String> {
    const DECELERATE: &str = "Landroid/view/animation/DecelerateInterpolator;";
    const INTERPOLATOR: &str = "Landroid/view/animation/Interpolator;";
    const OVERSHOOT: &str = "Landroid/view/animation/OvershootInterpolator;";
    for class in [DECELERATE, INTERPOLATOR, OVERSHOOT] {
        vm.define_host_class(class).map_err(|e| e.to_string())?;
    }
    for class in [CURVE, PROPERTY, "Landroid/animation/TimeInterpolator;"] {
        vm.define_host_class(class).map_err(|e| e.to_string())?;
    }
    let curve = vm.ensure_class_by_desc(CURVE).map_err(|e| e.to_string())?;
    let interface = vm
        .ensure_class_by_desc("Landroid/animation/TimeInterpolator;")
        .map_err(|e| e.to_string())?;
    let interpolator = vm
        .ensure_class_by_desc(INTERPOLATOR)
        .map_err(|e| e.to_string())?;
    let decel = vm
        .ensure_class_by_desc(DECELERATE)
        .map_err(|e| e.to_string())?;
    vm.classes[interpolator as usize].interfaces.push(interface);
    let overshoot = vm
        .ensure_class_by_desc(OVERSHOOT)
        .map_err(|e| e.to_string())?;
    const LINEAR: &str = "Landroid/view/animation/LinearInterpolator;";
    let linear = vm.define_host_class(LINEAR).map_err(|e| e.to_string())?;
    register(vm, LINEAR, "<init>", "()V", true, |_, _| Ok(JValue::Null))?;
    register(vm, LINEAR, "getInterpolation", "(F)F", true, |_, a| {
        Ok(JValue::Float(scalar(a[1])))
    })?;
    for id in [curve, decel, overshoot, linear] {
        vm.classes[id as usize].interfaces.push(interpolator);
    }
    register(vm, DECELERATE, "<init>", "()V", true, |vm, a| {
        set(vm, a[0], "factor", JValue::Float(1.0));
        Ok(JValue::Null)
    })?;
    register(vm, DECELERATE, "<init>", "(F)V", true, |vm, a| {
        set(vm, a[0], "factor", a[1]);
        Ok(JValue::Null)
    })?;
    register(vm, DECELERATE, "getInterpolation", "(F)F", true, |vm, a| {
        let factor = scalar(get(vm, a[0], "factor"));
        Ok(JValue::Float(1.0 - (1.0 - scalar(a[1])).powf(2.0 * factor)))
    })?;
    register(vm, OVERSHOOT, "<init>", "()V", true, |vm, a| {
        set(vm, a[0], "tension", JValue::Float(2.0));
        Ok(JValue::Null)
    })?;
    register(vm, OVERSHOOT, "<init>", "(F)V", true, |vm, a| {
        set(vm, a[0], "tension", a[1]);
        Ok(JValue::Null)
    })?;
    register(vm, OVERSHOOT, "getInterpolation", "(F)F", true, |vm, a| {
        let tension = scalar(get(vm, a[0], "tension"));
        let t = scalar(a[1]) - 1.0;
        Ok(JValue::Float(t * t * ((tension + 1.0) * t + tension) + 1.0))
    })?;
    register(vm, CURVE, "<init>", "(FFFF)V", true, |vm, a| {
        for (key, value) in ["x1", "y1", "x2", "y2"].iter().zip(&a[1..]) {
            set(vm, a[0], key, *value);
        }
        Ok(JValue::Null)
    })?;
    register(
        vm,
        VIEW,
        "animate",
        "()Landroid/view/ViewPropertyAnimator;",
        true,
        |vm, a| {
            let mut animator = get(vm, a[0], "animator");
            if animator.is_null_ref() {
                animator = allocate(vm, PROPERTY)?;
                set(vm, animator, "owner", a[0]);
                set(vm, a[0], "animator", animator);
            }
            Ok(animator)
        },
    )?;
    macro_rules! property {
        ($name:literal,$suffix:literal,$default:expr) => {
            register(vm, VIEW, concat!("set", $suffix), "(F)V", true, |vm, a| {
                set(vm, a[0], $name, a[1]);
                Ok(JValue::Null)
            })?;
            register(vm, VIEW, concat!("get", $suffix), "()F", true, |vm, a| {
                Ok(match get(vm, a[0], $name) {
                    JValue::Null => JValue::Float($default),
                    JValue::Int(i) => JValue::Float(f32::from_bits(i as u32)),
                    v => v,
                })
            })?;
            register(
                vm,
                PROPERTY,
                $name,
                "(F)Landroid/view/ViewPropertyAnimator;",
                true,
                |vm, a| {
                    set(vm, a[0], $name, a[1]);
                    Ok(a[0])
                },
            )?;
        };
    }
    property!("alpha", "Alpha", 1.0);
    property!("scaleX", "ScaleX", 1.0);
    property!("scaleY", "ScaleY", 1.0);
    property!("translationX", "TranslationX", 0.0);
    property!("translationY", "TranslationY", 0.0);
    register(
        vm,
        PROPERTY,
        "setInterpolator",
        "(Landroid/animation/TimeInterpolator;)Landroid/view/ViewPropertyAnimator;",
        true,
        |vm, a| {
            set(vm, a[0], "curve", a[1]);
            Ok(a[0])
        },
    )?;
    register(
        vm,
        PROPERTY,
        "setDuration",
        "(J)Landroid/view/ViewPropertyAnimator;",
        true,
        |vm, a| {
            set(vm, a[0], "duration", a[1]);
            Ok(a[0])
        },
    )?;
    register(
        vm,
        PROPERTY,
        "setStartDelay",
        "(J)Landroid/view/ViewPropertyAnimator;",
        true,
        |vm, a| {
            set(vm, a[0], "delay", a[1]);
            Ok(a[0])
        },
    )?;
    register(
        vm,
        PROPERTY,
        "withEndAction",
        "(Ljava/lang/Runnable;)Landroid/view/ViewPropertyAnimator;",
        true,
        |vm, a| {
            set(vm, a[0], "endAction", a[1]);
            Ok(a[0])
        },
    )?;
    register(
        vm,
        PROPERTY,
        "withLayer",
        "()Landroid/view/ViewPropertyAnimator;",
        true,
        |_, a| Ok(a[0]),
    )?;
    register(vm, PROPERTY, "start", "()V", true, finish_properties)
}

#[test]
fn linear_interpolator_preserves_fraction() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    super::install(&mut vm).unwrap();
    let curve = new(&mut vm, "Landroid/view/animation/LinearInterpolator;").unwrap();
    let input = JValue::Float(0.375);
    assert_eq!(
        invoke(&mut vm, curve, "getInterpolation", "(F)F", vec![input]).unwrap(),
        input
    );
}
