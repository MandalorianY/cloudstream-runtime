//! java.util.concurrent.atomic.AtomicBoolean and AtomicInteger host shims
//! (mutable host state; memory ordering is irrelevant in the interpreter).

use crate::vm::native::*;

pub(crate) fn atomic_ref_init(vm: &mut Vm, args: &[JValue]) -> R {
    let v = args.get(1).copied().unwrap_or(JValue::Null);
    require_payload!(mut vm, args[0] => Native::Lazy(slot));
    *slot = v;
    Ok(JValue::Null)
}
pub(crate) fn atomic_ref_get(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Lazy(v));
    Ok(*v)
}
pub(crate) fn atomic_ref_compare_and_set(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::Lazy(value));
    if *value != args[1] {
        return Ok(JValue::Int(0));
    }
    *value = args[2];
    Ok(JValue::Int(1))
}

pub(crate) fn atomic_ref_array_init(vm: &mut Vm, args: &[JValue]) -> R {
    let n = int_of(vm, args[1]).max(0) as usize;
    let JValue::Obj(id) = args[0] else {
        return Err(npe(vm));
    };
    vm.arena.objects[id as usize].native =
        Some(Native::Array(ArrayData::Obj(vec![JValue::Null; n])));
    Ok(JValue::Null)
}
pub(crate) fn atomic_ref_array_get(vm: &mut Vm, args: &[JValue]) -> R {
    let i = int_of(vm, args[1]);
    require_payload!(vm, args[0] => Native::Array(ArrayData::Obj(v)));
    match v.get(i as usize) {
        Some(&x) => Ok(x),
        None => Err(ioobe(vm, i)),
    }
}
pub(crate) fn atomic_ref_array_set(vm: &mut Vm, args: &[JValue]) -> R {
    let i = int_of(vm, args[1]).max(0) as usize;
    let value = args[2];
    require_payload!(mut vm, args[0] => Native::Array(ArrayData::Obj(v)));
    if i >= v.len() {
        return Err(ioobe(vm, i as i32));
    }
    v[i] = value;
    Ok(JValue::Null)
}
pub(crate) fn atomic_ref_array_get_and_set(vm: &mut Vm, args: &[JValue]) -> R {
    let i = int_of(vm, args[1]).max(0) as usize;
    let value = args[2];
    require_payload!(mut vm, args[0] => Native::Array(ArrayData::Obj(v)));
    if i >= v.len() {
        return Err(ioobe(vm, i as i32));
    }
    let old = v[i];
    v[i] = value;
    Ok(old)
}
pub(crate) fn atomic_ref_array_cas(vm: &mut Vm, args: &[JValue]) -> R {
    let i = int_of(vm, args[1]).max(0) as usize;
    let expect = args[2];
    let update = args[3];
    require_payload!(mut vm, args[0] => Native::Array(ArrayData::Obj(v)));
    match v.get_mut(i) {
        Some(slot) if *slot == expect => {
            *slot = update;
            Ok(JValue::Int(1))
        }
        Some(_) => Ok(JValue::Int(0)),
        None => Err(ioobe(vm, i as i32)),
    }
}

pub(crate) fn atomic_bool_init(vm: &mut Vm, args: &[JValue]) -> R {
    let v = if args.len() > 1 && args[1].as_int() != 0 {
        JValue::Int(1)
    } else {
        JValue::Int(0)
    };
    require_payload!(mut vm, args[0] => Native::AtomicBool(slot));
    *slot = v.as_int() != 0;
    Ok(JValue::Null)
}

pub(crate) fn atomic_bool_cas(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::AtomicBool(slot));
    let exp = args[1].as_int() != 0;
    let upd = args[2].as_int() != 0;
    if *slot == exp {
        *slot = upd;
        return Ok(JValue::Int(1));
    }
    Ok(JValue::Int(0))
}

pub(crate) fn atomic_int_init(vm: &mut Vm, args: &[JValue]) -> R {
    let v = if args.len() > 1 { args[1].as_int() } else { 0 };
    require_payload!(mut vm, args[0] => Native::AtomicInt(slot));
    *slot = v;
    Ok(JValue::Null)
}

fn atomic_add(vm: &mut Vm, receiver: JValue, delta: i32, return_old: bool) -> R {
    require_payload!(mut vm, receiver => Native::AtomicInt(slot));
    let old = *slot;
    *slot = old.wrapping_add(delta);
    Ok(JValue::Int(if return_old { old } else { *slot }))
}

pub(crate) fn atomic_int_cas(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::AtomicInt(slot));
    let exp = args[1].as_int();
    let upd = args[2].as_int();
    if *slot == exp {
        *slot = upd;
        return Ok(JValue::Int(1));
    }
    Ok(JValue::Int(0))
}

