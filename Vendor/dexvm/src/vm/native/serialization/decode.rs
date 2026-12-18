//! Decoder state and descriptor-indexed reads.

use super::*;

/// `Decoder.beginStructure(descriptor)` — the host decoder is reused across
/// nesting levels, like kotlinx's StreamingJsonDecoder.
pub(crate) fn dec_begin_structure(vm: &mut Vm, args: &[JValue]) -> R {
    if vm.trace_enabled {
        eprintln!("DEXVM_TRACE native dec_begin_structure");
    }
    let _ = vm;
    Ok(args[0])
}

/// `CompositeDecoder.decodeSequentially()` — always sequential; the
/// generated serializers then walk elements by descriptor index.
pub(crate) fn dec_decode_sequentially(vm: &mut Vm, _args: &[JValue]) -> R {
    if vm.trace_enabled {
        eprintln!("DEXVM_TRACE native dec_decode_sequentially");
    }
    Ok(JValue::Int(1))
}

/// `CompositeDecoder.decodeElementIndex(descriptor)` — walks the object
/// members in order, returning descriptor indexes of matching keys, or -1
/// when exhausted (non-sequential fallback; unused in the sequential path).
pub(crate) fn dec_decode_element_index(vm: &mut Vm, args: &[JValue]) -> R {
    if vm.trace_enabled {
        eprintln!("DEXVM_TRACE native dec_decode_element_index");
    }
    require_payload!(vm, args[0] => Native::JsonDecoder { element, index, .. });
    let members = object_members(vm, *element);
    let Some(Native::SerialDescriptor { elements, .. }) = payload(vm, args[1]) else {
        return Ok(JValue::Int(-1));
    };
    let next = members
        .iter()
        .zip(elements)
        .enumerate()
        .skip(*index as usize)
        .find(|(_, ((key, _), name))| key == *name);
    if let Some((i, _)) = next {
        require_payload!(mut vm, args[0] => Native::JsonDecoder { index, .. });
        *index = (i + 1) as i32;
        return Ok(JValue::Int(i as i32));
    }
    Ok(JValue::Int(-1))
}

/// `CompositeDecoder.decodeStringElement(descriptor, index)`.
pub(crate) fn dec_decode_string_element(vm: &mut Vm, args: &[JValue]) -> R {
    if vm.trace_enabled {
        eprintln!("DEXVM_TRACE native dec_decode_string_element");
    }
    let element = require_payload!(vm, args[0] => Native::JsonDecoder { element, .. } => *element);
    let index = int_of(vm, args[2]);
    let s = member_by_index(vm, element, args[1], index)
        .map(jsonval_to_string)
        .unwrap_or_default();
    Ok(new_str(vm, &s))
}

fn member_primitive<'a>(vm: &'a Vm, args: &[JValue]) -> Option<&'a JsonVal> {
    let element = match payload(vm, args[0]) {
        Some(Native::JsonDecoder { element, .. }) => *element,
        _ => return None,
    };
    let index = int_of(vm, args[2]);
    member_by_index(vm, element, args[1], index)
}

/// `CompositeDecoder.decodeIntElement(descriptor, index)`.
pub(crate) fn dec_decode_int_element(vm: &mut Vm, args: &[JValue]) -> R {
    if vm.trace_enabled {
        eprintln!("DEXVM_TRACE native dec_decode_int_element");
    }
    decode_integral_member::<i32>(vm, args)
}

pub(super) fn decode_integral_member<T: JsonNumber>(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(member_primitive(vm, args)
        .and_then(|v| T::convert(v, NumberMode::Member))
        .unwrap_or_default()
        .register())
}

pub(super) fn decode_float(vm: &mut Vm, value: Option<f64>) -> R {
    value
        .map(|v| JValue::Float(v as f32))
        .ok_or_else(|| iae(vm, "Invalid float value"))
}

pub(super) fn decode_double(vm: &mut Vm, value: Option<f64>) -> R {
    value
        .map(JValue::Double)
        .ok_or_else(|| iae(vm, "Invalid double value"))
}

/// Converts a JSON number or numeric string to a decimal value.
pub(super) fn decimal_value(value: &JsonVal) -> Option<f64> {
    match value {
        JsonVal::Int(value) => Some(*value as f64),
        JsonVal::Double(value) => Some(*value),
        JsonVal::Str(value) => value.parse().ok(),
        _ => None,
    }
}

