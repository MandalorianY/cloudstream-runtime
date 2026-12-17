//! kotlinx.serialization.protobuf support.
//!
//! Implements enough of the protobuf wire format plus the
//! `ProtoBuf` / decoder shim surface to run plugin-generated serializers
//! from Android extension APKs (e.g. M+), following the same approach as
//! the JSON pipeline in `serialization.rs`: the host parses the wire bytes,
//! then drives the APK's own generated serializer bytecode through a shim
//! decoder (`Lkotlinx/serialization/protobuf/ProtoDecoder;`).
//!
//! Field numbers are recovered from `@ProtoNumber` annotation objects the
//! guest pushed onto its serial descriptors via `pushAnnotation`.

use super::*;
use crate::vm::object::WireValue;

pub(crate) type PR = Result<JValue, NatErr>;

// ---------------------------------------------------------------------------
// wire format parsing
// ---------------------------------------------------------------------------

fn fixed<const N: usize>(bytes: &mut &[u8]) -> Option<[u8; N]> {
    bytes.split_off(..N)?.try_into().ok()
}

pub(crate) fn parse_wire(mut bytes: &[u8]) -> Result<Vec<(u32, WireValue)>, String> {
    let mut fields = Vec::new();
    while !bytes.is_empty() {
        let key = read_varint(&mut bytes).ok_or("truncated tag")?;
        let field = key >> 3;
        if !(1..(1 << 29)).contains(&field) {
            return Err(format!("invalid field number {field}"));
        }
        let value = match key & 7 {
            0 => WireValue::Varint(read_varint(&mut bytes).ok_or("truncated varint")? as i64),
            1 => WireValue::Fixed64(u64::from_le_bytes(
                fixed(&mut bytes).ok_or("truncated fixed64")?,
            )),
            2 => {
                let len = read_varint(&mut bytes)
                    .and_then(|n| usize::try_from(n).ok())
                    .ok_or("truncated length")?;
                let data = bytes
                    .split_off(..len)
                    .ok_or("truncated length-delimited data")?;
                WireValue::Bytes(data.to_vec())
            }
            5 => WireValue::Fixed32(u32::from_le_bytes(
                fixed(&mut bytes).ok_or("truncated fixed32")?,
            )),
            other => return Err(format!("unsupported wire type {other}")),
        };
        fields.push((field as u32, value));
    }
    Ok(fields)
}

fn read_varint(bytes: &mut &[u8]) -> Option<u64> {
    let mut value = 0;
    for shift in (0..64).step_by(7) {
        let byte = *bytes.split_off_first()?;
        if shift == 63 && byte > 1 {
            return None;
        }
        value |= u64::from(byte & 0x7f) << shift;
        if byte < 0x80 {
            return Some(value);
        }
    }
    None
}

// ---------------------------------------------------------------------------
// descriptor helpers (field number <-> element index via @ProtoNumber)
// ---------------------------------------------------------------------------

/// Reads the proto field number of an `@ProtoNumber` annotation object.
/// The annotation is a guest class whose `<init>(I)` stores the number into
/// its only int field; scan the instance fields for it.
fn anno_field_number(vm: &Vm, anno: JValue) -> Option<i32> {
    let JValue::Obj(id) = anno else {
        return None;
    };
    let obj = vm.arena.get(id)?;
    for f in &obj.fields {
        if let JValue::Int(v) = f {
            return Some(*v);
        }
    }
    None
}

