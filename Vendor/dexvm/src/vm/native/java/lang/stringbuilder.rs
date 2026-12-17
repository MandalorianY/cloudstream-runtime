//! java.lang.StringBuilder host shims.

use crate::vm::native::*;

const MAX_BUILDER_BYTES: usize = 8 * 1024 * 1024;

fn reserve_builder(vm: &mut Vm, target: JValue, required: usize) -> Result<(), NatErr> {
    let (length, capacity) = match payload(vm, target) {
        Some(Native::StringBuilder(value)) => (value.len(), value.capacity()),
        _ => return Err(npe(vm)),
    };
    if required > MAX_BUILDER_BYTES {
        return Err(nat_fatal(JvmError::Fatal(
            "guest string allocation limit exceeded".into(),
        )));
    }
    if required <= capacity {
        return Ok(());
    }
    let goal = capacity
        .saturating_mul(2)
        .max(required)
        .min(MAX_BUILDER_BYTES);
    vm.execution
        .check_allocation(goal - capacity)
        .map_err(nat_fatal)?;
    require_payload!(mut vm, target => Native::StringBuilder(value));
    value.try_reserve_exact(goal - length).map_err(|error| {
        nat_fatal(JvmError::Fatal(format!(
            "guest string allocation failed: {error}"
        )))
    })?;
    vm.arena.update_payload_size(target.as_obj());
    Ok(())
}

fn replace_builder(vm: &mut Vm, target: JValue, text: String) -> Result<(), NatErr> {
    if text.len() > MAX_BUILDER_BYTES {
        return Err(nat_fatal(JvmError::Fatal(
            "guest string allocation limit exceeded".into(),
        )));
    }
    require_payload!(mut vm, target => Native::StringBuilder(value));
    *value = text;
    vm.arena.update_payload_size(target.as_obj());
    Ok(())
}

fn append_bounded(vm: &mut Vm, target: JValue, text: &str) -> R {
    require_payload!(vm, target => Native::StringBuilder(value));
    reserve_builder(vm, target, value.len().saturating_add(text.len()))?;
    require_payload!(mut vm, target => Native::StringBuilder(value));
    value.push_str(text);
    Ok(target)
}

// java.lang.StringBuilder
// ---------------------------------------------------------------------------

pub(crate) fn sb_init(vm: &mut Vm, args: &[JValue]) -> R {
    let init = if args.len() > 1 && matches!(args[1], JValue::Obj(_)) {
        jstr(vm, args[1]).ok()
    } else {
        None
    };
    replace_builder(vm, args[0], init.unwrap_or_default())?;
    Ok(JValue::Null)
}

pub(crate) fn sb_to_string(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::StringBuilder(s));
    let s = s.clone();
    Ok(new_str(vm, &s))
}

fn append_reference(
    vm: &mut Vm,
    args: &[JValue],
    render: impl FnOnce(&mut Vm, JValue) -> Result<String, NatErr>,
) -> R {
    if args[1].is_null_ref() {
        return append_bounded(vm, args[0], "null");
    }
    let text = render(vm, args[1])?;
    append_bounded(vm, args[0], &text)
}

pub(crate) fn sb_append_charseq_range(vm: &mut Vm, args: &[JValue]) -> R {
    let s = if args[1].is_null_ref() {
        "null".to_string()
    } else {
        charseq_of(vm, args[1])?
    };
    let start = int_of(vm, args[2]).max(0) as usize;
    let end = (int_of(vm, args[3]).max(0) as usize).min(s.chars().count());
    let slice: String = s
        .chars()
        .skip(start)
        .take(end.saturating_sub(start))
        .collect();
    append_bounded(vm, args[0], &slice)
}

pub(crate) fn sb_append_bool(vm: &mut Vm, args: &[JValue]) -> R {
    let s = if bool_of(vm, args[1]) {
        "true"
    } else {
        "false"
    };
    append_bounded(vm, args[0], s)
}

pub(crate) fn sb_append_chars_range(vm: &mut Vm, args: &[JValue]) -> R {
    let offset = int_of(vm, args[2]);
    let length = int_of(vm, args[3]);
    require_payload!(vm, args[1] => Native::Array(ArrayData::Char(chars)));
    if offset < 0
        || length < 0
        || offset as usize > chars.len()
        || length as usize > chars.len() - offset as usize
    {
        return Err(ioobe(vm, offset));
    }
    let text = u16str(&chars[offset as usize..offset as usize + length as usize]);
    append_bounded(vm, args[0], &text)
}

pub(crate) fn sb_length(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::StringBuilder(s));
    Ok(JValue::Int(u16len(s) as i32))
}

