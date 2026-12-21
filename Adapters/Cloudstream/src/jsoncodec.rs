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
    input_aliases: Vec<String>,
    required: bool,
    ty: Ty,
    offset: usize,
    flags: u32,
}
fn fields(vm: &Vm, cid: u32) -> Result<Vec<Field>, NatErr> {
    let cls = &vm.classes[cid as usize];
    let desc = vm.str_of(cls.descriptor);
    let mut required = std::collections::HashSet::new();
    let mut input_aliases = HashMap::<String, Vec<String>>::new();
    let mut by_name: HashMap<String, (String, Option<String>)> = HashMap::new();
    if let Some((di, index)) = vm.class_location(desc) {
        let dex = vm.dex_at(di);
        let meta = annotations::metadata(dex, index).map_err(|e| error(e.to_string()))?;
        if let Some(data) = dex
            .loaded_class_data(index)
            .map_err(|e| error(e.to_string()))?
        {
            let getter_properties =
                annotations::getter_properties(&data, &meta).map_err(|e| error(e.to_string()))?;
            for f in &data.instance_fields {
                let fid = dex.fields.at(f.field_idx as usize);
                let name = dex.strings[fid.name as usize].to_string();
                let a = meta
                    .fields
                    .get(&f.field_idx)
                    .map(Vec::as_slice)
                    .unwrap_or(&[]);
                let getter = getter_properties
                    .get(&f.field_idx)
                    .and_then(|id| meta.methods.get(id))
                    .map(Vec::as_slice)
                    .unwrap_or_default();
                let mut names = annotations::input_aliases(dex, a);
                names.extend(annotations::input_aliases(dex, getter));
                if !names.is_empty() {
                    input_aliases.insert(name.clone(), names);
                }
                by_name.insert(
                    name.clone(),
                    (
                        annotations::property(dex, a)
                            .or_else(|| annotations::property(dex, getter))
                            .unwrap_or(name),
                        annotations::signature(dex, a),
                    ),
                );
            }
            // Only infer required inputs for a single, direct field constructor.
            // Overloads (including Kotlin default masks) may supply absent values.
            let mut constructors = data.direct_methods.iter().filter(|m| {
                let id = dex.methods.at(m.method_idx as usize);
                &dex.strings[id.name as usize] == "<init>"
            });
            if let (Some(m), None) = (constructors.next(), constructors.next()) {
                if let (Some(code), Some(params)) = (&m.code, meta.parameters.get(&m.method_idx)) {
                    let id = dex.methods.at(m.method_idx as usize);
                    let types: Vec<_> = dex
                        .protos
                        .at(id.proto as usize)
                        .params
                        .iter()
                        .map(|&t| dex.type_descriptor(t))
                        .collect();
                    if let Some(names) = constructor::parameter_fields(dex, id.class, code, &types)
                    {
                        for (name, annotations) in names.into_iter().zip(params) {
                            if annotations.iter().any(|a| {
                                dex.type_descriptor(a.type_idx)
                                    == "Lorg/jetbrains/annotations/NotNull;"
                            }) {
                                required.insert(name);
                            }
                        }
                    }
                }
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
                                aliases.insert(*dst, i);
                            } else {
                                aliases.remove(dst);
                            }
                        }
                        Insn::IPut(src, _, field)
                        | Insn::IPutObj(src, _, field)
                        | Insn::IPutWide(src, _, field) => {
                            if let Some(a) =
                                aliases.get(&(*src as u16)).and_then(|i| params.get(*i))
                            {
                                let field_name = dex.strings
                                    [dex.fields.at(*field as usize).name as usize]
                                    .to_string();
                                let names = annotations::input_aliases(dex, a);
                                if !names.is_empty() {
                                    input_aliases
                                        .entry(field_name.clone())
                                        .or_default()
                                        .extend(names);
                                }
                                if let Some(name) = annotations::property(dex, a) {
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
                required: required.contains(&name),
                input_aliases: input_aliases.remove(&name).unwrap_or_default(),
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
mod decoding;
use decoding::{decode, DecodeFeatures};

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
mod coercion_tests;