/// Maps a wire field number to a descriptor element index:
/// 1. exact match against an `@ProtoNumber` annotation on the element,
/// 2. otherwise the protobuf default numbering (`index + 1`) for elements
///    without any annotation,
/// 3. otherwise `None` (unknown field — skipped by the decoder).
fn field_index_for(vm: &Vm, descriptor: JValue, field_no: u32) -> Option<i32> {
    let Some(Native::SerialDescriptor {
        name,
        elements,
        element_annotations,
        ..
    }) = payload(vm, descriptor)
    else {
        if std::env::var("DEXVM_TRACE").is_ok() {
            eprintln!("PROTO map f{field_no}: no SerialDescriptor payload");
        }
        return Some((field_no as i32) - 1);
    };

    if std::env::var("DEXVM_TRACE").is_ok() {
        eprintln!(
            "PROTO map f{field_no}: descriptor name={name:?} elements={} annotations={}",
            elements.len(),
            element_annotations.len()
        );
        for (i, annos) in element_annotations.iter().enumerate() {
            let nums: Vec<String> = annos
                .iter()
                .map(|&a| format!("{:?}", anno_field_number(vm, a)))
                .collect();
            eprintln!("PROTO   elem{i} annos=[{}]", nums.join(","));
        }
    }

    for (i, annos) in element_annotations.iter().enumerate() {
        for &anno in annos {
            if let Some(num) = anno_field_number(vm, anno) {
                if num >= 0 && num as u32 == field_no {
                    return Some(i as i32);
                }
            }
        }
    }

    // Default numbering applies to un-annotated elements only.
    let idx = (field_no as i32) - 1;
    if idx >= 0
        && (idx as usize) < elements.len()
        && element_annotations
            .get(idx as usize)
            .is_some_and(|a| a.is_empty())
    {
        return Some(idx);
    }
    None
}

// ---------------------------------------------------------------------------
// decoder payload plumbing
// ---------------------------------------------------------------------------

fn take_current(vm: &mut Vm, decoder: JValue) -> Result<(u32, WireValue), NatErr> {
    require_payload!(mut vm, decoder => Native::ProtoDecoder { pending, .. });
    pending.take().ok_or_else(|| npe(vm))
}

fn wire_to_int(v: &WireValue) -> i32 {
    wire_to_long(v) as i32
}

fn wire_to_long(v: &WireValue) -> i64 {
    match v {
        WireValue::Varint(i) => *i,
        WireValue::Fixed32(u) => *u as i64,
        WireValue::Fixed64(b) => *b as i64,
        WireValue::Bytes(_) => 0,
    }
}

fn wire_to_bool(v: &WireValue) -> bool {
    match v {
        WireValue::Varint(i) => *i != 0,
        _ => false,
    }
}

fn wire_to_float(v: &WireValue) -> f32 {
    match v {
        WireValue::Fixed32(u) => f32::from_bits(*u),
        WireValue::Varint(i) => *i as f32,
        _ => 0.0,
    }
}

fn wire_to_double(v: &WireValue) -> f64 {
    match v {
        WireValue::Fixed64(b) => f64::from_bits(*b),
        WireValue::Varint(i) => *i as f64,
        _ => 0.0,
    }
}

// ---------------------------------------------------------------------------
// CompositeDecoder natives (class Lkotlinx/serialization/protobuf/ProtoDecoder;)
// ---------------------------------------------------------------------------

/// `CompositeDecoder.decodeElementIndex(descriptor)` — consumes the next
/// wire tag and returns the matching descriptor index (or -1 when done).
/// Unknown field numbers are skipped, mirroring kotlinx-protobuf's default
/// behaviour of ignoring unannotated/unknown fields.
pub(crate) fn p_decode_element_index(vm: &mut Vm, args: &[JValue]) -> PR {
    let trace = std::env::var("DEXVM_TRACE").is_ok();
    loop {
        require_payload!(mut vm, args[0] => Native::ProtoDecoder { fields, .. });
        let Some((number, value)) = fields.next() else {
            return Ok(JValue::Int(-1));
        };
        let Some(index) = field_index_for(vm, args[1], number) else {
            if trace {
                eprintln!("PROTO decodeElementIndex SKIP unknown field {number}");
            }
            continue;
        };
        if trace {
            eprintln!("PROTO decodeElementIndex field={number} -> idx={index}");
        }
        require_payload!(mut vm, args[0] => Native::ProtoDecoder { pending, .. });
        *pending = Some((number, value));
        return Ok(JValue::Int(index));
    }
}