pub(crate) fn sb_char_at(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::StringBuilder(s));
    let i = int_of(vm, args[1]);
    match char_at(s, i.max(0) as usize) {
        Some(c) => Ok(JValue::Int(i32::from(c))),
        None => Err(ioobe(vm, i)),
    }
}

pub(crate) fn sb_set_char_at(vm: &mut Vm, args: &[JValue]) -> R {
    let index = int_of(vm, args[1]);
    let replacement = int_of(vm, args[2]) as u16;
    require_payload!(vm, args[0] => Native::StringBuilder(current));
    let mut units = u16(current);
    if index < 0 || index as usize >= units.len() {
        return Err(sioobe(vm, "StringBuilder.setCharAt out of range"));
    }
    units[index as usize] = replacement;
    let updated = String::from_utf16(&units)
        .map_err(|_| sioobe(vm, "unsupported unpaired UTF16 surrogate"))?;
    replace_builder(vm, args[0], updated)?;
    Ok(JValue::Null)
}

pub(crate) fn sb_substring(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::StringBuilder(s));
    let begin = int_of(vm, args[1]);
    let end = if args.len() > 2 {
        int_of(vm, args[2])
    } else {
        u16len(s) as i32
    };
    let v = u16(s);
    if begin < 0 || end < begin || end as usize > v.len() {
        return Err(sioobe(vm, "StringBuilder.substring out of range"));
    }
    Ok(new_str(vm, &u16str(&v[begin as usize..end as usize])))
}

pub(crate) fn sb_delete(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::StringBuilder(s));
    let begin = int_of(vm, args[1]);
    let end = int_of(vm, args[2]);
    let v = u16(s);
    if begin < 0 || begin > v.len() as i32 {
        return Err(sioobe(vm, "StringBuilder.delete out of range"));
    }
    let end = end.clamp(begin, v.len() as i32);
    let mut kept: Vec<u16> = Vec::with_capacity(v.len() - (end - begin) as usize);
    kept.extend_from_slice(&v[..begin as usize]);
    kept.extend_from_slice(&v[end as usize..]);
    let out = u16str(&kept);
    replace_builder(vm, args[0], out)?;
    Ok(args[0])
}

pub(crate) fn sb_replace(vm: &mut Vm, args: &[JValue]) -> R {
    let replacement = jstr(vm, args[3])?;
    require_payload!(vm, args[0] => Native::StringBuilder(current));
    let start = int_of(vm, args[1]);
    let end = int_of(vm, args[2]);
    let mut units = u16(current);
    if start < 0 || start as usize > units.len() || end < start {
        return Err(sioobe(vm, "StringBuilder.replace out of range"));
    }
    let end = (end as usize).min(units.len());
    if current.len().saturating_add(replacement.len()) > 8 * 1024 * 1024 {
        return Err(nat_fatal(JvmError::Fatal(
            "guest string allocation limit exceeded".into(),
        )));
    }
    vm.execution
        .check_allocation(replacement.len().saturating_mul(3))
        .map_err(nat_fatal)?;
    units.splice(start as usize..end, replacement.encode_utf16());
    let updated = String::from_utf16(&units)
        .map_err(|_| sioobe(vm, "unsupported unpaired UTF16 surrogate"))?;
    replace_builder(vm, args[0], updated)?;
    Ok(args[0])
}

pub(crate) fn sb_set_length(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::StringBuilder(s));
    let new_len = int_of(vm, args[1]);
    if new_len < 0 {
        return Err(sioobe(vm, "StringBuilder.setLength negative"));
    }
    vm.check_array_allocation("C", new_len as usize)
        .map_err(nat_fatal)?;
    let v = u16(s);
    let out = if (new_len as usize) <= v.len() {
        u16str(&v[..new_len as usize])
    } else {
        let mut w = v.clone();
        w.resize(new_len as usize, 0);
        u16str(&w)
    };
    replace_builder(vm, args[0], out)?;
    Ok(JValue::Null)
}

fn insert(vm: &mut Vm, args: &[JValue], s: &str) -> R {
    let idx = int_of(vm, args[1]) as usize;
    require_payload!(vm, args[0] => Native::StringBuilder(dst));
    reserve_builder(vm, args[0], dst.len().saturating_add(s.len()))?;
    require_payload!(mut vm, args[0] => Native::StringBuilder(dst));
    let mut offset = 0;
    let mut boundary = dst.len();
    for (byte, ch) in dst.char_indices() {
        if offset >= idx {
            boundary = byte;
            break;
        }
        offset += ch.len_utf16();
    }
    if offset != idx {
        return Err(sioobe(vm, "insert index out of bounds"));
    }
    dst.insert_str(boundary, s);
    Ok(args[0])
}

