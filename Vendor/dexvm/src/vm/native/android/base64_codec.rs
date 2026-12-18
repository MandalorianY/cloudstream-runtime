//! Android-specific Base64 flags and guest compatibility semantics.

use super::*;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD};

/// Android ignores bytes outside the selected alphabet, not just whitespace.
/// An omitted suffix is legal; an explicit padding suffix must be complete.
/// Keep these semantics local to android.util, not java.util or Kotlin.
fn decode_android(vm: &mut Vm, mut input: Vec<u8>, flags: i32) -> R {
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
    let decoded = engine
        .decode(&input)
        .map_err(|_| iae(vm, "Base64 decode failed"))?;
    drop(input);
    byte_array(vm, decoded)
}

pub(super) fn base64_decode(vm: &mut Vm, args: &[JValue]) -> R {
    let input = jstr(vm, args[0])?.into_bytes();
    decode_android(vm, input, int_of(vm, args[1]))
}

/// `android.util.Base64.encodeToString(byte[], int)`.
pub(super) fn base64_encode_to_string(vm: &mut Vm, args: &[JValue]) -> R {
    let bytes = bytes_of(vm, args[0]).ok_or_else(|| npe(vm))?;
    let flags = int_of(vm, args[1]);
    let url_safe = flags & 8 != 0;
    let no_padding = flags & 1 != 0;
    let raw = match (url_safe, no_padding) {
        (false, false) => STANDARD.encode(bytes),
        (false, true) => STANDARD_NO_PAD.encode(bytes),
        (true, false) => URL_SAFE.encode(bytes),
        (true, true) => URL_SAFE_NO_PAD.encode(bytes),
    };
    if flags & 2 != 0 || raw.is_empty() {
        return Ok(new_str(vm, &raw));
    }
    let newline = if flags & 4 != 0 { "\r\n" } else { "\n" };
    let mut wrapped = raw
        .as_bytes()
        .chunks(76)
        .map(|line| std::str::from_utf8(line).expect("base64 is ASCII"))
        .collect::<Vec<_>>()
        .join(newline);
    wrapped.push_str(newline);
    Ok(new_str(vm, &wrapped))
}

/// `Base64.decode(byte[], int) -> [B`: byte-input sibling of `base64_decode`.
pub(super) fn base64_decode_bytes(vm: &mut Vm, args: &[JValue]) -> R {
    let bytes = bytes_of(vm, args[0]).ok_or_else(|| npe(vm))?;
    decode_android(vm, bytes, int_of(vm, args[1]))
}

/// `Base64.encode(byte[], int) -> [B`: byte-output sibling of
/// `base64_encode_to_string` with the same flag semantics.
pub(super) fn base64_encode_bytes(vm: &mut Vm, args: &[JValue]) -> R {
    let bytes = bytes_of(vm, args[0]).ok_or_else(|| npe(vm))?;
    let flags = int_of(vm, args[1]);
    let url_safe = flags & 8 != 0;
    let no_padding = flags & 1 != 0;
    let raw = match (url_safe, no_padding) {
        (false, false) => STANDARD.encode(bytes),
        (false, true) => STANDARD_NO_PAD.encode(bytes),
        (true, false) => URL_SAFE.encode(bytes),
        (true, true) => URL_SAFE_NO_PAD.encode(bytes),
    };
    let wrapped = if flags & 2 != 0 || raw.is_empty() {
        raw.into_bytes()
    } else {
        let newline: &[u8] = if flags & 4 != 0 { b"\r\n" } else { b"\n" };
        let mut out: Vec<u8> = raw.as_bytes().chunks(76).collect::<Vec<_>>().join(newline);
        out.extend_from_slice(newline);
        out
    };
    byte_array(vm, wrapped)
}
/// `Base64InputStream.<init>`: the decode stream is not implemented.
pub(super) fn base64_input_stream_init(_vm: &mut Vm, _args: &[JValue]) -> R {
    log::warn!("Base64InputStream is not implemented on the host; it reads nothing");
    Ok(JValue::Null)
}
