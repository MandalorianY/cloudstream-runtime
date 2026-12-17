//! Minimal java.lang.reflect: `Field` payloads from `Class.getDeclaredField`,
//! with `AccessibleObject.setAccessible` and `Field.set/get`. Host-owned
//! shim classes keep no instance fields, so field writes there are accepted
//! and exposed through the corresponding natives; real DEX classes get strict
//! NoSuchFieldException semantics.

use crate::vm::native::*;

fn class_get_declared_fields(vm: &mut Vm, args: &[JValue]) -> R {
    let mut fields = Vec::new();
    if let Some(Native::ClassObj(ClassOrPrim::Class(class))) = payload(vm, args[0]) {
        let class = *class;
        if let Some((dex_idx, def_idx)) =
            vm.class_location(vm.str_of(vm.classes[class as usize].descriptor))
        {
            let dex = vm.dex_at(dex_idx);
            let data = dex
                .loaded_class_data(def_idx)
                .map_err(|error| nat_fatal(JvmError::Resolution(error.to_string())))?;
            if let Some(data) = data {
                let names: Vec<_> = data
                    .instance_fields
                    .iter()
                    .chain(&data.static_fields)
                    .map(|field| {
                        dex.strings[dex.fields.at(field.field_idx as usize).name as usize]
                            .to_owned()
                    })
                    .collect();
                for name in names {
                    let name = vm.intern(&name);
                    fields.push(alloc(
                        vm,
                        "Ljava/lang/reflect/Field;",
                        Native::Field { class, name },
                    )?);
                }
            }
        }
    }
    object_array(vm, "Ljava/lang/reflect/Field;", fields)
}

struct FieldMetadata {
    dex: u32,
    class_def: usize,
    field: u32,
    field_type: u32,
    modifiers: u32,
}

fn field_metadata(vm: &mut Vm, field: JValue) -> Result<FieldMetadata, NatErr> {
    let Some((class, name)) = field_targets(vm, field) else {
        return Err(npe(vm));
    };
    let desc = vm.str_of(vm.classes[class as usize].descriptor);
    let name = vm.str_of(name);
    if let Some((dex_idx, def_idx)) = vm.class_location(desc) {
        let dex = vm.dex_at(dex_idx);
        let data = dex
            .loaded_class_data(def_idx)
            .map_err(|error| nat_fatal(JvmError::Resolution(error.to_string())))?;
        if let Some(data) = data {
            for field in data.instance_fields.iter().chain(&data.static_fields) {
                let identity = dex.fields.at(field.field_idx as usize);
                if dex.strings.get(identity.name as usize) == Some(name) {
                    return Ok(FieldMetadata {
                        dex: dex_idx,
                        class_def: def_idx,
                        field: field.field_idx,
                        field_type: identity.ty,
                        modifiers: field.access_flags,
                    });
                }
            }
        }
    }
    Err(guest_exception(
        vm,
        "Ljava/lang/NoSuchFieldException;",
        "field metadata unavailable",
    ))
}

fn raw_field_type(vm: &mut Vm, field: &FieldMetadata) -> R {
    let desc = vm.dex_at(field.dex).type_descriptor(field.field_type);
    if desc.len() == 1 {
        return Ok(super::class::prim_class_obj(vm, desc.as_bytes()[0]));
    }
    let class = vm
        .ensure_class_by_type(field.dex, field.field_type)
        .map_err(nat_fatal)?;
    vm.class_obj(class).map_err(nat_fatal)
}

fn field_type(vm: &mut Vm, args: &[JValue]) -> R {
    let field = field_metadata(vm, args[0])?;
    raw_field_type(vm, &field)
}

fn field_generic_type(vm: &mut Vm, args: &[JValue]) -> R {
    let field = field_metadata(vm, args[0])?;
    let dex = vm.dex_at(field.dex);
    let signature = dex
        .field_annotation(
            &dex.classes[field.class_def],
            field.field,
            "Ldalvik/annotation/Signature;",
            2,
        )
        .map_err(|error| nat_fatal(JvmError::Resolution(error.to_string())))?;
    if let Some(signature) = signature {
        for (_, value) in signature.elements {
            if let crate::dex::EncodedValue::Array(items) = value {
                let signature: String = items
                    .iter()
                    .filter_map(|item| match item {
                        crate::dex::EncodedValue::String(index) => dex.strings.get(*index as usize),
                        _ => None,
                    })
                    .collect();
                return super::generic_type::signature_type(vm, &signature);
            }
        }
    }
    raw_field_type(vm, &field)
}

