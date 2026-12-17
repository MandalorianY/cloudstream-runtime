//! java.lang.String host shims.

use crate::vm::native::*;

// java.lang.String
// ---------------------------------------------------------------------------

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

#[cfg(all(test, feature = "android"))]
#[test]
fn owned_text_preserves_decoding_and_reuses_utf8_storage() {
    let mut vm = Vm::shell(vec![], Box::new(std::io::sink()));
    let bytes = "cache data: café".as_bytes().to_vec();
    let address = bytes.as_ptr();
    let text = decode_owned_octets(&mut vm, bytes, "UTF-8").unwrap();
    assert_eq!(text, "cache data: café");
    assert_eq!(text.as_ptr(), address);
    for (bytes, charset) in [
        (&b"caf\xe9"[..], "ISO-8859-1"),
        (&b"a\xe2\x82Z\xff"[..], "UTF-8"),
    ] {
        assert_eq!(
            decode_owned_octets(&mut vm, bytes.to_vec(), charset).unwrap(),
            decode_octets(bytes, charset),
        );
    }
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

pub(crate) fn string_char_at(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(s) = peek_str(vm, args[0]) else {
        return Err(npe(vm));
    };
    let i = int_of(vm, args[1]);
    if i < 0 {
        return Err(sioobe(vm, format!("String index out of range: {i}")));
    }
    match char_at(s, i as usize) {
        Some(c) => Ok(JValue::Int(i32::from(c))),
        None => Err(sioobe(vm, format!("String index out of range: {i}"))),
    }
}

fn string_code_points(vm: &mut Vm, args: &[JValue]) -> R {
    if peek_str(vm, args[0]).is_none() {
        return Err(npe(vm));
    }
    alloc(
        vm,
        "Ljava/util/stream/IntStream;",
        Native::ArrayStream(Some(args[0])),
    )
}

fn code_points_to_array(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::ArrayStream(source));
    let Some(source) = source.take() else {
        return Err(guest_exception(
            vm,
            "Ljava/lang/IllegalStateException;",
            "stream has already been consumed",
        ));
    };
    let Some(text) = peek_str(vm, source) else {
        return Err(npe(vm));
    };
    let len = if text.is_ascii() {
        text.len()
    } else {
        text.chars().count()
    };
    vm.check_array_allocation("I", len).map_err(nat_fatal)?;
    let Some(text) = peek_str(vm, source) else {
        return Err(npe(vm));
    };
    let points = text.chars().map(|point| point as i32).collect();
    alloc_arr(vm, "I", len, move || ArrayData::Int(points))
}

fn string_code_point_at(vm: &mut Vm, args: &[JValue]) -> R {
    let index = int_of(vm, args[1]);
    let Some(text) = peek_str(vm, args[0]) else {
        return Err(npe(vm));
    };
    let code_point = usize::try_from(index).ok().and_then(|index| {
        if text.is_ascii() {
            return text.as_bytes().get(index).copied().map(i32::from);
        }
        let mut units = text.encode_utf16().skip(index);
        let first = units.next()?;
        let scalar = char::decode_utf16(std::iter::once(first).chain(units.take(1))).next()?;
        Some(scalar.map_or(i32::from(first), |character| character as i32))
    });
    code_point
        .map(JValue::Int)
        .ok_or_else(|| sioobe(vm, format!("String index out of range: {index}")))
}

pub(crate) fn string_equals(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(s) = peek_str(vm, args[0]) else {
        return Err(npe(vm));
    };
    let t = peek_str(vm, args[1]);
    Ok(JValue::Int(i32::from(t.is_some_and(|t| t == s))))
}

pub(crate) fn string_hash_code(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(s) = peek_str(vm, args[0]) else {
        return Err(npe(vm));
    };
    let mut h: i64 = 0;
    for u in s.encode_utf16() {
        h = (h * 31 + i64::from(u)) & 0xFFFF_FFFF;
    }
    Ok(JValue::Int(h as i32))
}

pub(crate) fn string_substring(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    let begin = int_of(vm, args[1]);
    let end = if args.len() > 2 {
        int_of(vm, args[2])
    } else {
        u16len(&s) as i32
    };
    let v = u16(&s);
    if begin < 0 || end < begin || end as usize > v.len() {
        return Err(sioobe(
            vm,
            format!("begin {begin}, end {end}, length {}", v.len()),
        ));
    }
    Ok(new_str(vm, &u16str(&v[begin as usize..end as usize])))
}

