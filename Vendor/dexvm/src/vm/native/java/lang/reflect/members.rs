//! Method and constructor discovery and metadata.

use super::*;

pub(super) fn find_method(vm: &mut Vm, args: &[JValue], declared: bool) -> R {
    require_payload!(vm, args[0] => Native::ClassObj(ClassOrPrim::Class(class)));
    let class = *class;
    let name = jstr(vm, args[1])?;
    let parameters = match payload(vm, args[2]) {
        Some(Native::Array(ArrayData::Obj(params))) => params.clone(),
        _ if args[2].is_null_ref() => Vec::new(),
        _ => return Err(npe(vm)),
    };
    let mut descriptors = Vec::with_capacity(parameters.len());
    for parameter in parameters {
        let desc = match payload(vm, parameter) {
            Some(Native::ClassObj(ClassOrPrim::Class(class))) => {
                vm.classes[*class as usize].descriptor
            }
            Some(Native::ClassObj(ClassOrPrim::Primitive(code))) => {
                vm.intern(&char::from(*code).to_string())
            }
            _ if parameter.is_null_ref() => {
                return Err(guest_exception(
                    vm,
                    "Ljava/lang/NoSuchMethodException;",
                    name,
                ));
            }
            _ => return Err(npe(vm)),
        };
        descriptors.push(desc);
    }
    let method_name = vm.intern(&name);
    let mut classes = vec![class];
    let mut visited = std::collections::HashSet::new();
    while let Some(owner) = classes.pop() {
        if !visited.insert(owner) {
            continue;
        }
        let candidate = &vm.classes[owner as usize];
        if let Some(method) = candidate.methods.iter().find(|method| {
            method.name == method_name
                && !name.starts_with('<')
                && (declared || method.access_flags & 1 != 0)
                && method.args == descriptors
                && (owner == class || !candidate.is_interface || !method.static_method)
        }) {
            return alloc(
                vm,
                "Ljava/lang/reflect/Method;",
                Native::ReflectMethod {
                    class: owner,
                    slot: method.slot,
                },
            );
        }
        if declared {
            break;
        }
        classes.extend(candidate.interfaces.iter().rev().copied());
        if let Some(parent) = candidate.superclass {
            classes.push(parent);
        }
    }
    Err(guest_exception(
        vm,
        "Ljava/lang/NoSuchMethodException;",
        name,
    ))
}

pub(super) fn enclosing_executable(vm: &mut Vm, args: &[JValue], constructor: bool) -> R {
    let Some((dex_idx, nesting)) = super::super::class::class_nesting(vm, args[0])? else {
        return Ok(JValue::Null);
    };
    let Some(method) = nesting.enclosing_method else {
        return Ok(JValue::Null);
    };
    let dex = vm.dex_at(dex_idx);
    let Some((owner, proto, name)) = dex.method_key(method) else {
        return Ok(JValue::Null);
    };
    let name = dex.strings[name as usize].to_owned();
    if name == "<clinit>" || (name == "<init>") != constructor {
        return Ok(JValue::Null);
    }
    let signature = vm.proto_sig(dex_idx, proto);
    let class = vm.ensure_class_by_type(dex_idx, owner).map_err(nat_fatal)?;
    let Some(slot) = vm.classes[class as usize]
        .methods
        .iter()
        .find(|method| vm.str_of(method.name) == name && vm.str_of(method.sig) == signature)
        .map(|method| method.slot)
    else {
        return Ok(JValue::Null);
    };
    if constructor {
        alloc(
            vm,
            "Ljava/lang/reflect/Constructor;",
            Native::ReflectConstructor { class, slot },
        )
    } else {
        alloc(
            vm,
            "Ljava/lang/reflect/Method;",
            Native::ReflectMethod { class, slot },
        )
    }
}

pub(super) fn method_name(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::ReflectMethod { class, slot });
    let name = vm
        .str_of(vm.classes[*class as usize].methods[*slot as usize].name)
        .to_owned();
    Ok(new_str(vm, &name))
}

