//! Kotlin Pair/Triple/Tuples registrations.
use crate::vm::native::*;

pub(super) fn tupled_to(vm: &mut Vm, args: &[JValue]) -> R {
    alloc(vm, "Lkotlin/Pair;", Native::Pair(args[0], args[1]))
}

pub(super) fn pair_get_first(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Pair(a, _));
    Ok(*a)
}

pub(super) fn pair_get_second(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Pair(_, b));
    Ok(*b)
}

pub(super) fn pair_init(vm: &mut Vm, args: &[JValue]) -> R {
    let this = args[0].as_obj();
    vm.arena.objects[this as usize].native = Some(Native::Pair(args[1], args[2]));
    Ok(JValue::Null)
}

pub(super) fn tripled_to(vm: &mut Vm, args: &[JValue]) -> R {
    alloc(
        vm,
        "Lkotlin/Triple;",
        Native::Triple(args[0], args[1], args[2]),
    )
}

fn triple_get(vm: &mut Vm, args: &[JValue], which: u8) -> R {
    match payload(vm, args[0]) {
        Some(Native::Triple(a, b, c)) => Ok(match which {
            0 => *a,
            1 => *b,
            _ => *c,
        }),
        _ => Err(npe(vm)),
    }
}

pub(super) fn triple_get_first(vm: &mut Vm, args: &[JValue]) -> R {
    triple_get(vm, args, 0)
}
pub(super) fn triple_get_second(vm: &mut Vm, args: &[JValue]) -> R {
    triple_get(vm, args, 1)
}
pub(super) fn triple_get_third(vm: &mut Vm, args: &[JValue]) -> R {
    triple_get(vm, args, 2)
}
pub(super) fn triple_init(vm: &mut Vm, args: &[JValue]) -> R {
    vm.arena.objects[args[0].as_obj() as usize].native =
        Some(Native::Triple(args[1], args[2], args[3]));
    Ok(JValue::Null)
}
pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Lkotlin/Pair;"]
        instance "getFirst" "()Ljava/lang/Object;" => pair_get_first;
        instance "getSecond" "()Ljava/lang/Object;" => pair_get_second;
        instance "component1" "()Ljava/lang/Object;" => pair_get_first;
        instance "component2" "()Ljava/lang/Object;" => pair_get_second;
        instance "<init>" "(Ljava/lang/Object;Ljava/lang/Object;)V" => pair_init;
    ["Lkotlin/TuplesKt;"]
        static "to" "(Ljava/lang/Object;Ljava/lang/Object;)Lkotlin/Pair;" => tupled_to;
        static "to" "(Ljava/lang/Object;Ljava/lang/Object;Ljava/lang/Object;)Lkotlin/Triple;" => tripled_to;
    ["Lkotlin/Triple;"]
        instance "getFirst" "()Ljava/lang/Object;" => triple_get_first;
        instance "getSecond" "()Ljava/lang/Object;" => triple_get_second;
        instance "getThird" "()Ljava/lang/Object;" => triple_get_third;
        instance "component1" "()Ljava/lang/Object;" => triple_get_first;
        instance "component2" "()Ljava/lang/Object;" => triple_get_second;
        instance "component3" "()Ljava/lang/Object;" => triple_get_third;
        instance "<init>" "(Ljava/lang/Object;Ljava/lang/Object;Ljava/lang/Object;)V" => triple_init;
};
