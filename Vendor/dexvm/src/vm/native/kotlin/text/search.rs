//! Text comparisons, search, substring, and literal splitting.

use super::*;

pub(super) fn stringskt_starts_with_offset_default(vm: &mut Vm, args: &[JValue]) -> R {
    let ignore_case = if args[4].as_int() & 4 == 0 {
        args[3]
    } else {
        JValue::Int(0)
    };
    crate::vm::native::java::string_starts_with(vm, &[args[0], args[1], args[2], ignore_case])
}

// ---------------------------------------------------------------------------

fn text_matches(
    text: &str,
    part: &str,
    ignore: bool,
    test: impl FnOnce(&str, &str) -> bool,
) -> bool {
    if ignore {
        test(&text.to_lowercase(), &part.to_lowercase())
    } else {
        test(text, part)
    }
}

pub(super) const CONTAINS: NativeFn =
    typed!(
        |s: seq, part: seq, ignore: raw_int| text_matches(s, part, ignore != 0, |s, p| s
            .contains(p))
    );
pub(super) const STARTS_WITH: NativeFn =
    typed!(
        |s: seq, part: seq, ignore: raw_int| text_matches(s, part, ignore != 0, |s, p| s
            .starts_with(p))
    );
pub(super) const ENDS_WITH: NativeFn =
    typed!(
        |s: seq, part: seq, ignore: raw_int| text_matches(s, part, ignore != 0, |s, p| s
            .ends_with(p))
    );

// The synthetic signatures use different default masks.
pub(super) const STARTS_WITH_DEFAULT: NativeFn = typed!(
    |s: seq, part: seq, ignore: raw_int, mask: raw_int| text_matches(
        s,
        part,
        ignore != 0 && mask & 4 == 0,
        |s, p| s.starts_with(p)
    )
);
pub(super) const CONTAINS_DEFAULT: NativeFn = typed!(
    |s: seq, part: seq, ignore: raw_int, mask: raw_int| text_matches(
        s,
        part,
        ignore != 0 && mask & 2 == 0,
        |s, p| s.contains(p)
    )
);

pub(super) fn stringskt_ends_with_default(vm: &mut Vm, args: &[JValue]) -> R {
    let ignore_case = if int_of(vm, args[3]) & 2 != 0 {
        JValue::Int(0)
    } else {
        args[2]
    };
    ENDS_WITH(vm, &[args[0], args[1], ignore_case])
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Substring {
    Before,
    BeforeLast,
    After,
    AfterLast,
}

impl Substring {
    fn select<'a>(self, text: &'a str, delimiter: &str) -> Option<&'a str> {
        match self {
            Self::Before => text.split_once(delimiter).map(|pair| pair.0),
            Self::BeforeLast => text.rsplit_once(delimiter).map(|pair| pair.0),
            Self::After => text.split_once(delimiter).map(|pair| pair.1),
            Self::AfterLast => text.rsplit_once(delimiter).map(|pair| pair.1),
        }
    }

    pub(super) fn character(self, vm: &mut Vm, args: &[JValue]) -> R {
        let text = jstr(vm, args[0])?;
        let invalid = if self == Self::After && args.len() > 3 {
            char::REPLACEMENT_CHARACTER
        } else {
            '\0'
        };
        let ch = char::from_u32(int_of(vm, args[1]) as u32).unwrap_or(invalid);
        let mut buf = [0; 4];
        self.finish(vm, args, &text, ch.encode_utf8(&mut buf), jstr)
    }

    pub(super) fn string(self, vm: &mut Vm, args: &[JValue]) -> R {
        let read = if self == Self::After {
            charseq_of
        } else {
            jstr
        };
        let text = read(vm, args[0])?;
        let delimiter = read(vm, args[1])?;
        self.finish(vm, args, &text, &delimiter, read)
    }

    fn finish(
        self,
        vm: &mut Vm,
        args: &[JValue],
        text: &str,
        delimiter: &str,
        read: fn(&mut Vm, JValue) -> Result<String, NatErr>,
    ) -> R {
        let masked = args.get(3).is_some_and(|&mask| int_of(vm, mask) & 2 != 0);
        let fallback = if masked {
            None
        } else {
            Some(read(vm, args[2])?)
        };
        // The plain afterLast overload treats an empty delimiter as missing.
        let result = if delimiter.is_empty() && self == Self::AfterLast && args.len() == 3 {
            None
        } else {
            self.select(text, delimiter)
        };
        let out = result.or(fallback.as_deref()).unwrap_or(text);
        Ok(new_str(vm, out))
    }
}

