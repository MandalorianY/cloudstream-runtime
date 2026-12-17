//! java.lang.Object host shims.

use crate::vm::native::*;

// java.lang.Object
// ---------------------------------------------------------------------------

fn init_io_lock(vm: &mut Vm, args: &[JValue]) -> R {
    let lock = args.get(1).copied().unwrap_or(args[0]);
    if lock.is_null_ref() || !vm.instance_field_set(args[0].as_obj(), "lock", lock) {
        return Err(npe(vm));
    }
    Ok(JValue::Null)
}

#[test]
fn io_superclass_locks_are_receiver_local() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    for owner in ["Ljava/io/StringReader;", "Ljava/io/StringWriter;"] {
        let object = alloc(&mut vm, owner, Native::Opaque).unwrap();
        init_io_lock(&mut vm, &[object]).unwrap();
        assert_eq!(vm.instance_field(object.as_obj(), "lock"), Some(object));
        assert!(init_io_lock(&mut vm, &[object, JValue::Null]).is_err());
    }
}

pub(crate) fn object_equals(_vm: &mut Vm, args: &[JValue]) -> R {
    let eq = match (args[0], args[1]) {
        (JValue::Obj(x), JValue::Obj(y)) => x == y,
        (JValue::Null, JValue::Null) => true,
        _ => false,
    };
    Ok(JValue::Int(i32::from(eq)))
}

pub(crate) fn object_to_string(vm: &mut Vm, args: &[JValue]) -> R {
    let recv = args[0].as_obj();
    let class = obj_class(vm, recv);
    let name = vm.class_desc_str(class);
    Ok(new_str(vm, &format!("{name}@{:x}", recv)))
}

pub(crate) fn thread_local_get(vm: &mut Vm, args: &[JValue]) -> R {
    let local = args[0];
    let main_value = require_payload!(vm, local => Native::ThreadLocal(value) => *value);
    let value = match vm.java_threads.last() {
        Some(thread) => thread.locals.get(&local.as_obj()).copied(),
        None => main_value,
    };
    if let Some(value) = value {
        return Ok(value);
    }
    let value = vm
        .invoke_virtual_args(local, "initialValue", "()Ljava/lang/Object;", vec![])
        .map_err(nat_fatal)?;
    thread_local_set(vm, &[local, value])?;
    Ok(value)
}

fn thread_local_initial_value(_: &mut Vm, _: &[JValue]) -> R {
    Ok(JValue::Null)
}

pub(crate) fn thread_local_init(vm: &mut Vm, args: &[JValue]) -> R {
    let JValue::Obj(id) = args[0] else {
        return Err(npe(vm));
    };
    vm.arena.objects[id as usize].native = Some(Native::ThreadLocal(None));
    Ok(JValue::Null)
}

pub(crate) fn thread_local_set(vm: &mut Vm, args: &[JValue]) -> R {
    thread_local_update(vm, args[0], Some(args[1]))
}

fn thread_local_remove(vm: &mut Vm, args: &[JValue]) -> R {
    thread_local_update(vm, args[0], None)
}

fn thread_local_update(vm: &mut Vm, object: JValue, value: Option<JValue>) -> R {
    if !matches!(payload(vm, object), Some(Native::ThreadLocal(_))) {
        return Err(npe(vm));
    }
    if let Some(thread) = vm.java_threads.last_mut() {
        if let Some(value) = value {
            thread.locals.insert(object.as_obj(), value);
        } else {
            thread.locals.remove(&object.as_obj());
        }
    } else if let Some(Native::ThreadLocal(main_value)) = payload_mut(vm, object) {
        *main_value = value;
    }
    Ok(JValue::Null)
}

pub(crate) fn object_clone(vm: &mut Vm, args: &[JValue]) -> R {
    let recv = args[0].as_obj();
    let class = obj_class(vm, recv);
    require_payload!(vm, args[0] => n);
    match n {
        Native::Array(d) => Ok(JValue::Obj(vm.arena.alloc(
            class,
            Vec::new(),
            Some(Native::Array(d.clone())),
        ))),
        _ => Err(uoe(vm, "clone not supported")),
    }
}

