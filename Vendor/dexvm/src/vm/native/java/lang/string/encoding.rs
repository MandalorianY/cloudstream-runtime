//! String constructors, conversion, and charset bridges.

use super::*;

pub(crate) fn string_init(_vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(JValue::Null)
}

pub(crate) fn string_init_copy(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[1])?;
    require_payload!(mut vm, args[0] => Native::Str(dst));
    *dst = s;
    Ok(JValue::Null)
}

pub(crate) fn string_init_chars(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[1] => Native::Array(ArrayData::Char(cs)));
    let s = u16str(cs);
    require_payload!(mut vm, args[0] => Native::Str(dst));
    *dst = s;
    Ok(JValue::Null)
}

pub(crate) fn string_init_bytes(vm: &mut Vm, args: &[JValue]) -> R {
    let b = require_payload!(vm, args[1] => Native::Array(ArrayData::Byte(bs)) => bs.clone());
    let charset = if args.len() > 2 {
        jstr(vm, args[2]).ok().unwrap_or_default()
    } else {
        String::new()
    };
    let s = decode_bytes(&b, &charset);
    require_payload!(mut vm, args[0] => Native::Str(dst));
    *dst = s;
    Ok(JValue::Null)
}

/// `String(byte[] bytes, int offset, int length, Charset charset)`.
pub(crate) fn string_init_bytes_range(vm: &mut Vm, args: &[JValue]) -> R {
    let b = require_payload!(vm, args[1] => Native::Array(ArrayData::Byte(bs)) => bs.clone());
    let off = int_of(vm, args[2]).max(0) as usize;
    let len = int_of(vm, args[3]).max(0) as usize;
    let end = off.saturating_add(len).min(b.len());
    let slice = if off <= end { &b[off..end] } else { &[] };
    let charset = jstr(vm, args[4]).ok().unwrap_or_default();
    let s = decode_bytes(slice, &charset);
    require_payload!(mut vm, args[0] => Native::Str(dst));
    *dst = s;
    Ok(JValue::Null)
}

/// `String(char[] value, int offset, int count)`.
pub(crate) fn string_init_chars_range(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[1] => Native::Array(ArrayData::Char(cs)));
    let cs = cs.clone();
    let off = int_of(vm, args[2]).max(0) as usize;
    let len = int_of(vm, args[3]).max(0) as usize;
    let end = off.saturating_add(len).min(cs.len());
    let slice = if off <= end { &cs[off..end] } else { &[] };
    let s = u16str(slice);
    require_payload!(mut vm, args[0] => Native::Str(dst));
    *dst = s;
    Ok(JValue::Null)
}

pub(crate) fn decode_bytes(bs: &[i8], charset: &str) -> String {
    decode_octets(&bs.iter().map(|&b| b as u8).collect::<Vec<_>>(), charset).into_owned()
}

pub(crate) fn decode_octets<'a>(bytes: &'a [u8], charset: &str) -> std::borrow::Cow<'a, str> {
    if latin1_charset(charset) {
        std::borrow::Cow::Owned(bytes.iter().copied().map(char::from).collect())
    } else {
        String::from_utf8_lossy(bytes)
    }
}

fn latin1_charset(charset: &str) -> bool {
    let up = charset.to_uppercase();
    up.contains("8859") || up.contains("LATIN1")
}