// Unlike the plain overload this returns a fresh string and treats "" as missing.
pub(super) fn substring_after_default(vm: &mut Vm, args: &[JValue]) -> R {
    let text = charseq_of(vm, args[0])?;
    let delimiter = charseq_of(vm, args[1])?;
    let fallback = if args[3].as_int() & 2 == 0 {
        Some(charseq_of(vm, args[2])?)
    } else {
        None
    };
    let result = if delimiter.is_empty() {
        None
    } else {
        Substring::After.select(&text, &delimiter)
    };
    let out = result.map(str::to_owned).or(fallback).unwrap_or(text);
    alloc(vm, "Ljava/lang/String;", Native::Str(out))
}

fn split_literal(value: &str, delimiters: &[String], ignore_case: bool, limit: i32) -> Vec<String> {
    let mut output = Vec::new();
    let mut offset = 0;
    while offset <= value.len() && (limit <= 0 || output.len() + 1 < limit as usize) {
        let rest = &value[offset..];
        let hit = delimiters
            .iter()
            .filter(|delimiter| !delimiter.is_empty())
            .filter_map(|delimiter| {
                let index = if ignore_case {
                    find_ignore_case(rest, delimiter)
                } else {
                    rest.find(delimiter)
                }?;
                Some((index, delimiter.len()))
            })
            .min_by_key(|(index, _)| *index);
        let Some((index, delimiter_len)) = hit else {
            break;
        };
        output.push(rest[..index].to_string());
        offset += index + delimiter_len;
    }
    output.push(value[offset..].to_string());
    output
}

/// Finds `needle` in `haystack` case-insensitively, returning a byte index
/// that is a valid char boundary of `haystack`. Unlike `to_lowercase()`
/// based lookups this is safe for strings whose lowercasing changes their
/// byte length.
pub(super) fn find_ignore_case(haystack: &str, needle: &str) -> Option<usize> {
    let needle_chars: Vec<char> = needle.chars().collect();
    if needle_chars.is_empty() {
        return Some(0);
    }
    let haystack_chars: Vec<(usize, char)> = haystack.char_indices().collect();
    haystack_chars
        .windows(needle_chars.len())
        .find_map(|window| {
            let matches = window
                .iter()
                .zip(&needle_chars)
                .all(|((_, hay_char), needle_char)| {
                    hay_char.to_lowercase().next() == needle_char.to_lowercase().next()
                });
            matches.then_some(window[0].0)
        })
}

/// Like [`find_ignore_case`], but returns the last match.
fn rfind_ignore_case(haystack: &str, needle: &str) -> Option<usize> {
    let needle_chars: Vec<char> = needle.chars().collect();
    if needle_chars.is_empty() {
        return Some(haystack.len());
    }
    let haystack_chars: Vec<(usize, char)> = haystack.char_indices().collect();
    haystack_chars
        .windows(needle_chars.len())
        .rfind(|window| {
            window
                .iter()
                .zip(&needle_chars)
                .all(|((_, hay_char), needle_char)| {
                    hay_char.to_lowercase().next() == needle_char.to_lowercase().next()
                })
        })
        .map(|window| window[0].0)
}

pub(super) fn stringskt_split_strings_default(vm: &mut Vm, args: &[JValue]) -> R {
    let value = charseq_of(vm, args[0])?;
    let delimiters = coll_elems(vm, args[1])?
        .into_iter()
        .map(|value| jstr(vm, value))
        .collect::<Result<Vec<_>, _>>()?;
    split_default(vm, args, &value, &delimiters)
}

