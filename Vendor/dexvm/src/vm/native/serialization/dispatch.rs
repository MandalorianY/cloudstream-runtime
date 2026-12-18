//! Guest serializer dispatch plus JSON, Okio, and stream entry points.

use super::*;

/// Invokes `deserializer.deserialize(decoder)` (interface dispatch into real
/// dex bytecode where the serializer is a dex class).
pub(crate) fn invoke_deserialize(vm: &mut Vm, serializer: JValue, decoder: JValue) -> R {
    if vm.trace_enabled {
        eprintln!("DEXVM_TRACE native invoke_deserialize");
    }
    let JValue::Obj(_) = serializer else {
        return Err(nat_fatal(JvmError::Resolution(
            "deserialize: null serializer".into(),
        )));
    };
    vm.invoke_instance_slice(
        InvokeKind::Interface,
        serializer,
        "deserialize",
        "(Lkotlinx/serialization/encoding/Decoder;)Ljava/lang/Object;",
        &[decoder],
    )
    .map_err(nat_fatal)
}

/// Invokes the extension's generated `serializer.serialize(encoder, value)`.
fn invoke_serialize(
    vm: &mut Vm,
    serializer: JValue,
    encoder: JValue,
    value: JValue,
) -> Result<(), NatErr> {
    let JValue::Obj(_) = serializer else {
        return Err(nat_fatal(JvmError::Resolution(
            "serialize: null serializer".into(),
        )));
    };
    vm.invoke_instance_slice(
        InvokeKind::Interface,
        serializer,
        "serialize",
        "(Lkotlinx/serialization/encoding/Encoder;Ljava/lang/Object;)V",
        &[encoder, value],
    )
    .map_err(nat_fatal)?;
    Ok(())
}

pub(super) fn json_decoder(vm: &mut Vm, element: JValue, module: Option<JValue>) -> R {
    alloc(
        vm,
        "Lkotlinx/serialization/json/internal/StreamingJsonDecoder;",
        Native::JsonDecoder {
            element,
            members: None,
            index: 0,
            module,
        },
    )
}

pub(super) fn parse_for_json(vm: &mut Vm, json: JValue, text: &str) -> Result<JsonVal, NatErr> {
    let (lenient, trailing) = match payload(vm, json) {
        Some(Native::JsonWithModule {
            lenient,
            trailing_comma,
            ..
        }) => (*lenient, *trailing_comma),
        _ => (false, false),
    };
    let parsed = if !lenient && !trailing {
        parse_json(text)
    } else {
        parse_json_options(text, lenient, trailing)
    };
    parsed.map_err(|error| {
        NatErr::Throw(vm.throwable_of(
            "Lkotlinx/serialization/json/internal/JsonDecodingException;",
            &error,
        ))
    })
}
/// SerializersModule attached to a Json object, if any.
fn json_module_of(vm: &Vm, json: JValue) -> Option<JValue> {
    match payload(vm, json) {
        Some(Native::JsonWithModule { module, .. }) if !module.is_null_ref() => Some(*module),
        _ => None,
    }
}

