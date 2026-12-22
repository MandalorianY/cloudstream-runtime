//! java.lang.Math host shims.

use crate::vm::native::*;

// Java propagates either NaN and orders -0.0 before +0.0. Widen only
// for comparison; return the original operand at its guest precision.
fn floating_extreme<T: Copy + Into<f64>>(a: T, b: T, prefer: Ordering) -> T {
    let (left, right) = (a.into(), b.into());
    if left.is_nan() || (!right.is_nan() && left.total_cmp(&right) == prefer) {
        a
    } else {
        b
    }
}

fn exact_long<const PRODUCT: bool>(vm: &mut Vm, args: &[JValue]) -> R {
    let (a, b) = (long_of(vm, args[0]), long_of(vm, args[1]));
    let value = if PRODUCT {
        a.checked_mul(b)
    } else {
        a.checked_add(b)
    };
    value
        .map(JValue::Long)
        .ok_or_else(|| guest_exception(vm, "Ljava/lang/ArithmeticException;", "long overflow"))
}

#[test]
fn checked_long_operations_throw_instead_of_wrapping() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let pair = |x, y| [JValue::Long(x), JValue::Long(y)];
    assert!(matches!(
        exact_long::<true>(&mut vm, &pair(i64::MIN, -1)),
        Err(NatErr::Throw(_))
    ));
    assert!(matches!(
        exact_long::<false>(&mut vm, &pair(i64::MAX, 1)),
        Err(NatErr::Throw(_))
    ));
    assert_eq!(
        exact_long::<true>(&mut vm, &pair(-2, 3)).unwrap(),
        JValue::Long(-6)
    );
    assert_eq!(
        exact_long::<false>(&mut vm, &pair(i64::MIN, 1)).unwrap(),
        JValue::Long(i64::MIN + 1)
    );
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/lang/Math;"]
        static "addExact" "(JJ)J" => exact_long::<false>;
        static "multiplyExact" "(II)I" => |vm,args| {
            args[0].as_int().checked_mul(args[1].as_int()).map(JValue::Int)
                .ok_or_else(||guest_exception(vm, "Ljava/lang/ArithmeticException;", "integer overflow"))
        };
        static "hypot" "(DD)D" => typed!(|a: f64, b: f64| a.hypot(b));
        static "multiplyExact" "(JJ)J" => exact_long::<true>;
        static "abs" "(I)I" => typed!(|x: i32| x.wrapping_abs());
        static "abs" "(J)J" => typed!(|x: i64| x.wrapping_abs());
        static "abs" "(F)F" => typed!(|x: f32| x.abs());
        static "abs" "(D)D" => typed!(|x: f64| x.abs());
        static "max" "(II)I" => typed!(|a: i32, b: i32| a.max(b));
        static "max" "(JJ)J" => typed!(|a: i64, b: i64| a.max(b));
        static "max" "(FF)F" => typed!(|a: f32, b: f32| floating_extreme(a, b, Ordering::Greater));
        static "max" "(DD)D" => typed!(|a: f64, b: f64| floating_extreme(a, b, Ordering::Greater));
        static "min" "(II)I" => typed!(|a: i32, b: i32| a.min(b));
        static "min" "(JJ)J" => typed!(|a: i64, b: i64| a.min(b));
        static "min" "(FF)F" => typed!(|a: f32, b: f32| floating_extreme(a, b, Ordering::Less));
        static "min" "(DD)D" => typed!(|a: f64, b: f64| floating_extreme(a, b, Ordering::Less));
        static "sqrt" "(D)D" => typed!(|x: f64| x.sqrt());
        static "cbrt" "(D)D" => typed!(|x: f64| x.cbrt());
        static "pow" "(DD)D" => typed!(|a: f64, b: f64| a.powf(b));
        static "exp" "(D)D" => typed!(|x: f64| x.exp());
        static "log" "(D)D" => typed!(|x: f64| x.ln());
        static "log10" "(D)D" => typed!(|x: f64| x.log10());
        static "log1p" "(D)D" => typed!(|x: f64| x.ln_1p());
        static "floor" "(D)D" => typed!(|x: f64| x.floor());
        static "ceil" "(D)D" => typed!(|x: f64| x.ceil());
        static "rint" "(D)D" => typed!(|x: f64| x.round());
        static "floorDiv" "(II)I" => typed!(|a: i32, b: i32| floor_div_i(a, b));
        static "floorDiv" "(JJ)J" => typed!(|a: i64, b: i64| floor_div_l(a, b));
        static "floorMod" "(II)I" => typed!(|a: i32, b: i32| floor_mod_i(a, b));
        static "floorMod" "(JJ)J" => typed!(|a: i64, b: i64| floor_mod_l(a, b));
        static "round" "(F)I" => typed!(|x: f32| (x + 0.5).floor() as i32);
        static "round" "(D)J" => typed!(|x: f64| (x + 0.5).floor() as i64);
        static "signum" "(F)F" => typed!(|x: f32| x.signum());
        static "signum" "(D)D" => typed!(|x: f64| x.signum());
        static "random" "()D" => |_vm, _args| {
            let bits = next_random_u64() >> 11;
            Ok(JValue::Double((bits as f64) / ((1u64 << 53) as f64)))
        };
        static "sin" "(D)D" => typed!(|x: f64| x.sin());
        static "cos" "(D)D" => typed!(|x: f64| x.cos());
        static "tan" "(D)D" => typed!(|x: f64| x.tan());
        static "asin" "(D)D" => typed!(|x: f64| x.asin());
        static "acos" "(D)D" => typed!(|x: f64| x.acos());
        static "atan" "(D)D" => typed!(|x: f64| x.atan());
        static "atan2" "(DD)D" => typed!(|a: f64, b: f64| a.atan2(b));
        static "toRadians" "(D)D" => typed!(|x: f64| x.to_radians());
        static "toDegrees" "(D)D" => typed!(|x: f64| x.to_degrees());
        static "copySign" "(FF)F" => typed!(|a: f32, b: f32| a.copysign(b));
        static "copySign" "(DD)D" => typed!(|a: f64, b: f64| a.copysign(b));
};

#[test]
fn typed_operations_keep_guest_number_semantics() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let class = "Ljava/lang/Math;";
    let min = JValue::Int(i32::MIN);
    assert_eq!(
        vm.invoke_static(class, "abs", "(I)I", vec![min]).unwrap(),
        min
    );
    let args = vec![JValue::Long(-5), JValue::Long(2)];
    assert_eq!(
        vm.invoke_static(class, "floorDiv", "(JJ)J", args).unwrap(),
        JValue::Long(-3)
    );
    let args = vec![JValue::Float(-0.0), JValue::Float(0.0)];
    let result = vm.invoke_static(class, "max", "(FF)F", args).unwrap();
    assert!(matches!(result, JValue::Float(v) if v.to_bits() == 0));
    let args = vec![JValue::Double(1.0), JValue::Double(f64::NAN)];
    let result = vm.invoke_static(class, "max", "(DD)D", args).unwrap();
    assert!(matches!(result, JValue::Double(v) if v.is_nan()));
    let args = vec![JValue::Double(0.0), JValue::Double(-0.0)];
    let result = vm.invoke_static(class, "min", "(DD)D", args).unwrap();
    assert!(matches!(result, JValue::Double(v) if v.to_bits() == (-0.0_f64).to_bits()));
}
