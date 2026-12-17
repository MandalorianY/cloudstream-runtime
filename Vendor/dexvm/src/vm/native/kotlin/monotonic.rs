//! Kotlin monotonic time marks use the VM-owned steady clock.
use crate::vm::native::*;

pub(crate) fn singleton(vm: &mut Vm) -> JValue {
    opaque_object(vm, "Lkotlin/time/TimeSource$Monotonic;").expect("monotonic singleton")
}

fn reading(vm: &Vm) -> i64 {
    vm.monotonic_origin
        .elapsed()
        .as_nanos()
        .min(i64::MAX as u128) as i64
}

fn boxed_mark_now(vm: &mut Vm, _args: &[JValue]) -> R {
    alloc(
        vm,
        "Lkotlin/time/TimeSource$Monotonic$ValueTimeMark;",
        Native::MonotonicTimeMark(reading(vm)),
    )
}

fn elapsed(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(JValue::Long(
        super::time::encode_ns(i128::from(reading(vm)) - i128::from(long_of(vm, args[0]))),
    ))
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Lkotlin/time/TimeSource$Monotonic$ValueTimeMark;"]
        static "box-impl" "(J)Lkotlin/time/TimeSource$Monotonic$ValueTimeMark;" => |vm, args| {
            let value = long_of(vm, args[0]);
            alloc(vm, "Lkotlin/time/TimeSource$Monotonic$ValueTimeMark;", Native::MonotonicTimeMark(value))
        };
    ["Lkotlin/time/TimeSource$Monotonic;"]
        instance "markNow-z9LOYto" "()J" => |vm, _| Ok(JValue::Long(reading(vm)));
        instance "markNow" ["()Lkotlin/time/TimeMark;", "()Lkotlin/time/ComparableTimeMark;"] => boxed_mark_now;
    ["Lkotlin/time/TimeSource$Monotonic$ValueTimeMark;"]
        static "elapsedNow-UwyO8pc" "(J)J" => elapsed;
        instance "elapsedNow-UwyO8pc" "()J" => |vm, args| {
            require_payload!(vm, args[0] => Native::MonotonicTimeMark(mark));
            Ok(JValue::Long(super::time::encode_ns(i128::from(reading(vm)) - i128::from(*mark))))
        };
};
