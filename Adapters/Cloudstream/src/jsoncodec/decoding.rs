//! Map JSON to guest values, including coercion and cached field binding.
use super::*;
use std::rc::Rc;

pub(super) fn integer(value: &Value, accept_float: bool) -> Result<i64, &'static str> {
    if let Some(value) = value.as_i64() {
        return Ok(value);
    }
    if let Some(value) = value.as_str() {
        return value
            .trim()
            .parse()
            .map_err(|_| "JSON integer type mismatch");
    }
    if let Some(value) = value.as_f64().filter(|_| accept_float && value.is_f64()) {
        let value = value.trunc();
        if value >= i64::MIN as f64 && value < -(i64::MIN as f64) {
            return Ok(value as i64);
        }
    }
    Err("JSON integer overflow or type mismatch")
}

fn floating_number(value: &Value) -> Result<f64, &'static str> {
    value
        .as_f64()
        .or_else(|| value.as_str()?.trim().parse().ok())
        .ok_or("JSON number type mismatch")
}

fn list_subclass_element(vm: &Vm, mut class: u32) -> Option<Ty> {
    while let Some(parent) = vm.classes[class as usize].superclass {
        if let Some(signature) = vm.generic_signature(class) {
            if let Ok(base) = parse_ty(&signature) {
                if let Some(element) = base.args.into_iter().next() {
                    return Some(element);
                }
            }
        }
        class = parent;
    }
    None
}

#[derive(Clone, Copy, Default)]
pub(super) struct DecodeFeatures {
    pub(super) empty_array_as_null: bool,
    pub(super) empty_string_as_null: bool,
    pub(super) accept_float_as_int: bool,
    pub(super) accept_single_value_as_array: bool,
}

pub(super) fn decode(
    vm: &mut Vm,
    value: Value,
    ty: &Ty,
    depth: usize,
    features: DecodeFeatures,
) -> Result<JValue, NatErr> {
    decode_value(
        vm,
        value,
        ty,
        depth,
        features,
        &mut HashMap::new(),
        &str::to_owned,
    )
}

// Metadata belongs to one JSON read: class IDs are local to the guest VM.
pub(super) type DecodeSchemas = HashMap<u32, Rc<Vec<DecodeField>>>;

pub(super) struct DecodeField {
    field: Field,
    shared: bool,
}

fn decode_fields(
    vm: &Vm,
    cid: u32,
    schemas: &mut DecodeSchemas,
) -> Result<Rc<Vec<DecodeField>>, NatErr> {
    if let Some(schema) = schemas.get(&cid) {
        return Ok(schema.clone());
    }
    // Only the last field for an alias may move the JSON subtree out of the map.
    let mut names = std::collections::HashSet::new();
    let mut plan: Vec<_> = fields(vm, cid)?
        .into_iter()
        .rev()
        .filter(|field| field.flags & 0x80 == 0)
        .map(|field| {
            let mut shared = !names.insert(field.json_name.clone());
            for alias in &field.input_aliases {
                shared |= !names.insert(alias.clone());
            }
            DecodeField { shared, field }
        })
        .collect();
    plan.reverse();
    let schema = Rc::new(plan);
    // Keep the cache small even when decoding heterogeneous guest graphs.
    if schemas.len() < 8 && schema.len() <= 128 {
        schemas.insert(cid, schema.clone());
    }
    Ok(schema)
}