fn atomic_long_init(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::AtomicLong(slot));
    *slot = args.get(1).map_or(0, |value| value.as_long());
    Ok(JValue::Null)
}

fn atomic_long_compare_and_set(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::AtomicLong(value));
    if *value != args[1].as_long() {
        return Ok(JValue::Int(0));
    }
    *value = args[2].as_long();
    Ok(JValue::Int(1))
}

fn atomic_long_add_and_get(vm: &mut Vm, args: &[JValue]) -> R {
    let delta = args.get(1).map_or(1, |value| value.as_long());
    require_payload!(mut vm, args[0] => Native::AtomicLong(slot));
    *slot = slot.wrapping_add(delta);
    Ok(JValue::Long(*slot))
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/util/concurrent/atomic/AtomicLong;"]
        instance "<init>" ["()V", "(J)V"] => atomic_long_init;
        instance "incrementAndGet" "()J" => atomic_long_add_and_get;
        instance "get" "()J" => getter!(AtomicLong(value) => JValue::Long(*value));
        instance "compareAndSet" "(JJ)Z" => atomic_long_compare_and_set;
        instance "set" "(J)V" => atomic_long_init;
        instance "getAndSet" "(J)J" => |vm, args| {
            require_payload!(mut vm, args[0] => Native::AtomicLong(value));
            Ok(JValue::Long(std::mem::replace(value, args[1].as_long())))
        };
        instance "addAndGet" "(J)J" => atomic_long_add_and_get;
    ["Ljava/util/concurrent/atomic/AtomicReference;"]
        instance "compareAndSet" "(Ljava/lang/Object;Ljava/lang/Object;)Z" => atomic_ref_compare_and_set;
        instance "<init>" ["(Ljava/lang/Object;)V", "()V"] => atomic_ref_init;
        instance "get" "()Ljava/lang/Object;" => atomic_ref_get;
        instance "getAndSet" "(Ljava/lang/Object;)Ljava/lang/Object;" => |vm, args| {
            require_payload!(mut vm, args[0] => Native::Lazy(slot));
            Ok(std::mem::replace(slot, args[1]))
        };
        instance "set" "(Ljava/lang/Object;)V" => |vm, args| {
            require_payload!(mut vm, args[0] => Native::Lazy(slot));
            *slot = args[1];
            Ok(JValue::Null)
        };
    ["Ljava/util/concurrent/atomic/AtomicReferenceArray;"]
        instance "<init>" "(I)V" => atomic_ref_array_init;
        instance "get" "(I)Ljava/lang/Object;" => atomic_ref_array_get;
        instance "set" "(ILjava/lang/Object;)V" => atomic_ref_array_set;
        instance "getAndSet" "(ILjava/lang/Object;)Ljava/lang/Object;" => atomic_ref_array_get_and_set;
        instance "compareAndSet" "(ILjava/lang/Object;Ljava/lang/Object;)Z" => atomic_ref_array_cas;
    ["Ljava/util/concurrent/atomic/AtomicBoolean;"]
        instance "<init>" "(Z)V" => atomic_bool_init;
        instance "<init>" "()V" => |vm, args| {
            require_payload!(mut vm, args[0] => Native::AtomicBool(slot));
            *slot = false;
            Ok(JValue::Null)
        };
        instance "get" "()Z" => getter!(AtomicBool(v) => JValue::Int(u8::from(*v) as i32));
        instance "set" "(Z)V" => |vm, args| {
            require_payload!(mut vm, args[0] => Native::AtomicBool(slot));
            *slot = args[1].as_int() != 0;
            Ok(JValue::Null)
        };
        instance "compareAndSet" "(ZZ)Z" => atomic_bool_cas;
        instance "toString" "()Ljava/lang/String;" => |vm, args| {
            require_payload!(vm, args[0] => Native::AtomicBool(v));
            Ok(new_str(vm, if *v { "true" } else { "false" }))
        };
    ["Ljava/util/concurrent/atomic/AtomicInteger;"]
        instance "<init>" ["(I)V", "()V"] => atomic_int_init;
        instance "get" "()I" => getter!(AtomicInt(v) => JValue::Int(*v));
        instance "set" "(I)V" => |vm, args| {
            require_payload!(mut vm, args[0] => Native::AtomicInt(slot));
            *slot = args[1].as_int();
            Ok(JValue::Null)
        };
        instance "addAndGet" "(I)I" => |vm, args| atomic_add(vm, args[0], args[1].as_int(), false);
        instance "getAndAdd" "(I)I" => |vm, args| atomic_add(vm, args[0], args[1].as_int(), true);
        instance "incrementAndGet" "()I" => |vm, args| atomic_add(vm, args[0], 1, false);
        instance "decrementAndGet" "()I" => |vm, args| atomic_add(vm, args[0], -1, false);
        instance "getAndIncrement" "()I" => |vm, args| atomic_add(vm, args[0], 1, true);
        instance "compareAndSet" "(II)Z" => atomic_int_cas;
        instance "toString" "()Ljava/lang/String;" => |vm, args| {
            require_payload!(vm, args[0] => Native::AtomicInt(v));
            Ok(new_str(vm, &v.to_string()))
        };
};

