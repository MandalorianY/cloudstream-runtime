//! Kotlin JVM implementation helpers.
use crate::vm::native::*;

fn spread_add_all(vm: &mut Vm, args: &[JValue]) -> R {
    let extra = coll_elems(vm, args[1])?;
    require_payload!(mut vm, args[0] => Native::List(values));
    values.extend(extra);
    Ok(JValue::Null)
}
fn spread_to_array(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::List(values));
    let values = values.clone();
    if let Some(Native::Array(ArrayData::Obj(dst))) = payload_mut(vm, args[1]) {
        for (slot, value) in dst.iter_mut().zip(values) {
            *slot = value;
        }
    }
    Ok(args[1])
}
fn collection_to_array_typed(vm: &mut Vm, args: &[JValue]) -> R {
    let items = coll_elems(vm, args[0])?;
    if let Some(Native::Array(ArrayData::Obj(slots))) = payload(vm, args[1]) {
        if slots.len() >= items.len() {
            let mut out = slots.clone();
            for (i, v) in items.iter().enumerate() {
                out[i] = *v;
            }
            if out.len() > items.len() {
                out[items.len()] = JValue::Null;
            }
            if let Some(Native::Array(ArrayData::Obj(d))) = payload_mut(vm, args[1]) {
                *d = out;
            }
            return Ok(args[1]);
        }
        let cls = vm.arena.objects[args[1].as_obj() as usize].class;
        return Ok(JValue::Obj(vm.arena.alloc(
            cls,
            Vec::new(),
            Some(Native::Array(ArrayData::Obj(items))),
        )));
    }
    Err(npe(vm))
}
pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Lkotlin/jvm/internal/SpreadBuilder;"]
        instance "<init>" "(I)V" => |vm, args| {
            vm.arena.objects[args[0].as_obj() as usize].native = Some(Native::List(Vec::new()));
            Ok(JValue::Null)
        };
        instance "add" "(Ljava/lang/Object;)V" => |vm, args| {
            require_payload!(mut vm, args[0] => Native::List(values));
            values.push(args[1]);
            Ok(JValue::Null)
        };
        instance "addSpread" "(Ljava/lang/Object;)V" => spread_add_all;
        instance "size" "()I" => getter!(List(values) => JValue::Int(values.len() as i32));
        instance "toArray" "([Ljava/lang/Object;)[Ljava/lang/Object;" => spread_to_array;
    ["Lkotlin/coroutines/jvm/internal/SuspendLambda;"] instance "<init>" "(ILkotlin/coroutines/Continuation;)V" => return_void;
    ["Lkotlin/coroutines/jvm/internal/ContinuationImpl;"] instance "<init>" "(Lkotlin/coroutines/Continuation;)V" => return_void;
    ["Lkotlin/coroutines/jvm/internal/SpillingKt;"] static "nullOutSpilledVariable" "(Ljava/lang/Object;)Ljava/lang/Object;" => return_first;
    ["Lkotlin/jvm/internal/CollectionToArray;"]
        static "toArray" "(Ljava/util/Collection;)[Ljava/lang/Object;" => |vm, args| {
            let items = coll_elems(vm, args[0])?;
            object_array(vm, "Ljava/lang/Object;", items)
        };
        static "toArray" "(Ljava/util/Collection;[Ljava/lang/Object;)[Ljava/lang/Object;" => collection_to_array_typed;
    ["Lkotlin/coroutines/jvm/internal/RestrictedSuspendLambda;"] instance "<init>" "(ILkotlin/coroutines/Continuation;)V" => return_void;
    ["Lkotlin/jvm/internal/Intrinsics;"]
        static "compare" "(II)I" => typed!(|a:i32,b:i32| a.cmp(&b) as i32);
        static "compare" "(JJ)I" => |vm,a| Ok(JValue::Int(long_of(vm,a[0]).cmp(&long_of(vm,a[1])) as i32));
    ["Lkotlin/jdk7/AutoCloseableKt;"] static "closeFinally" "(Ljava/lang/AutoCloseable;Ljava/lang/Throwable;)V" => super::io::close_finally;
};

#[test]
fn compatibility_compare_signed_longs_without_subtraction() {
    with_vm(|vm| {
        for (a, b, expect) in [
            (i64::MIN, i64::MAX, -1),
            (i64::MAX, 0, 1),
            (1 << 56, 1 << 56, 0),
            (1 << 40, 2, 1),
        ] {
            assert_eq!(
                vm.invoke_static(
                    "Lkotlin/jvm/internal/Intrinsics;",
                    "compare",
                    "(JJ)I",
                    vec![JValue::Long(a), JValue::Long(b)]
                )
                .unwrap(),
                JValue::Int(expect)
            );
        }
    });
}
