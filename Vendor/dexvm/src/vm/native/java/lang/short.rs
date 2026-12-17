//! java.lang.Short host shims.

use crate::vm::native::*;

/// Native methods for Ljava/lang/Short;
pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/lang/Short;"]
        static "valueOf" "(S)Ljava/lang/Short;" => typed!(|n: i32| Boxed(n as i16));
        static "parseShort" ["(Ljava/lang/String;)S", "(Ljava/lang/String;I)S"] => super::number::parse_narrow::<i16>;
        static "toString" "(S)Ljava/lang/String;" => typed!(|n: i32| n.to_string());
        instance "intValue" "()I" => typed!(|n: i32| n);
        instance "shortValue" "()S" => typed!(|n: i32| i32::from(n as i16));
        instance "byteValue" "()B" => typed!(|n: i32| i32::from(n as i8));
        instance "equals" "(Ljava/lang/Object;)Z" => typed!(|a: i32, b: i32| a == b);
        instance "hashCode" "()I" => typed!(|n: i32| n);
        static "hashCode" "(S)I" => typed!(|n: i32| n);
        instance "toString" "()Ljava/lang/String;" => typed!(|n: i32| n.to_string());
        instance "compareTo" ["(Ljava/lang/Short;)I", "(Ljava/lang/Object;)I"] => typed!(|a: i32, b: i32| a.cmp(&b) as i32);
};
