//! java.lang.Long host shims.

use crate::vm::native::*;

pub(crate) fn long_parse_long(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    let radix = if args.len() > 1 {
        int_of(vm, args[1]) as u32
    } else {
        10
    };
    parse_long_radix(vm, &s, radix).map(JValue::Long)
}

// ---------------------------------------------------------------------------

/// Native methods for Ljava/lang/Long;
pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/lang/Long;"]
        static "numberOfLeadingZeros" "(J)I" => typed!(|x: i64| x.leading_zeros() as i32);
        static "valueOf" "(J)Ljava/lang/Long;" => typed!(|x: i64| Boxed(x));
        static "valueOf" "(Ljava/lang/String;)Ljava/lang/Long;" => |vm, args| {
            let s = jstr(vm, args[0])?;
            let n = parse_long_radix(vm, &s, 10)?;
            box_value::<i64>(vm, n)
        };
        static "parseLong" ["(Ljava/lang/String;)J", "(Ljava/lang/String;I)J"] => long_parse_long;
        static "toString" "(J)Ljava/lang/String;" => typed!(|x: i64| long_to_string_help(x, 10));
        static "toString" "(JI)Ljava/lang/String;" => typed!(|x: i64, radix: i32| long_to_string_help(x, radix as u32));
        static "toHexString" "(J)Ljava/lang/String;" => typed!(|x: i64| format!("{:x}", x as u64));
        static "compare" "(JJ)I" => typed!(|x: i64, y: i64| x.cmp(&y) as i32);
        static "bitCount" "(J)I" => typed!(|x: i64| x.count_ones() as i32);
        static "signum" "(J)I" => typed!(|x: i64| x.signum());
        family numeric_accessors (i64);
        instance "equals" "(Ljava/lang/Object;)Z" => typed!(|x: i64, y: i64| x == y);
        instance "hashCode" "()I" => typed!(|x: i64| (x ^ (x >> 32)) as i32);
        static "hashCode" "(J)I" => typed!(|x: i64| (x ^ (x >> 32)) as i32);
        static "rotateLeft" "(JI)J" => typed!(|x: i64, distance: i32| x.rotate_left(distance as u32));
        static "rotateRight" "(JI)J" => typed!(|x: i64, distance: i32| x.rotate_right(distance as u32));
        instance "toString" "()Ljava/lang/String;" => typed!(|x: i64| x.to_string());
        instance "compareTo" ["(Ljava/lang/Long;)I", "(Ljava/lang/Object;)I"] => typed!(|x: i64, y: i64| x.cmp(&y) as i32);
};
