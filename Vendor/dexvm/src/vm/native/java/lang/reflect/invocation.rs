//! Reflective invocation and Java exception wrapping.

use super::*;

pub(super) fn method_invoke(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::ReflectMethod { class, slot });
    let (class, slot) = (*class, *slot);
    let method = &vm.classes[class as usize].methods[slot as usize];
    let signature = vm.str_of(method.sig).to_owned();
    let name = vm.str_of(method.name).to_owned();
    let is_static = method.static_method;
    let expected = method.args.clone();
    let mut parameters = match payload(vm, args[2]) {
        Some(Native::Array(ArrayData::Obj(parameters))) => parameters.clone(),
        _ if args[2].is_null_ref() => Vec::new(),
        _ => return Err(iae(vm, "expected method argument array")),
    };
    if expected.len() != parameters.len() {
        return Err(iae(vm, "method argument count mismatch"));
    }
    for (argument, class) in parameters.iter_mut().zip(expected) {
        let desc = vm.str_of(class).to_owned();
        if !desc.starts_with(['[', 'L']) {
            *argument = unbox_exact(vm, &desc, *argument)
                .ok_or_else(|| iae(vm, "method primitive argument mismatch"))?;
        } else if let JValue::Obj(id) = *argument {
            let actual = vm.arena.objects[id as usize].class;
            let expected = vm.ensure_class_by_desc(&desc).map_err(nat_fatal)?;
            if !vm.is_assignable(actual, expected).map_err(nat_fatal)? {
                return Err(iae(vm, "method reference argument mismatch"));
            }
        } else if !argument.is_null_ref() {
            return Err(iae(vm, "method reference argument required"));
        }
    }
    let result = if is_static {
        let desc = vm.str_of(vm.classes[class as usize].descriptor).to_owned();
        vm.ensure_class_initialized(class).map_err(nat_fatal)?;
        vm.invoke_static(&desc, &name, &signature, parameters)
    } else {
        let JValue::Obj(id) = args[1] else {
            return Err(npe(vm));
        };
        let receiver = vm.arena.objects[id as usize].class;
        if !vm.is_assignable(receiver, class).map_err(nat_fatal)? {
            return Err(iae(vm, "method receiver type mismatch"));
        }
        vm.invoke_virtual_args(args[1], &name, &signature, parameters)
    };
    let value = result.map_err(|error| match error {
        JvmError::Uncaught(exception) => invocation_target(vm, exception),
        other => nat_fatal(other),
    })?;
    box_reflection_value(vm, crate::vm::parse_sig(&signature).1, value)
}

pub(super) fn box_reflection_value(vm: &mut Vm, desc: &str, value: JValue) -> R {
    Ok(match (desc, value) {
        ("Z", JValue::Int(value)) => box_value::<bool>(vm, value != 0)?,
        ("B", JValue::Int(value)) => box_value::<i8>(vm, value as i8)?,
        ("C", JValue::Int(value)) => box_value::<u16>(vm, value as u16)?,
        ("S", JValue::Int(value)) => box_value::<i16>(vm, value as i16)?,
        ("I", JValue::Int(value)) => box_value::<i32>(vm, value)?,
        (_, JValue::Long(value)) => box_value::<i64>(vm, value)?,
        (_, JValue::Float(value)) => box_value::<f32>(vm, value)?,
        (_, JValue::Double(value)) => box_value::<f64>(vm, value)?,
        (_, value) => value,
    })
}

pub(super) fn invocation_target(vm: &mut Vm, cause: u32) -> NatErr {
    let class = match vm.ensure_class_by_desc("Ljava/lang/reflect/InvocationTargetException;") {
        Ok(class) => class,
        Err(error) => return nat_fatal(error),
    };
    NatErr::Throw(vm.arena.alloc(
        class,
        Vec::new(),
        Some(Native::Throwable {
            trace: vm.guest_trace(),
            message: None,
            cause: JValue::Obj(cause),
        }),
    ))
}

pub(super) fn allocate_serializable_guest(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(ClassOrPrim::Class(class)) = super::super::class::class_cop(vm, args[0]) else {
        return Err(iae(vm, "guest class required"));
    };
    let class = *class;
    let Some(ClassOrPrim::Class(base)) = super::super::class::class_cop(vm, args[1]) else {
        return Err(iae(vm, "base class required"));
    };
    let base = *base;
    let desc = |class: u32| vm.str_of(vm.classes[class as usize].descriptor);
    let mut current = class;
    let mut allowed = desc(base) == "Ljava/lang/Object;" && current != base;
    while allowed && current != base {
        let info = &vm.classes[current as usize];
        if info.is_interface
            || desc(current).starts_with('[')
            || vm.class_location(desc(current)).is_none()
        {
            allowed = false;
        } else if let Some(parent) = info.superclass {
            current = parent;
        } else {
            allowed = false;
        }
    }
    let info = &vm.classes[class as usize];
    if !allowed || info.is_abstract || info.access_flags & crate::vm::class::ACC_ENUM != 0 {
        return Err(guest_exception(
            vm,
            "Ljava/lang/InstantiationException;",
            "ordinary guest class required",
        ));
    }
    vm.ensure_class_initialized(class).map_err(nat_fatal)?;
    vm.alloc_instance(class).map(JValue::Obj).map_err(nat_fatal)
}

pub(super) fn constructor_new_instance(vm: &mut Vm, args: &[JValue]) -> R {
    let (class, slot) = match payload(vm, args[0]) {
        Some(Native::ReflectConstructor { class, slot }) => (*class, *slot),
        _ => return Err(npe(vm)),
    };
    let mut params = match payload(vm, args[1]) {
        Some(Native::Array(ArrayData::Obj(v))) => v.clone(),
        _ if args[1].is_null_ref() => vec![],
        _ => return Err(npe(vm)),
    };
    let method = &vm.classes[class as usize].methods[slot as usize];
    let sig = vm.str_of(method.sig).to_string();
    let types = method.args.clone();
    if params.len() != types.len() {
        return Err(iae(vm, "constructor argument count mismatch"));
    }
    for (p, t) in params.iter_mut().zip(types) {
        if vm.str_of(t).len() == 1 {
            *p = match payload(vm, *p) {
                Some(Native::IntBox(v)) => JValue::Int(*v),
                Some(Native::BoolBox(v)) => JValue::Int(i32::from(*v)),
                Some(Native::LongBox(v)) => JValue::Long(*v),
                Some(Native::DoubleBox(v)) => JValue::Double(*v),
                Some(Native::FloatBox(v)) => JValue::Float(*v),
                _ => return Err(iae(vm, "constructor primitive argument mismatch")),
            };
        }
    }
    vm.ensure_class_initialized(class).map_err(nat_fatal)?;
    let object = vm.alloc_instance(class).map_err(nat_fatal)?;
    match vm.invoke_virtual_args(JValue::Obj(object), "<init>", &sig, params) {
        Ok(_) => Ok(JValue::Obj(object)),
        Err(JvmError::Uncaught(cause)) => {
            let cid = vm
                .ensure_class_by_desc("Ljava/lang/reflect/InvocationTargetException;")
                .map_err(nat_fatal)?;
            let exception = vm.arena.alloc(
                cid,
                vec![],
                Some(Native::Throwable {
                    trace: vm.guest_trace(),
                    message: None,
                    cause: JValue::Obj(cause),
                }),
            );
            Err(NatErr::Throw(exception))
        }
        Err(e) => Err(nat_fatal(e)),
    }
}