// Java offsets are UTF-16 code units, including offsets inside a surrogate
// pair. Traverse only the requested range without allocating two u16 buffers.
fn matching_region(left: &str, a: i32, right: &str, b: i32, length: i32) -> bool {
    if a < 0 || b < 0 {
        return false;
    }
    if length <= 0 {
        return i64::from(a) + i64::from(length) <= left.encode_utf16().count() as i64
            && i64::from(b) + i64::from(length) <= right.encode_utf16().count() as i64;
    }
    let mut left = left.encode_utf16().skip(a as usize);
    let mut right = right.encode_utf16().skip(b as usize);
    (0..length).all(|_| matches!((left.next(), right.next()), (Some(x), Some(y)) if x == y))
}

fn string_region_matches(vm: &mut Vm, args: &[JValue]) -> R {
    let left = jstr(vm, args[0])?;
    let right = jstr(vm, args[2])?;
    let matched = matching_region(
        &left,
        args[1].as_int(),
        &right,
        args[3].as_int(),
        args[4].as_int(),
    );
    Ok(JValue::Int(i32::from(matched)))
}

#[test]
fn string_regions_use_java_offsets_and_do_not_match_two_truncated_ranges() {
    assert!(matching_region("🎞abc", 2, "zabc", 1, 3));
    assert!(matching_region("😀", 0, "😁", 0, 1));
    assert!(!matching_region("😀", 1, "😁", 1, 1));
    assert!(!matching_region("a", 0, "a", 0, 2));
    assert!(!matching_region("A", 0, "a", 0, 1));
    assert!(!matching_region("", -1, "", 0, 0));
    assert!(matching_region("a", 1, "", 0, 0));
    assert!(!matching_region("a", 2, "", 0, 0));
    assert!(!matching_region("a", i32::MAX, "a", 0, i32::MAX));
}

pub(crate) fn string_starts_with(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    let p = jstr(vm, args[1])?;
    let Some(offset) = args.get(2) else {
        return Ok(JValue::Int(i32::from(s.starts_with(&p))));
    };
    let off = int_of(vm, *offset) as usize;
    let sv = u16(&s);
    let pv = u16(&p);
    let result = sv.get(off..).is_some_and(|suffix| {
        if args
            .get(3)
            .is_some_and(|ignore_case| ignore_case.as_int() != 0)
        {
            suffix.get(..pv.len()).is_some_and(|region| {
                String::from_utf16_lossy(region).to_lowercase() == p.to_lowercase()
            })
        } else {
            suffix.starts_with(&pv)
        }
    });
    Ok(JValue::Int(i32::from(result)))
}

pub(crate) fn string_index_of_char(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    let c = int_of(vm, args[1]) as u16;
    let from = if args.len() > 2 {
        int_of(vm, args[2]).max(0) as usize
    } else {
        0
    };
    let v = u16(&s);
    let idx = v
        .iter()
        .enumerate()
        .skip(from)
        .find(|&(_, &u)| u == c)
        .map(|(i, _)| i);
    Ok(JValue::Int(idx.map_or(-1, |i| i as i32)))
}

pub(crate) fn string_last_index_of_char(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    let c = int_of(vm, args[1]) as u16;
    let from = if args.len() > 2 {
        int_of(vm, args[2])
    } else {
        u16len(&s) as i32 - 1
    };
    let v = u16(&s);
    if v.is_empty() {
        return Ok(JValue::Int(-1));
    }
    let mut i = (from.max(0) as usize).min(v.len() - 1);
    let idx = loop {
        if v[i] == c {
            break i;
        }
        if i == 0 {
            break usize::MAX;
        }
        i -= 1;
    };
    Ok(JValue::Int(if idx == usize::MAX { -1 } else { idx as i32 }))
}

