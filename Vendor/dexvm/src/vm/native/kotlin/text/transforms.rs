//! Text construction, replacements, trimming, padding, and line splitting.

use super::*;

pub(super) fn stringskt_trim_end_chars(vm: &mut Vm, args: &[JValue]) -> R {
    let value = jstr(vm, args[0])?;
    let chars = chars_from_array(vm, args[1])?;
    Ok(new_str(
        vm,
        value.trim_end_matches(|ch| chars.contains(&ch)),
    ))
}

pub(super) fn stringskt_remove_surrounding(vm: &mut Vm, args: &[JValue]) -> R {
    let value = jstr(vm, args[0])?;
    let prefix = charseq_of(vm, args[1])?;
    let suffix = args.get(2).map(|arg| charseq_of(vm, *arg)).transpose()?;
    match value
        .strip_prefix(&prefix)
        .and_then(|rest| rest.strip_suffix(suffix.as_deref().unwrap_or(&prefix)))
    {
        Some(stripped) => Ok(new_str(vm, stripped)),
        None => Ok(args[0]),
    }
}

pub(super) fn charskt_titlecase(vm: &mut Vm, args: &[JValue]) -> R {
    let value = char::from_u32(args[0].as_int() as u32).unwrap_or('\u{fffd}');
    Ok(new_str(vm, &value.to_uppercase().collect::<String>()))
}

pub(super) fn stringskt_trim_margin_default(vm: &mut Vm, args: &[JValue]) -> R {
    let text = jstr(vm, args[0])?.replace("\r\n", "\n").replace('\r', "\n");
    let prefix = if args[2].as_int() & 1 != 0 {
        "|".to_owned()
    } else {
        jstr(vm, args[1])?
    };
    if prefix.trim().is_empty() {
        return Err(iae(vm, "blank margin prefix"));
    }
    let mut lines = text.split('\n').peekable();
    let mut result = String::new();
    let mut first = true;
    if lines.peek().is_some_and(|s| s.trim().is_empty()) {
        lines.next();
    }
    while let Some(line) = lines.next() {
        if lines.peek().is_none() && line.trim().is_empty() {
            break;
        }
        if !first {
            result.push('\n');
        }
        first = false;
        result.push_str(line.trim_start().strip_prefix(&prefix).unwrap_or(line));
    }
    Ok(vm.alloc_string(&result))
}

pub(super) fn stringskt_trim_indent(vm: &mut Vm, args: &[JValue]) -> R {
    let text = jstr(vm, args[0])?;
    let lines: Vec<&str> = text.lines().collect();
    let nonblank: Vec<&str> = lines
        .iter()
        .copied()
        .filter(|l| !l.trim().is_empty())
        .collect();
    let indent = nonblank
        .iter()
        .map(|l| l.chars().take_while(|c| c.is_whitespace()).count())
        .min()
        .unwrap_or(0);
    let out = lines
        .into_iter()
        .map(|l| {
            l.chars()
                .skip(indent)
                .collect::<String>()
                .trim_end()
                .to_string()
        })
        .collect::<Vec<_>>()
        .join("\n");
    Ok(new_str(vm, &out))
}

// ---------------------------------------------------------------------------
pub(super) fn strings_append_array(vm: &mut Vm, args: &[JValue]) -> R {
    let items = match payload(vm, args[1]) {
        Some(Native::Array(data)) => {
            let mut v = Vec::new();
            for i in 0..data.len() {
                v.push(data.get(i));
            }
            v
        }
        _ => return Err(npe(vm)),
    };
    let mut s = String::new();
    for item in items {
        if let Ok(t) = jstr(vm, item) {
            s.push_str(&t);
        }
    }
    require_payload!(mut vm, args[0] => Native::StringBuilder(dst));
    dst.push_str(&s);
    Ok(args[0])
}

// kotlin.text.StringsKt synthetic default-arg shims (mask bit 2 = ignoreCase default false)
// ---------------------------------------------------------------------------