/// Runs a serializer over an element tree: `JsonElementSerializer` returns
/// the element itself; `ArrayListSerializer` decodes each array item through
/// its child serializer.
pub(super) fn run_serializer(
    vm: &mut Vm,
    serializer: JValue,
    element: JValue,
    module: Option<JValue>,
) -> R {
    let child = match payload(vm, serializer) {
        Some(Native::JsonElementSerializer) => return Ok(element),
        Some(Native::PrimitiveSerializer(kind)) => {
            return decode_primitive(vm, *kind, element);
        }
        Some(Native::ArrayListSerializer { child }) => *child,
        Some(Native::LinkedHashMapSerializer { value, .. }) => {
            return decode_map(vm, serializer, element, module, *value);
        }
        _ => {
            if let JValue::Obj(_) = serializer {
                let dec = json_decoder(vm, element, module)?;
                return invoke_deserialize(vm, serializer, dec);
            }
            let desc = match serializer {
                JValue::Obj(o) => vm.arena.objects[o as usize].class.to_string(),
                _ => String::new(),
            };
            return Err(nat_fatal(JvmError::Resolution(format!(
                "decode: unsupported serializer class {desc}"
            ))));
        }
    };
    let items = match payload(vm, element) {
        Some(Native::Json(JsonVal::Array(items))) => items.clone(),
        _ => Vec::new(),
    };
    if vm.trace_enabled {
        let cls: &str = match payload(vm, element) {
            Some(Native::Json(JsonVal::Array(_))) => "array",
            Some(Native::Json(JsonVal::Object(_))) => "object",
            Some(Native::Json(_)) => "scalar",
            _ => "none",
        };
        eprintln!(
            "DEXVM_TRACE run_serializer array-branch element={cls} items={}",
            items.len()
        );
    }
    let mut out = Vec::with_capacity(items.len());
    for item in &items {
        let node = alloc_json_node(vm, item.clone())?;
        let dec = json_decoder(vm, node, module)?;
        out.push(invoke_deserialize(vm, child, dec)?);
    }
    alloc(vm, "Ljava/util/ArrayList;", Native::List(out))
}

fn json_encoder(vm: &mut Vm) -> R {
    alloc(
        vm,
        "Lkotlinx/serialization/json/internal/StreamingJsonEncoder;",
        Native::JsonEncoder {
            value: None,
            elements: Vec::new(),
        },
    )
}

/// Encodes a value using either a host serializer marker or the extension's
/// generated serializer bytecode.
pub(super) fn run_serializer_encode(
    vm: &mut Vm,
    serializer: JValue,
    value: JValue,
) -> Result<JsonVal, NatErr> {
    match payload(vm, serializer) {
        Some(Native::JsonElementSerializer) => {
            return match payload(vm, value) {
                Some(Native::Json(value)) => Ok(value.clone()),
                _ => Err(iae(vm, "JsonElement serializer expects JsonElement")),
            };
        }
        Some(Native::PrimitiveSerializer(kind)) => {
            return Ok(match kind {
                PrimitiveSerializerKind::Boolean => JsonVal::Bool(bool_of(vm, value)),
                PrimitiveSerializerKind::String => JsonVal::Str(jstr(vm, value)?),
                PrimitiveSerializerKind::Int => i32::read(vm, value).encode(),
                PrimitiveSerializerKind::Long => i64::read(vm, value).encode(),
                PrimitiveSerializerKind::Float => f32::read(vm, value).encode(),
                PrimitiveSerializerKind::Double => f64::read(vm, value).encode(),
            });
        }
        Some(Native::ArrayListSerializer { child }) => {
            let child = *child;
            let values = coll_elems(vm, value)?;
            let mut encoded = Vec::with_capacity(values.len());
            for value in values {
                encoded.push(run_serializer_encode(vm, child, value)?);
            }
            return Ok(JsonVal::Array(encoded));
        }
        _ => {}
    }

    let encoder = json_encoder(vm)?;
    invoke_serialize(vm, serializer, encoder, value)?;
    match payload(vm, encoder) {
        Some(Native::JsonEncoder {
            value: Some(value), ..
        }) => Ok(value.clone()),
        _ => Err(nat_fatal(JvmError::Resolution(
            "serializer produced no JSON value".into(),
        ))),
    }
}

/// `Json.decodeFromJsonElement(strategy, element)`.
pub(crate) fn json_decode_from_json_element(vm: &mut Vm, args: &[JValue]) -> R {
    let module = json_module_of(vm, args[0]);
    run_serializer(vm, args[1], args[2], module)
}

/// `Json.decodeFromString(strategy, text)`.
pub(crate) fn json_decode_from_string(vm: &mut Vm, args: &[JValue]) -> R {
    if vm.trace_enabled {
        eprintln!("DEXVM_TRACE native json_decode_from_string");
    }
    let text = jstr(vm, args[2])?;
    decode_document(vm, args, &text, json_module_of(vm, args[0]))
}

fn decode_document(vm: &mut Vm, args: &[JValue], text: &str, module: Option<JValue>) -> R {
    let val = parse_for_json(vm, args[0], text)?;
    let node = alloc_json_node(vm, val)?;
    run_serializer(vm, args[1], node, module)
}