pub(super) fn decode_value(
    vm: &mut Vm,
    value: Value,
    ty: &Ty,
    depth: usize,
    features: DecodeFeatures,
    schemas: &mut DecodeSchemas,
    field_path: &dyn Fn(&str) -> String,
) -> Result<JValue, NatErr> {
    if depth > 48 {
        return Err(error("JSON nesting limit"));
    }
    if value.is_null() {
        return Ok(JValue::Null);
    }
    let collection = matches!(
        ty.desc.as_str(),
        "Ljava/util/List;" | "Ljava/util/ArrayList;" | "Ljava/util/Collection;"
    );
    if ty.desc.starts_with('L') && ty.desc != "Ljava/lang/Object;" {
        if features.empty_array_as_null
            && !collection
            && value.as_array().is_some_and(Vec::is_empty)
        {
            return Ok(JValue::Null);
        }
        if features.empty_string_as_null
            && ty.desc != "Ljava/lang/String;"
            && value.as_str() == Some("")
        {
            return Ok(JValue::Null);
        }
    }
    // Build the field path only on error; never turn a VM limit or a lookup failure into guest input.
    let scalar_error = |vm: &mut Vm, reason: &str| {
        let class = if value.is_string() {
            "Lcom/fasterxml/jackson/databind/exc/InvalidFormatException;"
        } else {
            "Lcom/fasterxml/jackson/databind/exc/MismatchedInputException;"
        };
        NatErr::Throw(vm.throwable_of(class, field_path(reason)))
    };
    match ty.desc.as_str() {
        "Ljava/lang/String;" => {
            let s = match value {
                Value::String(s) => s,
                Value::Number(_) | Value::Bool(_) => value.to_string(),
                _ => return Err(scalar_error(vm, "JSON string type mismatch")),
            };
            return Ok(vm.alloc_owned_string(s));
        }
        "I" | "S" | "B" | "Ljava/lang/Integer;" => {
            let n = integer(&value, features.accept_float_as_int)
                .and_then(|n| i32::try_from(n).map_err(|_| "JSON integer overflow"))
                .map_err(|reason| scalar_error(vm, reason))?;
            return if ty.desc == "Ljava/lang/Integer;" {
                alloc(vm, &ty.desc, Native::IntBox(n))
            } else {
                Ok(JValue::Int(n))
            };
        }
        "J" | "Ljava/lang/Long;" => {
            let n = integer(&value, features.accept_float_as_int)
                .map_err(|reason| scalar_error(vm, reason))?;
            return if ty.desc == "J" {
                Ok(JValue::Long(n))
            } else {
                alloc(vm, &ty.desc, Native::LongBox(n))
            };
        }
        "D" | "F" | "Ljava/lang/Double;" | "Ljava/lang/Float;" => {
            let n = floating_number(&value).map_err(|reason| scalar_error(vm, reason))?;
            return match ty.desc.as_str() {
                "D" => Ok(JValue::Double(n)),
                "F" => Ok(JValue::Float(n as f32)),
                "Ljava/lang/Double;" => alloc(vm, &ty.desc, Native::DoubleBox(n)),
                _ => alloc(vm, &ty.desc, Native::FloatBox(n as f32)),
            };
        }
        "Z" | "Ljava/lang/Boolean;" => {
            let b = value
                .as_bool()
                .ok_or_else(|| scalar_error(vm, "JSON boolean type mismatch"))?;
            return if ty.desc == "Z" {
                Ok(JValue::Int(i32::from(b)))
            } else {
                alloc(vm, &ty.desc, Native::BoolBox(b))
            };
        }
        "Ljava/util/List;" | "Ljava/util/ArrayList;" | "Ljava/util/Collection;" => {
            let list = match value {
                Value::Array(list) => list,
                single if features.accept_single_value_as_array => vec![single],
                _ => return Err(type_mismatch(vm, ty, "array")),
            };
            if list.len() > 20_000 {
                return Err(error("JSON collection limit"));
            }
            let default = Ty {
                desc: "Ljava/lang/Object;".into(),
                args: vec![],
            };
            let element = ty.args.first().unwrap_or(&default);
            let mut out = Vec::new();
            for v in list {
                out.push(decode_value(
                    vm,
                    v,
                    element,
                    depth + 1,
                    features,
                    schemas,
                    field_path,
                )?);
            }
            return alloc(vm, "Ljava/util/ArrayList;", Native::List(out));
        }
        "Ljava/util/Map;" | "Ljava/util/HashMap;" | "Ljava/util/LinkedHashMap;" => {
            let Value::Object(map) = value else {
                return Err(type_mismatch(vm, ty, "object"));
            };
            if map.len() > 20_000 {
                return Err(error("JSON map limit"));
            }
            let default = Ty {
                desc: "Ljava/lang/Object;".into(),
                args: vec![],
            };
            let element = ty.args.get(1).unwrap_or(&default);
            let mut out = Vec::new();
            for (k, v) in map {
                let key = vm.alloc_owned_string(k);
                out.push((
                    key,
                    decode_value(vm, v, element, depth + 1, features, schemas, field_path)?,
                ));
            }
            return alloc(vm, "Ljava/util/LinkedHashMap;", Native::Map(out));
        }
        "Ljava/lang/Object;" => {
            let dynamic = match &value {
                Value::String(_) => "Ljava/lang/String;",
                Value::Bool(_) => "Ljava/lang/Boolean;",
                Value::Number(n) if n.is_i64() => "Ljava/lang/Long;",
                Value::Number(_) => "Ljava/lang/Double;",
                Value::Array(_) => "Ljava/util/List;",
                Value::Object(_) => "Ljava/util/Map;",
                _ => return Ok(JValue::Null),
            };
            return decode_value(
                vm,
                value,
                &Ty {
                    desc: dynamic.into(),
                    args: vec![],
                },
                depth + 1,
                features,
                schemas,
                field_path,
            );
        }
        _ => {}
    }
    let cid = vm.ensure_class_by_desc(&ty.desc).map_err(NatErr::Fatal)?;
    if let Value::String(name) = &value {
        let base = vm
            .ensure_class_by_desc("Ljava/lang/Enum;")
            .map_err(NatErr::Fatal)?;
        if vm.is_assignable(cid, base).map_err(NatErr::Fatal)? {
            let class = vm.class_obj(cid).map_err(NatErr::Fatal)?;
            let name = vm.alloc_string(name);
            return vm
                .invoke_static(
                    "Ljava/lang/Enum;",
                    "valueOf",
                    "(Ljava/lang/Class;Ljava/lang/String;)Ljava/lang/Enum;",
                    vec![class, name],
                )
                .map_err(|e| match e {
                    JvmError::Uncaught(_) => type_mismatch(vm, ty, "known enum name"),
                    other => NatErr::Fatal(other),
                });
        }
    }
    let object = vm.alloc_instance(cid).map_err(NatErr::Fatal)?;
    // Jackson supports default construction plus field properties; execute defaults when supplied.
    let name = vm.intern("<init>");
    let sig = vm.intern("()V");
    let has_default_constructor = vm.classes[cid as usize].dispatch.contains_key(&(name, sig));
    if has_default_constructor {
        vm.invoke_virtual_args(JValue::Obj(object), "<init>", "()V", vec![])
            .map_err(NatErr::Fatal)?;
    }
    if let Value::Array(values) = value {
        let array_list = vm
            .ensure_class_by_desc("Ljava/util/ArrayList;")
            .map_err(NatErr::Fatal)?;
        if !vm.is_assignable(cid, array_list).map_err(NatErr::Fatal)? {
            return Err(type_mismatch(vm, ty, "object"));
        }
        if values.len() > 20_000 {
            return Err(error("JSON collection limit"));
        }
        let element = ty
            .args
            .first()
            .cloned()
            .or_else(|| list_subclass_element(vm, cid))
            .unwrap_or(Ty {
                desc: "Ljava/lang/Object;".into(),
                args: vec![],
            });
        for value in values {
            let value = decode_value(
                vm,
                value,
                &element,
                depth + 1,
                features,
                schemas,
                field_path,
            )?;
            vm.invoke_virtual_args(
                JValue::Obj(object),
                "add",
                "(Ljava/lang/Object;)Z",
                vec![value],
            )
            .map_err(NatErr::Fatal)?;
        }
        return Ok(JValue::Obj(object));
    }
    let Value::Object(mut map) = value else {
        return Err(type_mismatch(vm, ty, "object"));
    };
    let definitions = decode_fields(vm, cid, schemas)?;
    for DecodeField { field: f, shared } in definitions.iter() {
        // Release each parsed subtree as it becomes guest data. Preserve repeated
        // aliases while moving the common single-owner case without string copies.
        let value = std::iter::once(&f.json_name)
            .chain(&f.input_aliases)
            .find_map(|key| {
                if *shared {
                    map.get(key).cloned()
                } else {
                    map.remove(key)
                }
            });
        if f.required && value.as_ref().is_none_or(Value::is_null) {
            return Err(type_mismatch(
                vm,
                ty,
                &format!("non-null field {}", f.json_name),
            ));
        }
        if let Some(value) = value {
            let here = |message: &str| {
                format!(
                    "JSON field {}.{} ({}) : {message}",
                    ty.desc, f.json_name, f.ty.desc
                )
            };
            let v = decode_value(vm, value, &f.ty, depth + 1, features, schemas, &|message| {
                field_path(&here(message))
            })
            .map_err(|e| match e {
                NatErr::Fatal(JvmError::Resolution(message)) => error(here(&message)),
                other => other,
            })?;
            let field = vm.arena.objects[object as usize]
                .fields
                .get_mut(f.offset)
                .ok_or_else(|| error("invalid field storage"))?;
            *field = v;
        }
    }
    if !has_default_constructor {
        if let Some((signature, parameters)) = constructor::delegated_constructor(vm, cid) {
            let arguments = parameters
                .iter()
                .map(|name| {
                    vm.instance_field_id(object, name)
                        .map(|(_, value)| value)
                        .ok_or_else(|| error("invalid constructor field"))
                })
                .collect::<Result<Vec<_>, _>>()?;
            vm.invoke_virtual_args(JValue::Obj(object), "<init>", &signature, arguments)
                .map_err(NatErr::Fatal)?;
        }
    }
    Ok(JValue::Obj(object))
}
