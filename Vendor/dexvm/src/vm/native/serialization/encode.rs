//! Encoder state and composite numeric writes.

use super::*;

pub(crate) fn enc_begin_structure(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::JsonEncoder { value, elements });
    *value = None;
    elements.clear();
    Ok(args[0])
}

fn descriptor_element_name(vm: &Vm, descriptor: JValue, index: i32) -> String {
    match payload(vm, descriptor) {
        Some(Native::SerialDescriptor { elements, .. }) => elements
            .get(index as usize)
            .cloned()
            .unwrap_or_else(|| index.to_string()),
        _ => index.to_string(),
    }
}

pub(super) fn encoder_push_member(vm: &mut Vm, args: &[JValue], value: JsonVal) -> R {
    let name = descriptor_element_name(vm, args[1], int_of(vm, args[2]));
    require_payload!(mut vm, args[0] => Native::JsonEncoder { elements, .. });
    elements.push((name, value));
    Ok(JValue::Null)
}

pub(crate) fn enc_encode_serializable_element(vm: &mut Vm, args: &[JValue]) -> R {
    let value = run_serializer_encode(vm, args[3], args[4])?;
    encoder_push_member(vm, args, value)
}

pub(crate) fn enc_encode_nullable_serializable_element(vm: &mut Vm, args: &[JValue]) -> R {
    if args[4].is_null_ref() {
        return encoder_push_member(vm, args, JsonVal::Null);
    }
    enc_encode_serializable_element(vm, args)
}

pub(super) fn encoder_set_value(vm: &mut Vm, encoder: JValue, value: JsonVal) -> R {
    require_payload!(mut vm, encoder => Native::JsonEncoder { value: slot, .. });
    *slot = Some(value);
    Ok(JValue::Null)
}

pub(super) fn encode_number<T: JsonNumber>(vm: &mut Vm, args: &[JValue]) -> R {
    encoder_set_value(vm, args[0], T::read(vm, args[1]).encode())
}

pub(super) fn encode_number_member<T: JsonNumber>(vm: &mut Vm, args: &[JValue]) -> R {
    encoder_push_member(vm, args, T::read(vm, args[3]).encode())
}

/// The nullable wrapper only changes null handling at call sites in the
/// generated serializer, so retaining the underlying serializer is enough.
pub(crate) fn builtin_get_nullable(_vm: &mut Vm, args: &[JValue]) -> R {
    Ok(args[0])
}

pub(crate) fn lazy_primitive_serializer(
    vm: &mut Vm,
    desc: &str,
    kind: PrimitiveSerializerKind,
) -> JValue {
    alloc(vm, desc, Native::PrimitiveSerializer(kind)).unwrap_or(JValue::Null)
}

pub(crate) fn lazy_json_element_serializer(vm: &mut Vm) -> JValue {
    alloc(
        vm,
        "Lkotlinx/serialization/json/JsonElementSerializer;",
        Native::JsonElementSerializer,
    )
    .expect("JsonElementSerializer singleton")
}
