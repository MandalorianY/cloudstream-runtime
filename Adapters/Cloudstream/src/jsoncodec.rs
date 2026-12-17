//! Bounded, annotation-driven JSON mapping for guest Kotlin/JVM data models.
//! Host implementation of ObjectMapper entry points; provider code remains DEX.
use crate::annotations;
use dexvm::dex::insn::Insn;
use dexvm::vm::error::JvmError;
use dexvm::vm::object::{ArrayData, ClassOrPrim, Native};
use dexvm::vm::value::JValue;
use dexvm::vm::{NatErr, NativeEntry, Vm};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::rc::Rc;
#[derive(Clone, Debug)]
struct Ty {
    desc: String,
    args: Vec<Ty>,
}
fn parse_ty(s: &str) -> Result<Ty, String> {
    fn next(b: &[u8], p: &mut usize) -> Result<Ty, String> {
        while matches!(b.get(*p), Some(b'+') | Some(b'-')) {
            *p += 1;
        }
        let start = *p;
        let head = *b.get(*p).ok_or("missing JSON type")?;
        *p += 1;
        if head == b'L' {
            while !matches!(b.get(*p), None | Some(b';') | Some(b'<')) {
                *p += 1;
            }
            let mut desc = String::from_utf8(b[start..*p].to_vec()).map_err(|_| "invalid type")?;
            desc.push(';');
            let mut args = Vec::new();
            if b.get(*p) == Some(&b'<') {
                *p += 1;
                while b.get(*p) != Some(&b'>') {
                    if args.len() > 32 {
                        return Err("type limit".into());
                    }
                    args.push(next(b, p)?);
                }
                *p += 1;
            }
            if b.get(*p) != Some(&b';') {
                return Err("invalid object type".into());
            }
            *p += 1;
            Ok(Ty { desc, args })
        } else if head == b'[' {
            let elem = next(b, p)?;
            Ok(Ty {
                desc: format!("[{}", elem.desc),
                args: vec![elem],
            })
        } else if head == b'*' {
            Ok(Ty {
                desc: "Ljava/lang/Object;".into(),
                args: vec![],
            })
        } else {
            Ok(Ty {
                desc: String::from_utf8(vec![head]).map_err(|_| "invalid type")?,
                args: vec![],
            })
        }
    }
    next(s.as_bytes(), &mut 0)
}
fn error(text: impl Into<String>) -> NatErr {
    NatErr::Fatal(JvmError::Resolution(text.into()))
}
// A response shape mismatch must reach the guest's Jackson catch block.
// VM limits and resolution failures remain fatal.
fn type_mismatch(vm: &mut Vm, ty: &Ty, expected: &str) -> NatErr {
    NatErr::Throw(vm.throwable_of(
        "Lcom/fasterxml/jackson/databind/exc/MismatchedInputException;",
        format!("Expected a JSON {expected} for {}", ty.desc),
    ))
}
fn alloc(vm: &mut Vm, desc: &str, payload: Native) -> Result<JValue, NatErr> {
    let cid = vm.ensure_class_by_desc(desc).map_err(NatErr::Fatal)?;
    Ok(JValue::Obj(vm.arena.alloc(cid, vec![], Some(payload))))
}
fn text(vm: &Vm, v: JValue) -> Result<&str, NatErr> {
    if let JValue::Obj(id) = v {
        if let Some(Native::Str(s)) = &vm.arena.objects[id as usize].native {
            return Ok(s.as_str());
        }
    }
    Err(error("expected JSON string"))
}
#[derive(Clone)]
struct Field {
    name: String,
    json_name: String,
    ty: Ty,
    offset: usize,
    flags: u32,
}
fn fields(vm: &Vm, cid: u32) -> Result<Vec<Field>, NatErr> {
    let cls = &vm.classes[cid as usize];
    let desc = vm.str_of(cls.descriptor);
    let mut by_name: HashMap<String, (String, Option<String>)> = HashMap::new();
    if let Some((di, index)) = vm.class_location(desc) {
        let dex = vm.dex_at(di);
        let meta = annotations::metadata(dex, index).map_err(|e| error(e.to_string()))?;
        if let Some(data) = dex
            .loaded_class_data(index)
            .map_err(|e| error(e.to_string()))?
        {
            let mut getter_properties = annotations::getter_properties(dex, &data, &meta)
                .map_err(|e| error(e.to_string()))?;
            for f in &data.instance_fields {
                let fid = dex.fields.at(f.field_idx as usize);
                let name = dex.strings[fid.name as usize].to_string();
                let a = meta
                    .fields
                    .get(&f.field_idx)
                    .map(Vec::as_slice)
                    .unwrap_or(&[]);
                by_name.insert(
                    name.clone(),
                    (
                        annotations::property(dex, a)
                            .or_else(|| getter_properties.remove(&f.field_idx))
                            .unwrap_or(name),
                        annotations::signature(dex, a),
                    ),
                );
            }
            // Constructor parameter annotations map to fields through actual iput bytecode.
            for m in &data.direct_methods {
                let method = dex.methods.at(m.method_idx as usize);
                if &dex.strings[method.name as usize] != "<init>" {
                    continue;
                }
                let Some(code) = &m.code else {
                    continue;
                };
                let Some(params) = meta.parameters.get(&m.method_idx) else {
                    continue;
                };
                let mut aliases = HashMap::new();
                let mut reg = code.registers_size - code.ins_size + 1;
                for (i, ty) in dex
                    .protos
                    .at(method.proto as usize)
                    .params
                    .iter()
                    .enumerate()
                {
                    aliases.insert(reg as u16, i);
                    reg += if matches!(dex.type_descriptor(*ty), "J" | "D") {
                        2
                    } else {
                        1
                    };
                }
                for ins in code
                    .decoded()
                    .map_err(|e| error(e.to_string()))?
                    .insns
                    .iter()
                {
                    match ins {
                        Insn::Move(dst, src) | Insn::MoveWide(dst, src) => {
                            if let Some(i) = aliases.get(src).copied() {
                                aliases.insert(*dst as u16, i);
                            } else {
                                aliases.remove(&(*dst as u16));
                            }
                        }
                        Insn::IPut(src, _, field)
                        | Insn::IPutObj(src, _, field)
                        | Insn::IPutWide(src, _, field) => {
                            if let Some(a) =
                                aliases.get(&(*src as u16)).and_then(|i| params.get(*i))
                            {
                                if let Some(name) = annotations::property(dex, a) {
                                    let field_name = dex.strings
                                        [dex.fields.at(*field as usize).name as usize]
                                        .to_string();
                                    by_name
                                        .entry(field_name.clone())
                                        .and_modify(|v| v.0 = name.clone())
                                        .or_insert((name, None));
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    cls.instance_fields
        .iter()
        .enumerate()
        .map(|(offset, (n, t, flags))| {
            let name = vm.str_of(*n).to_string();
            let (json_name, sig) = by_name.get(&name).cloned().unwrap_or((name.clone(), None));
            Ok(Field {
                name,
                json_name,
                ty: parse_ty(sig.as_deref().unwrap_or(vm.str_of(*t))).map_err(error)?,
                offset,
                flags: *flags,
            })
        })
        .collect()
}
mod constructor;
mod encoding;
pub(crate) use encoding::bounded_bytes as encode_bounded_bytes;
pub fn encode_bytes(vm: &Vm, value: JValue, depth: usize) -> Result<Vec<u8>, NatErr> {
    encoding::bytes(vm, value, depth)
}
pub fn encode(vm: &Vm, value: JValue, depth: usize) -> Result<Value, NatErr> {
    serde_json::from_slice(&encode_bytes(vm, value, depth)?).map_err(|e| error(e.to_string()))
}
/// Jackson's default scalar coercion accepts numeric strings and truncates floating numbers.
/// Check the range before casting: Rust's saturating casts would silently hide overflow.
fn integer(value: &Value, accept_float: bool) -> Result<i64, &'static str> {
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
struct DecodeFeatures {
    empty_array_as_null: bool,
    empty_string_as_null: bool,
    accept_float_as_int: bool,
    accept_single_value_as_array: bool,
}

fn decode(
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
type DecodeSchemas = HashMap<u32, Rc<Vec<DecodeField>>>;

struct DecodeField {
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
        .map(|field| DecodeField {
            shared: !names.insert(field.json_name.clone()),
            field,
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

fn decode_value(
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
        let value = if *shared {
            map.get(&f.json_name).cloned()
        } else {
            map.remove(&f.json_name)
        };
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
fn write(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let bytes = encode_bytes(vm, args[1], 0)?;
    let value = String::from_utf8(bytes).map_err(|e| error(e.to_string()))?;
    Ok(vm.alloc_owned_string(value))
}
fn read(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let input = text(vm, args[1])?;
    if input.len() > 8 * 1024 * 1024 {
        return Err(error("JSON input limit"));
    }
    let ty = match args[2] {
        JValue::Obj(id) => match &vm.arena.objects[id as usize].native {
            Some(Native::ClassObj(ClassOrPrim::Class(cid))) => {
                parse_ty(vm.str_of(vm.classes[*cid as usize].descriptor)).map_err(error)?
            }
            Some(Native::Type { desc }) => parse_ty(desc).map_err(error)?,
            _ => {
                let cid = vm.arena.objects[id as usize].class;
                let signature = vm
                    .generic_signature(cid)
                    .ok_or_else(|| error("JSON type reference metadata missing"))?;
                let reference = parse_ty(&signature).map_err(error)?;
                reference
                    .args
                    .first()
                    .cloned()
                    .ok_or_else(|| error("JSON type parameter missing"))?
            }
        },
        _ => return Err(error("JSON target type missing")),
    };
    // Delegate tree reads to the bundled mapper. Instantiating JsonNode
    // directly would leave an abstract object without path/get implementations.
    if ty.desc == "Lcom/fasterxml/jackson/databind/JsonNode;" {
        return vm
            .invoke_virtual_args(
                args[0],
                "readTree",
                "(Ljava/lang/String;)Lcom/fasterxml/jackson/databind/JsonNode;",
                vec![args[1]],
            )
            .map_err(|err| match err {
                JvmError::Uncaught(id) => NatErr::Throw(id),
                other => NatErr::Fatal(other),
            });
    }
    let parsed = serde_json::from_str::<Value>(input);
    let value = parsed.map_err(|e| {
        NatErr::Throw(vm.throwable_of(
            "Lcom/fasterxml/jackson/core/JsonParseException;",
            format!("invalid JSON at line {} column {}", e.line(), e.column()),
        ))
    })?;
    let features = DecodeFeatures {
        empty_array_as_null: mapper_has_feature(vm, args[0], "ACCEPT_EMPTY_ARRAY_AS_NULL_OBJECT")?,
        empty_string_as_null: mapper_has_feature(
            vm,
            args[0],
            "ACCEPT_EMPTY_STRING_AS_NULL_OBJECT",
        )?,
        accept_float_as_int: mapper_has_feature(vm, args[0], "ACCEPT_FLOAT_AS_INT")?,
        accept_single_value_as_array: mapper_has_feature(
            vm,
            args[0],
            "ACCEPT_SINGLE_VALUE_AS_ARRAY",
        )?,
    };
    decode(vm, value, &ty, 0, features)
}

fn guest_error(error: JvmError) -> NatErr {
    match error {
        JvmError::Uncaught(id) => NatErr::Throw(id),
        other => NatErr::Fatal(other),
    }
}

// A plain tree can round-trip through JSON. Embedded POJOs, binary values and
// custom nodes carry information that is only available to Jackson's parser.
fn plain_json_tree(vm: &Vm, root: JValue) -> Result<bool, NatErr> {
    let mut pending = vec![(root, 0)];
    let mut remaining = 1_000_000usize;
    while let Some((node, depth)) = pending.pop() {
        if depth >= 128 || remaining == 0 {
            return Err(error("JSON tree limit"));
        }
        remaining -= 1;
        let Some(class) = vm.object_class(node) else {
            return Ok(false);
        };
        let desc = vm.str_of(vm.classes[class as usize].descriptor);
        let Some(kind) = desc.strip_prefix("Lcom/fasterxml/jackson/databind/node/") else {
            return Ok(false);
        };
        if matches!(
            kind,
            "TextNode;"
                | "BooleanNode;"
                | "NullNode;"
                | "ShortNode;"
                | "IntNode;"
                | "LongNode;"
                | "BigIntegerNode;"
                | "FloatNode;"
                | "DoubleNode;"
                | "DecimalNode;"
        ) {
            continue;
        }
        if !matches!(kind, "ObjectNode;" | "ArrayNode;") {
            return Ok(false);
        }
        let Some((_, JValue::Obj(children))) = vm.instance_field_id(node.as_obj(), "_children")
        else {
            return Ok(false);
        };
        match &vm.arena.objects[children as usize].native {
            Some(Native::Map(items)) if kind == "ObjectNode;" => {
                if items.len() > remaining.saturating_sub(pending.len()) {
                    return Err(error("JSON tree limit"));
                }
                pending.extend(items.iter().map(|&(_, value)| (value, depth + 1)));
            }
            Some(Native::List(items)) if kind == "ArrayNode;" => {
                if items.len() > remaining.saturating_sub(pending.len()) {
                    return Err(error("JSON tree limit"));
                }
                pending.extend(items.iter().map(|&value| (value, depth + 1)));
            }
            _ => return Ok(false),
        }
    }
    Ok(true)
}

fn tree_to_value(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let [mapper, node, target] = *args else {
        return Err(error(
            "JSON tree conversion needs a mapper, tree and target",
        ));
    };
    if node.is_null_ref() {
        return Ok(JValue::Null);
    }
    let node_class = vm
        .object_class(node)
        .ok_or_else(|| error("JSON tree missing"))?;
    let node_desc = vm
        .str_of(vm.classes[node_class as usize].descriptor)
        .to_owned();
    let target_class = match target {
        JValue::Obj(id) => match &vm.arena.objects[id as usize].native {
            Some(Native::ClassObj(ClassOrPrim::Class(class))) => Some(*class),
            _ => None,
        },
        _ => None,
    };
    if let Some(target_class) = target_class {
        let tree = vm
            .ensure_class_by_desc("Lcom/fasterxml/jackson/core/TreeNode;")
            .map_err(NatErr::Fatal)?;
        if vm
            .is_assignable(target_class, tree)
            .map_err(NatErr::Fatal)?
            && vm
                .is_assignable(node_class, target_class)
                .map_err(NatErr::Fatal)?
        {
            return Ok(node);
        }
        if node_desc == "Lcom/fasterxml/jackson/databind/node/POJONode;" {
            let pojo = vm
                .invoke_virtual_args(node, "getPojo", "()Ljava/lang/Object;", vec![])
                .map_err(guest_error)?;
            if pojo.is_null_ref()
                || vm
                    .object_class(pojo)
                    .map(|class| vm.is_assignable(class, target_class))
                    .transpose()
                    .map_err(NatErr::Fatal)?
                    == Some(true)
            {
                return Ok(pojo);
            }
        }
        // A plain tree can use the typed decoder already used for textual JSON.
        if plain_json_tree(vm, node)? {
            let text = vm
                .invoke_virtual_args(node, "toString", "()Ljava/lang/String;", vec![])
                .map_err(guest_error)?;
            return read(vm, &[mapper, text, target]);
        }
    }
    // Preserve Jackson's token semantics for specialized nodes.
    let parser = vm
        .invoke_virtual_args(
            mapper,
            "treeAsTokens",
            "(Lcom/fasterxml/jackson/core/TreeNode;)Lcom/fasterxml/jackson/core/JsonParser;",
            vec![node],
        )
        .map_err(guest_error)?;
    vm.invoke_virtual_args(
        mapper,
        "readValue",
        "(Lcom/fasterxml/jackson/core/JsonParser;Ljava/lang/Class;)Ljava/lang/Object;",
        vec![parser, target],
    )
    .map_err(guest_error)
}

fn mapper_has_feature(vm: &mut Vm, mapper: JValue, name: &str) -> Result<bool, NatErr> {
    let feature_desc = vm.intern("Lcom/fasterxml/jackson/databind/DeserializationFeature;");
    let feature_name = vm.intern(name);
    let feature = vm
        .static_field_get(dexvm::vm::FieldRef {
            class_desc: feature_desc,
            name: feature_name,
            ty: feature_desc,
        })
        .map_err(NatErr::Fatal)?;
    vm.invoke_virtual_args(
        mapper,
        "isEnabled",
        "(Lcom/fasterxml/jackson/databind/DeserializationFeature;)Z",
        vec![feature],
    )
    .map(|enabled| enabled.truthy())
    .map_err(NatErr::Fatal)
}

fn reference_init(_vm: &mut Vm, _args: &[JValue]) -> Result<JValue, NatErr> {
    Ok(JValue::Null)
}
pub const TABLE: &[NativeEntry] = &[
    NativeEntry {
        class: "Lcom/fasterxml/jackson/databind/ObjectMapper;",
        name: "writeValueAsString",
        sig: "(Ljava/lang/Object;)Ljava/lang/String;",
        instance: true,
        f: write,
    },
    NativeEntry {
        class: "Lcom/fasterxml/jackson/databind/ObjectMapper;",
        name: "readValue",
        sig:
            "(Ljava/lang/String;Lcom/fasterxml/jackson/core/type/TypeReference;)Ljava/lang/Object;",
        instance: true,
        f: read,
    },
    NativeEntry {
        class: "Lcom/fasterxml/jackson/databind/ObjectMapper;",
        name: "readValue",
        sig: "(Ljava/lang/String;Ljava/lang/Class;)Ljava/lang/Object;",
        instance: true,
        f: read,
    },
    NativeEntry {
        class: "Lcom/fasterxml/jackson/databind/ObjectMapper;",
        name: "treeToValue",
        sig: "(Lcom/fasterxml/jackson/core/TreeNode;Ljava/lang/Class;)Ljava/lang/Object;",
        instance: true,
        f: tree_to_value,
    },
    NativeEntry {
        class: "Lcom/fasterxml/jackson/core/type/TypeReference;",
        name: "<init>",
        sig: "()V",
        instance: true,
        f: reference_init,
    },
];

#[cfg(test)]
mod coercion_tests {
    use super::*;
    #[test]
    fn repeated_models_reuse_metadata_but_keep_independent_values() {
        let mut runtime = crate::Runtime::prepare(
            include_bytes!("../../../Tests/Fixtures/runtime-fixture.dex"),
            crate::operations::BUNDLED_SDK,
        )
        .unwrap();
        let vm = runtime.context.vm();
        let ty = parse_ty("Ljava/util/List<Lapp/cloudstream/RuntimeFixture$AnnotatedMetadata;>;")
            .unwrap();
        let input = json!([{"original_title":"First"}, {"original_title":"Second"}]);
        let mut schemas = DecodeSchemas::new();
        let result = decode_value(
            vm,
            input,
            &ty,
            0,
            DecodeFeatures::default(),
            &mut schemas,
            &str::to_owned,
        )
        .unwrap();
        assert_eq!(schemas.len(), 1);
        let output = encode(vm, result, 0).unwrap();
        assert_eq!(output[0]["original_title"], "First");
        assert_eq!(output[1]["original_title"], "Second");
    }

    #[test]
    fn empty_json_coercion_is_opt_in_and_keeps_real_empty_values() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let string = parse_ty("Ljava/lang/String;").unwrap();
        let list = parse_ty("Ljava/util/List<Ljava/lang/String;>;").unwrap();
        let mut features = DecodeFeatures::default();
        assert!(decode(&mut vm, json!([]), &string, 0, features).is_err());
        features.empty_array_as_null = true;
        features.empty_string_as_null = true;
        assert_eq!(
            decode(&mut vm, json!([]), &string, 0, features).unwrap(),
            JValue::Null
        );
        assert_eq!(
            decode(&mut vm, json!(""), &list, 0, features).unwrap(),
            JValue::Null
        );
        assert!(!decode(&mut vm, json!([]), &list, 0, features)
            .unwrap()
            .is_null_ref());
        assert!(!decode(&mut vm, json!(""), &string, 0, features)
            .unwrap()
            .is_null_ref());
        assert!(decode(&mut vm, json!(["one"]), &string, 0, features).is_err());
    }

    #[test]
    fn nested_collection_mismatches_are_catchable_by_the_guest() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        for (target, input) in [
            (
                "Ljava/util/List<Ljava/util/List<Ljava/lang/String;>;>;",
                json!([{}]),
            ),
            (
                "Ljava/util/Map<Ljava/lang/String;Ljava/lang/String;>;",
                json!([]),
            ),
        ] {
            let ty = parse_ty(target).unwrap();
            let result = decode(&mut vm, input, &ty, 0, DecodeFeatures::default());
            assert!(matches!(result, Err(NatErr::Throw(_))), "{result:?}");
        }
    }

    #[test]
    fn jackson_single_value_as_array_uses_the_mapper_setting() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let ty = parse_ty("Ljava/util/List<Ljava/lang/String;>;").unwrap();
        let mut features = DecodeFeatures {
            accept_float_as_int: true,
            ..Default::default()
        };
        assert!(decode(&mut vm, json!("artist"), &ty, 0, features).is_err());
        features.accept_single_value_as_array = true;
        let list = decode(&mut vm, json!("artist"), &ty, 0, features).unwrap();
        let Some(Native::List(values)) = vm
            .arena
            .get(list.as_obj())
            .and_then(|object| object.native.as_ref())
        else {
            panic!("expected a list");
        };
        assert_eq!(values.len(), 1);
        assert_eq!(text(&vm, values[0]).unwrap(), "artist");
    }

    #[test]
    fn jackson_decodes_boxed_floats_from_numbers_and_numeric_strings() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let ty = parse_ty("Ljava/lang/Float;").unwrap();
        let features = DecodeFeatures {
            accept_float_as_int: true,
            ..Default::default()
        };
        for input in [json!(1234.5), json!(" 1234.5 ")] {
            let decoded = decode(&mut vm, input, &ty, 0, features).unwrap();
            assert!(
                matches!(vm.arena.get(decoded.as_obj()).and_then(|object| object.native.as_ref()),
                             Some(Native::FloatBox(value)) if *value == 1234.5)
            );
        }
        assert_eq!(
            decode(&mut vm, Value::Null, &ty, 0, features).unwrap(),
            JValue::Null
        );
        assert!(decode(&mut vm, json!({}), &ty, 0, features).is_err());
    }

    #[test]
    fn jackson_integral_coercion_truncates_only_when_enabled_and_checks_bounds() {
        for (input, expected) in [
            (json!(1420.9), 1420),
            (json!(-1.9), -1),
            (json!(" 42 "), 42),
            (json!(i64::MAX), i64::MAX),
        ] {
            assert_eq!(integer(&input, true).unwrap(), expected);
        }
        assert!(integer(&json!(1.1), false).is_err());
        assert_eq!(integer(&json!(42), false).unwrap(), 42);
        for invalid in [
            json!(9223372036854775808u64),
            json!(9223372036854775808.0),
            json!(-1e30),
            json!("oops"),
            json!(true),
            json!({}),
        ] {
            assert!(integer(&invalid, true).is_err());
        }
    }
}