pub(super) fn stringskt_split_chars_default(vm: &mut Vm, args: &[JValue]) -> R {
    let value = charseq_of(vm, args[0])?;
    let delimiters = match payload(vm, args[1]) {
        Some(Native::Array(ArrayData::Char(chars))) => chars
            .iter()
            .map(|value| {
                char::from_u32(u32::from(*value))
                    .unwrap_or('\u{fffd}')
                    .to_string()
            })
            .collect::<Vec<_>>(),
        _ => return Err(npe(vm)),
    };
    split_default(vm, args, &value, &delimiters)
}

fn split_default(vm: &mut Vm, args: &[JValue], value: &str, delimiters: &[String]) -> R {
    let mask = int_of(vm, args[4]);
    let ignore_case = mask & 2 == 0 && args[2].as_int() != 0;
    let limit = if mask & 4 != 0 {
        0
    } else {
        int_of(vm, args[3])
    };
    let parts = split_literal(value, delimiters, ignore_case, limit)
        .into_iter()
        .map(|part| new_str(vm, &part))
        .collect();
    list_alloc(vm, parts)
}

// Kotlin indexes UTF-16 code units. The start bounds the first unit of
// the match (inclusive), not the last byte of a truncated UTF-8 string.
pub(super) fn stringskt_last_index_of(vm: &mut Vm, args: &[JValue]) -> R {
    let text = charseq_of(vm, args[0])?;
    let needle = charseq_of(vm, args[1])?;
    let mask = args.get(4).map_or(0, |v| int_of(vm, *v));
    let start = if mask & 2 != 0 {
        u16len(&text) as i32 - 1
    } else {
        int_of(vm, args[2])
    };
    if start < 0 {
        return Ok(JValue::Int(-1));
    }
    if needle.is_empty() {
        return Ok(JValue::Int(start.min(u16len(&text) as i32)));
    }
    let ignore_case = mask & 4 == 0 && int_of(vm, args[3]) != 0;
    let end = (start as usize).saturating_add(u16len(&needle));
    let mut units = 0;
    let boundary = text
        .char_indices()
        .find_map(|(i, c)| {
            units += c.len_utf16();
            (units > end).then_some(i)
        })
        .unwrap_or(text.len());
    let hay = &text[..boundary];
    let found = if ignore_case {
        rfind_ignore_case(hay, &needle)
    } else {
        hay.rfind(&needle)
    };
    Ok(JValue::Int(found.map_or(-1, |i| u16len(&text[..i]) as i32)))
}

pub(super) fn stringskt_index_of_any_default(vm: &mut Vm, args: &[JValue]) -> R {
    let text = charseq_of(vm, args[0])?;
    let mask = args[4].as_int();
    let start = if mask & 2 != 0 {
        0
    } else {
        args[2].as_int().max(0) as usize
    };
    let ignore = mask & 4 == 0 && args[3].as_int() != 0;
    require_payload!(vm, args[1] => Native::Array(ArrayData::Char(chars)));
    let fold = |c: u16| {
        if !ignore {
            return c;
        }
        char::from_u32(u32::from(c))
            .and_then(|v| {
                let mut upper = v.to_uppercase();
                let first = upper.next()?;
                if upper.next().is_some() {
                    Some(c)
                } else {
                    first.to_lowercase().next().map(|ch| ch as u16)
                }
            })
            .unwrap_or(c)
    };
    let needles: std::collections::HashSet<_> = chars.iter().copied().map(fold).collect();
    let i = text
        .encode_utf16()
        .skip(start)
        .position(|c| needles.contains(&fold(c)));
    Ok(JValue::Int(i.map_or(-1, |i| (start + i) as i32)))
}