pub(super) fn public_methods(vm: &mut Vm, args: &[JValue]) -> R {
    let root = match payload(vm, args[0]) {
        Some(Native::ClassObj(ClassOrPrim::Class(cid))) => *cid,
        Some(Native::ClassObj(ClassOrPrim::Primitive(_))) => {
            return alloc_empty_arr(vm, "Ljava/lang/reflect/Method;");
        }
        _ => return Err(npe(vm)),
    };
    let mut pending = vec![root];
    let mut visited = std::collections::HashSet::new();
    let mut signatures = std::collections::HashSet::new();
    let mut slots = Vec::new();
    while let Some(class) = pending.pop() {
        if !visited.insert(class) {
            continue;
        }
        let info = &vm.classes[class as usize];
        for method in &info.methods {
            if method.access_flags & 1 == 0
                || vm.str_of(method.name).starts_with('<')
                || (info.is_interface && class != root && method.static_method)
            {
                continue;
            }
            if signatures.insert((method.name, method.sig)) {
                slots.push((class, method.slot));
            }
        }
        pending.extend(info.interfaces.iter().rev().copied());
        if !info.is_interface {
            pending.extend(info.superclass);
        }
    }
    method_array(vm, slots)
}

pub(super) fn declared_methods(vm: &mut Vm, args: &[JValue]) -> R {
    let slots = match payload(vm, args[0]) {
        Some(Native::ClassObj(ClassOrPrim::Class(class))) => vm.classes[*class as usize]
            .methods
            .iter()
            .filter(|method| !vm.str_of(method.name).starts_with('<'))
            .map(|method| (*class, method.slot))
            .collect::<Vec<_>>(),
        Some(Native::ClassObj(ClassOrPrim::Primitive(_))) => Vec::new(),
        _ => return Err(npe(vm)),
    };
    method_array(vm, slots)
}

fn method_array(vm: &mut Vm, slots: Vec<(u32, u32)>) -> R {
    let methods = slots
        .into_iter()
        .map(|(class, slot)| {
            alloc(
                vm,
                "Ljava/lang/reflect/Method;",
                Native::ReflectMethod { class, slot },
            )
        })
        .collect::<Result<Vec<_>, _>>()?;
    object_array(vm, "Ljava/lang/reflect/Method;", methods)
}

fn constructor_array(vm: &mut Vm, slots: Vec<(u32, u32)>) -> R {
    let constructors = slots
        .into_iter()
        .map(|(class, slot)| {
            alloc(
                vm,
                "Ljava/lang/reflect/Constructor;",
                Native::ReflectConstructor { class, slot },
            )
        })
        .collect::<Result<Vec<_>, _>>()?;
    object_array(vm, "Ljava/lang/reflect/Constructor;", constructors)
}

fn constructor_slots(vm: &Vm, class: u32, declared_only: bool) -> Vec<(u32, u32)> {
    let info = &vm.classes[class as usize];
    info.methods
        .iter()
        .filter(|method| {
            vm.str_of(method.name) == "<init>" && (declared_only || method.access_flags & 1 != 0)
        })
        .map(|method| (class, method.slot))
        .collect()
}

pub(super) fn public_constructors(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(Native::ClassObj(ClassOrPrim::Class(class))) = payload(vm, args[0]) else {
        return alloc_empty_arr(vm, "Ljava/lang/reflect/Constructor;");
    };
    let slots = constructor_slots(vm, *class, false);
    constructor_array(vm, slots)
}

pub(super) fn declared_constructors(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(Native::ClassObj(ClassOrPrim::Class(class))) = payload(vm, args[0]) else {
        return alloc_empty_arr(vm, "Ljava/lang/reflect/Constructor;");
    };
    let slots = constructor_slots(vm, *class, true);
    constructor_array(vm, slots)
}

pub(super) fn dex_method(
    vm: &Vm,
    method: &crate::vm::class::Method,
) -> Result<Option<(u32, usize, u32)>, NatErr> {
    let desc = vm.str_of(vm.classes[method.class as usize].descriptor);
    let Some((dex_idx, def_idx)) = vm.class_location(desc) else {
        return Ok(None);
    };
    let dex = vm.dex_at(dex_idx);
    let data = dex
        .loaded_class_data(def_idx)
        .map_err(|error| nat_fatal(JvmError::Resolution(error.to_string())))?;
    let Some(index) = data
        .as_ref()
        .into_iter()
        .flat_map(|data| data.direct_methods.iter().chain(&data.virtual_methods))
        .map(|entry| entry.method_idx)
        .find(|&index| {
            dex.method_key(index).is_some_and(|(_, proto, name)| {
                dex.strings.get(name as usize) == Some(vm.str_of(method.name))
                    && vm.proto_sig(dex_idx, proto) == vm.str_of(method.sig)
            })
        })
    else {
        return Ok(None);
    };
    Ok(Some((dex_idx, def_idx, index)))
}

