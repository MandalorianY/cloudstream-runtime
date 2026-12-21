//! Android-specific Base64 flags and guest compatibility semantics.

use super::*;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD};

/// Android ignores bytes outside the selected alphabet, not just whitespace.
/// An omitted suffix is legal; an explicit padding suffix must be complete.
/// Keep these semantics local to android.util, not java.util or Kotlin.
fn decode_bytes(mut input: Vec<u8>, flags: i32) -> Result<Vec<u8>, base64::DecodeError> {
    use base64::engine::general_purpose::{GeneralPurpose, GeneralPurposeConfig};
    const CONFIG: GeneralPurposeConfig =
        GeneralPurposeConfig::new().with_decode_allow_trailing_bits(true);
    const STD: GeneralPurpose = GeneralPurpose::new(&base64::alphabet::STANDARD, CONFIG);
    const URL: GeneralPurpose = GeneralPurpose::new(&base64::alphabet::URL_SAFE, CONFIG);

    let url = flags & 8 != 0;
    let pair = if url { b"-_" } else { b"+/" };
    input.retain(|b| b.is_ascii_alphanumeric() || *b == b'=' || pair.contains(b));
    if !input.ends_with(b"=") {
        match input.len() % 4 {
            2 => input.extend_from_slice(b"=="),
            3 => input.push(b'='),
            _ => {}
        }
    }
    let engine = if url { &URL } else { &STD };
    engine.decode(input)
}

fn decode_android(vm: &mut Vm, input: Vec<u8>, flags: i32) -> R {
    let decoded = decode_bytes(input, flags).map_err(|_| iae(vm, "Base64 decode failed"))?;
    byte_array(vm, decoded)
}

pub(super) fn base64_decode(vm: &mut Vm, args: &[JValue]) -> R {
    let input = jstr(vm, args[0])?.into_bytes();
    decode_android(vm, input, int_of(vm, args[1]))
}

// The whole-array and offset/length overloads share all flag handling.
fn byte_input_range(vm: &mut Vm, args: &[JValue]) -> Result<(Vec<u8>, i32), NatErr> {
    require_payload!(vm, args[0] => Native::Array(ArrayData::Byte(bytes)));
    let (slice, flags) = match args {
        [_, flags] => (bytes.as_slice(), *flags),
        [_, off, len, flags] => {
            let start = int_of(vm, *off);
            let count = int_of(vm, *len);
            let Some(slice) = bytes
                .get(start as usize..)
                .and_then(|tail| tail.get(..count as usize))
            else {
                return Err(aioobe(vm, start.saturating_add(count), bytes.len() as i32));
            };
            (slice, *flags)
        }
        _ => return Err(iae(vm, "invalid Base64 arguments")),
    };
    Ok((slice.iter().map(|&b| b as u8).collect(), int_of(vm, flags)))
}

pub(super) fn base64_decode_bytes(vm: &mut Vm, args: &[JValue]) -> R {
    let (bytes, flags) = byte_input_range(vm, args)?;
    decode_android(vm, bytes, flags)
}

pub(super) fn base64_encode_to_string(vm: &mut Vm, args: &[JValue]) -> R {
    let encoded = encode_android(vm, args)?;
    Ok(vm.alloc_owned_string(encoded))
}

pub(super) fn base64_encode_bytes(vm: &mut Vm, args: &[JValue]) -> R {
    let encoded = encode_android(vm, args)?;
    byte_array(vm, encoded.into_bytes())
}

fn encode_android(vm: &mut Vm, args: &[JValue]) -> Result<String, NatErr> {
    let (bytes, flags) = byte_input_range(vm, args)?;
    let url_safe = flags & 8 != 0;
    let no_padding = flags & 1 != 0;
    let raw = match (url_safe, no_padding) {
        (false, false) => STANDARD.encode(bytes),
        (false, true) => STANDARD_NO_PAD.encode(bytes),
        (true, false) => URL_SAFE.encode(bytes),
        (true, true) => URL_SAFE_NO_PAD.encode(bytes),
    };
    if flags & 2 != 0 || raw.is_empty() {
        return Ok(raw);
    }
    let newline = if flags & 4 != 0 { "\r\n" } else { "\n" };
    let mut wrapped = raw
        .as_bytes()
        .chunks(76)
        .map(|line| std::str::from_utf8(line).expect("base64 is ASCII"))
        .collect::<Vec<_>>()
        .join(newline);
    wrapped.push_str(newline);
    Ok(wrapped)
}