pub(crate) fn string_last_index_of_str(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    let n = jstr(vm, args[1])?;
    let from = if args.len() > 2 {
        i64::from(int_of(vm, args[2]))
    } else {
        u16len(&s) as i64 - u16len(&n) as i64 + 1
    };
    Ok(JValue::Int(
        u16_last_index_of(&s, &n, from).map_or(-1, |i| i as i32),
    ))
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

pub(crate) fn string_split(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    let re_str = jstr(vm, args[1])?;
    let limit = if args.len() > 2 {
        int_of(vm, args[2])
    } else {
        0
    };
    let re = Regex::new(&re_str).map_err(|e| iae(vm, format!("PatternSyntaxException: {e}")))?;
    let parts = split_java(&re, &s, limit);
    str_array(vm, parts)
}

pub(crate) fn str_array(vm: &mut Vm, parts: Vec<String>) -> Result<JValue, NatErr> {
    let class = vm
        .ensure_class_by_desc("[Ljava/lang/String;")
        .map_err(nat_fatal)?;
    let items: Vec<JValue> = parts.iter().map(|p| vm.alloc_string(p)).collect();
    Ok(JValue::Obj(vm.arena.alloc(
        class,
        Vec::new(),
        Some(Native::Array(ArrayData::Obj(items))),
    )))
}

#[test]
fn string_comparison_returns_utf16_deltas() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    for (a, b, expected) in [
        ("a", "z", -25),
        ("x😀", "x", 2),
        ("x", "x😀", -2),
        ("x", "x", 0),
    ] {
        let left = vm.alloc_string(a);
        let right = vm.alloc_string(b);
        let result = vm
            .invoke_virtual_args(left, "compareTo", "(Ljava/lang/Object;)I", vec![right])
            .unwrap();
        assert!(matches!(result, JValue::Int(value) if value == expected));
    }
}

pub(crate) fn string_compare_to_ignore_case(vm: &mut Vm, args: &[JValue]) -> R {
    fn fold(c: char) -> char {
        let mut uppercase = c.to_uppercase();
        let upper = uppercase
            .next()
            .filter(|_| uppercase.next().is_none())
            .unwrap_or(c);
        upper.to_lowercase().next().unwrap_or(upper)
    }
    let s = jstr(vm, args[0])?.chars().map(fold).collect::<String>();
    let t = jstr(vm, args[1])?.chars().map(fold).collect::<String>();
    Ok(JValue::Int(utf16_cmp(&s, &t)))
}

pub(crate) fn lazy_string_case_insensitive_order(vm: &mut Vm) -> JValue {
    opaque_object(vm, "Ljava/lang/String$CaseInsensitiveComparator;").unwrap_or(JValue::Null)
}

fn case_insensitive_compare(vm: &mut Vm, args: &[JValue]) -> R {
    for value in &args[1..3] {
        if value.is_null_ref() {
            return Err(npe(vm));
        }
        if peek_str(vm, *value).is_none() {
            return Err(guest_exception(
                vm,
                "Ljava/lang/ClassCastException;",
                "Expected a String for case-insensitive comparison",
            ));
        }
    }
    string_compare_to_ignore_case(vm, &args[1..3])
}

pub(crate) fn string_matches(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    let re_str = jstr(vm, args[1])?;
    let re = Regex::new(&re_str).map_err(|e| iae(vm, format!("PatternSyntaxException: {e}")))?;
    Ok(JValue::Int(i32::from(re.is_match(&s).unwrap_or(false))))
}

pub(crate) fn string_replace_chars(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    let a = char::from_u32(int_of(vm, args[1]) as u32).unwrap_or('\u{0}');
    let b = char::from_u32(int_of(vm, args[2]) as u32).unwrap_or('\u{0}');
    Ok(new_str(vm, &s.replace(&a.to_string(), &b.to_string())))
}

// Java Formatter renders negative integral values using the width of their
// boxed type. Promoting a byte to u32 first would turn ff into ffffffff.
fn unsigned_format_value(vm: &Vm, value: JValue) -> u64 {
    match payload(vm, value) {
        Some(Native::ByteBox(n)) => u64::from(*n as u8),
        Some(Native::ShortBox(n)) => u64::from(*n as u16),
        Some(Native::LongBox(n)) => *n as u64,
        _ => match value {
            JValue::Long(n) => n as u64,
            _ => u64::from(int_of(vm, value) as u32),
        },
    }
}