pub(super) fn executable_declared_annotations(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(method) = executable(vm, args[0]) else {
        return Err(npe(vm));
    };
    let Some((dex_idx, def_idx, index)) = dex_method(vm, method)? else {
        return alloc_empty_arr(vm, "Ljava/lang/annotation/Annotation;");
    };
    let dex = vm.dex_at(dex_idx);
    let annotations = dex
        .method_runtime_annotations(&dex.classes[def_idx], index)
        .map_err(|error| nat_fatal(JvmError::Resolution(error.to_string())))?;
    super::super::annotations::annotation_array(vm, dex_idx, annotations)
}

pub(super) fn executable_flag(vm: &mut Vm, args: &[JValue], flag: u32) -> R {
    let Some(method) = executable(vm, args[0]) else {
        return Err(npe(vm));
    };
    Ok(JValue::Int(i32::from(method.access_flags & flag != 0)))
}

pub(super) fn executable_is_var_args(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(method) = executable(vm, args[0]) else {
        return Err(npe(vm));
    };
    Ok(JValue::Int(i32::from(method.access_flags & 0x80 != 0)))
}

pub(super) fn executable(vm: &Vm, object: JValue) -> Option<&crate::vm::class::Method> {
    let (class, slot) = match payload(vm, object)? {
        Native::ReflectMethod { class, slot } | Native::ReflectConstructor { class, slot } => {
            (*class, *slot)
        }
        _ => return None,
    };
    vm.classes.get(class as usize)?.methods.get(slot as usize)
}

pub(super) fn reflected_type(vm: &mut Vm, ty: u32) -> R {
    let desc = vm.str_of(ty);
    if desc.len() == 1 {
        return vm
            .primitive_class_obj(desc.as_bytes()[0])
            .map_err(nat_fatal);
    }
    let class = vm.ensure_class_by_desc_id(ty).map_err(nat_fatal)?;
    vm.class_obj(class).map_err(nat_fatal)
}

pub(super) fn parameter_types(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(method) = executable(vm, args[0]) else {
        return Err(npe(vm));
    };
    let types = method
        .args
        .clone()
        .into_iter()
        .map(|ty| reflected_type(vm, ty))
        .collect::<Result<Vec<_>, _>>()?;
    object_array(vm, "Ljava/lang/Class;", types)
}

pub(super) fn public_constructor(vm: &mut Vm, args: &[JValue]) -> R {
    let value = class_get_declared_constructor(vm, args)?;
    if constructor_modifiers(vm, &[value])?.as_int() & 1 == 0 {
        return Err(guest_exception(
            vm,
            "Ljava/lang/NoSuchMethodException;",
            "no public constructor",
        ));
    }
    Ok(value)
}

pub(super) fn class_get_declared_constructor(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::ClassObj(ClassOrPrim::Class(cid)));
    let cid = *cid;
    let params = match payload(vm, args[1]) {
        Some(Native::Array(ArrayData::Obj(values))) => values.clone(),
        _ if args[1].is_null_ref() => Vec::new(),
        _ => return Err(npe(vm)),
    };
    let mut sig = String::from("(");
    for p in params {
        match payload(vm, p) {
            Some(Native::ClassObj(ClassOrPrim::Class(cid))) => {
                sig.push_str(vm.str_of(vm.classes[*cid as usize].descriptor))
            }
            Some(Native::ClassObj(ClassOrPrim::Primitive(c))) => sig.push(*c as char),
            _ => return Err(npe(vm)),
        }
    }
    sig.push_str(")V");
    let name = vm.intern("<init>");
    let sig = vm.intern(&sig);
    let Some(slot) = vm.classes[cid as usize].dispatch.get(&(name, sig)).copied() else {
        return Err(guest_exception(
            vm,
            "Ljava/lang/NoSuchMethodException;",
            "constructor unavailable",
        ));
    };
    alloc(
        vm,
        "Ljava/lang/reflect/Constructor;",
        Native::ReflectConstructor { class: cid, slot },
    )
}
pub(super) fn constructor_modifiers(vm: &mut Vm, args: &[JValue]) -> R {
    let (class, slot) = match payload(vm, args[0]) {
        Some(Native::ReflectConstructor { class, slot }) => (*class, *slot),
        _ => return Err(npe(vm)),
    };
    Ok(JValue::Int(
        vm.classes[class as usize].methods[slot as usize].access_flags as i32,
    ))
}