fn p_decode_int_element(vm: &mut Vm, args: &[JValue]) -> PR {
    let (f, v) = take_current(vm, args[0])?;
    let r = wire_to_int(&v);
    if std::env::var("DEXVM_TRACE").is_ok() {
        eprintln!("PROTO int f{f} = {r}");
    }
    Ok(JValue::Int(r))
}

fn p_decode_long_element(vm: &mut Vm, args: &[JValue]) -> PR {
    let (_, v) = take_current(vm, args[0])?;
    Ok(JValue::Long(wire_to_long(&v)))
}

fn p_decode_boolean_element(vm: &mut Vm, args: &[JValue]) -> PR {
    if std::env::var("DEXVM_TRACE").is_ok() {
        eprintln!("PROTO bool element");
    }
    let (_, v) = take_current(vm, args[0])?;
    Ok(JValue::Int(i32::from(wire_to_bool(&v))))
}

fn p_decode_float_element(vm: &mut Vm, args: &[JValue]) -> PR {
    let (_, v) = take_current(vm, args[0])?;
    Ok(JValue::Float(wire_to_float(&v)))
}

fn p_decode_double_element(vm: &mut Vm, args: &[JValue]) -> PR {
    let (_, v) = take_current(vm, args[0])?;
    Ok(JValue::Double(wire_to_double(&v)))
}

fn p_decode_string_element(vm: &mut Vm, args: &[JValue]) -> PR {
    let (f, v) = take_current(vm, args[0])?;
    match v {
        WireValue::Bytes(b) => {
            let s = String::from_utf8_lossy(&b);
            if std::env::var("DEXVM_TRACE").is_ok() {
                eprintln!("PROTO string f{f} = {s:?}");
            }
            Ok(vm.alloc_text(s))
        }
        WireValue::Varint(_) => Err(npe(vm)),
        _ => Ok(new_str(vm, "")),
    }
}

fn p_decode_bytes_element(vm: &mut Vm, args: &[JValue]) -> PR {
    let (_, v) = take_current(vm, args[0])?;
    match v {
        WireValue::Bytes(b) => byte_array(vm, b),
        _ => Err(npe(vm)),
    }
}

fn new_decoder(vm: &mut Vm, fields: Vec<(u32, WireValue)>) -> PR {
    alloc(
        vm,
        PROTO_DECODER,
        Native::ProtoDecoder {
            fields: fields.into_iter(),
            pending: None,
        },
    )
}

/// Public entry used by `ArrayListSerializer.deserialize` when the decoder
/// is a protobuf decoder: consumes the repeated field's consecutive entries.
pub(crate) fn proto_list_deserialize(vm: &mut Vm, decoder: JValue, child_serializer: JValue) -> PR {
    require_payload!(mut vm, decoder => Native::ProtoDecoder { fields, pending });
    let Some((number, first)) = pending else {
        return Err(npe(vm));
    };
    // Finish advancing the decoder before invoking reentrant guest code.
    // Keep the pending value available for the list serializer's peek semantics.
    let count = fields
        .as_slice()
        .iter()
        .take_while(|(tag, _)| tag == number)
        .count();
    let mut items = Vec::with_capacity(count + 1);
    items.push(first.clone());
    items.extend(fields.take(count).map(|(_, value)| value));
    let mut out = Vec::with_capacity(items.len());
    for value in &items {
        out.push(wire_value_as(vm, value, child_serializer)?);
    }
    list_alloc(vm, out)
}

