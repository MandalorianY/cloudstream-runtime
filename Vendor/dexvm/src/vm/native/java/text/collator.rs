//! Minimal java.text.Collator comparator bridge.

use crate::vm::native::*;

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/text/Collator;"]
        static "getInstance" ["(Ljava/util/Locale;)Ljava/text/Collator;", "()Ljava/text/Collator;"] =>
            |vm, _| opaque_object(vm, "Ljava/text/Collator;");
        instance "compare" ["(Ljava/lang/String;Ljava/lang/String;)I", "(Ljava/lang/Object;Ljava/lang/Object;)I"] => |vm, args| {
            let left = charseq_of(vm, args[1])?;
            let right = charseq_of(vm, args[2])?;
            Ok(JValue::Int(left.cmp(&right) as i32))
        };
};