// Like the inflater shim, materialize the remaining in-memory stream once
// and use the inherited InputStream operations for reads and skips.
pub(super) fn base64_input_stream_init(vm: &mut Vm, args: &[JValue]) -> R {
    if args[1].is_null_ref() {
        return Err(npe(vm));
    }
    let Some(Native::ByteArrayInputStream { bytes, pos }) = payload(vm, args[1]) else {
        return Err(ioe(vm, "Base64 requires an in-memory stream"));
    };
    let input = &bytes[*pos..];
    vm.execution
        .check_allocation(input.len().saturating_mul(2))
        .map_err(nat_fatal)?;
    let decoded = decode_bytes(input.to_vec(), int_of(vm, args[2]))
        .map_err(|_| ioe(vm, "Base64 decode failed"))?;
    if let Some(Native::ByteArrayInputStream { bytes, pos }) = payload_mut(vm, args[1]) {
        *pos = bytes.len();
    }
    let id = args[0].as_obj();
    vm.arena.objects[id as usize].native = Some(Native::ByteArrayInputStream {
        bytes: decoded.into(),
        pos: 0,
    });
    vm.arena.update_payload_size(id);
    Ok(JValue::Null)
}

#[test]
fn base64_input_stream_reads_remaining_url_safe_data() {
    with_vm(|vm| {
        let src = byte_input(vm, b"x_w".to_vec().into()).unwrap();
        assert_eq!(
            vm.invoke_virtual(src, "read", "()I").unwrap(),
            JValue::Int(120)
        );
        let stream = opaque_inst(vm, "Landroid/util/Base64InputStream;");
        base64_input_stream_init(vm, &[stream, src, JValue::Int(8)]).unwrap();
        for expected in [255, -1] {
            assert_eq!(
                vm.invoke_virtual(stream, "read", "()I").unwrap(),
                JValue::Int(expected)
            );
        }
        assert_eq!(
            vm.invoke_virtual(src, "read", "()I").unwrap(),
            JValue::Int(-1)
        );
        let bad = byte_input(vm, b"A".to_vec().into()).unwrap();
        assert!(base64_input_stream_init(vm, &[stream, bad, JValue::Int(0)]).is_err());
    });
}

#[test]
fn base64_subranges_use_only_selected_bytes_and_flags() {
    with_vm(|vm| {
        let cls = "Landroid/util/Base64;";
        let input = byte_array(vm, vec![1, 255, 2]).unwrap();
        let args = vec![input, JValue::Int(1), JValue::Int(1), JValue::Int(11)];
        let encoded = vm
            .invoke_static(
                cls,
                "encodeToString",
                "([BIII)Ljava/lang/String;",
                args.clone(),
            )
            .unwrap();
        assert_eq!(peek_str(vm, encoded), Some("_w"));
        let bytes = vm.invoke_static(cls, "encode", "([BIII)[B", args).unwrap();
        assert_eq!(bytes_of(vm, bytes).unwrap(), b"_w");
        let src = byte_array(vm, b"X_wY".to_vec()).unwrap();
        let decoded = vm
            .invoke_static(
                cls,
                "decode",
                "([BIII)[B",
                vec![src, JValue::Int(1), JValue::Int(2), JValue::Int(8)],
            )
            .unwrap();
        assert_eq!(bytes_of(vm, decoded).unwrap(), [255]);
        for (off, len) in [(-1, 1), (0, -1), (2, 2), (i32::MAX, 1)] {
            assert!(matches!(
                base64_encode_bytes(
                    vm,
                    &[input, JValue::Int(off), JValue::Int(len), JValue::Int(0)]
                ),
                Err(NatErr::Throw(_))
            ));
        }
    });
}