/// Converts one wire value into a JVM value using the given child serializer:
/// builtins are converted directly; message serializers recurse.
fn wire_value_as(vm: &mut Vm, v: &WireValue, serializer: JValue) -> PR {
    if let Some(Native::PrimitiveSerializer(kind)) = payload(vm, serializer) {
        let kind = *kind;
        return Ok(match kind {
            PrimitiveSerializerKind::Boolean => box_value::<bool>(vm, wire_to_int(v) != 0)?,
            PrimitiveSerializerKind::String => match v {
                WireValue::Bytes(b) => new_str(vm, &String::from_utf8_lossy(b)),
                _ => new_str(vm, ""),
            },
            PrimitiveSerializerKind::Int => JValue::Int(wire_to_int(v)),
            PrimitiveSerializerKind::Long => JValue::Long(wire_to_long(v)),
            PrimitiveSerializerKind::Float => JValue::Float(wire_to_float(v)),
            PrimitiveSerializerKind::Double => JValue::Double(wire_to_double(v)),
        });
    }

    // Message-typed field: hand the embedded bytes to the child serializer.
    let WireValue::Bytes(bytes) = v else {
        return Err(npe(vm));
    };
    let fields = parse_wire(bytes).map_err(|_| npe(vm))?;
    let child_decoder = new_decoder(vm, fields)?;
    invoke_deserialize(vm, serializer, child_decoder)
}

/// `CompositeDecoder.decodeSerializableElement(descriptor, index,
/// serializer, previous)` for protobuf.
pub(crate) fn p_decode_serializable_element(vm: &mut Vm, args: &[JValue]) -> PR {
    let serializer = args[3];

    if std::env::var("DEXVM_TRACE").is_ok() {
        let kind = match payload(vm, serializer) {
            Some(Native::ArrayListSerializer { .. }) => "list",
            Some(Native::PrimitiveSerializer(_)) => "primitive",
            Some(Native::JsonElementSerializer) => "jsonelement",
            _ => "message/other",
        };
        eprintln!("PROTO serializable element kind={kind}");
    }

    if let Some(Native::ArrayListSerializer { child }) = payload(vm, serializer) {
        return proto_list_deserialize(vm, args[0], *child);
    }
    let (_, value) = take_current(vm, args[0])?;
    wire_value_as(vm, &value, serializer)
}

// All registrations start with a receiver or format, then strategy and input.
// Synthetic default arguments follow the input and never participate in selection.
fn pb_decode<const BUFFERED: bool>(vm: &mut Vm, args: &[JValue]) -> PR {
    use std::borrow::Cow;
    let [_, serializer, source, ..] = args else {
        return Err(npe(vm));
    };
    let data = match unread_bytes(vm, *source) {
        Some(bytes) if BUFFERED => Cow::Borrowed(bytes),
        _ => Cow::Owned(
            bytes_of(vm, *source)
                .filter(|b| BUFFERED || !b.is_empty())
                .ok_or_else(|| npe(vm))?,
        ),
    };
    let len = data.len();
    let fields = parse_wire(&data).map_err(|e| iae(vm, format!("invalid protobuf: {e}")))?;
    if !BUFFERED && std::env::var("DEXVM_TRACE").is_ok() {
        eprintln!("PROTO pb_decode data_len={} fields={}", len, fields.len(),);
        for (f, v) in &fields {
            let desc = match v {
                WireValue::Varint(i) => format!("varint({i})"),
                WireValue::Fixed32(u) => format!("fixed32({u})"),
                WireValue::Fixed64(b) => format!("fixed64({b})"),
                WireValue::Bytes(b) => {
                    format!("bytes[{}]", b.len())
                }
            };
            eprintln!("PROTO   field {f}: {desc}");
        }
    }
    let decoder = new_decoder(vm, fields)?;
    invoke_deserialize(vm, *serializer, decoder)
}

/// `encodeToByteArray` — not needed by any Android source flow we support;
/// fail loudly rather than silently producing wrong bytes.
pub(crate) fn pb_encode_unsupported(_vm: &mut Vm, _args: &[JValue]) -> PR {
    Err(nat_fatal(JvmError::Resolution(
        "ProtoBuf.encodeToByteArray is not supported".into(),
    )))
}

// ---------------------------------------------------------------------------
// native table
// ---------------------------------------------------------------------------