pub(super) fn stringskt_pad_start(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    let n = int_of(vm, args[1]).max(0) as usize;
    let pad = char::from_u32(int_of(vm, args[2]) as u32).unwrap_or(' ');
    let len = s.chars().count();
    let mut out = std::iter::repeat_n(pad, n.saturating_sub(len)).collect::<String>();
    out.push_str(&s);
    Ok(new_str(vm, &out))
}
pub(super) fn stringskt_replace_first_default(vm: &mut Vm, args: &[JValue]) -> R {
    let s = charseq_of(vm, args[0])?;
    let from = charseq_of(vm, args[1])?;
    let to = charseq_of(vm, args[2])?;
    let ignore = args[3].as_int() != 0 && args.get(4).is_none_or(|m| m.as_int() & 4 == 0);
    let pos = if ignore {
        find_ignore_case(&s, &from)
    } else {
        s.find(&from)
    };
    let out = pos
        .map(|i| {
            let end = s[i..]
                .char_indices()
                .nth(from.chars().count())
                .map_or(s.len(), |(n, _)| i + n);
            format!("{}{}{}", &s[..i], to, &s[end..])
        })
        .unwrap_or(s);
    Ok(new_str(vm, &out))
}

pub(super) fn stringskt_replace_default(vm: &mut Vm, args: &[JValue]) -> R {
    let s = charseq_of(vm, args[0])?;
    let from = charseq_of(vm, args[1])?;
    let to = charseq_of(vm, args[2])?;
    let ignore = args[3].as_int() != 0;
    let ignore_case = if args[4].as_int() & 4 != 0 {
        false
    } else {
        ignore
    };
    let r = if ignore_case {
        regex_replace_case_insensitive(&s, &from, &to)
    } else {
        s.replace(&from, &to)
    };
    alloc(vm, "Ljava/lang/String;", Native::Str(r))
}

// Char/Char variant: String.replace(oldChar, newChar, ignoreCase) — the
// compiler emits the `$default` synthetic for the trailing `ignoreCase`.
pub(super) fn stringskt_replace_char_default(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    let old = char::from_u32(int_of(vm, args[1]) as u32).unwrap_or('\u{FFFD}');
    let new = char::from_u32(int_of(vm, args[2]) as u32).unwrap_or('\u{FFFD}');
    let r = s.replace(old, &new.to_string());
    alloc(vm, "Ljava/lang/String;", Native::Str(r))
}

// kotlin.text.StringsKt.trimStart(String, charArray) — strips every leading
// char present in the (sparse) trim character array.
pub(super) fn stringskt_trim_start(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    let trim =
        require_payload!(vm, args[1] => Native::Array(ArrayData::Char(chars)) => chars.clone());
    let r = s.trim_start_matches(|c: char| trim.contains(&(c as u16)));
    alloc(vm, "Ljava/lang/String;", Native::Str(r.to_string()))
}

pub(super) fn stringskt_trim(vm: &mut Vm, args: &[JValue]) -> R {
    let s = charseq_of(vm, args[0])?;
    alloc(vm, "Ljava/lang/String;", Native::Str(s.trim().to_string()))
}

// Keep the existing scalar-count semantics without building a Vec<char>.
pub(super) fn tail_start(s: &str, count: i32) -> usize {
    if count <= 0 {
        return s.len();
    }
    s.char_indices()
        .rev()
        .nth(count as usize - 1)
        .map_or(0, |(i, _)| i)
}

pub(super) fn stringskt_repeat(vm: &mut Vm, args: &[JValue]) -> R {
    let s = charseq_of(vm, args[0])?;
    let n = int_of(vm, args[1]);
    if n < 0 {
        return Err(iae(
            vm,
            format!("Repeat count must be non-negative, but was {n}."),
        ));
    }
    let out = s.repeat(n as usize);
    Ok(new_str(vm, &out))
}

