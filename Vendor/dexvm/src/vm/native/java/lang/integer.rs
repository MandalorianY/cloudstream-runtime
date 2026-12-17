//! java.lang.Integer host shims.

use crate::vm::native::*;

pub(crate) fn integer_parse_int(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    let radix = if args.len() > 1 {
        int_of(vm, args[1]) as u32
    } else {
        10
    };
    parse_int_radix(vm, &s, radix).map(JValue::Int)
}

pub(crate) fn integer_highest_one_bit(vm: &mut Vm, args: &[JValue]) -> R {
    let v = int_of(vm, args[0]);
    if v == 0 {
        Ok(JValue::Int(0))
    } else {
        Ok(JValue::Int(1i32 << (31 - v.leading_zeros())))
    }
}

/// Native methods for Ljava/lang/Integer;
pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/lang/Integer;"]
        static "numberOfLeadingZeros" "(I)I" => typed!(|x: i32| x.leading_zeros() as i32);
        static "hashCode" "(I)I" => typed!(|x: i32| x);
        static "valueOf" "(I)Ljava/lang/Integer;" => typed!(|x: i32| Boxed(x));
        static "valueOf" "(Ljava/lang/String;)Ljava/lang/Integer;" => |vm, args| {
            let s = jstr(vm, args[0])?;
            let n = parse_int_radix(vm, &s, 10)?;
            box_value(vm, n)
        };
        static "parseInt" ["(Ljava/lang/String;)I", "(Ljava/lang/String;I)I"] => integer_parse_int;
        static "toString" "(I)Ljava/lang/String;" => typed!(|x: i32| int_to_string(x, 10));
        static "toString" "(II)Ljava/lang/String;" => typed!(|x: i32, radix: i32| int_to_string(x, radix as u32));
        static "toHexString" "(I)Ljava/lang/String;" => typed!(|x: i32| format!("{:x}", x as u32));
        static "toBinaryString" "(I)Ljava/lang/String;" => typed!(|x: i32| format!("{:b}", x as u32));
        static "toOctalString" "(I)Ljava/lang/String;" => typed!(|x: i32| format!("{:o}", x as u32));
        static "compare" "(II)I" => typed!(|x: i32, y: i32| x.cmp(&y) as i32);
        static "bitCount" "(I)I" => typed!(|x: i32| x.count_ones() as i32);
        static "highestOneBit" "(I)I" => integer_highest_one_bit;
        static "signum" "(I)I" => typed!(|x: i32| x.signum());
        family numeric_accessors (i32);
        instance "equals" "(Ljava/lang/Object;)Z" => typed!(|x: i32, y: i32| x == y);
        instance "hashCode" "()I" => typed!(|x: i32| x);
        instance "toString" "()Ljava/lang/String;" => typed!(|x: i32| x.to_string());
        instance "compareTo" ["(Ljava/lang/Integer;)I", "(Ljava/lang/Object;)I"] => typed!(|x: i32, y: i32| x.cmp(&y) as i32);
        static "compareUnsigned" "(II)I" => typed!(|a: i32, b: i32| (a as u32).cmp(&(b as u32)) as i32);
        static "remainderUnsigned" "(II)I" => |vm, args| {
            let a = int_of(vm, args[0]) as u32;
            let b = int_of(vm, args[1]) as u32;
            Ok(JValue::Int((a % b) as i32))
        };
        static "divideUnsigned" "(II)I" => |vm, args| {
            let a = int_of(vm, args[0]) as u32;
            let b = int_of(vm, args[1]) as u32;
            Ok(JValue::Int((a / b) as i32))
        };
        static "rotateLeft" "(II)I" => typed!(|x: i32, distance: i32| x.rotate_left(distance as u32));
        static "rotateRight" "(II)I" => typed!(|x: i32, distance: i32| x.rotate_right(distance as u32));
        static "toUnsignedString" "(I)Ljava/lang/String;" => typed!(|x: i32| (x as u32).to_string());
        static "toUnsignedLong" "(I)J" => typed!(|x: i32| i64::from(x as u32));
};
