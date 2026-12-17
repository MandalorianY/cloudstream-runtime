//! Host BitSet operations needed by Jackson. Unimplemented operations fail closed.
use dexvm::vm::native::{NatErr, NativeEntry};
use dexvm::vm::object::Native;
use dexvm::vm::value::JValue;
use dexvm::vm::{error::JvmError, Vm};
fn failure(message: &str) -> NatErr {
    NatErr::Fatal(JvmError::Resolution(message.into()))
}
fn init(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let JValue::Obj(id) = args[0] else {
        return Err(failure("null BitSet"));
    };
    vm.arena.objects[id as usize].native = Some(Native::Set(vec![]));
    Ok(JValue::Null)
}
fn set(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let JValue::Obj(id) = args[0] else {
        return Err(failure("null BitSet"));
    };
    let index = args[1].as_int();
    if !(0..1_000_000).contains(&index) {
        return Err(failure("BitSet index outside runtime bounds"));
    }
    let Some(Native::Set(bits)) = &mut vm.arena.objects[id as usize].native else {
        return Err(failure("invalid BitSet"));
    };
    let value = JValue::Int(index);
    if !bits.contains(&value) {
        bits.push(value);
    }
    Ok(JValue::Null)
}
fn get(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let JValue::Obj(id) = args[0] else {
        return Err(failure("null BitSet"));
    };
    let index = args[1].as_int();
    if index < 0 {
        return Err(failure("negative BitSet index"));
    }
    let Some(Native::Set(bits)) = &vm.arena.objects[id as usize].native else {
        return Err(failure("invalid BitSet"));
    };
    Ok(JValue::Int(i32::from(bits.contains(&JValue::Int(index)))))
}
fn intersects(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let (JValue::Obj(a), JValue::Obj(b)) = (args[0], args[1]) else {
        return Err(failure("null BitSet"));
    };
    let (Some(Native::Set(left)), Some(Native::Set(right))) = (
        &vm.arena.objects[a as usize].native,
        &vm.arena.objects[b as usize].native,
    ) else {
        return Err(failure("invalid BitSet"));
    };
    Ok(JValue::Int(i32::from(
        left.iter().any(|bit| right.contains(bit)),
    )))
}
fn union(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let (JValue::Obj(a), JValue::Obj(b)) = (args[0], args[1]) else {
        return Err(NatErr::Throw(vm.err_npe()));
    };
    let (Some(Native::Set(left)), Some(Native::Set(right))) = (
        &vm.arena.objects[a as usize].native,
        &vm.arena.objects[b as usize].native,
    ) else {
        return Err(failure("invalid BitSet"));
    };
    if a != b && !right.is_empty() {
        let n = left.len() + right.len();
        vm.execution
            .check_allocation(n * std::mem::size_of::<JValue>())
            .map_err(NatErr::Fatal)?;
        let mut bits = Vec::with_capacity(n);
        bits.extend_from_slice(left);
        bits.extend_from_slice(right);
        bits.sort_unstable_by_key(|v| v.as_int());
        bits.dedup();
        vm.arena.objects[a as usize].native = Some(Native::Set(bits));
    }
    Ok(JValue::Null)
}
pub static TABLE: &[NativeEntry] = &[
    NativeEntry {
        class: "Ljava/util/BitSet;",
        name: "or",
        sig: "(Ljava/util/BitSet;)V",
        instance: true,
        f: union,
    },
    NativeEntry {
        class: "Ljava/util/BitSet;",
        name: "intersects",
        sig: "(Ljava/util/BitSet;)Z",
        instance: true,
        f: intersects,
    },
    NativeEntry {
        class: "Ljava/util/BitSet;",
        name: "<init>",
        sig: "()V",
        instance: true,
        f: init,
    },
    NativeEntry {
        class: "Ljava/util/BitSet;",
        name: "<init>",
        sig: "(I)V",
        instance: true,
        f: init,
    },
    NativeEntry {
        class: "Ljava/util/BitSet;",
        name: "set",
        sig: "(I)V",
        instance: true,
        f: set,
    },
    NativeEntry {
        class: "Ljava/util/BitSet;",
        name: "get",
        sig: "(I)Z",
        instance: true,
        f: get,
    },
];

#[test]
fn bitset_union_handles_self_and_preserves_input() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let a = vm
        .alloc_native("Ljava/util/HashSet;", Native::Set(vec![JValue::Int(3)]))
        .unwrap();
    let b = vm
        .alloc_native(
            "Ljava/util/HashSet;",
            Native::Set(vec![JValue::Int(1), JValue::Int(3)]),
        )
        .unwrap();
    union(&mut vm, &[a, b]).unwrap();
    union(&mut vm, &[a, a]).unwrap();
    set(&mut vm, &[a, JValue::Int(5)]).unwrap();
    assert_eq!(get(&mut vm, &[a, JValue::Int(1)]).unwrap(), JValue::Int(1));
    assert_eq!(get(&mut vm, &[b, JValue::Int(5)]).unwrap(), JValue::Int(0));
}