pub(crate) fn sb_get_chars(vm: &mut Vm, args: &[JValue]) -> R {
    let start = int_of(vm, args[1]).max(0) as usize;
    let end = int_of(vm, args[2]).max(0) as usize;
    let dst_begin = int_of(vm, args[4]).max(0) as usize;
    let src: Vec<char> = match payload(vm, args[0]) {
        Some(Native::StringBuilder(s)) => s.chars().collect(),
        _ => return Err(npe(vm)),
    };
    if end > src.len() || start > end {
        return Err(sioobe(vm, "getChars index out of range"));
    }
    let slice = &src[start..end];
    if let Some(Native::Array(ArrayData::Char(dst))) = payload_mut(vm, args[3]) {
        for (i, c) in slice.iter().enumerate() {
            if dst_begin + i < dst.len() {
                dst[dst_begin + i] = *c as u16;
            }
        }
    }
    Ok(JValue::Null)
}

fn sb_ensure_capacity(vm: &mut Vm, args: &[JValue]) -> R {
    let minimum = int_of(vm, args[1]).max(0) as usize;
    require_payload!(vm, args[0] => Native::StringBuilder(value));
    let required = value.len() + minimum.saturating_sub(u16len(value));
    reserve_builder(vm, args[0], required)?;
    Ok(JValue::Null)
}

pub(crate) fn sb_index_of(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::StringBuilder(s));
    let s = s.clone();
    let n = jstr(vm, args[1])?;
    let from = if args.len() > 2 {
        int_of(vm, args[2]).max(0) as usize
    } else {
        0
    };
    Ok(JValue::Int(
        u16_index_of(&s, &n, from).map_or(-1, |i| i as i32),
    ))
}

// Guest strings store valid Unicode scalar values. Reversing those values
// preserves surrogate pairs as required by StringBuilder.reverse().
fn sb_reverse(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::StringBuilder(text));
    replace_builder(vm, args[0], text.chars().rev().collect())?;
    Ok(args[0])
}

/// Native methods for Ljava/lang/StringBuilder;
pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/lang/StringBuilder;"]
        instance "lastIndexOf" "(Ljava/lang/String;I)I" =>
            typed!(|s: seq, needle: str, start: i32| u16_last_index_of(s, needle, i64::from(start)).map_or(-1, |i| i as i32));
        instance "ensureCapacity" "(I)V" => sb_ensure_capacity;
        instance "reverse" "()Ljava/lang/StringBuilder;" => sb_reverse;
        instance "append" "([CII)Ljava/lang/StringBuilder;" => sb_append_chars_range;
        instance "replace" "(IILjava/lang/String;)Ljava/lang/StringBuilder;" => sb_replace;
        instance "setCharAt" "(IC)V" => sb_set_char_at;
        instance "<init>" ["()V", "(I)V", "(Ljava/lang/String;)V"] => sb_init;
        instance "toString" "()Ljava/lang/String;" => sb_to_string;
        instance "append" "(Ljava/lang/String;)Ljava/lang/StringBuilder;" => |vm, args| append_reference(vm, args, jstr);
        instance "append" "(Ljava/lang/CharSequence;)Ljava/lang/StringBuilder;" => |vm, args| append_reference(vm, args, charseq_of);
        instance "append" "(Ljava/lang/CharSequence;II)Ljava/lang/StringBuilder;" => sb_append_charseq_range;
        instance "append" "(Ljava/lang/Object;)Ljava/lang/StringBuilder;" => |vm, args| append_reference(vm, args, to_string_of);
        instance "append" "(I)Ljava/lang/StringBuilder;" => |vm, args| {
            let s = int_of(vm, args[1]).to_string();
            append_bounded(vm, args[0], &s)
        };
        instance "append" "(J)Ljava/lang/StringBuilder;" => |vm, args| {
            let s = long_of(vm, args[1]).to_string();
            append_bounded(vm, args[0], &s)
        };
        instance "append" "(Z)Ljava/lang/StringBuilder;" => sb_append_bool;
        instance "append" ["(C)Ljava/lang/StringBuilder;", "(C)Ljava/lang/Appendable;"] => |vm, args| {
            let c = int_of(vm, args[1]) as u16;
            append_bounded(vm, args[0], &u16str(&[c]))
        };
        instance "append" "(F)Ljava/lang/StringBuilder;" => |vm, args| {
            let s = fmt_f32(float_of(vm, args[1]));
            append_bounded(vm, args[0], &s)
        };
        instance "append" "(D)Ljava/lang/StringBuilder;" => |vm, args| {
            let s = fmt_f64(double_of(vm, args[1]));
            append_bounded(vm, args[0], &s)
        };
        instance "append" "([C)Ljava/lang/StringBuilder;" => |vm, args| {
            require_payload!(vm, args[1] => Native::Array(ArrayData::Char(cs)));
            let s = u16str(cs);
            append_bounded(vm, args[0], &s)
        };
        instance "length" "()I" => sb_length;
    ["Ljava/lang/StringBuffer;"] instance "length" "()I" => sb_length;
    ["Ljava/lang/StringBuilder;"]
        instance "charAt" "(I)C" => sb_char_at;
        instance "substring" "(II)Ljava/lang/String;" => sb_substring;
        instance "delete" "(II)Ljava/lang/StringBuilder;" => sb_delete;
        instance "setLength" "(I)V" => sb_set_length;
        instance "capacity" "()I" => |vm, args| {
            require_payload!(vm, args[0] => Native::StringBuilder(value));
            let units = u16len(value) + (value.capacity() - value.len());
            Ok(JValue::Int(units as i32))
        };
        instance "indexOf" ["(Ljava/lang/String;)I", "(Ljava/lang/String;I)I"] => sb_index_of;
        instance "appendCodePoint" "(I)Ljava/lang/StringBuilder;" => |vm, args| {
            let cp = int_of(vm, args[1]) as u32;
            let c = char::from_u32(cp).unwrap_or('\u{fffd}');
            append_bounded(vm, args[0], c.encode_utf8(&mut [0; 4]))
        };
        instance "insert" "(IC)Ljava/lang/StringBuilder;" => |vm, args| {
            let c = char::from_u32(int_of(vm, args[2]) as u16 as u32).unwrap_or(char::REPLACEMENT_CHARACTER);
            insert(vm, args, c.encode_utf8(&mut [0; 4]))
        };
        instance "insert" "(ILjava/lang/String;)Ljava/lang/StringBuilder;" => |vm, args| {
            let s = jstr(vm, args[2])?;
            insert(vm, args, &s)
        };
        instance "getChars" "(II[CI)V" => sb_get_chars;
    ["Ljava/lang/StringBuffer;"] instance "getChars" "(II[CI)V" => sb_get_chars;
    ["Ljava/lang/StringBuilder;"]
        instance "append" "(Ljava/lang/CharSequence;)Ljava/lang/Appendable;" => |vm, args| append_reference(vm, args, charseq_of);
};

