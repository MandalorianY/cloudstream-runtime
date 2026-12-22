//! Field lookup, metadata, access, and primitive wrappers.

use super::*;

pub(super) fn class_get_declared_fields(vm: &mut Vm, args: &[JValue]) -> R {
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

pub(super) struct FieldMetadata {
    dex: u32,
    class_def: usize,
    field: u32,
    field_type: u32,
    pub(super) modifiers: u32,
}

pub(super) fn field_metadata(vm: &mut Vm, field: JValue) -> Result<FieldMetadata, NatErr> {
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
        return Ok(super::super::class::prim_class_obj(vm, desc.as_bytes()[0]));
    }
    let class = vm
        .ensure_class_by_type(field.dex, field.field_type)
        .map_err(nat_fatal)?;
    vm.class_obj(class).map_err(nat_fatal)
}

pub(super) fn field_type(vm: &mut Vm, args: &[JValue]) -> R {
    let field = field_metadata(vm, args[0])?;
    raw_field_type(vm, &field)
}

pub(super) fn field_generic_type(vm: &mut Vm, args: &[JValue]) -> R {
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
                return super::super::generic_type::signature_type(vm, &signature);
            }
        }
    }
    raw_field_type(vm, &field)
}

pub(super) fn field_annotation(vm: &mut Vm, args: &[JValue]) -> R {
    let field = field_metadata(vm, args[0])?;
    let Some(ClassOrPrim::Class(annotation)) = super::super::class::class_cop(vm, args[1]) else {
        return Err(npe(vm));
    };
    let annotation = *annotation;
    let descriptor = vm.str_of(vm.classes[annotation as usize].descriptor);
    let dex = vm.dex_at(field.dex);
    match dex
        .field_annotation(&dex.classes[field.class_def], field.field, descriptor, 1)
        .map_err(|error| nat_fatal(JvmError::Resolution(error.to_string())))?
    {
        Some(elements) => {
            super::super::annotations::make_annotation(vm, annotation, field.dex, elements)
        }
        None => Ok(JValue::Null),
    }
}

pub(super) fn field_declaring_class(vm: &mut Vm, args: &[JValue]) -> R {
    let (class, _) = field_targets(vm, args[0]).ok_or_else(|| npe(vm))?;
    vm.class_obj(class).map_err(nat_fatal)
}

pub(super) fn field_declared_annotations(vm: &mut Vm, args: &[JValue]) -> R {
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
    super::super::annotations::annotation_array(vm, field.dex, annotations)
}

pub(super) fn class_get_field(vm: &mut Vm, args: &[JValue]) -> R {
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

pub(super) fn class_get_fields(vm: &mut Vm, args: &[JValue]) -> R {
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
pub(crate) fn class_get_declared_field(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::ClassObj(ClassOrPrim::Class(cid)));
    let cid = *cid;
    let name = jstr(vm, args[1])?;
    let declared_static = vm.classes[cid as usize]
        .static_fields
        .iter()
        .any(|((key, _), (owner, _))| *owner == cid && vm.str_of(*key) == name);
    if vm.class_has_instance_fields(cid)
        && vm.class_field_offset(cid, &name).is_none()
        && !declared_static
    {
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
pub(super) fn accessible_override(vm: &mut Vm, args: &[JValue]) -> R {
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

#[derive(Clone, Copy)]
pub(super) enum Primitive {
    Boolean,
    Int,
    Long,
}

// Keep the declared field identity: a subclass may hide a same-named field.
// Only real DEX metadata is eligible; never project host storage into reflection.
pub(super) fn primitive_field(vm: &mut Vm, a: &[JValue], kind: Primitive) -> R {
    use crate::vm::class::{ACC_FINAL, ACC_STATIC};
    use JValue::{Double, Float, Int, Long, Null, Obj};
    let meta = field_metadata(vm, a[0])?;
    let reference = vm.field_ref(meta.dex, meta.field).map_err(nat_fatal)?;
    let (owner, _) = field_targets(vm, a[0]).ok_or_else(|| npe(vm))?;
    let is_static = meta.modifiers & ACC_STATIC != 0;
    let slot = if is_static {
        None
    } else {
        let Obj(id) = a[1] else {
            return Err(npe(vm));
        };
        let receiver = vm.object_class(a[1]).ok_or_else(|| npe(vm))?;
        if !vm.is_assignable(receiver, owner).map_err(nat_fatal)? {
            return Err(iae(vm, "not an instance of the declaring class"));
        }
        let offset = vm
            .field_offset(owner, reference.name, reference.ty)
            .ok_or_else(|| iae(vm, "missing field slot"))?;
        Some((id, offset as usize))
    };
    if let Some(value) = a.get(2) {
        if meta.modifiers & ACC_FINAL != 0 && (is_static || accessible_override(vm, a)?.is_zero()) {
            return Err(guest_exception(
                vm,
                "Ljava/lang/IllegalAccessException;",
                "final field",
            ));
        }
        let stored = match (kind, vm.str_of(reference.ty), *value) {
            (Primitive::Boolean, "Z", Int(v)) => Int(i32::from(v != 0)),
            (Primitive::Long, "J", Long(v)) => Long(v),
            (Primitive::Long, "F", Long(v)) => Float(v as f32),
            (Primitive::Long, "D", Long(v)) => Double(v as f64),
            _ => return Err(iae(vm, "incompatible primitive field type")),
        };
        if let Some((id, offset)) = slot {
            let Some(dest) = vm.arena.get_mut(id).and_then(|o| o.fields.get_mut(offset)) else {
                return Err(iae(vm, "missing field slot"));
            };
            *dest = stored;
        } else {
            vm.static_field_put(reference, stored).map_err(nat_fatal)?;
        }
        return Ok(Null);
    }
    let raw = if let Some((id, offset)) = slot {
        vm.arena
            .get(id)
            .and_then(|o| o.fields.get(offset))
            .copied()
            .ok_or_else(|| iae(vm, "missing field slot"))?
    } else {
        vm.static_field_get(reference).map_err(nat_fatal)?
    };
    let integral = match (kind, vm.str_of(reference.ty), raw) {
        (Primitive::Boolean, "Z", Int(v)) => return Ok(Int(i32::from(v != 0))),
        (Primitive::Long, "J", Long(v)) => return Ok(Long(v)),
        (Primitive::Long | Primitive::Int, "B", Int(v)) => i32::from(v as i8),
        (Primitive::Long | Primitive::Int, "S", Int(v)) => i32::from(v as i16),
        (Primitive::Long | Primitive::Int, "C", Int(v)) => i32::from(v as u16),
        (Primitive::Long | Primitive::Int, "I", Int(v)) => v,
        _ => return Err(iae(vm, "incompatible primitive field type")),
    };
    Ok(if matches!(kind, Primitive::Long) {
        Long(i64::from(integral))
    } else {
        Int(integral)
    })
}
