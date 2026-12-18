//! Built-in list, map, primitive, and enum serializers.

use super::*;

/// `ArrayListSerializer.<init>(elementSerializer)`.
pub(crate) fn array_list_serializer_init(vm: &mut Vm, args: &[JValue]) -> R {
    let child = args[1];
    require_payload!(mut vm, args[0] => n);
    *n = Native::ArrayListSerializer { child };
    Ok(JValue::Null)
}

/// `ArrayListSerializer.deserialize(decoder)` — decodes the array currently
/// under the decoder.
pub(crate) fn array_list_serializer_deserialize(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[1]) {
        Some(Native::JsonDecoder {
            element, module, ..
        }) => run_serializer(vm, args[0], *element, *module),
        // protobuf: consume the repeated field's consecutive wire entries.
        #[cfg(feature = "proto")]
        Some(Native::ProtoDecoder { .. }) => {
            let child =
                require_payload!(vm, args[0] => Native::ArrayListSerializer { child } => *child);
            crate::vm::native::proto::proto_list_deserialize(vm, args[1], child)
        }
        _ => Err(npe(vm)),
    }
}

/// Shared no-op `<init>` for serializer shim classes that only carry the
/// serializer object around (the real dex bytecode drives the encode/decode).
pub(super) fn serializer_opaque_init(vm: &mut Vm, args: &[JValue]) -> R {
    initialize_receiver!(vm, args, Native::Opaque)
}

/// `JsonObject$Companion.serializer()` / `JsonArray$Companion.serializer()`
/// — the JsonElement serializer marker (decode/encode return the tree node).
pub(super) fn json_element_serializer_marker(vm: &mut Vm, _args: &[JValue]) -> R {
    // KSerializer implements both SerializationStrategy and
    // DeserializationStrategy, matching real kotlinx objects.
    alloc(
        vm,
        "Lkotlinx/serialization/KSerializer;",
        Native::JsonElementSerializer,
    )
}

/// `JsonNames.names()` — annotation alternatives; none by default.
pub(super) fn json_names_names(vm: &mut Vm, _args: &[JValue]) -> R {
    alloc_empty_arr(vm, "Ljava/lang/String;")
}

/// `ArrayListSerializer.getDescriptor()`.
pub(super) fn array_list_serializer_descriptor(vm: &mut Vm, _args: &[JValue]) -> R {
    new_descriptor(vm, "kotlin.collections.ArrayList".into())
}

/// `BuiltinSerializersKt.ListSerializer(child)`.
pub(super) fn list_serializer(vm: &mut Vm, args: &[JValue]) -> R {
    let child = args[0];
    alloc(
        vm,
        "Lkotlinx/serialization/internal/ArrayListSerializer;",
        Native::ArrayListSerializer { child },
    )
}

/// `BuiltinSerializersKt.MapSerializer(k, v)`.
pub(super) fn map_serializer(vm: &mut Vm, _args: &[JValue]) -> R {
    opaque_object(
        vm,
        "Lkotlinx/serialization/internal/LinkedHashMapSerializer;",
    )
}

/// `BuiltinSerializersKt.serializer(StringCompanionObject)`.
pub(super) fn string_serializer_of(vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(lazy_primitive_serializer(
        vm,
        "Lkotlinx/serialization/internal/StringSerializer;",
        PrimitiveSerializerKind::String,
    ))
}

/// `EnumsKt.createSimpleEnumSerializer` / `createAnnotatedEnumSerializer`.
pub(super) fn enum_serializer_create(vm: &mut Vm, args: &[JValue]) -> R {
    let values = match payload(vm, args[1]) {
        Some(Native::Array(ArrayData::Obj(values))) => values.clone(),
        _ => Vec::new(),
    };
    let supplied = match args.get(2).and_then(|v| payload(vm, *v)) {
        Some(Native::Array(ArrayData::Obj(names))) => names.clone(),
        _ => vec![],
    };
    let mut names = Vec::with_capacity(values.len());
    for (index, value) in values.iter().enumerate() {
        let name = supplied
            .get(index)
            .and_then(|v| jstr(vm, *v).ok())
            .unwrap_or_else(|| match payload(vm, *value) {
                Some(Native::Enum { name, .. }) => name.clone(),
                _ => String::new(),
            });
        names.push(name);
    }
    alloc(
        vm,
        "Lkotlinx/serialization/internal/EnumSerializer;",
        Native::EnumSerializer { values, names },
    )
}