pub(crate) const PROTO_DECODER: &str = "Lkotlinx/serialization/protobuf/ProtoDecoder;";
pub(crate) const PROTO_BUF: &str = "Lkotlinx/serialization/protobuf/ProtoBuf;";

pub(crate) static PROTO_TABLE: &[NativeEntry] = binding_table! {
    [PROTO_DECODER]
        instance "beginStructure" "(Lkotlinx/serialization/descriptors/SerialDescriptor;)Lkotlinx/serialization/encoding/CompositeDecoder;" => return_first;
        instance "decodeSequentially" "()Z" => return_int::<0>;
        instance "decodeElementIndex" "(Lkotlinx/serialization/descriptors/SerialDescriptor;)I" => p_decode_element_index;
        instance "decodeIntElement" "(Lkotlinx/serialization/descriptors/SerialDescriptor;I)I" => p_decode_int_element;
        instance "decodeLongElement" "(Lkotlinx/serialization/descriptors/SerialDescriptor;I)J" => p_decode_long_element;
        instance "decodeBooleanElement" "(Lkotlinx/serialization/descriptors/SerialDescriptor;I)Z" => p_decode_boolean_element;
        instance "decodeFloatElement" "(Lkotlinx/serialization/descriptors/SerialDescriptor;I)F" => p_decode_float_element;
        instance "decodeDoubleElement" "(Lkotlinx/serialization/descriptors/SerialDescriptor;I)D" => p_decode_double_element;
        instance "decodeStringElement" "(Lkotlinx/serialization/descriptors/SerialDescriptor;I)Ljava/lang/String;" => p_decode_string_element;
        instance "decodeBytesElement" "(Lkotlinx/serialization/descriptors/SerialDescriptor;I)[B" => p_decode_bytes_element;
        instance "decodeSerializableElement" "(Lkotlinx/serialization/descriptors/SerialDescriptor;ILkotlinx/serialization/DeserializationStrategy;Ljava/lang/Object;)Ljava/lang/Object;" => p_decode_serializable_element;
        instance "endStructure" "(Lkotlinx/serialization/descriptors/SerialDescriptor;)V" => return_void;
    // ProtoBuf instance + companion entry points. The `$default`-style
    // synthetic signatures carry a trailing (int, Object) mask pair.
    [PROTO_BUF]
        instance "decodeFromByteArray" "(Lkotlinx/serialization/DeserializationStrategy;[B)Ljava/lang/Object;" => pb_decode::<false>;
        static "decodeFromByteArray$default" "(Lkotlinx/serialization/protobuf/ProtoBuf;Lkotlinx/serialization/DeserializationStrategy;[BILjava/lang/Object;)Ljava/lang/Object;" => pb_decode::<false>;
    ["Lkotlinx/serialization/protobuf/ProtoBuf$Companion;"]
        instance "decodeFromByteArray" "(Lkotlinx/serialization/DeserializationStrategy;[B)Ljava/lang/Object;" => pb_decode::<false>;
    [PROTO_BUF]
        instance "decodeFromBufferedSource" "(Lkotlinx/serialization/DeserializationStrategy;Lokio/BufferedSource;)Ljava/lang/Object;" => pb_decode::<true>;
    ["Lkotlinx/serialization/protobuf/ProtoBuf$Companion;"]
        instance "decodeFromBufferedSource" "(Lkotlinx/serialization/DeserializationStrategy;Lokio/BufferedSource;)Ljava/lang/Object;" => pb_decode::<true>;
    ["Lkotlinx/serialization/protobuf/okio/ProtobufOkioKt;"]
        static "decodeFromBufferedSource" "(Lkotlinx/serialization/BinaryFormat;Lkotlinx/serialization/DeserializationStrategy;Lokio/BufferedSource;)Ljava/lang/Object;" => pb_decode::<true>;
    [PROTO_BUF] instance "encodeToByteArray" "(Lkotlinx/serialization/SerializationStrategy;Ljava/lang/Object;)[B" => pb_encode_unsupported;
};

