//! java.lang.Double host shims.

use crate::vm::native::*;

pub(crate) fn double_compare(vm: &mut Vm, args: &[JValue]) -> R {
    let a = double_of(vm, args[0]);
    let b = double_of(vm, args[1]);
    super::number::compare_floating(a, b)
}

/// Native methods for Ljava/lang/Double;
pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/lang/Double;"]
        static "valueOf" "(D)Ljava/lang/Double;" => typed!(|x: f64| Boxed(x));
        static "valueOf" "(Ljava/lang/String;)Ljava/lang/Double;" => |vm, args| {
            let s = jstr(vm, args[0])?;
            let d = parse_double(vm, &s)?;
            box_value::<f64>(vm, d)
        };
        static "parseDouble" "(Ljava/lang/String;)D" => |vm, args| {
            let s = jstr(vm, args[0])?;
            parse_double(vm, &s).map(JValue::Double)
        };
        family numeric_accessors (f64);
        instance "equals" "(Ljava/lang/Object;)Z" => typed!(|x: f64, y: f64| x.to_bits() == y.to_bits());
        instance "hashCode" "()I" => typed!(|x: f64| (x.to_bits() ^ (x.to_bits() >> 32)) as i32);
        static "hashCode" "(D)I" => typed!(|x: f64| (x.to_bits() ^ (x.to_bits() >> 32)) as i32);
        instance "toString" "()Ljava/lang/String;" => typed!(|x: f64| fmt_f64(x));
        static "toString" "(D)Ljava/lang/String;" => typed!(|x: f64| fmt_f64(x));
        instance "compareTo" ["(Ljava/lang/Double;)I", "(Ljava/lang/Object;)I"] => double_compare;
        static "compare" "(DD)I" => double_compare;
        static "isNaN" "(D)Z" => typed!(|x: f64| x.is_nan());
        static "isInfinite" "(D)Z" => typed!(|x: f64| x.is_infinite());
        static "doubleToLongBits" "(D)J" => typed!(|x: f64| x.to_bits() as i64);
        static "doubleToRawLongBits" "(D)J" => typed!(|x: f64| x.to_bits() as i64);
        static "longBitsToDouble" "(J)D" => typed!(|bits: i64| f64::from_bits(bits as u64));
};