/// Transfer file bytes directly when they already represent the required text.
/// For recoding, check the exact output length before allocating the string.
#[cfg(feature = "android")]
pub(crate) fn decode_owned_octets(
    vm: &mut Vm,
    bytes: Vec<u8>,
    charset: &str,
) -> Result<String, NatErr> {
    let latin1 = latin1_charset(charset);
    let bytes = if latin1 && !bytes.is_ascii() {
        bytes
    } else {
        match String::from_utf8(bytes) {
            Ok(text) => return Ok(text),
            Err(error) => error.into_bytes(),
        }
    };
    let length = if latin1 {
        bytes.len() + bytes.iter().filter(|byte| !byte.is_ascii()).count()
    } else {
        bytes
            .utf8_chunks()
            .map(|chunk| {
                chunk.valid().len()
                    + if chunk.invalid().is_empty() {
                        0
                    } else {
                        '\u{fffd}'.len_utf8()
                    }
            })
            .sum()
    };
    if length > 8 * 1024 * 1024 {
        return Err(ioe(vm, "decoded text exceeds guest string limit"));
    }
    if !vm.execution.permits_exact_allocation(length) {
        return Err(ioe(vm, "decoded text exceeds available guest memory"));
    }
    let mut text = String::new();
    text.try_reserve_exact(length)
        .map_err(|error| ioe(vm, error.to_string()))?;
    if latin1 {
        text.extend(bytes.into_iter().map(char::from));
    } else {
        for chunk in bytes.utf8_chunks() {
            text.push_str(chunk.valid());
            if !chunk.invalid().is_empty() {
                text.push('\u{fffd}');
            }
        }
    }
    Ok(text)
}

pub(crate) fn encode_bytes(s: &str, charset: &str) -> Vec<i8> {
    let up = charset.to_uppercase();
    if up.contains("8859") || up.contains("LATIN1") {
        s.chars()
            .map(|c| ((c as u32).min(0xFF) as u8) as i8)
            .collect()
    } else {
        s.as_bytes().iter().map(|&b| b as i8).collect()
    }
}

pub(crate) fn string_value_of_obj(vm: &mut Vm, args: &[JValue]) -> R {
    if args[0].is_null_ref() {
        return Ok(new_str(vm, "null"));
    }
    let s = to_string_of(vm, args[0])?;
    Ok(new_str(vm, &s))
}

pub(crate) fn string_get_bytes(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    let charset = if args.len() > 1 {
        match payload(vm, args[1]) {
            Some(Native::Str(name)) => name.clone(),
            _ => jstr(vm, args[1])?,
        }
    } else {
        String::new()
    };
    let bytes = encode_bytes(&s, &charset);
    let class = vm
        .ensure_class_by_desc("[B")
        .map_err(nat_fatal)
        .or_else(|_| {
            vm.ensure_class_by_desc("[Ljava/lang/Object;")
                .map_err(nat_fatal)
        })?;
    Ok(JValue::Obj(vm.arena.alloc(
        class,
        Vec::new(),
        Some(Native::Array(ArrayData::Byte(bytes))),
    )))
}

pub(crate) fn string_to_char_array(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    let chars = u16(&s);
    let class = vm.ensure_class_by_desc("[C").map_err(nat_fatal)?;
    Ok(JValue::Obj(vm.arena.alloc(
        class,
        Vec::new(),
        Some(Native::Array(ArrayData::Char(chars))),
    )))
}

pub(crate) fn string_get_chars(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    let src_begin = int_of(vm, args[1]);
    let src_end = int_of(vm, args[2]);
    let dst_begin = int_of(vm, args[4]);
    require_payload!(vm, args[3] => Native::Array(ArrayData::Char(cs)));
    let v = u16(&s);
    if src_begin < 0 || src_end < src_begin || src_end as usize > v.len() {
        return Err(sioobe(vm, "String.getChars out of range"));
    }
    let n_copy = (src_end - src_begin) as usize;
    if dst_begin < 0 || (dst_begin as usize) + n_copy > cs.len() {
        return Err(aioobe(vm, dst_begin, cs.len() as i32));
    }
    require_payload!(mut vm, args[3] => Native::Array(ArrayData::Char(dst)));
    let db = dst_begin as usize;
    dst[db..db + n_copy].copy_from_slice(&v[src_begin as usize..src_end as usize]);
    Ok(JValue::Null)
}

pub(crate) fn string_value_of_chars(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Array(ArrayData::Char(cs)));
    Ok(new_str(vm, &u16str(cs)))
}