fn field_annotation(vm: &mut Vm, args: &[JValue]) -> R {
    let field = field_metadata(vm, args[0])?;
    let Some(ClassOrPrim::Class(annotation)) = super::class::class_cop(vm, args[1]) else {
        return Err(npe(vm));
    };
    let annotation = *annotation;
    let descriptor = vm.str_of(vm.classes[annotation as usize].descriptor);
    let dex = vm.dex_at(field.dex);
    match dex
        .field_annotation(&dex.classes[field.class_def], field.field, descriptor, 1)
        .map_err(|error| nat_fatal(JvmError::Resolution(error.to_string())))?
    {
        Some(elements) => super::annotations::make_annotation(vm, annotation, field.dex, elements),
        None => Ok(JValue::Null),
    }
}

fn field_declaring_class(vm: &mut Vm, args: &[JValue]) -> R {
    let (class, _) = field_targets(vm, args[0]).ok_or_else(|| npe(vm))?;
    vm.class_obj(class).map_err(nat_fatal)
}

fn field_declared_annotations(vm: &mut Vm, args: &[JValue]) -> R {
    let (class, _) = field_targets(vm, args[0]).ok_or_else(|| npe(vm))?;
    let desc = vm.str_of(vm.classes[class as usize].descriptor);
    if vm.class_location(desc).is_none() {
        return alloc_empty_arr(vm, "Ljava/lang/annotation/Annotation;");
    }
    let field = field_metadata(vm, args[0])?;
    let dex = vm.dex_at(field.dex);
    let annotations = dex
        .field_runtime_annotations(&dex.classes[field.class_def], field.field)
        .map_err(|error| nat_fatal(JvmError::Resolution(error.to_string())))?;
    super::annotations::annotation_array(vm, field.dex, annotations)
}

fn class_get_field(vm: &mut Vm, args: &[JValue]) -> R {
    let name = jstr(vm, args[1])?;
    let fields = class_get_fields(vm, args)?;
    if let Some(Native::Array(ArrayData::Obj(values))) = payload(vm, fields) {
        for &field in values {
            if let Some(Native::Field { name: id, .. }) = payload(vm, field) {
                if vm.str_of(*id) == name {
                    return Ok(field);
                }
            }
        }
    }
    Err(guest_exception(
        vm,
        "Ljava/lang/NoSuchFieldException;",
        name,
    ))
}

fn class_get_fields(vm: &mut Vm, args: &[JValue]) -> R {
    let mut pending = match payload(vm, args[0]) {
        Some(Native::ClassObj(ClassOrPrim::Class(cid))) => vec![*cid],
        Some(Native::ClassObj(ClassOrPrim::Primitive(_))) => vec![],
        _ => return Err(npe(vm)),
    };
    let mut fields = Vec::new();
    let mut visited = std::collections::HashSet::new();
    while let Some(class) = pending.pop() {
        if !visited.insert(class) {
            continue;
        }
        let c = &vm.classes[class as usize];
        let begin = c
            .superclass
            .map(|p| vm.classes[p as usize].instance_fields.len())
            .unwrap_or(0);
        let mut names = c.instance_fields[begin..]
            .iter()
            .filter(|(_, _, flags)| flags & 1 != 0)
            .map(|(name, _, _)| *name)
            .collect::<Vec<_>>();
        let desc = vm.str_of(c.descriptor);
        let mut static_flags = std::collections::HashMap::new();
        if let Some((di, index)) = vm.class_location(desc) {
            let dex = vm.dex_at(di);
            if let Ok(Some(data)) = dex.class_data(&dex.classes[index]) {
                for f in &data.static_fields {
                    static_flags.insert(
                        dex.strings[dex.fields.at(f.field_idx as usize).name as usize].to_string(),
                        f.access_flags,
                    );
                }
            }
        }
        names.extend(
            c.static_fields
                .iter()
                .filter(|((name, _), (owner, _))| {
                    *owner == class
                        && static_flags.get(vm.str_of(*name)).copied().unwrap_or(1) & 1 != 0
                })
                .map(|((name, _), _)| *name),
        );
        pending.extend(c.superclass);
        pending.extend(c.interfaces.iter().rev().copied());
        for name in names {
            fields.push(alloc(
                vm,
                "Ljava/lang/reflect/Field;",
                Native::Field { class, name },
            )?);
        }
    }
    let len = fields.len();
    alloc_arr(vm, "Ljava/lang/reflect/Field;", len, move || {
        ArrayData::Obj(fields)
    })
}
fn find_method(vm: &mut Vm, args: &[JValue], declared: bool) -> R {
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
                ))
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