/// `CompositeDecoder.decodeFloatElement(descriptor, index)`.
pub(crate) fn dec_decode_float_element(vm: &mut Vm, args: &[JValue]) -> R {
    decode_float(vm, member_primitive(vm, args).and_then(decimal_value))
}

/// `CompositeDecoder.decodeDoubleElement(descriptor, index)`.
pub(crate) fn dec_decode_double_element(vm: &mut Vm, args: &[JValue]) -> R {
    decode_double(vm, member_primitive(vm, args).and_then(decimal_value))
}

/// `CompositeDecoder.decodeBooleanElement(descriptor, index)`.
pub(crate) fn dec_decode_bool_element(vm: &mut Vm, args: &[JValue]) -> R {
    let v = member_primitive(vm, args).unwrap_or(&JsonVal::Bool(false));
    Ok(JValue::Int(match v {
        JsonVal::Bool(b) => i32::from(*b),
        JsonVal::Str(s) => i32::from(!matches!(s.as_str(), "false" | "0" | "")),
        _ => 0,
    }))
}

/// `CompositeDecoder.decodeCollectionSize(descriptor)`.
pub(crate) fn dec_decode_collection_size(vm: &mut Vm, args: &[JValue]) -> R {
    let element = require_payload!(vm, args[0] => Native::JsonDecoder { element, .. } => *element);
    let n = match payload(vm, element) {
        Some(Native::Json(JsonVal::Array(items))) => items.len(),
        _ => 0,
    };
    Ok(JValue::Int(n as i32))
}

fn decode_member(vm: &mut Vm, args: &[JValue], nullable: bool) -> R {
    require_payload!(vm, args[0] => Native::JsonDecoder { element, module, .. });
    let module = *module;
    let index = int_of(vm, args[2]);
    let Some(child) = member_by_index(vm, *element, args[1], index).cloned() else {
        return Ok(JValue::Null);
    };
    if nullable && matches!(child, JsonVal::Null) {
        return Ok(JValue::Null);
    }
    if vm.trace_enabled {
        eprintln!(
            "DEXVM_TRACE decodeSerializableElement idx={index} child={:?}",
            summary_of(&child)
        );
    }
    let node = alloc_json_node(vm, child)?;
    run_serializer(vm, args[3], node, module)
}

/// `CompositeDecoder.decodeSerializableElement(descriptor, index, serializer,
/// previous)`.
pub(crate) fn dec_decode_serializable_element(vm: &mut Vm, args: &[JValue]) -> R {
    decode_member(vm, args, false)
}

/// `CompositeDecoder.decodeNullableSerializableElement(...)` — null members
/// decode to null, otherwise forwards to the non-null path.
pub(crate) fn dec_decode_nullable_serializable_element(vm: &mut Vm, args: &[JValue]) -> R {
    decode_member(vm, args, true)
}

/// `CompositeDecoder.endStructure(descriptor)`.
pub(crate) fn dec_end_structure(vm: &mut Vm, _args: &[JValue]) -> R {
    if vm.trace_enabled {
        eprintln!("DEXVM_TRACE native dec_end_structure");
    }
    Ok(JValue::Null)
}

/// `CompositeDecoder.decodeJsonElement()` (Decoder extension) — returns the
/// element currently being decoded.
pub(crate) fn dec_decode_json_element(vm: &mut Vm, args: &[JValue]) -> R {
    if vm.trace_enabled {
        eprintln!("DEXVM_TRACE native dec_decode_json_element");
    }
    let element = require_payload!(vm, args[0] => Native::JsonDecoder { element, .. } => *element);
    Ok(element)
}

pub(super) fn decoder_value(vm: &mut Vm, receiver: JValue) -> Result<Option<&JsonVal>, NatErr> {
    require_payload!(vm, receiver => Native::JsonDecoder { element, .. });
    Ok(match payload(vm, *element) {
        Some(Native::Json(value)) => Some(value),
        _ => None,
    })
}

pub(crate) fn dec_decode_int(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(JValue::Int(match decoder_value(vm, args[0])? {
        Some(JsonVal::Int(i)) => *i as i32,
        Some(JsonVal::Double(d)) => *d as i32,
        Some(JsonVal::Bool(b)) => i32::from(*b),
        _ => 0,
    }))
}