pub(crate) fn string_format(vm: &mut Vm, args: &[JValue]) -> R {
    let fmt_off = if args.len() >= 3 { 1 } else { 0 };
    let fmt = jstr(vm, args[fmt_off])?;
    let varargs = args.get(fmt_off + 1).copied();
    let items: Vec<JValue> = match varargs {
        Some(JValue::Obj(id)) => match payload(vm, JValue::Obj(id)) {
            Some(Native::Array(ArrayData::Obj(items))) => items.clone(),
            _ => Vec::new(),
        },
        _ => Vec::new(),
    };
    let mut argi = 0usize;
    let mut out = String::new();
    let chars: Vec<char> = fmt.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        let c = chars[i];
        if c != '%' {
            out.push(c);
            i += 1;
            continue;
        }
        i += 1;
        if i >= chars.len() {
            break;
        }
        match chars[i] {
            '%' => {
                out.push('%');
                i += 1;
            }
            'n' => {
                out.push('\n');
                i += 1;
            }
            _ => {
                let mut j = i;
                let mut flags = String::new();
                while j < chars.len() && matches!(chars[j], '-' | '0' | '+' | ' ' | ',' | '(') {
                    flags.push(chars[j]);
                    j += 1;
                }
                let mut width_s = String::new();
                while j < chars.len() && chars[j].is_ascii_digit() {
                    width_s.push(chars[j]);
                    j += 1;
                }
                let mut prec: Option<usize> = None;
                if j < chars.len() && chars[j] == '.' {
                    j += 1;
                    let mut ps = String::new();
                    while j < chars.len() && chars[j].is_ascii_digit() {
                        ps.push(chars[j]);
                        j += 1;
                    }
                    prec = ps.parse().ok();
                }
                if j >= chars.len() {
                    break;
                }
                let conv = chars[j];
                let width: usize = width_s.parse().unwrap_or(0);
                let left = flags.contains('-');
                let zero = flags.contains('0');
                let plus = flags.contains('+');
                let comma = flags.contains(',');
                let arg = items.get(argi).copied().unwrap_or(JValue::Null);
                argi += 1;
                let s = match conv.to_ascii_lowercase() {
                    's' => to_string_of(vm, arg)?,
                    'd' => {
                        let n = long_of(vm, arg);
                        let mut t = if comma {
                            comma_group(n.to_string())
                        } else {
                            n.to_string()
                        };
                        if plus && n >= 0 {
                            t.insert(0, '+');
                        }
                        t
                    }
                    'f' => match prec {
                        Some(p) => format!("{:.p$}", double_of(vm, arg), p = p),
                        None => format!("{:.6}", double_of(vm, arg)),
                    },
                    'x' if conv == 'X' => format!("{:X}", unsigned_format_value(vm, arg)),
                    'x' => format!("{:x}", unsigned_format_value(vm, arg)),
                    'b' => bool_of(vm, arg).to_string(),
                    'c' => char::from_u32(int_of(vm, arg) as u32)
                        .map(String::from)
                        .unwrap_or_default(),
                    'e' => format!("{:e}", double_of(vm, arg)),
                    'o' => format!("{:o}", unsigned_format_value(vm, arg)),
                    _ => "?".to_string(),
                };
                if s.len() < width {
                    let pad = width - s.len();
                    let fill = if zero && !left { '0' } else { ' ' };
                    if left {
                        out.push_str(&s);
                        out.extend(std::iter::repeat_n(fill, pad));
                    } else {
                        out.extend(std::iter::repeat_n(fill, pad));
                        out.push_str(&s);
                    }
                } else {
                    out.push_str(&s);
                }
                i = j + 1;
            }
        }
    }
    Ok(new_str(vm, &out))
}

pub(crate) fn string_index_of_str(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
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

// ---------------------------------------------------------------------------
// misc: String.valueOf(char[]), Integer/Long.signum
// ---------------------------------------------------------------------------

pub(crate) fn string_value_of_chars(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Array(ArrayData::Char(cs)));
    Ok(new_str(vm, &u16str(cs)))
}

