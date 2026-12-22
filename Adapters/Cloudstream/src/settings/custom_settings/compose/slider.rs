//! The shared preferences protocol exposes editable text rather than a native
//! range selector. Preserve bounds, step snapping and both Slider callbacks.
use super::*;

pub(super) const SIGNATURE:&str="(FLkotlin/jvm/functions/Function1;Landroidx/compose/ui/Modifier;ZLkotlin/ranges/ClosedFloatingPointRange;ILkotlin/jvm/functions/Function0;Landroidx/compose/material3/SliderColors;Landroidx/compose/foundation/interaction/MutableInteractionSource;Landroidx/compose/runtime/Composer;II)V";

fn number(vm: &mut Vm, value: JValue) -> Result<f32, NatErr> {
    let n = match value {
        JValue::Float(f) => f,
        JValue::Int(i) => f32::from_bits(i as u32),
        _ => return Err(failure(vm, "invalid slider value")),
    };
    if !n.is_finite() {
        return Err(failure(vm, "non-finite slider value"));
    }
    Ok(n)
}

fn endpoint(vm: &mut Vm, range: JValue, name: &str) -> Result<f32, NatErr> {
    let boxed = invoke(vm, range, name, "()Ljava/lang/Comparable;", vec![])?;
    let value = invoke(vm, boxed, "floatValue", "()F", vec![])?;
    number(vm, value)
}

pub(super) fn render(vm: &mut Vm, a: &[JValue]) -> R {
    let mask = a[11].as_int();
    let (low, high) = if mask & 16 != 0 {
        (0., 1.)
    } else {
        (
            endpoint(vm, a[4], "getStart")?,
            endpoint(vm, a[4], "getEndInclusive")?,
        )
    };
    let steps = if mask & 32 != 0 { 0 } else { a[5].as_int() };
    if low > high || steps < 0 || a[1].is_null_ref() {
        return Err(failure(vm, "invalid slider range"));
    }
    let current = number(vm, a[0])?.clamp(low, high);
    let value = widgets::control(vm, "text")?;
    string(vm, value, "text", &current.to_string());
    string(vm, value, "hint", &format!("{low} – {high}"));
    if mask & 128 == 0 {
        set(vm, value, "sliderColors", a[7]);
    }
    set(vm, value, "sliderMin", JValue::Float(low));
    set(vm, value, "sliderMax", JValue::Float(high));
    set(vm, value, "sliderSteps", JValue::Int(steps));
    set(vm, value, "composeCallback", JValue::Int(1));
    set(vm, value, "composeChange", a[1]);
    if mask & 64 == 0 {
        set(vm, value, "finished", a[6]);
    }
    set(
        vm,
        value,
        "enabled",
        JValue::Int(i32::from(mask & 8 != 0 || a[3].truthy())),
    );
    Ok(JValue::Null)
}

pub(super) fn edit(vm: &mut Vm, control: JValue, input: &str) -> R {
    let low = number(vm, get(vm, control, "sliderMin"))?;
    let high = number(vm, get(vm, control, "sliderMax"))?;
    let steps = get(vm, control, "sliderSteps").as_int();
    let mut value = input
        .trim()
        .parse::<f32>()
        .ok()
        .filter(|v| v.is_finite() && (low..=high).contains(v))
        .ok_or_else(|| failure(vm, "slider value outside range"))?;
    if steps > 0 && low < high {
        let span = f64::from(high) - f64::from(low);
        let step = span / (f64::from(steps) + 1.);
        let index = ((f64::from(value) - f64::from(low)) / step).round();
        value = (f64::from(low) + index * step) as f32;
    }
    let boxed = vm
        .invoke_static(
            "Ljava/lang/Float;",
            "valueOf",
            "(F)Ljava/lang/Float;",
            vec![JValue::Float(value)],
        )
        .map_err(NatErr::Fatal)?;
    callback(vm, get(vm, control, "composeChange"), vec![boxed])?;
    callback(vm, get(vm, control, "finished"), vec![])
}
