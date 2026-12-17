//! java.lang.Float host shims.

use crate::vm::native::*;

pub(crate) fn float_compare(vm: &mut Vm, args: &[JValue]) -> R {
    let a = float_of(vm, args[0]);
    let b = float_of(vm, args[1]);
    super::number::compare_floating(a, b)
}

/// Native methods for Ljava/lang/Float;
pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/lang/Float;"]
        static "valueOf" "(F)Ljava/lang/Float;" => typed!(|x: f32| Boxed(x));
        static "valueOf" "(Ljava/lang/String;)Ljava/lang/Float;" => |vm, args| {
            let s = jstr(vm, args[0])?;
            let f = parse_float(vm, &s)?;
            box_value::<f32>(vm, f)
        };
        static "parseFloat" "(Ljava/lang/String;)F" => |vm, args| {
            let s = jstr(vm, args[0])?;
            parse_float(vm, &s).map(JValue::Float)
        };
        family numeric_accessors (f32);
        instance "equals" "(Ljava/lang/Object;)Z" => typed!(|x: f32, y: f32| x.to_bits() == y.to_bits());
        instance "hashCode" "()I" => typed!(|x: f32| x.to_bits() as i32);
        static "hashCode" "(F)I" => typed!(|x: f32| x.to_bits() as i32);
        instance "toString" "()Ljava/lang/String;" => typed!(|x: f32| fmt_f32(x));
        static "toString" "(F)Ljava/lang/String;" => typed!(|x: f32| fmt_f32(x));
        instance "compareTo" ["(Ljava/lang/Float;)I", "(Ljava/lang/Object;)I"] => float_compare;
        static "compare" "(FF)I" => float_compare;
        static "isNaN" "(F)Z" => typed!(|x: f32| x.is_nan());
        static "isInfinite" "(F)Z" => typed!(|x: f32| x.is_infinite());
        static "floatToIntBits" "(F)I" => typed!(|x: f32| x.to_bits() as i32);
        static "floatToRawIntBits" "(F)I" => typed!(|x: f32| x.to_bits() as i32);
        static "intBitsToFloat" "(I)F" => typed!(|bits: i32| f32::from_bits(bits as u32));
};