/// `Json.encodeToString(strategy, value)`.
pub(crate) fn json_encode_to_string(vm: &mut Vm, args: &[JValue]) -> R {
    let value = run_serializer_encode(vm, args[1], args[2])?;
    Ok(new_str(vm, &jsonval_to_json(&value)))
}

/// `Json.encodeToJsonElement(strategy, value)`.
pub(crate) fn json_encode_to_json_element(vm: &mut Vm, args: &[JValue]) -> R {
    let value = run_serializer_encode(vm, args[1], args[2])?;
    alloc_json_node(vm, value)
}

/// `OkioStreamsKt.decodeFromBufferedSource(json, strategy, source)` — reads
/// the buffered source to the end and decodes it.
pub(crate) fn okio_decode_from_buffered_source(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[2] => Native::OkioBuf { bytes, pos });
    let window = ByteWindow::remaining(bytes, *pos);
    decode_document(
        vm,
        args,
        &String::from_utf8_lossy(window.slice()),
        json_module_of(vm, args[0]),
    )
}

/// `OkioStreamsKt.encodeToBufferedSink(json, strategy, value, sink)`.
pub(crate) fn okio_encode_to_buffered_sink(vm: &mut Vm, args: &[JValue]) -> R {
    let value = run_serializer_encode(vm, args[1], args[2])?;
    let text = jsonval_to_json(&value);
    if !matches!(payload(vm, args[3]), Some(Native::OkioSink { .. })) {
        return Err(npe(vm));
    }
    append_bytes_bounded(vm, args[3], text.as_bytes())
}

/// `JsonElement$Companion.serializer()` — the JsonElement serializer marker.
pub(crate) fn json_element_companion_serializer(vm: &mut Vm, _args: &[JValue]) -> R {
    // KSerializer (not DeserializationStrategy) so guest `check-cast` to
    // SerializationStrategy succeeds: KSerializer implements both.
    alloc(
        vm,
        "Lkotlinx/serialization/KSerializer;",
        Native::JsonElementSerializer,
    )
}

/// Lazy materializer for the `JsonElement.Companion` static field.
pub(crate) fn lazy_json_element_companion(vm: &mut Vm) -> JValue {
    opaque_object(vm, "Lkotlinx/serialization/json/JsonElement$Companion;").unwrap_or(JValue::Null)
}

pub(crate) fn lazy_json_default(vm: &mut Vm) -> JValue {
    opaque_object(vm, "Lkotlinx/serialization/json/Json$Default;").unwrap_or(JValue::Null)
}

/// Lazy materializer for the `JsonObject.Companion` static field.
pub(crate) fn lazy_json_object_companion(vm: &mut Vm) -> JValue {
    opaque_object(vm, "Lkotlinx/serialization/json/JsonObject$Companion;").unwrap_or(JValue::Null)
}

/// `BinaryFormat.decodeFromByteArray(strategy, bytes)`.
pub(super) fn binary_format_decode_bytes(vm: &mut Vm, args: &[JValue]) -> R {
    let bytes = bytes_of(vm, args[2]).ok_or_else(|| npe(vm))?;
    decode_document(vm, args, &String::from_utf8_lossy(&bytes), None)
}

/// `BinaryFormat.encodeToByteArray(strategy, value)`.
pub(super) fn binary_format_encode_bytes(vm: &mut Vm, args: &[JValue]) -> R {
    let value = run_serializer_encode(vm, args[1], args[2])?;
    let text = jsonval_to_json(&value);
    byte_array(vm, text.into_bytes())
}

/// `JvmStreamsKt.decodeFromStream(json, strategy, stream)` — reads the
/// ByteArrayInputStream payload to the end and decodes it.
pub(super) fn jvm_streams_decode(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[2] => Native::ByteArrayInputStream { bytes, pos });
    let window = ByteWindow::remaining(bytes, *pos);
    decode_document(vm, args, &String::from_utf8_lossy(window.slice()), None)
}
