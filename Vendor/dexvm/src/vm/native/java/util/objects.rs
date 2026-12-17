//! java.util.Objects host shims.

use crate::vm::native::*;

// java.util.Objects (all static)
// ---------------------------------------------------------------------------

pub(crate) fn objects_equals(vm: &mut Vm, args: &[JValue]) -> R {
    java_equals(vm, args[0], args[1]).map(|b| JValue::Int(i32::from(b)))
}

pub(crate) fn objects_hash(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Array(ArrayData::Obj(items)));
    let items = items.clone();
    let mut h: i32 = 1;
    for v in items {
        h = h.wrapping_mul(31).wrapping_add(java_hash(vm, v));
    }
    Ok(JValue::Int(h))
}

pub(crate) fn objects_require_non_null(vm: &mut Vm, args: &[JValue]) -> R {
    if args[0].is_null() {
        let msg = if args.len() > 1 && !args[1].is_null() {
            jstr(vm, args[1])?
        } else {
            "null".to_string()
        };
        Err(guest_exception(vm, "Ljava/lang/NullPointerException;", msg))
    } else {
        Ok(args[0])
    }
}

pub(crate) fn objects_require_non_null_else(_vm: &mut Vm, args: &[JValue]) -> R {
    if args[0].is_null() {
        Ok(args[1])
    } else {
        Ok(args[0])
    }
}

pub(crate) fn objects_to_string_def(vm: &mut Vm, args: &[JValue]) -> R {
    if args[0].is_null() {
        let s = jstr(vm, args[1])?;
        Ok(new_str(vm, &s))
    } else {
        let s = to_string_of(vm, args[0])?;
        Ok(new_str(vm, &s))
    }
}

// ---------------------------------------------------------------------------

/// Native methods for Ljava/util/Objects;
pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/util/Objects;"]
        static "equals" "(Ljava/lang/Object;Ljava/lang/Object;)Z" => objects_equals;
        static "hashCode" "(Ljava/lang/Object;)I" => |vm, args| Ok(JValue::Int(java_hash(vm, args[0])));
        static "hash" "([Ljava/lang/Object;)I" => objects_hash;
        static "requireNonNull" "(Ljava/lang/Object;)Ljava/lang/Object;" => objects_require_non_null;
        static "requireNonNull" "(Ljava/lang/Object;Ljava/lang/String;)Ljava/lang/Object;" => objects_require_non_null;
        static "requireNonNullElse" "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;" => objects_require_non_null_else;
        static "toString" "(Ljava/lang/Object;)Ljava/lang/String;" => |vm, args| {
            let s = to_string_of(vm, args[0])?;
            Ok(new_str(vm, &s))
        };
        static "toString" "(Ljava/lang/Object;Ljava/lang/String;)Ljava/lang/String;" => objects_to_string_def;
        static "isNull" "(Ljava/lang/Object;)Z" => |_, args| Ok(JValue::Int(i32::from(args[0].is_null())));
        static "nonNull" "(Ljava/lang/Object;)Z" => |_, args| Ok(JValue::Int(i32::from(!args[0].is_null())));
};