pub(super) fn stringskt_equals(vm: &mut Vm, args: &[JValue]) -> R {
    if args[0].is_null_ref() || args[1].is_null_ref() {
        return Ok(JValue::Int(i32::from(
            args[0].is_null_ref() && args[1].is_null_ref(),
        )));
    }
    let left = jstr(vm, args[0])?;
    let right = jstr(vm, args[1])?;
    let equals = if int_of(vm, args[2]) != 0 {
        left.to_lowercase() == right.to_lowercase()
    } else {
        left == right
    };
    Ok(JValue::Int(i32::from(equals)))
}

// Guest indices are UTF-16 code units, including when a search starts
// inside a surrogate pair. Do not materialize a second copy of large pages.
fn string_search(text: &str, needle: &str, start: usize, ignore_case: bool) -> i32 {
    if needle.is_empty() {
        return start.min(text.encode_utf16().count()) as i32;
    }
    let mut units = 0;
    let mut suffix = text;
    while units < start {
        let Some(ch) = suffix.chars().next() else {
            return -1;
        };
        units += ch.len_utf16();
        suffix = &suffix[ch.len_utf8()..];
    }
    let found = if ignore_case {
        find_ignore_case(suffix, needle)
    } else {
        suffix.find(needle)
    };
    found.map_or(-1, |i| (units + suffix[..i].encode_utf16().count()) as i32)
}

pub(super) fn stringskt_index_of_char_default(vm: &mut Vm, args: &[JValue]) -> R {
    let text = charseq_of(vm, args[0])?;
    let needle = int_of(vm, args[1]) as u16;
    let mask = int_of(vm, args[4]);
    let start = if mask & 2 != 0 {
        0
    } else {
        int_of(vm, args[2]).max(0) as usize
    };
    let ignore = mask & 4 == 0 && int_of(vm, args[3]) != 0;
    let found = text.encode_utf16().skip(start).position(|unit| {
        if unit == needle {
            return true;
        }
        if !ignore {
            return false;
        }
        match (char::from_u32(unit.into()), char::from_u32(needle.into())) {
            (Some(a), Some(b)) => a.to_lowercase().eq(b.to_lowercase()),
            _ => false,
        }
    });
    Ok(JValue::Int(found.map_or(-1, |i| (start + i) as i32)))
}

pub(super) fn stringskt_index_of_string_default(vm: &mut Vm, args: &[JValue]) -> R {
    let mask = int_of(vm, args[4]);
    let mut values = [args[0], args[1], args[2], args[3]];
    if mask & 2 != 0 {
        values[2] = JValue::Int(0);
    }
    if mask & 4 != 0 {
        values[3] = JValue::Int(0);
    }
    stringskt_index_of(vm, &values)
}

// kotlin.text.StringsKt synthetic default-arg shims (mask bit 2 = ignoreCase default false)
pub(super) fn stringskt_contains_char_default(vm: &mut Vm, args: &[JValue]) -> R {
    let text = charseq_of(vm, args[0])?;
    let ch = char::from_u32(args[1].as_int() as u32).unwrap_or('\u{fffd}');
    let ignore = args[2].as_int() != 0 && args[3].as_int() & 4 == 0;
    let found = if ignore {
        text.to_lowercase().contains(ch.to_ascii_lowercase())
    } else {
        text.contains(ch)
    };
    Ok(JValue::Int(found as i32))
}

/// `StringsKt.startsWith$default(CharSequence, char, boolean, int, Object)`.
pub(super) fn stringskt_starts_with_char_default(vm: &mut Vm, args: &[JValue]) -> R {
    let s = charseq_of(vm, args[0])?;
    let ch = char::from_u32(int_of(vm, args[1]) as u32).unwrap_or('\0');
    let ignore = args[2].as_int() != 0 && args[3].as_int() & 4 == 0;
    let r = if ignore {
        s.to_lowercase().starts_with(&ch.to_lowercase().to_string())
    } else {
        s.starts_with(ch)
    };
    Ok(JValue::Int(i32::from(r)))
}

