use crate::vm::native::*;

pub fn lazy_bool_true(vm: &mut Vm) -> JValue {
    let Ok(class) = vm.ensure_class_by_desc("Ljava/lang/Boolean;") else {
        return JValue::Null;
    };
    JValue::Obj(
        vm.arena
            .alloc(class, Vec::new(), Some(Native::BoolBox(true))),
    )
}
pub fn lazy_bool_false(vm: &mut Vm) -> JValue {
    let Ok(class) = vm.ensure_class_by_desc("Ljava/lang/Boolean;") else {
        return JValue::Null;
    };
    JValue::Obj(
        vm.arena
            .alloc(class, Vec::new(), Some(Native::BoolBox(false))),
    )
}
// java.lang.Boolean host shims.

pub(crate) fn bool_equals(vm: &mut Vm, args: &[JValue]) -> R {
    let equal = match (payload(vm, args[0]), payload(vm, args[1])) {
        (Some(Native::BoolBox(left)), Some(Native::BoolBox(right))) => left == right,
        _ => false,
    };
    Ok(JValue::Int(i32::from(equal)))
}

/// Native methods for Ljava/lang/Boolean;
pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/lang/Boolean;"]
        static "valueOf" "(Z)Ljava/lang/Boolean;" => typed!(|b: bool| Boxed(b));
        instance "booleanValue" "()Z" => typed!(|b: bool| b);
        instance "equals" "(Ljava/lang/Object;)Z" => bool_equals;
        instance "hashCode" "()I" => typed!(|b: bool| if b { 1231 } else { 1237 });
        static "hashCode" "(Z)I" => typed!(|b: bool| if b { 1231 } else { 1237 });
        instance "toString" "()Ljava/lang/String;" => typed!(|b: bool| b.to_string());
        static "toString" "(Z)Ljava/lang/String;" => typed!(|b: bool| b.to_string());
        static "parseBoolean" "(Ljava/lang/String;)Z" => typed!(|s: str| s.eq_ignore_ascii_case("true"));
        instance "compareTo" ["(Ljava/lang/Boolean;)I", "(Ljava/lang/Object;)I"] => typed!(|a: bool, b: bool| a.cmp(&b) as i32);
};
