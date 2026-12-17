//! java.lang.Byte host shims.

use crate::vm::native::*;

/// Native methods for Ljava/lang/Byte;
pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/lang/Byte;"]
        static "valueOf" "(B)Ljava/lang/Byte;" => typed!(|n: i32| Boxed(n as i8));
        static "parseByte" ["(Ljava/lang/String;)B", "(Ljava/lang/String;I)B"] => super::number::parse_narrow::<i8>;
        static "toString" "(B)Ljava/lang/String;" => typed!(|n: i32| n.to_string());
        instance "intValue" "()I" => typed!(|n: i32| n);
        instance "shortValue" "()S" => typed!(|n: i32| i32::from(n as i16));
        instance "byteValue" "()B" => typed!(|n: i32| i32::from(n as i8));
        instance "equals" "(Ljava/lang/Object;)Z" => typed!(|a: i32, b: i32| a == b);
        instance "hashCode" "()I" => typed!(|n: i32| n);
        instance "toString" "()Ljava/lang/String;" => typed!(|n: i32| n.to_string());
        instance "compareTo" ["(Ljava/lang/Byte;)I", "(Ljava/lang/Object;)I"] => typed!(|a: i32, b: i32| a.cmp(&b) as i32);
};