/// Native methods for Ljava/lang/Object;
pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    // Stateless superclass constructors; subclass state is owned by the receiver.
    ["Ljava/io/InputStream;"] instance "<init>" "()V" => return_void;
    ["Ljava/util/AbstractMap;"] instance "<init>" "()V" => return_void;
    ["Ljava/util/AbstractSet;"] instance "<init>" "()V" => return_void;
    ["Ljava/io/Reader;"] instance "<init>" ["()V", "(Ljava/lang/Object;)V"] => init_io_lock;
    ["Ljava/io/Writer;"] instance "<init>" ["()V", "(Ljava/lang/Object;)V"] => init_io_lock;
    ["Ljava/text/DateFormat;"] instance "<init>" "()V" => return_void;
    ["Lkotlin/random/Random;"]
        #[cfg(feature = "kotlin")]
        instance "<init>" "()V" => return_void;
    ["Ljava/lang/ThreadLocal;"] instance "<init>" "()V" => thread_local_init;
    ["Ljava/lang/Object;"]
        instance "<init>" "()V" => return_void;
        instance "getClass" "()Ljava/lang/Class;" => |vm, args| {
            let recv = args[0].as_obj();
            let class = obj_class(vm, recv);
            vm.class_obj(class).map_err(nat_fatal)
        };
        instance "hashCode" "()I" => |_, args| Ok(JValue::Int(args[0].as_obj() as i32));
        instance "equals" "(Ljava/lang/Object;)Z" => object_equals;
        instance "toString" "()Ljava/lang/String;" => object_to_string;
        instance "clone" "()Ljava/lang/Object;" => object_clone;
    ["Ljava/lang/ThreadLocal;"]
        instance "get" "()Ljava/lang/Object;" => rooted_native!(thread_local_get);
        instance "initialValue" "()Ljava/lang/Object;" => thread_local_initial_value;
        instance "set" "(Ljava/lang/Object;)V" => thread_local_set;
        instance "remove" "()V" => thread_local_remove;
};

#[cfg(test)]
mod playback_tests {
    use super::*;
    #[test]
    fn thread_local_get_initializes_subclasses_once_and_roots_the_value() {
        let dex = crate::test_fixture();
        let mut ctx = crate::Context::new(&dex).unwrap();
        let vm = ctx.vm();
        let base = vm.ensure_class_by_desc("Ljava/lang/ThreadLocal;").unwrap();
        vm.register_native(NativeEntry {
            class: "Lfixture/InitializedLocal;",
            name: "initialValue",
            sig: "()Ljava/lang/Object;",
            instance: true,
            f: |vm, _| Ok(new_str(vm, "initial")),
        })
        .unwrap();
        let child = vm
            .ensure_class_by_desc("Lfixture/InitializedLocal;")
            .unwrap();
        vm.classes[child as usize].superclass = Some(base);
        let local = JValue::Obj(vm.alloc_instance(child).unwrap());
        thread_local_init(vm, &[local]).unwrap();
        let value = vm
            .invoke_virtual_args(local, "get", "()Ljava/lang/Object;", vec![])
            .unwrap();
        assert_eq!(jstr(vm, value).unwrap(), "initial");
        vm.gc(&[local.as_obj()]);
        assert_eq!(
            vm.invoke_virtual_args(local, "get", "()Ljava/lang/Object;", vec![])
                .unwrap(),
            value
        );
    }

    #[test]
    fn fresh_thread_local_is_initialized_and_keeps_its_value() {
        let dex = crate::test_fixture();
        let mut ctx = crate::Context::new_with(&dex, crate::SandboxOptions::allow_all()).unwrap();
        let vm = ctx.vm();
        let cid = vm.ensure_class_by_desc("Ljava/lang/ThreadLocal;").unwrap();
        let local = JValue::Obj(vm.alloc_instance(cid).unwrap());
        thread_local_init(vm, &[local]).unwrap();
        assert_eq!(thread_local_get(vm, &[local]).unwrap(), JValue::Null);
        let value = new_str(vm, "cached");
        thread_local_set(vm, &[local, value]).unwrap();
        assert_eq!(thread_local_get(vm, &[local]).unwrap(), value);
        thread_local_remove(vm, &[local]).unwrap();
        assert_eq!(thread_local_get(vm, &[local]).unwrap(), JValue::Null);
    }
}