/// `StringsKt.lines(CharSequence)` — split on \n, \r\n or \r; a trailing
/// empty line is dropped (kotlin semantics).
pub(super) fn stringskt_lines(vm: &mut Vm, args: &[JValue]) -> R {
    let s = charseq_of(vm, args[0])?;
    let bytes = s.as_bytes();
    let mut lines = Vec::new();
    let mut start = 0;
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\n' || bytes[i] == b'\r' {
            lines.push(new_str(vm, &s[start..i]));
            if bytes[i] == b'\r' && bytes.get(i + 1) == Some(&b'\n') {
                i += 1;
            }
            start = i + 1;
        }
        i += 1;
    }
    if start < s.len() {
        lines.push(new_str(vm, &s[start..]));
    }
    list_alloc(vm, lines)
}

pub(super) fn stringskt_trim_end(vm: &mut Vm, args: &[JValue]) -> R {
    let s = charseq_of(vm, args[0])?;
    alloc(
        vm,
        "Ljava/lang/String;",
        Native::Str(s.trim_end().to_string()),
    )
}

pub(super) fn stringskt_capitalize(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    let mut chars = s.chars();
    let out = match chars.next() {
        Some(first) if first.is_lowercase() => {
            let tag = args
                .get(1)
                .map(|locale| locale_tag(vm, *locale))
                .unwrap_or_default();
            let prefix = match (first, tag.split('-').next()) {
                ('i', Some("tr" | "az")) => "İ".to_owned(),
                ('ß', _) => "Ss".to_owned(),
                _ => first.to_uppercase().collect(),
            };
            prefix + chars.as_str()
        }
        Some(_) => return Ok(args[0]),
        None => s,
    };
    Ok(new_str(vm, &out))
}

pub(super) fn stringskt_pad_end(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    let n = int_of(vm, args[1]).max(0) as usize;
    let pad = char::from_u32(int_of(vm, args[2]) as u32).unwrap_or(' ');
    let len = s.chars().count();
    let mut out = s;
    if len < n {
        out.push_str(&std::iter::repeat_n(pad, n - len).collect::<String>());
    }
    Ok(new_str(vm, &out))
}

/// `StringsKt.replace(String, String, String, boolean)` — plain variant.
pub(super) fn stringskt_replace_ignore_case(vm: &mut Vm, args: &[JValue]) -> R {
    let s = charseq_of(vm, args[0])?;
    let from = charseq_of(vm, args[1])?;
    let to = charseq_of(vm, args[2])?;
    let r = if int_of(vm, args[3]) != 0 {
        regex_replace_case_insensitive(&s, &from, &to)
    } else {
        s.replace(&from, &to)
    };
    alloc(vm, "Ljava/lang/String;", Native::Str(r))
}

pub(super) fn stringskt_replace_range(vm: &mut Vm, args: &[JValue]) -> R {
    let s = charseq_of(vm, args[0])?;
    let (first, last) = match payload(vm, args[1]) {
        Some(Native::IntRange(f, l)) => (*f as usize, *l as usize),
        _ => return Err(npe(vm)),
    };
    let replacement = charseq_of(vm, args[2])?;
    let chars: Vec<char> = s.chars().collect();
    let end = (last + 1).min(chars.len());
    let start = first.min(end);
    let mut out: String = chars[..start].iter().collect();
    out.push_str(&replacement);
    out.extend(chars[end..].iter());
    Ok(new_str(vm, &out))
}

pub(super) fn stringskt_remove_range(vm: &mut Vm, args: &[JValue]) -> R {
    let s = charseq_of(vm, args[0])?;
    let (first, last) = match payload(vm, args[1]) {
        Some(Native::IntRange(f, l)) => (*f as usize, *l as usize),
        _ => return Err(npe(vm)),
    };
    let chars: Vec<char> = s.chars().collect();
    let end = (last + 1).min(chars.len());
    let start = first.min(end);
    let out: String = chars[..start].iter().chain(chars[end..].iter()).collect();
    Ok(new_str(vm, &out))
}

pub(super) fn stringskt_remove_range_indices(vm: &mut Vm, args: &[JValue]) -> R {
    let s = charseq_of(vm, args[0])?;
    let start = int_of(vm, args[1]).max(0) as usize;
    let end = int_of(vm, args[2]).max(0) as usize;
    let chars: Vec<char> = s.chars().collect();
    let out: String = chars[..start.min(chars.len())]
        .iter()
        .chain(chars[end.min(chars.len())..].iter())
        .collect();
    Ok(new_str(vm, &out))
}