#[cfg(test)]
mod playback_tests {
    use super::*;

    #[test]
    fn integer_updates_wrap_and_return_the_requested_side() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let receiver = alloc(
            &mut vm,
            "Ljava/util/concurrent/atomic/AtomicInteger;",
            Native::AtomicInt(i32::MAX),
        )
        .unwrap();
        for (name, value) in [
            ("getAndIncrement", i32::MAX),
            ("get", i32::MIN),
            ("decrementAndGet", i32::MAX),
        ] {
            assert_eq!(
                inv_virt(&mut vm, receiver, name, "()I", &[]).unwrap(),
                JValue::Int(value)
            );
        }
    }

    #[test]
    fn long_compare_and_set_preserves_full_width_and_rejects_stale_values() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let original = JValue::Long(1 << 40);
        let next = JValue::Long(i64::MAX);
        let atomic = alloc(
            &mut vm,
            "Ljava/util/concurrent/atomic/AtomicLong;",
            Native::AtomicLong(original.as_long()),
        )
        .unwrap();
        assert_eq!(
            inv_virt(
                &mut vm,
                atomic,
                "compareAndSet",
                "(JJ)Z",
                &[JValue::Long(0), next]
            )
            .unwrap(),
            JValue::Int(0)
        );
        assert_eq!(
            inv_virt(&mut vm, atomic, "get", "()J", &[]).unwrap(),
            original
        );
        assert_eq!(
            inv_virt(&mut vm, atomic, "compareAndSet", "(JJ)Z", &[original, next]).unwrap(),
            JValue::Int(1)
        );
        assert_eq!(inv_virt(&mut vm, atomic, "get", "()J", &[]).unwrap(), next);
        assert_eq!(
            inv_virt(&mut vm, atomic, "getAndSet", "(J)J", &[original]).unwrap(),
            next
        );
        assert_eq!(
            inv_virt(&mut vm, atomic, "get", "()J", &[]).unwrap(),
            original
        );
    }

    #[test]
    fn reference_compare_and_set_uses_identity_and_preserves_failed_updates() {
        let bytes = crate::test_fixture();
        let mut context =
            crate::Context::new_with(&bytes, crate::SandboxOptions::allow_all()).unwrap();
        let vm = context.vm();
        // String literals are interned; allocate distinct objects to exercise reference identity.
        let first = alloc(
            vm,
            "Ljava/lang/String;",
            Native::Str("same text".to_string()),
        )
        .unwrap();
        let equal_text = alloc(
            vm,
            "Ljava/lang/String;",
            Native::Str("same text".to_string()),
        )
        .unwrap();
        let replacement = new_str(vm, "replacement");
        let reference = alloc(
            vm,
            "Ljava/util/concurrent/atomic/AtomicReference;",
            Native::Lazy(first),
        )
        .unwrap();
        assert_eq!(
            atomic_ref_compare_and_set(vm, &[reference, equal_text, replacement]).unwrap(),
            JValue::Int(0)
        );
        assert_eq!(atomic_ref_get(vm, &[reference]).unwrap(), first);
        assert_eq!(
            atomic_ref_compare_and_set(vm, &[reference, first, JValue::Null]).unwrap(),
            JValue::Int(1)
        );
        assert_eq!(atomic_ref_get(vm, &[reference]).unwrap(), JValue::Null);
        assert_eq!(
            atomic_ref_compare_and_set(vm, &[reference, JValue::Null, replacement]).unwrap(),
            JValue::Int(1)
        );
        assert_eq!(atomic_ref_get(vm, &[reference]).unwrap(), replacement);
    }
}

#[test]
fn shared_api_get_and_set_preserves_identity_and_null() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let a = vm.alloc_string("first");
    let r = alloc(
        &mut vm,
        "Ljava/util/concurrent/atomic/AtomicReference;",
        Native::Lazy(a),
    )
    .unwrap();
    for (value, previous) in [(JValue::Null, a), (a, JValue::Null)] {
        assert_eq!(
            inv_virt(
                &mut vm,
                r,
                "getAndSet",
                "(Ljava/lang/Object;)Ljava/lang/Object;",
                &[value]
            )
            .unwrap(),
            previous
        );
        assert_eq!(atomic_ref_get(&mut vm, &[r]).unwrap(), value);
    }
}
