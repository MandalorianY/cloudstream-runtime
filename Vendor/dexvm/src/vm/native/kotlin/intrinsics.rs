//! Kotlin JVM intrinsic helpers.
use crate::vm::native::*;

fn check_not_null_parameter(vm: &mut Vm, args: &[JValue]) -> R {
    if args[0].is_null_ref() {
        let name = args
            .get(1)
            .and_then(|value| jstr(vm, *value).ok())
            .unwrap_or_else(|| "parameter".into());
        return Err(NatErr::Throw(vm.throwable_of(
            "Ljava/lang/NullPointerException;",
            format!("{name} must not be null"),
        )));
    }
    Ok(JValue::Null)
}
fn check_expression_value_is_not_null(vm: &mut Vm, args: &[JValue]) -> R {
    if args[0].is_null_ref() {
        let expression = jstr(vm, args[1])?;
        return Err(NatErr::Throw(
            vm.err_ise(format!("{expression} must not be null")),
        ));
    }
    Ok(JValue::Null)
}
pub(super) fn throw_uninitialized(vm: &mut Vm, args: &[JValue]) -> R {
    let name = jstr(vm, args[0]).unwrap_or_else(|_| "property".into());
    Err(NatErr::Throw(vm.throwable_of(
        "Lkotlin/UninitializedPropertyAccessException;",
        format!("lateinit property {name} has not been initialized"),
    )))
}
fn double_equal(vm: &mut Vm, args: &[JValue]) -> R {
    let equal = if args[0].is_null_ref() || args[1].is_null_ref() {
        args[0].is_null_ref() && args[1].is_null_ref()
    } else {
        double_of(vm, args[0]) == double_of(vm, args[1])
    };
    Ok(JValue::Int(i32::from(equal)))
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Lkotlin/jvm/internal/Intrinsics;"]
        static "areEqual" ["(Ljava/lang/Double;D)Z", "(Ljava/lang/Double;Ljava/lang/Double;)Z"] => double_equal;
        static "checkExpressionValueIsNotNull" "(Ljava/lang/Object;Ljava/lang/String;)V" => check_expression_value_is_not_null;
        static "checkNotNullExpressionValue" "(Ljava/lang/Object;Ljava/lang/String;)V" => check_not_null_parameter;
        static "checkNotNull" ["(Ljava/lang/Object;)V", "(Ljava/lang/Object;Ljava/lang/String;)V"] => check_not_null_parameter;
        static "areEqual" "(Ljava/lang/Object;Ljava/lang/Object;)Z" => |vm, args| Ok(JValue::Int(i32::from(java_equals(vm, args[0], args[1])?)));
        static "checkNotNullParameter" "(Ljava/lang/Object;Ljava/lang/String;)V" => check_not_null_parameter;
        static "throwUninitializedPropertyAccessException" "(Ljava/lang/String;)V" => throw_uninitialized;
};