/// `StringsKt.decodeToString(ByteArray)` — UTF-8 decode.
pub(super) fn stringskt_decode_to_string(vm: &mut Vm, args: &[JValue]) -> R {
    let mask = args.get(4).map_or(7, |value| int_of(vm, *value));
    let bytes = match payload(vm, args[0]) {
        Some(Native::Array(ArrayData::Byte(bytes))) => {
            bytes.iter().map(|b| *b as u8).collect::<Vec<u8>>()
        }
        _ => return Err(npe(vm)),
    };
    let start = if mask & 1 == 0 {
        int_of(vm, args[1])
    } else {
        0
    };
    let end = if mask & 2 == 0 {
        int_of(vm, args[2])
    } else {
        bytes.len() as i32
    };
    let range = bytes
        .get(start as usize..end as usize)
        .ok_or_else(|| ioobe(vm, end))?;
    if mask & 4 == 0 && bool_of(vm, args[3]) {
        let text = std::str::from_utf8(range).map_err(|_| {
            guest_exception(
                vm,
                "Ljava/nio/charset/CharacterCodingException;",
                "malformed UTF-8",
            )
        })?;
        return Ok(new_str(vm, text));
    }
    Ok(new_str(vm, &String::from_utf8_lossy(range)))
}

/// `StringsKt.replaceBefore$default(String, char, String, String, int,
/// Object)` — keeps the delimiter and everything after it.
pub(super) fn stringskt_replace_before_default(vm: &mut Vm, args: &[JValue]) -> R {
    let value = jstr(vm, args[0])?;
    let delimiter = char::from_u32(int_of(vm, args[1]) as u32).unwrap_or('\0');
    let missing = if int_of(vm, args[4]) & 2 != 0 {
        value.clone()
    } else {
        jstr(vm, args[2])?
    };
    let new_value = jstr(vm, args[3])?;
    let out = match value.find(delimiter) {
        Some(index) => format!("{new_value}{}", &value[index..]),
        None => missing,
    };
    Ok(new_str(vm, &out))
}

/// `StringsKt.replaceAfterLast$default(String, String, String, String, int,
/// Object)` — keeps everything up to and including the delimiter.
pub(super) fn stringskt_replace_after_last_default(vm: &mut Vm, args: &[JValue]) -> R {
    let value = jstr(vm, args[0])?;
    let delimiter = jstr(vm, args[1])?;
    let missing = if int_of(vm, args[4]) & 2 != 0 {
        value.clone()
    } else {
        jstr(vm, args[2])?
    };
    let new_value = jstr(vm, args[3])?;
    let out = match value.rfind(&delimiter) {
        Some(index) => format!("{}{new_value}", &value[..index + delimiter.len()]),
        None => missing,
    };
    Ok(new_str(vm, &out))
}

pub(super) fn stringskt_concat_to_string_range(vm: &mut Vm, args: &[JValue]) -> R {
    let chars = chars_from_array(vm, args[0])?;
    let start = int_of(vm, args[1]).max(0) as usize;
    let end = int_of(vm, args[2]).max(0) as usize;
    let out: String = if start <= end {
        chars[start.min(chars.len())..end.min(chars.len())]
            .iter()
            .collect()
    } else {
        String::new()
    };
    Ok(new_str(vm, &out))
}

pub(super) fn line_sequence(vm: &mut Vm, args: &[JValue]) -> R {
    let text = jstr(vm, args[0])?;
    let bytes = text.as_bytes();
    let mut values = vec![];
    let mut start = 0;
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'\r' || bytes[index] == b'\n' {
            if values.len() >= 20000 {
                return Err(iae(vm, "line sequence limit"));
            }
            values.push(new_str(vm, &text[start..index]));
            if bytes[index] == b'\r' && bytes.get(index + 1) == Some(&b'\n') {
                index += 1;
            }
            start = index + 1;
        }
        index += 1;
    }
    values.push(new_str(vm, &text[start..]));
    alloc(vm, "Lkotlin/sequences/Sequence;", Native::List(values))
}
