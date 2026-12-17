//! Kotlin Result inline-class helpers.
use crate::vm::native::*;

fn is_failure_impl(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(JValue::Int(i32::from(matches!(
        payload(vm, args[0]),
        Some(Native::ResultFailure(_))
    ))))
}
fn create_failure(vm: &mut Vm, args: &[JValue]) -> R {
    alloc(
        vm,
        "Lkotlin/Result$Failure;",
        Native::ResultFailure(args[0]),
    )
}
fn exception_or_null(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::ResultFailure(error)) => Ok(*error),
        _ => Ok(JValue::Null),
    }
}
fn throw_on_failure(vm: &mut Vm, args: &[JValue]) -> R {
    if let Some(Native::ResultFailure(value)) = payload(vm, args[0]) {
        return Err(NatErr::Throw(value.as_obj()));
    }
    Ok(JValue::Null)
}
fn is_success_impl(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(JValue::Int(i32::from(!matches!(
        payload(vm, args[0]),
        Some(Native::ResultFailure(_))
    ))))
}
fn box_result(vm: &mut Vm, args: &[JValue]) -> R {
    alloc(vm, "Lkotlin/Result;", Native::BoxedResult(args[0]))
}
pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Lkotlin/Result;"]
        static "constructor-impl" "(Ljava/lang/Object;)Ljava/lang/Object;" => return_first;
        static "isFailure-impl" "(Ljava/lang/Object;)Z" => is_failure_impl;
    ["Lkotlin/ResultKt;"] static "createFailure" "(Ljava/lang/Throwable;)Ljava/lang/Object;" => create_failure;
    ["Lkotlin/Result;"] static "exceptionOrNull-impl" "(Ljava/lang/Object;)Ljava/lang/Throwable;" => exception_or_null;
    ["Lkotlin/ResultKt;"] static "throwOnFailure" "(Ljava/lang/Object;)V" => throw_on_failure;
    ["Lkotlin/Result;"]
        static "isSuccess-impl" "(Ljava/lang/Object;)Z" => is_success_impl;
        static "box-impl" "(Ljava/lang/Object;)Lkotlin/Result;" => box_result;
        instance "unbox-impl" "()Ljava/lang/Object;" => getter!(BoxedResult(value) => *value);
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn result_box_round_trips_null_values_and_failures_through_virtual_dispatch() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let error = JValue::Obj(vm.throwable_of("Ljava/io/IOException;", "fixture"));
        let failure = create_failure(&mut vm, &[error]).unwrap();
        for value in [JValue::Null, vm.alloc_string("ok"), failure] {
            let boxed = box_result(&mut vm, &[value]).unwrap();
            assert_eq!(
                vm.invoke_virtual_args(boxed, "unbox-impl", "()Ljava/lang/Object;", vec![])
                    .unwrap(),
                value
            );
        }
    }
}