/// `StringsKt.endsWith$default(CharSequence, char, boolean, int, Object)`.
pub(super) fn stringskt_ends_with_char_default(vm: &mut Vm, args: &[JValue]) -> R {
    let s = charseq_of(vm, args[0])?;
    let ch = char::from_u32(int_of(vm, args[1]) as u32).unwrap_or('\0');
    let ignore = args[2].as_int() != 0 && args[3].as_int() & 4 == 0;
    let r = if ignore {
        s.to_lowercase().ends_with(&ch.to_lowercase().to_string())
    } else {
        s.ends_with(ch)
    };
    Ok(JValue::Int(i32::from(r)))
}

/// `StringsKt.lastIndexOf$default(CharSequence, char, int, boolean, int,
/// Object)` — start default is the text end (mask bit 2), ignoreCase default
/// false (mask bit 4).
pub(super) fn stringskt_last_index_of_char_default(vm: &mut Vm, args: &[JValue]) -> R {
    let text = charseq_of(vm, args[0])?;
    let needle = char::from_u32(int_of(vm, args[1]) as u32).unwrap_or('\0');
    let mask = int_of(vm, args[5]);
    let start = if mask & 4 != 0 {
        text.len()
    } else {
        int_of(vm, args[2]).max(0) as usize
    };
    let ignore_case = mask & 0x10 == 0 && int_of(vm, args[3]) != 0;
    let hay = &text[..start.min(text.len())];
    let found = if ignore_case {
        let needle_str = needle.to_string();
        rfind_ignore_case(hay, &needle_str)
    } else {
        hay.rfind(needle)
    };
    Ok(JValue::Int(found.map_or(-1, |i| i as i32)))
}

/// `StringsKt.indexOf(CharSequence, String, int, boolean)` — plain variant.
pub(super) fn stringskt_index_of(vm: &mut Vm, args: &[JValue]) -> R {
    let text = charseq_of(vm, args[0])?;
    let needle = jstr(vm, args[1])?;
    let start = int_of(vm, args[2]).max(0) as usize;
    let ignore_case = int_of(vm, args[3]) != 0;
    Ok(JValue::Int(string_search(
        &text,
        &needle,
        start,
        ignore_case,
    )))
}

/// `StringsKt.findAnyOf$default(CharSequence, Collection, int, boolean, int,
/// Object)` — returns Pair(found string, index) or null.
pub(super) fn stringskt_find_any_of_default(vm: &mut Vm, args: &[JValue]) -> R {
    let text = charseq_of(vm, args[0])?;
    let needles = coll_elems(vm, args[1])?
        .into_iter()
        .map(|value| jstr(vm, value))
        .collect::<Result<Vec<_>, _>>()?;
    let mask = int_of(vm, args[5]);
    let start = if mask & 2 != 0 {
        0
    } else {
        int_of(vm, args[2]).max(0) as usize
    };
    let ignore_case = mask & 4 == 0 && int_of(vm, args[3]) != 0;
    let hay = &text[start..];
    let mut best: Option<(usize, &str)> = None;
    for needle in &needles {
        let found = if ignore_case {
            find_ignore_case(hay, needle)
        } else {
            hay.find(needle)
        };
        if let Some(index) = found {
            if best.is_none_or(|(b, _)| index < b) {
                best = Some((index, needle));
            }
        }
    }
    match best {
        Some((index, needle)) => {
            let key = new_str(vm, needle);
            alloc(
                vm,
                "Lkotlin/Pair;",
                Native::Pair(key, JValue::Int((start + index) as i32)),
            )
        }
        None => Ok(JValue::Null),
    }
}

pub(super) fn stringskt_case_insensitive_order(vm: &mut Vm, args: &[JValue]) -> R {
    if args[0].is_null_ref() {
        return Err(npe(vm));
    }
    let field = crate::vm::FieldRef {
        class_desc: vm.intern("Ljava/lang/String;"),
        name: vm.intern("CASE_INSENSITIVE_ORDER"),
        ty: vm.intern("Ljava/util/Comparator;"),
    };
    vm.static_field_get(field).map_err(nat_fatal)
}