#[cfg(test)]
mod playback_tests {
    use super::*;
    #[test]
    fn append_char_buffer_honors_offset_length_and_utf16() {
        let bytes = crate::test_fixture();
        let mut context =
            crate::Context::new_with(&bytes, crate::SandboxOptions::allow_all()).unwrap();
        let vm = context.vm();
        let builder = alloc(
            vm,
            "Ljava/lang/StringBuilder;",
            Native::StringBuilder("prefix:".to_string()),
        )
        .unwrap();
        let chars = alloc(
            vm,
            "[C",
            Native::Array(ArrayData::Char("x😀éz".encode_utf16().collect())),
        )
        .unwrap();
        assert_eq!(
            sb_append_chars_range(vm, &[builder, chars, JValue::Int(1), JValue::Int(3)]).unwrap(),
            builder
        );
        let value = sb_to_string(vm, &[builder]).unwrap();
        assert_eq!(jstr(vm, value).unwrap(), "prefix:😀é");
        sb_append_chars_range(vm, &[builder, chars, JValue::Int(5), JValue::Int(0)]).unwrap();
        assert!(
            sb_append_chars_range(vm, &[builder, chars, JValue::Int(-1), JValue::Int(1)]).is_err()
        );
        assert!(
            sb_append_chars_range(vm, &[builder, chars, JValue::Int(4), JValue::Int(2)]).is_err()
        );
        let value = sb_to_string(vm, &[builder]).unwrap();
        assert_eq!(jstr(vm, value).unwrap(), "prefix:😀é");
    }

    #[test]
    fn replace_uses_utf16_and_clamps_the_end() {
        let bytes = crate::test_fixture();
        let mut context =
            crate::Context::new_with(&bytes, crate::SandboxOptions::allow_all()).unwrap();
        let vm = context.vm();
        let builder = alloc(
            vm,
            "Ljava/lang/StringBuilder;",
            Native::StringBuilder("a😀bc".to_string()),
        )
        .unwrap();
        let replacement = new_str(vm, "é");
        assert_eq!(
            sb_replace(vm, &[builder, JValue::Int(1), JValue::Int(3), replacement]).unwrap(),
            builder
        );
        let value = sb_to_string(vm, &[builder]).unwrap();
        assert_eq!(jstr(vm, value).unwrap(), "aébc");
        let replacement = new_str(vm, "!");
        sb_replace(vm, &[builder, JValue::Int(2), JValue::Int(99), replacement]).unwrap();
        let value = sb_to_string(vm, &[builder]).unwrap();
        assert_eq!(jstr(vm, value).unwrap(), "aé!");
        assert!(sb_replace(vm, &[builder, JValue::Int(2), JValue::Int(1), replacement]).is_err());
    }
}