#[test]
fn decode_entry_points_dispatch_to_the_strategy_and_preserve_the_cursor() {
    with_vm(|vm| {
        vm.register_native(ne!(
            "Ltest/ReadTag;",
            "deserialize",
            "(Lkotlinx/serialization/encoding/Decoder;)Ljava/lang/Object;",
            true,
            |vm, args| {
                let decoder = args[1];
                assert_eq!(
                    p_decode_element_index(vm, &[decoder, JValue::Null])?,
                    JValue::Int(0)
                );
                p_decode_int_element(vm, &[decoder])
            }
        ))
        .unwrap();
        let strategy = opaque_object(vm, "Ltest/ReadTag;").unwrap();
        let source = alloc(
            vm,
            "Lokio/Buffer;",
            Native::OkioBuf {
                bytes: vec![0, 8, 42].into(),
                pos: 1,
            },
        )
        .unwrap();
        let array = byte_array(vm, vec![8, 42]).unwrap();
        let mut tested = 0;
        for entry in PROTO_TABLE
            .iter()
            .filter(|e| e.name.starts_with("decodeFrom"))
        {
            let input = if entry.name == "decodeFromBufferedSource" {
                source
            } else {
                array
            };
            let format = opaque_object(
                vm,
                if entry.instance {
                    entry.class
                } else {
                    PROTO_BUF
                },
            )
            .unwrap();
            let result = if entry.instance {
                vm.invoke_virtual_args(format, entry.name, entry.sig, vec![strategy, input])
            } else {
                let mut args = vec![format, strategy, input];
                if entry.name.ends_with("$default") {
                    args.extend([JValue::Int(0), JValue::Null]);
                }
                vm.invoke_static(entry.class, entry.name, entry.sig, args)
            };
            assert_eq!(result.unwrap(), JValue::Int(42));
            assert_eq!(unread_bytes(vm, source), Some(&[8, 42][..]));
            tested += 1;
        }
        assert_eq!(tested, 6);
    });
}

#[test]
fn repeated_fields_stop_at_the_next_tag_and_unknown_fields_are_skipped() {
    with_vm(|vm| {
        let desc = alloc(
            vm,
            "Lkotlinx/serialization/descriptors/SerialDescriptor;",
            Native::SerialDescriptor {
                name: "Test".into(),
                elements: vec!["a".into(), "b".into()],
                element_annotations: vec![vec![], vec![]],
            },
        )
        .unwrap();
        let child = alloc(
            vm,
            "Lkotlinx/serialization/internal/IntSerializer;",
            Native::PrimitiveSerializer(PrimitiveSerializerKind::Int),
        )
        .unwrap();
        let fields = parse_wire(&[24, 0, 8, 5, 8, 7, 16, 9, 8, 11]).unwrap();
        let decoder = new_decoder(vm, fields).unwrap();
        let args = [decoder, desc];
        assert_eq!(p_decode_element_index(vm, &args).unwrap(), JValue::Int(0));
        let list = proto_list_deserialize(vm, decoder, child).unwrap();
        assert_eq!(
            coll_elems(vm, list).unwrap(),
            [JValue::Int(5), JValue::Int(7)]
        );
        for (index, value) in [(1, 9), (0, 11)] {
            assert_eq!(
                p_decode_element_index(vm, &args).unwrap(),
                JValue::Int(index)
            );
            assert_eq!(p_decode_int_element(vm, &args).unwrap(), JValue::Int(value));
            assert!(p_decode_int_element(vm, &args).is_err());
        }
        assert_eq!(p_decode_element_index(vm, &args).unwrap(), JValue::Int(-1));
    });
}

#[test]
fn wire_reader_rejects_truncation_and_overflow() {
    for input in [&[9, 0][..], &[13, 0], &[10, 2, 0], &[8, 128], &[0]] {
        assert!(parse_wire(input).is_err());
    }
    for last in [1, 2] {
        let mut input = vec![10];
        input.extend([255; 9]);
        input.push(last);
        assert!(parse_wire(&input).is_err());
    }
}