/// Native methods for Ljava/lang/String;
pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/lang/String$CaseInsensitiveComparator;"]
        instance "compare" "(Ljava/lang/Object;Ljava/lang/Object;)I" => case_insensitive_compare;
        instance "compare" "(Ljava/lang/String;Ljava/lang/String;)I" => case_insensitive_compare;
    ["Ljava/lang/String;"]
        instance "<init>" "()V" => string_init;
        instance "<init>" "(Ljava/lang/String;)V" => string_init_copy;
        instance "<init>" "([C)V" => string_init_chars;
        instance "<init>" ["([B)V", "([BLjava/lang/String;)V", "([BLjava/nio/charset/Charset;)V"] => string_init_bytes;
        instance "<init>" "([BIILjava/nio/charset/Charset;)V" => string_init_bytes_range;
        instance "<init>" "([CII)V" => string_init_chars_range;
        instance "length" "()I" => typed!(|s: str| u16len(s) as i32);
        instance "isEmpty" "()Z" => typed!(|s: str| s.is_empty());
        instance "charAt" "(I)C" => string_char_at;
        instance "codePointAt" "(I)I" => string_code_point_at;
        instance "codePoints" "()Ljava/util/stream/IntStream;" => string_code_points;
    ["Ljava/util/stream/IntStream;"] instance "toArray" "()[I" => code_points_to_array;
    ["Ljava/lang/String;"]
        instance "equals" "(Ljava/lang/Object;)Z" => string_equals;
        instance "equalsIgnoreCase" "(Ljava/lang/String;)Z" => typed!(|s: str, t: str| s.to_lowercase() == t.to_lowercase());
        instance "hashCode" "()I" => string_hash_code;
        instance "toString" "()Ljava/lang/String;" => return_first;
        instance "substring" ["(I)Ljava/lang/String;", "(II)Ljava/lang/String;"] => string_substring;
        instance "subSequence" "(II)Ljava/lang/CharSequence;" => string_substring;
        instance "concat" "(Ljava/lang/String;)Ljava/lang/String;" => typed!(|s: str, t: str| format!("{s}{t}"));
        instance "contains" "(Ljava/lang/CharSequence;)Z" => typed!(|s: str, t: str| s.contains(t));
        instance "regionMatches" "(ILjava/lang/String;II)Z" => string_region_matches;
        instance "startsWith" ["(Ljava/lang/String;)Z", "(Ljava/lang/String;I)Z"] => string_starts_with;
        instance "endsWith" "(Ljava/lang/String;)Z" => typed!(|s: str, t: str| s.ends_with(t));
        instance "indexOf" ["(I)I", "(II)I"] => string_index_of_char;
        instance "indexOf" ["(Ljava/lang/String;)I", "(Ljava/lang/String;I)I"] => string_index_of_str;
        instance "lastIndexOf" ["(I)I", "(II)I"] => string_last_index_of_char;
        instance "lastIndexOf" ["(Ljava/lang/String;)I", "(Ljava/lang/String;I)I"] => string_last_index_of_str;
        instance "toLowerCase" ["()Ljava/lang/String;", "(Ljava/util/Locale;)Ljava/lang/String;"] => typed!(|s: str| s.to_lowercase());
        instance "toUpperCase" ["()Ljava/lang/String;", "(Ljava/util/Locale;)Ljava/lang/String;"] => typed!(|s: str| s.to_uppercase());
        instance "trim" "()Ljava/lang/String;" => typed!(|s: str| s.trim_matches(|c: char| c <= '\u{20}').to_owned());
        instance "getBytes" ["()[B", "(Ljava/lang/String;)[B", "(Ljava/nio/charset/Charset;)[B"] => string_get_bytes;
        instance "toCharArray" "()[C" => string_to_char_array;
        instance "getChars" "(II[CI)V" => string_get_chars;
        instance "split" ["(Ljava/lang/String;)[Ljava/lang/String;", "(Ljava/lang/String;I)[Ljava/lang/String;"] => string_split;
        instance "matches" "(Ljava/lang/String;)Z" => string_matches;
        instance "replace" "(CC)Ljava/lang/String;" => string_replace_chars;
        instance "replace" "(Ljava/lang/CharSequence;Ljava/lang/CharSequence;)Ljava/lang/String;" =>
            typed!(|s: str, from: seq, to: seq| s.replace(from, to));
        instance "compareTo" ["(Ljava/lang/String;)I", "(Ljava/lang/Object;)I"] => typed!(|s: str, t: str| utf16_cmp(s, t));
        instance "compareToIgnoreCase" "(Ljava/lang/String;)I" => string_compare_to_ignore_case;
        instance "intern" "()Ljava/lang/String;" => return_first;
        static "valueOf" "(I)Ljava/lang/String;" => typed!(|x: i32| x.to_string());
        static "valueOf" "(J)Ljava/lang/String;" => typed!(|x: i64| x.to_string());
        static "valueOf" "(Z)Ljava/lang/String;" => typed!(|b: bool| b.to_string());
        static "valueOf" "(C)Ljava/lang/String;" => |vm, args| {
            let c = int_of(vm, args[0]) as u16;
            Ok(new_str(vm, &u16str(&[c])))
        };
        static "valueOf" "(F)Ljava/lang/String;" => typed!(|x: f32| fmt_f32(x));
        static "valueOf" "(D)Ljava/lang/String;" => typed!(|x: f64| fmt_f64(x));
        static "valueOf" "(Ljava/lang/Object;)Ljava/lang/String;" => string_value_of_obj;
        static "valueOf" "([C)Ljava/lang/String;" => string_value_of_chars;
        static "format" "(Ljava/lang/String;[Ljava/lang/Object;)Ljava/lang/String;" => string_format;
        static "format" "(Ljava/util/Locale;Ljava/lang/String;[Ljava/lang/Object;)Ljava/lang/String;" => string_format;
};
