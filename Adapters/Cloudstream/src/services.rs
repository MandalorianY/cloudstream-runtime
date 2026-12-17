//! Java service discovery from the actual META-INF/services declarations in
//! bundled runtime libraries. Guest packages cannot redirect service discovery
//! to arbitrary files or the host environment.
use dexvm::vm::object::{ClassOrPrim, Native};
use dexvm::vm::value::JValue;
use dexvm::vm::{NatErr, NativeEntry, Vm};
use serde_json::Value;

fn load(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let JValue::Obj(id) = args[0] else {
        return Err(NatErr::Throw(vm.err_npe()));
    };
    let Some(Native::ClassObj(ClassOrPrim::Class(cid))) = vm.arena.objects[id as usize].native
    else {
        return Err(NatErr::Throw(vm.err_iae("service must be a class")));
    };
    let descriptor = vm.str_of(vm.classes[cid as usize].descriptor).to_string();
    let table: Value =
        serde_json::from_str(include_str!("../service-providers.json")).map_err(|_| {
            NatErr::Fatal(dexvm::vm::error::JvmError::Fatal(
                "invalid bundled services".into(),
            ))
        })?;
    let mut values = Vec::new();
    if let Some(providers) = table[descriptor].as_array() {
        for provider in providers {
            let descriptor = provider
                .as_str()
                .ok_or_else(|| NatErr::Throw(vm.err_iae("invalid service provider")))?;
            let cid = vm.ensure_class_by_desc(descriptor).map_err(NatErr::Fatal)?;
            let instance = JValue::Obj(vm.alloc_instance(cid).map_err(NatErr::Fatal)?);
            vm.invoke_virtual_args(instance, "<init>", "()V", vec![])
                .map_err(NatErr::Fatal)?;
            values.push(instance);
        }
    }
    let cid = vm
        .ensure_class_by_desc("Ljava/util/ServiceLoader;")
        .map_err(NatErr::Fatal)?;
    let iterable = vm
        .ensure_class_by_desc("Ljava/lang/Iterable;")
        .map_err(NatErr::Fatal)?;
    if !vm.classes[cid as usize].interfaces.contains(&iterable) {
        vm.classes[cid as usize].interfaces.push(iterable);
    }
    Ok(JValue::Obj(vm.arena.alloc(
        cid,
        vec![],
        Some(Native::List(values)),
    )))
}
fn iterator(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let JValue::Obj(id) = args[0] else {
        return Err(NatErr::Throw(vm.err_npe()));
    };
    let Some(Native::List(values)) = vm.arena.objects[id as usize].native.clone() else {
        return Err(NatErr::Throw(vm.err_iae("invalid service loader")));
    };
    let cid = vm
        .ensure_class_by_desc("Ljava/util/ArrayList;")
        .map_err(NatErr::Fatal)?;
    let list = JValue::Obj(vm.arena.alloc(cid, vec![], Some(Native::List(values))));
    vm.invoke_virtual_args(list, "iterator", "()Ljava/util/Iterator;", vec![])
        .map_err(NatErr::Fatal)
}
pub const TABLE: &[NativeEntry] = &[
    NativeEntry {
        class: "Ljava/util/ServiceLoader;",
        name: "load",
        sig: "(Ljava/lang/Class;)Ljava/util/ServiceLoader;",
        instance: false,
        f: load,
    },
    NativeEntry {
        class: "Ljava/util/ServiceLoader;",
        name: "load",
        sig: "(Ljava/lang/Class;Ljava/lang/ClassLoader;)Ljava/util/ServiceLoader;",
        instance: false,
        f: load,
    },
    NativeEntry {
        class: "Ljava/util/ServiceLoader;",
        name: "iterator",
        sig: "()Ljava/util/Iterator;",
        instance: true,
        f: iterator,
    },
];