fn enclosing_executable(vm: &mut Vm, args: &[JValue], constructor: bool) -> R {
    let Some((dex_idx, nesting)) = super::class::class_nesting(vm, args[0])? else {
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

fn method_name(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::ReflectMethod { class, slot });
    let name = vm
        .str_of(vm.classes[*class as usize].methods[*slot as usize].name)
        .to_owned();
    Ok(new_str(vm, &name))
}

fn public_methods(vm: &mut Vm, args: &[JValue]) -> R {
    let root = match payload(vm, args[0]) {
        Some(Native::ClassObj(ClassOrPrim::Class(cid))) => *cid,
        Some(Native::ClassObj(ClassOrPrim::Primitive(_))) => {
            return alloc_empty_arr(vm, "Ljava/lang/reflect/Method;")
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

fn declared_methods(vm: &mut Vm, args: &[JValue]) -> R {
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

fn public_constructors(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(Native::ClassObj(ClassOrPrim::Class(class))) = payload(vm, args[0]) else {
        return alloc_empty_arr(vm, "Ljava/lang/reflect/Constructor;");
    };
    let slots = constructor_slots(vm, *class, false);
    constructor_array(vm, slots)
}

fn declared_constructors(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(Native::ClassObj(ClassOrPrim::Class(class))) = payload(vm, args[0]) else {
        return alloc_empty_arr(vm, "Ljava/lang/reflect/Constructor;");
    };
    let slots = constructor_slots(vm, *class, true);
    constructor_array(vm, slots)
}

fn executable_declared_annotations(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(method) = executable(vm, args[0]) else {
        return Err(npe(vm));
    };
    let desc = vm.str_of(vm.classes[method.class as usize].descriptor);
    let Some((dex_idx, def_idx)) = vm.class_location(desc) else {
        return alloc_empty_arr(vm, "Ljava/lang/annotation/Annotation;");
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
        return alloc_empty_arr(vm, "Ljava/lang/annotation/Annotation;");
    };
    let annotations = dex
        .method_runtime_annotations(&dex.classes[def_idx], index)
        .map_err(|error| nat_fatal(JvmError::Resolution(error.to_string())))?;
    super::annotations::annotation_array(vm, dex_idx, annotations)
}

fn executable_flag(vm: &mut Vm, args: &[JValue], flag: u32) -> R {
    let Some(method) = executable(vm, args[0]) else {
        return Err(npe(vm));
    };
    Ok(JValue::Int(i32::from(method.access_flags & flag != 0)))
}

fn executable_is_var_args(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(method) = executable(vm, args[0]) else {
        return Err(npe(vm));
    };
    Ok(JValue::Int(i32::from(method.access_flags & 0x80 != 0)))
}

fn reflected_array<T>(
    vm: &mut Vm,
    value: JValue,
    read: impl FnOnce(&ArrayData) -> T,
) -> Result<T, NatErr> {
    if value.is_null_ref() {
        return Err(npe(vm));
    }
    match payload(vm, value) {
        Some(Native::Array(data)) => Ok(read(data)),
        _ => Err(iae(vm, "not an array")),
    }
}

fn array_get(vm: &mut Vm, args: &[JValue]) -> R {
    let index = args[1].as_int();
    let result = reflected_array(vm, args[0], |data| {
        if index as usize >= data.len() {
            Err(data.len())
        } else {
            Ok((data.elem_desc(), data.get(index as usize)))
        }
    })?;
    let (desc, value) = result.map_err(|length| aioobe(vm, index, length as i32))?;
    box_reflection_value(vm, desc, value)
}

#[test]
fn reflective_get_boxes_filled_chars_and_preserves_references() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let chars = alloc_arr(&mut vm, "C", 2, || ArrayData::Char(vec![0; 2])).unwrap();
    vm.invoke_static(
        "Ljava/util/Arrays;",
        "fill",
        "([CC)V",
        vec![chars, JValue::Int(0xd800)],
    )
    .unwrap();
    let get = |vm: &mut Vm, array, index| {
        vm.invoke_static(
            "Ljava/lang/reflect/Array;",
            "get",
            "(Ljava/lang/Object;I)Ljava/lang/Object;",
            vec![array, JValue::Int(index)],
        )
    };
    let boxed = get(&mut vm, chars, 1).unwrap();
    assert!(matches!(payload(&vm, boxed), Some(Native::CharBox(0xd800))));
    let refs = alloc_arr(&mut vm, "Ljava/lang/Object;", 2, || {
        ArrayData::Obj(vec![boxed, JValue::Null])
    })
    .unwrap();
    assert_eq!(get(&mut vm, refs, 0).unwrap().as_obj(), boxed.as_obj());
    assert!(get(&mut vm, refs, 1).unwrap().is_null_ref());
    for (array, index) in [(chars, -1), (chars, 2), (boxed, 0), (JValue::Null, 0)] {
        assert!(get(&mut vm, array, index).is_err());
    }
}

fn executable(vm: &Vm, object: JValue) -> Option<&crate::vm::class::Method> {
    let (class, slot) = match payload(vm, object)? {
        Native::ReflectMethod { class, slot } | Native::ReflectConstructor { class, slot } => {
            (*class, *slot)
        }
        _ => return None,
    };
    vm.classes.get(class as usize)?.methods.get(slot as usize)
}

fn reflected_type(vm: &mut Vm, ty: u32) -> R {
    let desc = vm.str_of(ty);
    if desc.len() == 1 {
        return vm
            .primitive_class_obj(desc.as_bytes()[0])
            .map_err(nat_fatal);
    }
    let class = vm.ensure_class_by_desc_id(ty).map_err(nat_fatal)?;
    vm.class_obj(class).map_err(nat_fatal)
}

fn parameter_types(vm: &mut Vm, args: &[JValue]) -> R {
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

fn method_invoke(vm: &mut Vm, args: &[JValue]) -> R {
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

fn box_reflection_value(vm: &mut Vm, desc: &str, value: JValue) -> R {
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

fn invocation_target(vm: &mut Vm, cause: u32) -> NatErr {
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

fn allocate_serializable_guest(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(ClassOrPrim::Class(class)) = super::class::class_cop(vm, args[0]) else {
        return Err(iae(vm, "guest class required"));
    };
    let class = *class;
    let Some(ClassOrPrim::Class(base)) = super::class::class_cop(vm, args[1]) else {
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

fn public_constructor(vm: &mut Vm, args: &[JValue]) -> R {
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

fn class_get_declared_constructor(vm: &mut Vm, args: &[JValue]) -> R {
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
fn constructor_modifiers(vm: &mut Vm, args: &[JValue]) -> R {
    let (class, slot) = match payload(vm, args[0]) {
        Some(Native::ReflectConstructor { class, slot }) => (*class, *slot),
        _ => return Err(npe(vm)),
    };
    Ok(JValue::Int(
        vm.classes[class as usize].methods[slot as usize].access_flags as i32,
    ))
}
fn constructor_new_instance(vm: &mut Vm, args: &[JValue]) -> R {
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

fn array_new_instance(vm: &mut Vm, args: &[JValue]) -> R {
    let count = int_of(vm, args[1]);
    if count < 0 {
        return Err(NatErr::Throw(vm.err_neg_arr_size()));
    }
    if count > 1_000_000 {
        return Err(NatErr::Fatal(crate::vm::error::JvmError::Resolution(
            "array exceeds runtime limit".into(),
        )));
    }
    let descriptor = match payload(vm, args[0]) {
        Some(Native::ClassObj(ClassOrPrim::Class(class))) => vm
            .str_of(vm.classes[*class as usize].descriptor)
            .to_string(),
        Some(Native::ClassObj(ClassOrPrim::Primitive(code))) if *code != b'V' => {
            (*code as char).to_string()
        }
        _ => return Err(npe(vm)),
    };
    alloc_arr(vm, &descriptor, count as usize, || {
        ArrayData::new(&descriptor, count as usize)
    })
}

pub(crate) fn class_get_declared_field(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::ClassObj(ClassOrPrim::Class(cid)));
    let cid = *cid;
    let name = jstr(vm, args[1])?;
    if vm.class_has_instance_fields(cid) && vm.class_field_offset(cid, &name).is_none() {
        return Err(NatErr::Throw(vm.throwable_of(
            "Ljava/lang/NoSuchFieldException;",
            format!("{} on {}.", name, vm.class_desc_str(cid)),
        )));
    }
    let name_id = vm.intern(&name);
    alloc(
        vm,
        "Ljava/lang/reflect/Field;",
        Native::Field {
            class: cid,
            name: name_id,
        },
    )
}

// Reflective handles allocated with native payloads start with no field
// storage. This flag is metadata only; it never grants host permissions.
fn accessible_override(vm: &mut Vm, args: &[JValue]) -> R {
    let flag = vm.instance_field(args[0].as_obj(), "override");
    Ok(JValue::Int(i32::from(matches!(flag, Some(JValue::Int(1))))))
}

pub(crate) fn accessible_set_accessible(vm: &mut Vm, args: &[JValue]) -> R {
    let id = args[0].as_obj();
    let enabled = JValue::Int(i32::from(bool_of(vm, args[1])));
    let obj = &mut vm.arena.objects[id as usize];
    if obj.fields.is_empty() {
        obj.fields.push(JValue::Int(0));
    }
    vm.instance_field_set(id, "override", enabled);
    Ok(JValue::Null)
}

fn field_targets(vm: &Vm, field: JValue) -> Option<(u32, u32)> {
    match payload(vm, field) {
        Some(Native::Field { class, name }) => Some((*class, *name)),
        _ => None,
    }
}

pub(crate) fn field_set(vm: &mut Vm, args: &[JValue]) -> R {
    let Some((class, name)) = field_targets(vm, args[0]) else {
        return Err(npe(vm));
    };
    let name_str = vm.str_of(name).to_string();
    if !vm.class_has_instance_fields(class) {
        return Ok(JValue::Null);
    }
    let value = if let Ok(meta) = field_metadata(vm, args[0]) {
        let desc = vm.dex_at(meta.dex).type_descriptor(meta.field_type);
        unbox_exact(vm, desc, args[2]).unwrap_or(args[2])
    } else {
        args[2]
    };
    let JValue::Obj(target) = args[1] else {
        return Err(npe(vm));
    };
    let ok = vm.instance_field_set(target, &name_str, value);
    if !ok {
        return Err(NatErr::Throw(vm.throwable_of(
            "Ljava/lang/NoSuchFieldException;",
            format!("{} on {}.", name_str, vm.class_desc_str(class)),
        )));
    }
    Ok(JValue::Null)
}

pub(crate) fn field_get(vm: &mut Vm, args: &[JValue]) -> R {
    let Some((class, name)) = field_targets(vm, args[0]) else {
        return Err(npe(vm));
    };
    let name_str = vm.str_of(name).to_string();
    if !vm.class_has_instance_fields(class) {
        return Ok(JValue::Null);
    }
    let JValue::Obj(target) = args[1] else {
        return Err(npe(vm));
    };
    match vm.instance_field(target, &name_str) {
        Some(value) => {
            let Ok(meta) = field_metadata(vm, args[0]) else {
                return Ok(value);
            };
            let desc = vm
                .dex_at(meta.dex)
                .type_descriptor(meta.field_type)
                .to_owned();
            box_reflection_value(vm, &desc, value)
        }
        None => Err(NatErr::Throw(vm.throwable_of(
            "Ljava/lang/NoSuchFieldException;",
            format!("{} on {}.", name_str, vm.class_desc_str(class)),
        ))),
    }
}

fn primitive_field(vm: &mut Vm, a: &[JValue], allowed: &[&str]) -> R {
    let meta = field_metadata(vm, a[0])?;
    let desc = vm.dex_at(meta.dex).type_descriptor(meta.field_type);
    if !allowed.contains(&desc) {
        return Err(iae(vm, "incompatible primitive field type"));
    }
    let value = field_get(vm, a)?;
    if value.is_null_ref() {
        return Err(iae(vm, "missing primitive field"));
    }
    Ok(JValue::Int(int_of(vm, value)))
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/lang/Class;"]
        instance "getMethods" "()[Ljava/lang/reflect/Method;" => rooted_native!(public_methods);
        instance "getConstructor" "([Ljava/lang/Class;)Ljava/lang/reflect/Constructor;" => rooted_native!(public_constructor);
        instance "getField" "(Ljava/lang/String;)Ljava/lang/reflect/Field;" => rooted_native!(class_get_field);
    ["Ljava/lang/reflect/InvocationTargetException;"]
        instance "getTargetException" "()Ljava/lang/Throwable;" => super::throwable::throwable_get_cause;
    ["Ljava/lang/reflect/Field;"]
        instance "getBoolean" "(Ljava/lang/Object;)Z" => |vm,a| primitive_field(vm,a,&["Z"]);
        instance "getInt" "(Ljava/lang/Object;)I" => |vm,a| primitive_field(vm,a,&["B","C","S","I"]);
    ["Ljava/lang/reflect/AccessibleObject;"] instance "isAccessible" "()Z" => accessible_override;
    ["Ljava/lang/Class;"] instance "getDeclaredFields" "()[Ljava/lang/reflect/Field;" => rooted_native!(class_get_declared_fields);
    ["Ljava/lang/reflect/Field;"]
        instance "getType" "()Ljava/lang/Class;" => field_type;
        instance "getGenericType" "()Ljava/lang/reflect/Type;" => rooted_native!(field_generic_type);
        instance "getModifiers" "()I" => |vm, args| Ok(JValue::Int(field_metadata(vm, args[0])?.modifiers as i32));
        instance "isSynthetic" "()Z" => |vm, args| {
            let modifiers = field_metadata(vm, args[0])?.modifiers;
            Ok(JValue::Int(i32::from(modifiers & crate::vm::class::ACC_SYNTHETIC != 0)))
        };
        instance "getAnnotation" "(Ljava/lang/Class;)Ljava/lang/annotation/Annotation;" => rooted_native!(field_annotation);
        instance "getDeclaredAnnotations" "()[Ljava/lang/annotation/Annotation;" => rooted_native!(field_declared_annotations);
        instance "getAnnotations" "()[Ljava/lang/annotation/Annotation;" => rooted_native!(field_declared_annotations);
        instance "getDeclaringClass" "()Ljava/lang/Class;" => field_declaring_class;
    ["Ljava/lang/Class;"]
        instance "getMethod" "(Ljava/lang/String;[Ljava/lang/Class;)Ljava/lang/reflect/Method;" => |vm, args| find_method(vm, args, false);
        instance "getDeclaredMethod" "(Ljava/lang/String;[Ljava/lang/Class;)Ljava/lang/reflect/Method;" =>
            |vm, args| find_method(vm, args, true);
        instance "getDeclaredMethods" "()[Ljava/lang/reflect/Method;" => rooted_native!(declared_methods);
        instance "getEnclosingMethod" "()Ljava/lang/reflect/Method;" => |vm, args| enclosing_executable(vm, args, false);
        instance "getEnclosingConstructor" "()Ljava/lang/reflect/Constructor;" => |vm, args| enclosing_executable(vm, args, true);
    ["Ljava/lang/reflect/Method;"]
        instance "getName" "()Ljava/lang/String;" => method_name;
        instance "getDeclaredAnnotations" "()[Ljava/lang/annotation/Annotation;" => rooted_native!(executable_declared_annotations);
        instance "getAnnotations" "()[Ljava/lang/annotation/Annotation;" => rooted_native!(executable_declared_annotations);
        instance "isSynthetic" "()Z" => |vm, args| executable_flag(vm, args, crate::vm::class::ACC_SYNTHETIC);
        instance "isBridge" "()Z" => |vm, args| executable_flag(vm, args, 0x40);
        instance "getDeclaringClass" "()Ljava/lang/Class;" => |vm, args| {
            let Some(method) = executable(vm, args[0]) else { return Err(npe(vm)); };
            vm.class_obj(method.class).map_err(nat_fatal)
        };
        instance "getModifiers" "()I" => |vm, args| {
            let Some(method) = executable(vm, args[0]) else { return Err(npe(vm)); };
            Ok(JValue::Int(method.access_flags as i32))
        };
        instance "getReturnType" "()Ljava/lang/Class;" => |vm, args| {
            let Some(method) = executable(vm, args[0]) else { return Err(npe(vm)); };
            reflected_type(vm, method.ret)
        };
        instance "getParameterTypes" "()[Ljava/lang/Class;" => rooted_native!(parameter_types);
        instance "invoke" "(Ljava/lang/Object;[Ljava/lang/Object;)Ljava/lang/Object;" => rooted_native!(method_invoke);
    ["Ljava/io/ObjectInputStream;"]
        static "newInstance" "(Ljava/lang/Class;Ljava/lang/Class;)Ljava/lang/Object;" => rooted_native!(allocate_serializable_guest);
    ["Ljava/lang/Class;"] instance "getFields" "()[Ljava/lang/reflect/Field;" => class_get_fields;
    ["Ljava/lang/reflect/Field;"]
        instance "getName" "()Ljava/lang/String;" => |vm, args| {
            let name = require_payload!(vm, args[0] => Native::Field { name, .. } => vm.str_of(*name).to_string());
            Ok(new_str(vm, &name))
        };
    ["Ljava/lang/reflect/Modifier;"]
        static "isPublic" "(I)Z" => |vm, args| Ok(JValue::Int(i32::from(int_of(vm, args[0]) & 1 != 0)));
        static "isPrivate" "(I)Z" => |vm, args| Ok(JValue::Int(i32::from(int_of(vm, args[0]) & 2 != 0)));
        static "isProtected" "(I)Z" => |vm, args| Ok(JValue::Int(i32::from(int_of(vm, args[0]) & 4 != 0)));
        static "isStatic" "(I)Z" => |vm, args| Ok(JValue::Int(i32::from(int_of(vm, args[0]) & 8 != 0)));
        static "isFinal" "(I)Z" => |vm, args| Ok(JValue::Int(i32::from(int_of(vm, args[0]) & 16 != 0)));
        static "isSynchronized" "(I)Z" => |vm, args| Ok(JValue::Int(i32::from(int_of(vm, args[0]) & 32 != 0)));
        static "isVolatile" "(I)Z" => |vm, args| Ok(JValue::Int(i32::from(int_of(vm, args[0]) & 64 != 0)));
        static "isTransient" "(I)Z" => |vm, args| Ok(JValue::Int(i32::from(int_of(vm, args[0]) & 128 != 0)));
        static "isNative" "(I)Z" => |vm, args| Ok(JValue::Int(i32::from(int_of(vm, args[0]) & 256 != 0)));
        static "isInterface" "(I)Z" => |vm, args| Ok(JValue::Int(i32::from(int_of(vm, args[0]) & 512 != 0)));
        static "isAbstract" "(I)Z" => |vm, args| Ok(JValue::Int(i32::from(int_of(vm, args[0]) & 1024 != 0)));
        static "isStrict" "(I)Z" => |vm, args| Ok(JValue::Int(i32::from(int_of(vm, args[0]) & 2048 != 0)));
    ["Ljava/lang/Class;"]
        instance "getDeclaredConstructor" "([Ljava/lang/Class;)Ljava/lang/reflect/Constructor;" => class_get_declared_constructor;
    ["Ljava/lang/reflect/Constructor;"]
        instance "getModifiers" "()I" => constructor_modifiers;
        instance "getDeclaredAnnotations" "()[Ljava/lang/annotation/Annotation;" => rooted_native!(executable_declared_annotations);
        instance "getAnnotations" "()[Ljava/lang/annotation/Annotation;" => rooted_native!(executable_declared_annotations);
        instance "newInstance" "([Ljava/lang/Object;)Ljava/lang/Object;" => constructor_new_instance;
    ["Ljava/lang/reflect/Array;"] static "newInstance" "(Ljava/lang/Class;I)Ljava/lang/Object;" => array_new_instance;
    ["Ljava/lang/Class;"] instance "getDeclaredField" "(Ljava/lang/String;)Ljava/lang/reflect/Field;" => class_get_declared_field;
    ["Ljava/lang/reflect/AccessibleObject;"] instance "setAccessible" ["(Z)V", "(Z)Z"] => accessible_set_accessible;
    ["Ljava/lang/reflect/Field;"]
        instance "set" "(Ljava/lang/Object;Ljava/lang/Object;)V" => field_set;
        instance "get" "(Ljava/lang/Object;)Ljava/lang/Object;" => field_get;
    ["Ljava/lang/Class;"]
        instance "getConstructors" "()[Ljava/lang/reflect/Constructor;" => public_constructors;
        instance "getDeclaredConstructors" "()[Ljava/lang/reflect/Constructor;" => declared_constructors;
    ["Ljava/lang/reflect/Constructor;"]
        instance "getParameterTypes" "()[Ljava/lang/Class;" => rooted_native!(parameter_types);
        instance "isVarArgs" "()Z" => executable_is_var_args;
    ["Ljava/lang/reflect/Method;"] instance "isVarArgs" "()Z" => executable_is_var_args;
    // Annotation queries are declarative metadata; host shims carry none.
    ["Ljava/lang/reflect/AccessibleObject;"] instance "isAnnotationPresent" "(Ljava/lang/Class;)Z" => return_int::<0>;
    ["Ljava/lang/reflect/Method;"]
        instance "isAnnotationPresent" "(Ljava/lang/Class;)Z" => return_int::<0>;
        instance "getAnnotation" "(Ljava/lang/Class;)Ljava/lang/annotation/Annotation;" => return_void;
    ["Ljava/lang/reflect/AccessibleObject;"] static "setAccessible" "([Ljava/lang/reflect/AccessibleObject;Z)V" => return_void;
    ["Ljava/lang/reflect/Array;"]
        static "get" "(Ljava/lang/Object;I)Ljava/lang/Object;" => array_get;
        static "getLength" "(Ljava/lang/Object;)I" => |vm, args| Ok(JValue::Int(reflected_array(vm, args[0], ArrayData::len)? as i32));
};

#[test]
fn public_lookup_filters_nonpublic_members_and_preserves_throwable_target() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let cid = vm.ensure_class_by_desc("Ljava/lang/Object;").unwrap();
    let object = vm.class_obj(cid).unwrap();
    let constructor = vm.classes[cid as usize]
        .methods
        .iter()
        .position(|m| vm.str_of(m.name) == "<init>" && m.args.is_empty())
        .unwrap();
    vm.classes[cid as usize].methods[constructor].access_flags |= 1;
    public_constructor(&mut vm, &[object, JValue::Null]).unwrap();
    vm.classes[cid as usize].methods[constructor].access_flags &= !1;
    assert!(public_constructor(&mut vm, &[object, JValue::Null]).is_err());
    let name = vm.intern("member");
    let ty = vm.intern("I");
    vm.classes[cid as usize].instance_fields.push((name, ty, 1));
    let key = vm.alloc_string("member");
    class_get_field(&mut vm, &[object, key]).unwrap();
    vm.classes[cid as usize]
        .instance_fields
        .last_mut()
        .unwrap()
        .2 = 2;
    assert!(class_get_field(&mut vm, &[object, key]).is_err());
    let method = vm.classes[cid as usize]
        .methods
        .iter()
        .position(|m| vm.str_of(m.name) == "toString")
        .unwrap();
    vm.classes[cid as usize].methods[method].access_flags |= 1;
    let methods = public_methods(&mut vm, &[object]).unwrap();
    let Some(Native::Array(ArrayData::Obj(values))) = payload(&vm, methods) else {
        panic!()
    };
    assert!(values.iter().any(|v| matches!(payload(&vm, *v), Some(Native::ReflectMethod { slot, .. }) if *slot as usize == method)));
    let cause = vm.err_iae("cause");
    let NatErr::Throw(id) = invocation_target(&mut vm, cause) else {
        panic!()
    };
    assert_eq!(
        vm.invoke_virtual_args(
            JValue::Obj(id),
            "getTargetException",
            "()Ljava/lang/Throwable;",
            vec![]
        )
        .unwrap(),
        JValue::Obj(cause)
    );
}
