//! java.lang.Number host shims shared by all boxed numeric values.

use crate::vm::native::*;

pub(super) fn parse_narrow<T: TryFrom<i32>>(vm: &mut Vm, args: &[JValue]) -> R {
    let text = jstr(vm, args[0])?;
    let radix = args.get(1).map_or(10, |&v| int_of(vm, v) as u32);
    let n = parse_int_radix(vm, &text, radix)?;
    if T::try_from(n).is_err() {
        return Err(nfe(vm, format!("Value out of range: \"{text}\"")));
    }
    Ok(JValue::Int(n))
}

pub(super) fn compare_floating(a: impl Into<f64>, b: impl Into<f64>) -> R {
    let (a, b) = (a.into(), b.into());
    let order = a
        .partial_cmp(&b)
        .unwrap_or_else(|| a.is_nan().cmp(&b.is_nan()));
    Ok(JValue::Int(order as i32))
}

fn number_int_value(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(JValue::Int(int_of(vm, args[0])))
}

fn number_long_value(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(JValue::Long(long_of(vm, args[0])))
}

fn number_float_value(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(JValue::Float(float_of(vm, args[0])))
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/lang/Number;"]
        instance "intValue" "()I" => number_int_value;
        instance "longValue" "()J" => number_long_value;
        instance "floatValue" "()F" => number_float_value;
        instance "doubleValue" "()D" => |vm, args| Ok(JValue::Double(double_of(vm, args[0])));
        instance "byteValue" "()B" => |vm, args| Ok(JValue::Int(int_of(vm, args[0]) as i8 as i32));
        instance "shortValue" "()S" => |vm, args| Ok(JValue::Int(int_of(vm, args[0]) as i16 as i32));
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::Context;
    use crate::SandboxOptions;

    #[test]
    fn number_conversions_dispatch_for_boxed_values() {
        let data = crate::test_fixture();
        let mut context = Context::new_with(&data, SandboxOptions::allow_all()).unwrap();
        let vm = context.vm();
        let value = box_value::<f64>(vm, 42.75).unwrap();
        assert_eq!(number_int_value(vm, &[value]).unwrap().as_int(), 42);
        assert_eq!(number_long_value(vm, &[value]).unwrap().as_long(), 42);
        assert!(matches!(
            number_float_value(vm, &[value]).unwrap(),
            JValue::Float(value) if value == 42.75
        ));
    }
}

#[test]
fn float_conversion_preserves_precision_and_special_values() {
    assert_eq!(fmt_f32(0.1), "0.1");
    assert_eq!(fmt_f64(-0.0), "-0.0");
    assert_eq!(fmt_f32(f32::NAN), "NaN");
    assert_eq!(fmt_f64(f64::NEG_INFINITY), "-Infinity");
    assert_eq!(
        compare_floating(f32::NAN, f32::NAN).unwrap(),
        JValue::Int(0)
    );
    assert_eq!(compare_floating(f64::NAN, 1.0).unwrap(), JValue::Int(1));
    assert_eq!(compare_floating(1.0, f64::NAN).unwrap(), JValue::Int(-1));
}
