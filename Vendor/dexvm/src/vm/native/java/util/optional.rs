//! java.util.Optional stores its value in a normal guest field.

use crate::vm::native::*;

const OPTIONAL: &str = "Ljava/util/Optional;";

fn empty(vm: &mut Vm, _: &[JValue]) -> R {
    let class = vm.ensure_class_by_desc(OPTIONAL).map_err(nat_fatal)?;
    if vm.classes[class as usize].statics[0].is_null_ref() {
        let singleton = JValue::Obj(vm.alloc_instance(class).map_err(nat_fatal)?);
        vm.classes[class as usize].statics[0] = singleton;
    }
    Ok(vm.classes[class as usize].statics[0])
}

fn of(vm: &mut Vm, args: &[JValue]) -> R {
    if args[0].is_null_ref() {
        return Err(npe(vm));
    }
    let class = vm.ensure_class_by_desc(OPTIONAL).map_err(nat_fatal)?;
    let instance = vm.alloc_instance(class).map_err(nat_fatal)?;
    vm.instance_field_set(instance, "value", args[0]);
    Ok(JValue::Obj(instance))
}

fn of_nullable(vm: &mut Vm, args: &[JValue]) -> R {
    if args[0].is_null_ref() {
        empty(vm, args)
    } else {
        of(vm, args)
    }
}

fn value(vm: &mut Vm, args: &[JValue]) -> R {
    vm.instance_field_id(args[0].as_obj(), "value")
        .map(|(_, value)| value)
        .ok_or_else(|| npe(vm))
}

fn map(vm: &mut Vm, args: &[JValue]) -> R {
    let mapper = args[1];
    if mapper.is_null_ref() {
        return Err(npe(vm));
    }
    let current = value(vm, args)?;
    if current.is_null_ref() {
        return empty(vm, &[]);
    }
    let mapped = inv_virt(
        vm,
        mapper,
        "apply",
        "(Ljava/lang/Object;)Ljava/lang/Object;",
        &[current],
    )?;
    of_nullable(vm, &[mapped])
}

fn or_else_throw(vm: &mut Vm, args: &[JValue]) -> R {
    let current = value(vm, args)?;
    if !current.is_null_ref() {
        return Ok(current);
    }
    let supplier = args[1];
    if supplier.is_null_ref() {
        return Err(npe(vm));
    }
    let exception = inv_virt(vm, supplier, "get", "()Ljava/lang/Object;", &[])?;
    let JValue::Obj(error) = exception else {
        return Err(npe(vm));
    };
    let throwable = vm
        .ensure_class_by_desc("Ljava/lang/Throwable;")
        .map_err(nat_fatal)?;
    let class = vm.object_class(exception).ok_or_else(|| npe(vm))?;
    if !vm.is_assignable(class, throwable).map_err(nat_fatal)? {
        return Err(guest_exception(
            vm,
            "Ljava/lang/ClassCastException;",
            "supplier must return a Throwable",
        ));
    }
    Err(NatErr::Throw(error))
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    [OPTIONAL]
        static "empty" "()Ljava/util/Optional;" => empty;
        static "of" "(Ljava/lang/Object;)Ljava/util/Optional;" => of;
        static "ofNullable" "(Ljava/lang/Object;)Ljava/util/Optional;" => of_nullable;
        instance "get" "()Ljava/lang/Object;" => |vm, args| {
            let result = value(vm, args)?;
            if result.is_null_ref() {
                Err(guest_exception(vm, "Ljava/util/NoSuchElementException;", "No value present"))
            } else {
                Ok(result)
            }
        };
        instance "isPresent" "()Z" => |vm, args| Ok(
            JValue::Int(i32::from(!value(vm, args)?.is_null_ref()))
        );
        instance "isEmpty" "()Z" => |vm, args| Ok(
            JValue::Int(i32::from(value(vm, args)?.is_null_ref()))
        );
        instance "map" "(Ljava/util/function/Function;)Ljava/util/Optional;" => rooted_native!(map);
        instance "orElseThrow" "(Ljava/util/function/Supplier;)Ljava/lang/Object;" => rooted_native!(or_else_throw);
        instance "orElse" "(Ljava/lang/Object;)Ljava/lang/Object;" => |vm, args| {
            let result = value(vm, args)?;
            Ok(if result.is_null_ref() {
                args[1]
            } else {
                result
            })
        };
};