pub(super) fn enum_serializer_init(vm: &mut Vm, args: &[JValue]) -> R {
    let value = enum_serializer_create(vm, &args[1..])?;
    let native = payload(vm, value).cloned().ok_or_else(|| npe(vm))?;
    let JValue::Obj(id) = args[0] else {
        return Err(npe(vm));
    };
    vm.arena.objects[id as usize].native = Some(native);
    Ok(JValue::Null)
}
/// `EnumSerializer.deserialize(decoder)` — maps the JSON string value to the
/// enum constant via its serial name.
pub(super) fn enum_serializer_deserialize(vm: &mut Vm, args: &[JValue]) -> R {
    let (values, names) = match payload(vm, args[0]) {
        Some(Native::EnumSerializer { values, names }) => (values.clone(), names.clone()),
        _ => return Err(npe(vm)),
    };
    let element = require_payload!(vm, args[1] => Native::JsonDecoder { element, .. } => *element);
    let value = match payload(vm, element) {
        Some(Native::Json(JsonVal::Str(s))) => s.clone(),
        _ => String::new(),
    };
    for (i, name) in names.iter().enumerate() {
        if *name == value {
            return Ok(values.get(i).copied().unwrap_or(JValue::Null));
        }
    }
    Err(nat_fatal(JvmError::Resolution(format!(
        "enum: no constant for {value}"
    ))))
}

pub(super) fn decode_map(
    vm: &mut Vm,
    _serializer: JValue,
    element: JValue,
    module: Option<JValue>,
    value_ser: JValue,
) -> R {
    let entries = match payload(vm, element) {
        Some(Native::Json(JsonVal::Object(entries))) => entries.clone(),
        _ => Vec::new(),
    };
    let mut out = Vec::with_capacity(entries.len());
    for (key, val) in &entries {
        let kobj = new_str(vm, key);
        let node = alloc_json_node(vm, val.clone())?;
        let v = run_serializer(vm, value_ser, node, module)?;
        if vm.trace_enabled {
            let vc = match v {
                JValue::Obj(o) => vm
                    .class_desc_str(vm.arena.objects[o as usize].class)
                    .rsplit('/')
                    .next()
                    .unwrap_or("?")
                    .to_string(),
                other => format!("{other:?}"),
            };
            eprintln!("DEXVM_TRACE decode_map key={key} value={vc}");
        }
        out.push((kobj, v));
    }
    alloc(vm, "Ljava/util/LinkedHashMap;", Native::Map(out))
}

pub(super) fn linked_hash_map_init(vm: &mut Vm, args: &[JValue]) -> R {
    let JValue::Obj(o) = args[0] else {
        return Err(npe(vm));
    };
    vm.arena.objects[o as usize].native = Some(Native::LinkedHashMapSerializer {
        key: args[1],
        value: args[2],
    });
    Ok(JValue::Null)
}

/// `LinkedHashMapSerializer.deserialize(decoder)` — decodes the decoder's
/// current JSON object into a LinkedHashMap.
pub(super) fn linked_hash_map_deserialize(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::LinkedHashMapSerializer { value, .. });
    let (element, module) = match payload(vm, args[1]) {
        Some(Native::JsonDecoder {
            element, module, ..
        }) => (*element, *module),
        _ => return Err(npe(vm)),
    };
    decode_map(vm, args[0], element, module, *value)
}

/// Direct `deserialize(Decoder)` call on primitive serializers
/// (StringSerializer, IntSerializer, LongSerializer).
pub(super) fn primitive_serializer_deserialize(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::PrimitiveSerializer(kind));
    let element = match payload(vm, args[1]) {
        Some(Native::JsonDecoder { element, .. }) => *element,
        _ => JValue::Null,
    };
    decode_primitive(vm, *kind, element)
}

pub(super) fn decode_primitive(vm: &mut Vm, kind: PrimitiveSerializerKind, element: JValue) -> R {
    let value = match payload(vm, element) {
        Some(Native::Json(value)) => value,
        _ => &JsonVal::Null,
    };
    match kind {
        PrimitiveSerializerKind::Boolean => {
            let flag = match value {
                JsonVal::Bool(b) => *b,
                JsonVal::Str(s) if s == "true" || s == "false" => s == "true",
                _ => return Err(iae(vm, "expected boolean")),
            };
            box_value(vm, flag)
        }
        PrimitiveSerializerKind::String => Ok(new_str(vm, &jsonval_to_string(value))),
        PrimitiveSerializerKind::Int => Ok(i32::convert(value, NumberMode::Serializer)
            .unwrap_or_default()
            .register()),
        PrimitiveSerializerKind::Long => Ok(i64::convert(value, NumberMode::Serializer)
            .unwrap_or_default()
            .register()),
        PrimitiveSerializerKind::Float => decode_float(vm, decimal_value(value)),
        PrimitiveSerializerKind::Double => decode_double(vm, decimal_value(value)),
    }
}

/// `EnumSerializer.getDescriptor()` — the enum serial name.
pub(super) fn enum_serializer_descriptor(vm: &mut Vm, args: &[JValue]) -> R {
    let (names, _) = match payload(vm, args[0]) {
        Some(Native::EnumSerializer { values, names }) => (names.clone(), values),
        _ => return Err(npe(vm)),
    };
    alloc(
        vm,
        "Lkotlinx/serialization/internal/EnumDescriptor;",
        Native::SerialDescriptor {
            name: String::new(),
            elements: names,
            element_annotations: Vec::new(),
        },
    )
}
