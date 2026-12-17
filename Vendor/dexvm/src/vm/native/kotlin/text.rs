//! Kotlin stdlib host shims.
#![allow(dead_code)]

use crate::vm::native::*;

#[cfg(test)]
use super::intrinsics::throw_uninitialized as intrinsics_throw_uninitialized;
#[cfg(test)]
use super::{collections::*, ranges::*, sequences::*, support::*, time::*, tuples::*};

// lazy static materializers
// ---------------------------------------------------------------------------

// kotlin.text.Regex (payload reuses Native::Pattern)
// ---------------------------------------------------------------------------

fn regex_init(vm: &mut Vm, args: &[JValue]) -> R {
    let src = jstr(vm, args[1])?;
    let re = crate::vm::native::java::cached_java_pattern(vm, &src)
        .map_err(|e| iae(vm, format!("bad regex {src}: {e}")))?;
    require_payload!(mut vm, args[0] => Native::Pattern { re: dst, source });
    *dst = re;
    *source = src;
    Ok(JValue::Null)
}

fn regex_init_option(vm: &mut Vm, args: &[JValue]) -> R {
    let mut src = jstr(vm, args[1])?;
    let option = match payload(vm, args[2]) {
        Some(Native::Enum { name, .. }) => name.as_str(),
        _ => "",
    };
    src = match option {
        "IGNORE_CASE" => format!("(?i:{src})"),
        "MULTILINE" => format!("(?m:{src})"),
        "DOT_MATCHES_ALL" => format!("(?s:{src})"),
        "LITERAL" => fancy_regex::escape(&src).into_owned(),
        _ => src,
    };
    let pattern = new_str(vm, &src);
    regex_init(vm, &[args[0], pattern])
}

fn regex_replace(vm: &mut Vm, args: &[JValue]) -> R {
    let re = require_payload!(vm, args[0] => Native::Pattern { re, .. } => re.clone());
    let text = charseq_of(vm, args[1])?;
    let repl = crate::vm::native::java::java_replacement(vm, args[2], re.captures_len())?;
    Ok(new_str(vm, &re.replace_all(&text, repl.as_str())))
}

fn match_result(
    vm: &mut Vm,
    pattern: std::rc::Rc<Regex>,
    text: std::rc::Rc<String>,
    groups: Vec<Option<(usize, usize)>>,
) -> R {
    // Capture zero is the entire match; its end is the next search position.
    let Some(&Some((start, end))) = groups.first() else {
        return Err(iae(vm, "missing whole match"));
    };
    alloc(
        vm,
        "Lkotlin/text/MatcherMatchResult;",
        Native::Matcher(MatcherState {
            pattern,
            text,
            pos: end,
            last: Some((start, end)),
            groups,
        }),
    )
}

fn regex_replace_function(vm: &mut Vm, args: &[JValue]) -> R {
    let re = require_payload!(vm, args[0] => Native::Pattern { re, .. } => re.clone());
    let text = std::rc::Rc::new(charseq_of(vm, args[1])?);
    let callback = args[2];
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0;
    for matched in re.captures_iter(text.as_ref()).flatten() {
        let m0 = matched.get(0).expect("group 0 exists");
        out.push_str(&text[cursor..m0.start()]);
        let groups = match_groups(&matched);
        let match_obj = match_result(vm, re.clone(), text.clone(), groups)?;
        let replacement = invoke_one(vm, callback, match_obj)?;
        out.push_str(&charseq_of(vm, replacement)?);
        cursor = m0.end();
    }
    out.push_str(&text[cursor..]);
    Ok(new_str(vm, &out))
}

fn regex_matches(vm: &mut Vm, args: &[JValue]) -> R {
    let re = require_payload!(vm, args[0] => Native::Pattern { re, .. } => re.clone());
    let text = charseq_of(vm, args[1])?;
    let full = re
        .find(&text)
        .ok()
        .flatten()
        .is_some_and(|m| m.start() == 0 && m.end() == text.len());
    Ok(JValue::Int(i32::from(full)))
}

fn regex_match_entire(vm: &mut Vm, args: &[JValue]) -> R {
    let re = require_payload!(vm, args[0] => Native::Pattern { re, .. } => re.clone());
    let text = charseq_of(vm, args[1])?;
    let Some(matched) = re.captures(&text).ok().flatten() else {
        return Ok(JValue::Null);
    };
    let m0 = matched.get(0).expect("group 0 exists");
    if m0.start() != 0 || m0.end() != text.len() {
        return Ok(JValue::Null);
    }
    let groups = match_groups(&matched);
    match_result(vm, re, text.into(), groups)
}

fn regex_contains_match_in(vm: &mut Vm, args: &[JValue]) -> R {
    let re = require_payload!(vm, args[0] => Native::Pattern { re, .. } => re.clone());
    let text = charseq_of(vm, args[1])?;
    Ok(JValue::Int(i32::from(re.is_match(&text).unwrap_or(false))))
}

fn regex_find_default(vm: &mut Vm, args: &[JValue]) -> R {
    let re = require_payload!(vm, args[0] => Native::Pattern { re, .. } => re.clone());
    let text = charseq_of(vm, args[1])?;
    let start = if int_of(vm, args[3]) & 2 != 0 {
        0
    } else {
        int_of(vm, args[2]).max(0) as usize
    };
    let hit = re
        .captures_iter(&text)
        .flatten()
        .find(|c| c.get(0).expect("group 0 exists").start() >= start);
    let Some(matched) = hit else {
        return Ok(JValue::Null);
    };
    let groups = match_groups(&matched);
    match_result(vm, re, text.into(), groups)
}

fn regex_find_all_default(vm: &mut Vm, args: &[JValue]) -> R {
    let re = require_payload!(vm, args[0] => Native::Pattern { re, .. } => re.clone());
    let text = std::rc::Rc::new(charseq_of(vm, args[1])?);
    let start = if int_of(vm, args[3]) & 2 != 0 {
        0
    } else {
        int_of(vm, args[2])
    };
    if start < 0 || start as usize > text.encode_utf16().count() {
        return Err(iae(vm, "start index outside input"));
    }
    let start = text
        .char_indices()
        .scan(0usize, |units, (index, ch)| {
            let previous = *units;
            *units += ch.len_utf16();
            Some((previous, index))
        })
        .find(|(units, _)| *units >= start as usize)
        .map(|(_, index)| index)
        .unwrap_or(text.len());
    let mut values = Vec::new();
    for captures in re.captures_iter(text.as_ref()) {
        let captures = captures.map_err(|e| iae(vm, e.to_string()))?;
        let whole = captures
            .get(0)
            .ok_or_else(|| iae(vm, "missing whole match"))?;
        if whole.start() < start {
            continue;
        }
        let matched = match_result(vm, re.clone(), text.clone(), match_groups(&captures))?;
        values.push(matched);
        if values.len() > 10_000 {
            return Err(iae(vm, "regex match limit"));
        }
    }
    alloc(vm, "Lkotlin/sequences/Sequence;", Native::List(values))
}

fn regex_find_all(vm: &mut Vm, args: &[JValue]) -> R {
    regex_find_all_default(vm, &[args[0], args[1], args[2], JValue::Int(0)])
}

/// Capture ranges of a fancy_regex match in Kotlin `MatchResult.groupValues`
/// order: index 0 is the whole match, then one entry per capturing group
/// (None for unmatched optional groups).
fn match_groups(c: &fancy_regex::Captures<'_, String>) -> Vec<Option<(usize, usize)>> {
    let mut groups = Vec::with_capacity(c.len());
    for i in 0..c.len() {
        groups.push(c.get(i).map(|m| (m.start(), m.end())));
    }
    groups
}

fn regex_split(vm: &mut Vm, args: &[JValue]) -> R {
    let re = require_payload!(vm, args[0] => Native::Pattern { re, .. } => re.clone());
    let text = charseq_of(vm, args[1])?;
    let limit = int_of(vm, args[2]);
    if limit < 0 {
        return Err(iae(vm, "regex split limit must be non-negative"));
    }
    let raw_parts = if limit > 0 {
        re.splitn(&text, limit as usize)
            .collect::<Result<Vec<_>, _>>()
    } else {
        re.split(&text).collect::<Result<Vec<_>, _>>()
    }
    .map_err(|error| iae(vm, format!("regex split failed: {error}")))?;
    let parts = raw_parts
        .into_iter()
        .map(|part| new_str(vm, part))
        .collect();
    list_alloc(vm, parts)
}

fn regex_split_default(vm: &mut Vm, args: &[JValue]) -> R {
    let limit = if args[3].as_int() & 2 == 0 {
        args[2]
    } else {
        JValue::Int(0)
    };
    regex_split(vm, &[args[0], args[1], limit])
}

fn regex_to_string(vm: &mut Vm, args: &[JValue]) -> R {
    let source = require_payload!(vm, args[0] => Native::Pattern { source, .. } => source.clone());
    Ok(new_str(vm, &source))
}

// kotlin.collections.CollectionsKt (statics)
// ---------------------------------------------------------------------------

// `CollectionsKt.build(list)` — the builder is already the final list.

fn stringskt_starts_with_offset_default(vm: &mut Vm, args: &[JValue]) -> R {
    let ignore_case = if args[4].as_int() & 4 == 0 {
        args[3]
    } else {
        JValue::Int(0)
    };
    crate::vm::native::java::string_starts_with(vm, &[args[0], args[1], args[2], ignore_case])
}

// kotlin.collections.joinToString with the compiler-generated `$default`
// marker: (iterable, separator, prefix, postfix, limit, truncated,
// transform, mask, marker).

// kotlin.text
// ---------------------------------------------------------------------------

/// `StringsKt.isBlank(CharSequence)`.
fn parse_or_null<T: GuestPrimitive + std::str::FromStr>(
    vm: &mut Vm,
    value: JValue,
    read: fn(&Vm, JValue) -> Option<&str>,
) -> R {
    let Some(text) = read(vm, value) else {
        return Err(npe(vm));
    };
    match text.trim().parse::<T>() {
        Ok(number) => box_value(vm, number),
        Err(_) => Ok(JValue::Null),
    }
}

fn stringskt_to_int_radix_or_null(vm: &mut Vm, args: &[JValue]) -> R {
    let value = jstr(vm, args[0])?;
    let radix = int_of(vm, args[1]);
    if !(2..=36).contains(&radix) {
        return Err(iae(vm, format!("radix {radix} was not in 2..36")));
    }
    match i32::from_str_radix(value.trim(), radix as u32) {
        Ok(value) => box_value::<i32>(vm, value),
        Err(_) => Ok(JValue::Null),
    }
}

fn stringskt_char_list(vm: &mut Vm, args: &[JValue]) -> R {
    let text = charseq_of(vm, args[0])?;
    let count = text.encode_utf16().count();
    vm.check_array_allocation("Ljava/lang/Character;", count)
        .map_err(nat_fatal)?;
    let mut chars = Vec::with_capacity(count);
    for unit in text.encode_utf16() {
        chars.push(box_value::<u16>(vm, unit)?);
    }
    list_alloc(vm, chars)
}

fn digit_to_char(vm: &mut Vm, args: &[JValue]) -> R {
    let digit = int_of(vm, args[0]);
    if !(0..=9).contains(&digit) {
        return Err(iae(vm, "not a decimal digit"));
    }
    Ok(JValue::Int(i32::from(b'0') + digit))
}

fn stringskt_long_radix(vm: &mut Vm, args: &[JValue]) -> R {
    let radix = int_of(vm, args[1]);
    if !(2..=36).contains(&radix) {
        return Err(iae(vm, format!("radix {radix} was not in 2..36")));
    }
    match i64::from_str_radix(&jstr(vm, args[0])?, radix as u32) {
        Ok(value) => box_value::<i64>(vm, value),
        Err(_) => Ok(JValue::Null),
    }
}

fn chars_from_array(vm: &mut Vm, value: JValue) -> Result<Vec<char>, NatErr> {
    match payload(vm, value) {
        Some(Native::Array(ArrayData::Char(chars))) => Ok(chars
            .iter()
            .map(|value| char::from_u32(u32::from(*value)).unwrap_or('\u{fffd}'))
            .collect()),
        _ => Err(npe(vm)),
    }
}

fn stringskt_trim_end_chars(vm: &mut Vm, args: &[JValue]) -> R {
    let value = jstr(vm, args[0])?;
    let chars = chars_from_array(vm, args[1])?;
    Ok(new_str(
        vm,
        value.trim_end_matches(|ch| chars.contains(&ch)),
    ))
}

fn stringskt_remove_surrounding(vm: &mut Vm, args: &[JValue]) -> R {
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

const CONTAINS: NativeFn =
    typed!(
        |s: seq, part: seq, ignore: raw_int| text_matches(s, part, ignore != 0, |s, p| s
            .contains(p))
    );
const STARTS_WITH: NativeFn =
    typed!(
        |s: seq, part: seq, ignore: raw_int| text_matches(s, part, ignore != 0, |s, p| s
            .starts_with(p))
    );
const ENDS_WITH: NativeFn =
    typed!(
        |s: seq, part: seq, ignore: raw_int| text_matches(s, part, ignore != 0, |s, p| s
            .ends_with(p))
    );

// The synthetic signatures use different default masks.
const STARTS_WITH_DEFAULT: NativeFn = typed!(
    |s: seq, part: seq, ignore: raw_int, mask: raw_int| text_matches(
        s,
        part,
        ignore != 0 && mask & 4 == 0,
        |s, p| s.starts_with(p)
    )
);
const CONTAINS_DEFAULT: NativeFn =
    typed!(
        |s: seq, part: seq, ignore: raw_int, mask: raw_int| text_matches(
            s,
            part,
            ignore != 0 && mask & 2 == 0,
            |s, p| s.contains(p)
        )
    );

fn stringskt_ends_with_default(vm: &mut Vm, args: &[JValue]) -> R {
    let ignore_case = if int_of(vm, args[3]) & 2 != 0 {
        JValue::Int(0)
    } else {
        args[2]
    };
    ENDS_WITH(vm, &[args[0], args[1], ignore_case])
}

#[derive(Clone, Copy, PartialEq)]
enum Substring {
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

    fn character(self, vm: &mut Vm, args: &[JValue]) -> R {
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

    fn string(self, vm: &mut Vm, args: &[JValue]) -> R {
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
fn substring_after_default(vm: &mut Vm, args: &[JValue]) -> R {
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
fn find_ignore_case(haystack: &str, needle: &str) -> Option<usize> {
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

fn stringskt_split_strings_default(vm: &mut Vm, args: &[JValue]) -> R {
    let value = charseq_of(vm, args[0])?;
    let delimiters = coll_elems(vm, args[1])?
        .into_iter()
        .map(|value| jstr(vm, value))
        .collect::<Result<Vec<_>, _>>()?;
    split_default(vm, args, &value, &delimiters)
}

fn stringskt_split_chars_default(vm: &mut Vm, args: &[JValue]) -> R {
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

fn charskt_titlecase(vm: &mut Vm, args: &[JValue]) -> R {
    let value = char::from_u32(args[0].as_int() as u32).unwrap_or('\u{fffd}');
    Ok(new_str(vm, &value.to_uppercase().collect::<String>()))
}

// Kotlin indexes UTF-16 code units. The start bounds the first unit of
// the match (inclusive), not the last byte of a truncated UTF-8 string.
fn stringskt_last_index_of(vm: &mut Vm, args: &[JValue]) -> R {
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

fn stringskt_trim_margin_default(vm: &mut Vm, args: &[JValue]) -> R {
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

fn stringskt_index_of_any_default(vm: &mut Vm, args: &[JValue]) -> R {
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

fn stringskt_trim_indent(vm: &mut Vm, args: &[JValue]) -> R {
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

fn stringskt_equals(vm: &mut Vm, args: &[JValue]) -> R {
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

fn stringskt_index_of_char_default(vm: &mut Vm, args: &[JValue]) -> R {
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

fn stringskt_index_of_string_default(vm: &mut Vm, args: &[JValue]) -> R {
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

fn charskt_check_radix(vm: &mut Vm, args: &[JValue]) -> R {
    let radix = int_of(vm, args[0]);
    if !(2..=36).contains(&radix) {
        return Err(NatErr::Throw(vm.throwable_of(
            "Ljava/lang/IllegalArgumentException;",
            format!("radix {radix} was not in range 2..36"),
        )));
    }
    Ok(JValue::Int(radix))
}

/// `MatchResult.getValue` — the whole matched text of the last match on a
/// regex-backed value.
fn match_result_get_value(vm: &mut Vm, args: &[JValue]) -> R {
    let s = match payload(vm, args[0]) {
        Some(Native::Matcher(ms)) => {
            let Some((start, end)) = ms.last else {
                return Ok(new_str(vm, ""));
            };
            ms.text.get(start..end).unwrap_or("").to_string()
        }
        _ => return Ok(new_str(vm, "")),
    };
    Ok(new_str(vm, &s))
}

fn match_result_destructured_to_list(vm: &mut Vm, args: &[JValue]) -> R {
    let values = match payload(vm, args[0]) {
        Some(Native::Matcher(ms)) => ms
            .groups
            .iter()
            .skip(1)
            .map(|group| match group {
                Some((start, end)) => ms.text.get(*start..*end).unwrap_or("").to_string(),
                None => String::new(),
            })
            .collect::<Vec<_>>(),
        _ => return Err(npe(vm)),
    };
    let values = values
        .into_iter()
        .map(|value| new_str(vm, &value))
        .collect();
    list_alloc(vm, values)
}

fn match_result_get_destructured(vm: &mut Vm, args: &[JValue]) -> R {
    let state = require_payload!(vm, args[0] => Native::Matcher(ms) => ms.clone());
    alloc(
        vm,
        "Lkotlin/text/MatchResult$Destructured;",
        Native::Matcher(state),
    )
}

fn match_result_get_range(vm: &mut Vm, args: &[JValue]) -> R {
    let (first, end) = match payload(vm, args[0]) {
        Some(Native::Matcher(state)) => state
            .last
            .map(|(start, end)| {
                (
                    state.text[..start].encode_utf16().count() as i32,
                    state.text[..end].encode_utf16().count() as i32,
                )
            })
            .ok_or_else(|| npe(vm))?,
        _ => return Err(npe(vm)),
    };
    alloc(
        vm,
        "Lkotlin/ranges/IntRange;",
        Native::IntRange(first, end - 1),
    )
}

/// `MatchResult.getGroupValues` — the whole match followed by every
/// capturing group (unmatched optional groups become empty strings).
fn match_result_get_group_values(vm: &mut Vm, args: &[JValue]) -> R {
    let text_values = match payload(vm, args[0]) {
        Some(Native::Matcher(ms)) => {
            if !ms.groups.is_empty() {
                ms.groups
                    .iter()
                    .map(|group| match group {
                        Some((start, end)) => ms.text.get(*start..*end).unwrap_or("").to_string(),
                        None => String::new(),
                    })
                    .collect()
            } else {
                let whole = match ms.last {
                    Some((start, end)) => ms.text.get(start..end).unwrap_or("").to_string(),
                    None => String::new(),
                };
                vec![whole]
            }
        }
        _ => vec![String::new()],
    };
    let values: Vec<JValue> = text_values.into_iter().map(|s| new_str(vm, &s)).collect();
    list_alloc(vm, values)
}

fn match_result_get_groups(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Matcher(state));
    alloc(
        vm,
        "Lkotlin/text/MatcherMatchResult$groups$1;",
        Native::Matcher(state.clone()),
    )
}

fn match_groups_size(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Matcher(state));
    Ok(JValue::Int(state.groups.len().max(1) as i32))
}

fn match_groups_get(vm: &mut Vm, args: &[JValue]) -> R {
    let index = args[1].as_int();
    require_payload!(vm, args[0] => Native::Matcher(state));
    let span = match index {
        0 if state.groups.is_empty() => state.last,
        _ => match state.groups.get(index as usize) {
            Some(group) => *group,
            None => return Err(ioobe(vm, index)),
        },
    };
    let Some(span) = span else {
        return Ok(JValue::Null);
    };
    let group = MatcherState {
        pattern: state.pattern.clone(),
        text: state.text.clone(),
        pos: 0,
        last: Some(span),
        groups: Vec::new(),
    };
    alloc(vm, "Lkotlin/text/MatchGroup;", Native::Matcher(group))
}

fn match_groups_iterator(vm: &mut Vm, args: &[JValue]) -> R {
    let size = match_groups_size(vm, args)?.as_int();
    let groups = (0..size)
        .map(|index| match_groups_get(vm, &[args[0], JValue::Int(index)]))
        .collect::<Result<Vec<_>, _>>()?;
    let list = list_alloc(vm, groups)?;
    vm.invoke_virtual_args(list, "iterator", "()Ljava/util/Iterator;", vec![])
        .map_err(nat_fatal)
}

fn match_group_get_value(vm: &mut Vm, args: &[JValue]) -> R {
    let value = match payload(vm, args[0]) {
        Some(Native::Str(value)) => value.clone(),
        Some(Native::Matcher(_)) => return match_result_get_value(vm, args),
        _ => String::new(),
    };
    Ok(new_str(vm, &value))
}

// Kotlin's ISO-8601 parser used by extension date filters.  This accepts the
// common UTC form (`YYYY-MM-DDTHH:MM:SS[.fraction]Z`) and returns null for
// malformed/unsupported values, matching `parseOrNull`.

// java.net.URI
// ---------------------------------------------------------------------------

// kotlin.comparisons.ComparisonsKt
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
fn strings_append_array(vm: &mut Vm, args: &[JValue]) -> R {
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

// kotlin.text.StringsKt synthetic default-arg shims (mask bit 2 = ignoreCase default false)
fn stringskt_contains_char_default(vm: &mut Vm, args: &[JValue]) -> R {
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

fn stringskt_pad_start(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    let n = int_of(vm, args[1]).max(0) as usize;
    let pad = char::from_u32(int_of(vm, args[2]) as u32).unwrap_or(' ');
    let len = s.chars().count();
    let mut out = std::iter::repeat_n(pad, n.saturating_sub(len)).collect::<String>();
    out.push_str(&s);
    Ok(new_str(vm, &out))
}
fn stringskt_replace_first_default(vm: &mut Vm, args: &[JValue]) -> R {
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

fn stringskt_replace_default(vm: &mut Vm, args: &[JValue]) -> R {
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
fn stringskt_replace_char_default(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    let old = char::from_u32(int_of(vm, args[1]) as u32).unwrap_or('\u{FFFD}');
    let new = char::from_u32(int_of(vm, args[2]) as u32).unwrap_or('\u{FFFD}');
    let r = s.replace(old, &new.to_string());
    alloc(vm, "Ljava/lang/String;", Native::Str(r))
}

// kotlin.text.StringsKt.trimStart(String, charArray) — strips every leading
// char present in the (sparse) trim character array.
fn stringskt_trim_start(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    let trim =
        require_payload!(vm, args[1] => Native::Array(ArrayData::Char(chars)) => chars.clone());
    let r = s.trim_start_matches(|c: char| trim.contains(&(c as u16)));
    alloc(vm, "Ljava/lang/String;", Native::Str(r.to_string()))
}

// kotlin.collections.ArraysKt.copyOfRange(byte[], from, to)

fn regex_replace_first(vm: &mut Vm, args: &[JValue]) -> R {
    let re = require_payload!(vm, args[0] => Native::Pattern { re, .. } => re.clone());
    let text = charseq_of(vm, args[1])?;
    let repl = crate::vm::native::java::java_replacement(vm, args[2], re.captures_len())?;
    Ok(new_str(vm, &re.replace(&text, repl.as_str())))
}

// kotlin.UInt / UByte `constructor-impl`: identity (already raw ints).
// Static: the value arrives as the only argument.
// kotlin.io.TextStreamsKt.readText(Reader) — drains the Reader through
// repeated virtual `read([CII)I` calls (any Reader the VM can invoke),
// assembling the chars into one String. A null reader is raised as an
// IllegalStateException (kotlin.UninitializedPropertyAccessException is
// not a registered shim, so this is its closest registered sibling).

// kotlin.io.CloseableKt.closeFinally(source, cause). With a primary failure,
// a close failure is suppressed; otherwise it propagates.

fn stringskt_trim(vm: &mut Vm, args: &[JValue]) -> R {
    let s = charseq_of(vm, args[0])?;
    alloc(vm, "Ljava/lang/String;", Native::Str(s.trim().to_string()))
}

fn regex_replace_case_insensitive(s: &str, from: &str, to: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(idx) = find_ignore_case(rest, from) {
        out.push_str(&rest[..idx]);
        out.push_str(to);
        rest = &rest[idx + from.len()..];
    }
    out.push_str(rest);
    out
}

// kotlin.text.StringsKt/CharsKt/HexFormat — audit-gap bridges
// ---------------------------------------------------------------------------

/// `StringsKt.startsWith$default(CharSequence, char, boolean, int, Object)`.
fn stringskt_starts_with_char_default(vm: &mut Vm, args: &[JValue]) -> R {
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
fn stringskt_ends_with_char_default(vm: &mut Vm, args: &[JValue]) -> R {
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

// Keep the existing scalar-count semantics without building a Vec<char>.
fn tail_start(s: &str, count: i32) -> usize {
    if count <= 0 {
        return s.len();
    }
    s.char_indices()
        .rev()
        .nth(count as usize - 1)
        .map_or(0, |(i, _)| i)
}

fn stringskt_repeat(vm: &mut Vm, args: &[JValue]) -> R {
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

/// `StringsKt.lastIndexOf$default(CharSequence, char, int, boolean, int,
/// Object)` — start default is the text end (mask bit 2), ignoreCase default
/// false (mask bit 4).
fn stringskt_last_index_of_char_default(vm: &mut Vm, args: &[JValue]) -> R {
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

/// `StringsKt.lines(CharSequence)` — split on \n, \r\n or \r; a trailing
/// empty line is dropped (kotlin semantics).
fn stringskt_lines(vm: &mut Vm, args: &[JValue]) -> R {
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

fn stringskt_chunked(vm: &mut Vm, args: &[JValue]) -> R {
    let s = charseq_of(vm, args[0])?;
    let size = int_of(vm, args[1]);
    if size <= 0 {
        return Err(iae(vm, format!("Size must be greater than zero: {size}")));
    }
    let chunks: Vec<String> = s
        .chars()
        .collect::<Vec<_>>()
        .chunks(size as usize)
        .map(|c| c.iter().collect::<String>())
        .collect();
    let mut items = Vec::new();
    for c in chunks {
        items.push(new_str(vm, &c));
    }
    list_alloc(vm, items)
}

fn stringskt_first(vm: &mut Vm, args: &[JValue]) -> R {
    let s = charseq_of(vm, args[0])?;
    let Some(ch) = s.chars().next() else {
        return Err(guest_exception(
            vm,
            "Ljava/util/NoSuchElementException;",
            "Char sequence is empty.",
        ));
    };
    Ok(JValue::Int(ch as u32 as i32))
}

fn stringskt_last(vm: &mut Vm, args: &[JValue]) -> R {
    let s = charseq_of(vm, args[0])?;
    let Some(ch) = s.chars().next_back() else {
        return Err(guest_exception(
            vm,
            "Ljava/util/NoSuchElementException;",
            "Char sequence is empty.",
        ));
    };
    Ok(JValue::Int(ch as u32 as i32))
}

fn stringskt_zip(vm: &mut Vm, args: &[JValue]) -> R {
    let left = charseq_of(vm, args[0])?;
    let right = charseq_of(vm, args[1])?;
    let count = left
        .encode_utf16()
        .count()
        .min(right.encode_utf16().count());
    vm.check_array_allocation("Lkotlin/Pair;", count)
        .map_err(nat_fatal)?;
    let mut pairs = Vec::with_capacity(count);
    for (left, right) in left.encode_utf16().zip(right.encode_utf16()) {
        let left = box_value::<u16>(vm, left)?;
        let right = box_value::<u16>(vm, right)?;
        pairs.push(alloc(vm, "Lkotlin/Pair;", Native::Pair(left, right))?);
    }
    list_alloc(vm, pairs)
}

fn stringskt_trim_end(vm: &mut Vm, args: &[JValue]) -> R {
    let s = charseq_of(vm, args[0])?;
    alloc(
        vm,
        "Ljava/lang/String;",
        Native::Str(s.trim_end().to_string()),
    )
}

/// Legacy `StringsKt.capitalize(String, Locale)` — first char uppercased,
/// the rest lowercased; the locale is ignored.
#[test]
fn capitalize_preserves_the_rest_of_the_string() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let input = vm.alloc_string("myAPI");
    let output = vm
        .invoke_static(
            "Lkotlin/text/StringsKt;",
            "capitalize",
            "(Ljava/lang/String;)Ljava/lang/String;",
            vec![input],
        )
        .unwrap();
    assert_eq!(peek_str(&vm, output), Some("MyAPI"));
}

fn stringskt_capitalize(vm: &mut Vm, args: &[JValue]) -> R {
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

fn stringskt_pad_end(vm: &mut Vm, args: &[JValue]) -> R {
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
fn stringskt_replace_ignore_case(vm: &mut Vm, args: &[JValue]) -> R {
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

fn stringskt_replace_range(vm: &mut Vm, args: &[JValue]) -> R {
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

fn stringskt_remove_range(vm: &mut Vm, args: &[JValue]) -> R {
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

fn stringskt_remove_range_indices(vm: &mut Vm, args: &[JValue]) -> R {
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

/// `StringsKt.indexOf(CharSequence, String, int, boolean)` — plain variant.
fn stringskt_index_of(vm: &mut Vm, args: &[JValue]) -> R {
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

/// `StringsKt.withIndex(CharSequence)` — materializes a List of
/// kotlin.collections.IndexedValue (payload: Pair(index, boxed char)).
fn stringskt_with_index(vm: &mut Vm, args: &[JValue]) -> R {
    let s = charseq_of(vm, args[0])?;
    let mut items = Vec::new();
    for (index, ch) in s.chars().enumerate() {
        let value = box_value::<u16>(vm, ch as u16)?;
        items.push(alloc(
            vm,
            "Lkotlin/collections/IndexedValue;",
            Native::Pair(JValue::Int(index as i32), value),
        )?);
    }
    list_alloc(vm, items)
}

fn indexed_value_get_index(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Pair(index, _));
    Ok(*index)
}

fn indexed_value_get_value(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Pair(_, value));
    Ok(*value)
}

fn stringskt_slice(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    let (first, last) = match payload(vm, args[1]) {
        Some(Native::IntRange(f, l)) => (*f as usize, *l as usize),
        _ => return Err(npe(vm)),
    };
    let chars: Vec<char> = s.chars().collect();
    let start = first.min(chars.len());
    let end = (last + 1).min(chars.len());
    let out: String = if start <= end {
        chars[start..end].iter().collect()
    } else {
        String::new()
    };
    Ok(new_str(vm, &out))
}

/// `StringsKt.findAnyOf$default(CharSequence, Collection, int, boolean, int,
/// Object)` — returns Pair(found string, index) or null.
fn stringskt_find_any_of_default(vm: &mut Vm, args: &[JValue]) -> R {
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

/// `StringsKt.decodeToString(ByteArray)` — UTF-8 decode.
fn stringskt_decode_to_string(vm: &mut Vm, args: &[JValue]) -> R {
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
fn stringskt_replace_before_default(vm: &mut Vm, args: &[JValue]) -> R {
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
fn stringskt_replace_after_last_default(vm: &mut Vm, args: &[JValue]) -> R {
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

fn stringskt_concat_to_string_range(vm: &mut Vm, args: &[JValue]) -> R {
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

fn digit_to_int_or_null(vm: &mut Vm, args: &[JValue]) -> R {
    let radix = args.get(1).map_or(10, |v| v.as_int());
    if !(2..=36).contains(&radix) {
        return Err(iae(vm, "radix must be in 2..36"));
    }
    match char::from_u32(args[0].as_int() as u32).and_then(|c| c.to_digit(radix as u32)) {
        Some(n) => box_value(vm, n as i32),
        None => Ok(JValue::Null),
    }
}

fn charskt_digit_to_int(vm: &mut Vm, args: &[JValue]) -> R {
    let value = char::from_u32(args[0].as_int() as u32).unwrap_or('\u{fffd}');
    match value.to_digit(10) {
        Some(d) => Ok(JValue::Int(d as i32)),
        None => Err(NatErr::Throw(vm.throwable_of(
            "Ljava/lang/IllegalArgumentException;",
            format!("Cannot take digit value of {value}"),
        ))),
    }
}

/// `StringsKt.random(CharSequence, Random)` — random char or throw.
fn stringskt_random(vm: &mut Vm, args: &[JValue]) -> R {
    let s = charseq_of(vm, args[0])?;
    let chars: Vec<char> = s.chars().collect();
    if chars.is_empty() {
        return Err(guest_exception(
            vm,
            "Ljava/util/NoSuchElementException;",
            "Char sequence is empty.",
        ));
    }
    let index = super::collections::kotlin_random_index(vm, args[1], chars.len() as i32)?;
    Ok(JValue::Int(chars[index as usize] as u32 as i32))
}

// kotlin.text.HexFormat
// ---------------------------------------------------------------------------

fn hex_state_of(vm: &mut Vm, value: JValue) -> Result<HexFormatState, NatErr> {
    require_payload!(vm, value => Native::HexFormat(s));
    Ok(s.clone())
}

pub(crate) fn lazy_hex_format_companion(vm: &mut Vm) -> JValue {
    opaque_object(vm, "Lkotlin/text/HexFormat$Companion;").unwrap_or(JValue::Null)
}

pub(crate) fn lazy_regex_companion(vm: &mut Vm) -> JValue {
    opaque_object(vm, "Lkotlin/text/Regex$Companion;").unwrap_or(JValue::Null)
}

/// `HexFormat$Companion.getDefault()`.
fn hex_format_companion_get_default(vm: &mut Vm, _args: &[JValue]) -> R {
    alloc(
        vm,
        "Lkotlin/text/HexFormat;",
        Native::HexFormat(HexFormatState {
            uppercase: false,
            byte_prefix: String::new(),
            byte_separator: String::new(),
        }),
    )
}

/// `HexFormat$Builder.getBytes()` — hands out the byte sub-format builder
/// with a back-reference to the outer builder, so its setters mutate the
/// shared state.
fn hex_format_builder_get_bytes(vm: &mut Vm, args: &[JValue]) -> R {
    alloc(
        vm,
        "Lkotlin/text/HexFormat$BytesHexFormat$Builder;",
        Native::HexFormatBytesBuilder(args[0]),
    )
}

fn hex_bytes_builder_set_byte_prefix(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::HexFormatBytesBuilder(parent));
    let parent = *parent;
    let prefix = jstr(vm, args[1])?;
    require_payload!(mut vm, parent => Native::HexFormat(state));
    state.byte_prefix = prefix;
    Ok(JValue::Null)
}

fn hex_bytes_builder_set_byte_separator(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::HexFormatBytesBuilder(parent));
    let parent = *parent;
    let separator = jstr(vm, args[1])?;
    require_payload!(mut vm, parent => Native::HexFormat(state));
    state.byte_separator = separator;
    Ok(JValue::Null)
}

fn hex_format_builder_set_uppercase(vm: &mut Vm, args: &[JValue]) -> R {
    let upper = int_of(vm, args[1]) != 0;
    require_payload!(mut vm, args[0] => Native::HexFormat(state));
    state.uppercase = upper;
    Ok(JValue::Null)
}

fn hex_format_byte(byte: u8, state: &HexFormatState) -> String {
    let digits = format!("{byte:02X}");
    if state.uppercase {
        digits
    } else {
        digits.to_lowercase()
    }
}

/// Byte sequence → prefix + hex, joined by the byte separator.
fn hex_format_bytes(bytes: &[u8], state: &HexFormatState) -> String {
    let mut out = String::new();
    let mut first = true;
    for byte in bytes {
        if !first {
            out.push_str(&state.byte_separator);
        }
        first = false;
        out.push_str(&state.byte_prefix);
        out.push_str(&hex_format_byte(*byte, state));
    }
    out
}

/// `HexExtensionsKt.toHexString$default(ByteArray, HexFormat, int, Object)`.
fn hex_extensions_to_hex_string_default(vm: &mut Vm, args: &[JValue]) -> R {
    let bytes = match payload(vm, args[0]) {
        Some(Native::Array(ArrayData::Byte(bytes))) => {
            bytes.iter().map(|b| *b as u8).collect::<Vec<u8>>()
        }
        _ => return Err(npe(vm)),
    };
    let state = hex_state_of(vm, args[1])?;
    Ok(new_str(vm, &hex_format_bytes(&bytes, &state)))
}

/// `Regex.find(CharSequence, int)` — instance variant of `find$default`.
fn regex_find(vm: &mut Vm, args: &[JValue]) -> R {
    regex_find_default(vm, &[args[0], args[1], args[2], JValue::Int(0)])
}

/// `Regex$Companion.escape(String)` — regex-literal escaping.
fn regex_companion_escape(vm: &mut Vm, args: &[JValue]) -> R {
    let pattern = jstr(vm, args[1])?;
    Ok(new_str(vm, &fancy_regex::escape(&pattern)))
}

/// `MatchResult$Destructured.getMatch()` — re-materializes the wrapped
/// MatchResult from the shared matcher state.
fn match_result_destructured_get_match(vm: &mut Vm, args: &[JValue]) -> R {
    let state = match payload(vm, args[0]) {
        Some(Native::Matcher(ms)) => MatcherState {
            pattern: ms.pattern.clone(),
            text: ms.text.clone(),
            pos: ms.pos,
            last: ms.last,
            groups: ms.groups.clone(),
        },
        _ => return Err(npe(vm)),
    };
    alloc(
        vm,
        "Lkotlin/text/MatcherMatchResult;",
        Native::Matcher(state),
    )
}

// kotlin.text.UStringsKt
// ---------------------------------------------------------------------------

/// `UStringsKt.toUInt(String)` — decimal parse into raw unsigned bits.
fn ustrings_to_uint(vm: &mut Vm, args: &[JValue]) -> R {
    let value = jstr(vm, args[0])?;
    match value.trim().parse::<u32>() {
        Ok(n) => Ok(JValue::Int(n as i32)),
        Err(_) => Err(NatErr::Throw(vm.throwable_of(
            "Ljava/lang/NumberFormatException;",
            format!("{value} is not a valid unsigned integer"),
        ))),
    }
}

fn radix_fmt(mut value: u64, radix: u64) -> String {
    if radix == 16 {
        return format!("{value:x}");
    }
    if radix == 8 {
        return format!("{value:o}");
    }
    if radix == 2 {
        return format!("{value:b}");
    }
    if radix == 10 {
        return value.to_string();
    }
    const DIGITS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let mut out = Vec::new();
    loop {
        out.push(DIGITS[(value % radix) as usize]);
        value /= radix;
        if value == 0 {
            break;
        }
    }
    out.reverse();
    String::from_utf8(out).unwrap_or_default()
}

/// `UStringsKt.toString-LxnNnR4(byte, int)` — UByte.toString(radix).
fn ustrings_to_string_radix(vm: &mut Vm, args: &[JValue]) -> R {
    let value = match args[0] {
        JValue::Long(bits) => bits as u64,
        _ => int_of(vm, args[0]) as u8 as u64,
    };
    unsigned_string(vm, value, args[1])
}

fn unsigned_string(vm: &mut Vm, value: u64, base: JValue) -> R {
    let radix = int_of(vm, base);
    if !(2..=36).contains(&radix) {
        return Err(iae(vm, format!("radix {radix} was not in 2..36")));
    }
    Ok(new_str(vm, &radix_fmt(value, radix as u64)))
}

// ---------------------------------------------------------------------------
// kotlin stdlib native table
// ---------------------------------------------------------------------------

fn line_sequence(vm: &mut Vm, args: &[JValue]) -> R {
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
fn stringskt_case_insensitive_order(vm: &mut Vm, args: &[JValue]) -> R {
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

pub(crate) const KOTLIN_TABLE: &[NativeEntry] = binding_table! {
    ["Lkotlin/text/StringsKt;"]
        static "getCASE_INSENSITIVE_ORDER" "(Lkotlin/jvm/internal/StringCompanionObject;)Ljava/util/Comparator;" => stringskt_case_insensitive_order;
        static "lineSequence" "(Ljava/lang/CharSequence;)Lkotlin/sequences/Sequence;" => line_sequence;
    ["Lkotlin/text/Regex;"]
        instance "<init>" "(Ljava/lang/String;)V" => regex_init;
        instance "<init>" "(Ljava/lang/String;Lkotlin/text/RegexOption;)V" => regex_init_option;
        instance "replace" "(Ljava/lang/CharSequence;Ljava/lang/String;)Ljava/lang/String;" => regex_replace;
        instance "replace" "(Ljava/lang/CharSequence;Lkotlin/jvm/functions/Function1;)Ljava/lang/String;" => regex_replace_function;
        instance "matches" "(Ljava/lang/CharSequence;)Z" => regex_matches;
        instance "matchEntire" "(Ljava/lang/CharSequence;)Lkotlin/text/MatchResult;" => regex_match_entire;
        instance "containsMatchIn" "(Ljava/lang/CharSequence;)Z" => regex_contains_match_in;
        static "find$default" "(Lkotlin/text/Regex;Ljava/lang/CharSequence;IILjava/lang/Object;)Lkotlin/text/MatchResult;" => regex_find_default;
        static "findAll$default" "(Lkotlin/text/Regex;Ljava/lang/CharSequence;IILjava/lang/Object;)Lkotlin/sequences/Sequence;" => regex_find_all_default;
        instance "findAll" "(Ljava/lang/CharSequence;I)Lkotlin/sequences/Sequence;" => regex_find_all;
        instance "split" "(Ljava/lang/CharSequence;I)Ljava/util/List;" => regex_split;
        static "split$default" "(Lkotlin/text/Regex;Ljava/lang/CharSequence;IILjava/lang/Object;)Ljava/util/List;" => regex_split_default;
        instance "toString" "()Ljava/lang/String;" => regex_to_string;
    ["Lkotlin/text/StringsKt;"]
        static "append" "(Ljava/lang/StringBuilder;[Ljava/lang/String;)Ljava/lang/StringBuilder;" => strings_append_array;
        static "startsWith$default" "(Ljava/lang/String;Ljava/lang/String;ZILjava/lang/Object;)Z" => STARTS_WITH_DEFAULT;
        static "startsWith$default" "(Ljava/lang/String;Ljava/lang/String;IZILjava/lang/Object;)Z" => stringskt_starts_with_offset_default;
        static "getLastIndex" "(Ljava/lang/CharSequence;)I" => typed!(|s: seq| u16len(s) as i32 - 1);
        static "isBlank" "(Ljava/lang/CharSequence;)Z" => typed!(|s: seq| s.trim().is_empty());
        static "toIntOrNull" "(Ljava/lang/String;)Ljava/lang/Integer;" => |vm, a| parse_or_null::<i32>(vm, a[0], peek_charseq);
        static "toFloatOrNull" "(Ljava/lang/String;)Ljava/lang/Float;" => |vm, a| parse_or_null::<f32>(vm, a[0], peek_str);
        static "toIntOrNull" "(Ljava/lang/String;I)Ljava/lang/Integer;" => stringskt_to_int_radix_or_null;
        static "toLongOrNull" "(Ljava/lang/String;I)Ljava/lang/Long;" => stringskt_long_radix;
    ["Lkotlin/text/CharsKt;"] static "digitToChar" "(I)C" => digit_to_char;
    ["Lkotlin/text/StringsKt;"]
        static "getIndices" "(Ljava/lang/CharSequence;)Lkotlin/ranges/IntRange;" => |vm, args| {
            let count = charseq_of(vm, args[0])?.encode_utf16().count();
            alloc(vm, "Lkotlin/ranges/IntRange;", Native::IntRange(0, count as i32 - 1))
        };
        static "toList" "(Ljava/lang/CharSequence;)Ljava/util/List;" => stringskt_char_list;
        static "toLongOrNull" "(Ljava/lang/String;)Ljava/lang/Long;" => |vm, a| parse_or_null::<i64>(vm, a[0], peek_str);
        static "trim" "(Ljava/lang/String;[C)Ljava/lang/String;" => |vm, args| {
            let value = jstr(vm, args[0])?;
            let chars = chars_from_array(vm, args[1])?;
            Ok(new_str(vm, value.trim_matches(|ch| chars.contains(&ch))))
        };
        static "trimEnd" "(Ljava/lang/String;[C)Ljava/lang/String;" => stringskt_trim_end_chars;
        static "removeSurrounding" "(Ljava/lang/String;Ljava/lang/CharSequence;)Ljava/lang/String;" => stringskt_remove_surrounding;
        static "removeSurrounding" "(Ljava/lang/String;Ljava/lang/CharSequence;Ljava/lang/CharSequence;)Ljava/lang/String;" => stringskt_remove_surrounding;
        static "contains" "(Ljava/lang/CharSequence;Ljava/lang/CharSequence;Z)Z" => CONTAINS;
        static "startsWith" "(Ljava/lang/CharSequence;Ljava/lang/CharSequence;Z)Z" => STARTS_WITH;
        static "startsWith$default" "(Ljava/lang/CharSequence;Ljava/lang/CharSequence;ZILjava/lang/Object;)Z" => STARTS_WITH_DEFAULT;
        static "startsWith" "(Ljava/lang/String;Ljava/lang/String;Z)Z" => STARTS_WITH;
        static "startsWith" "(Ljava/lang/String;Ljava/lang/String;IZ)Z" => crate::vm::native::java::string_starts_with;
        static "endsWith" "(Ljava/lang/String;Ljava/lang/String;Z)Z" => ENDS_WITH;
        static "endsWith$default" "(Ljava/lang/String;Ljava/lang/String;ZILjava/lang/Object;)Z" => stringskt_ends_with_default;
        static "removePrefix" "(Ljava/lang/String;Ljava/lang/CharSequence;)Ljava/lang/String;" =>
            typed!(|s: str, prefix: seq| s.strip_prefix(prefix).unwrap_or(s).to_owned());
        static "removeSuffix" "(Ljava/lang/String;Ljava/lang/CharSequence;)Ljava/lang/String;" =>
            typed!(|s: str, suffix: seq| s.strip_suffix(suffix).unwrap_or(s).to_owned());
        static "substringBefore$default" "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;ILjava/lang/Object;)Ljava/lang/String;" => |vm, args| Substring::Before.string(vm, args);
        static "split$default" "(Ljava/lang/CharSequence;[Ljava/lang/String;ZIILjava/lang/Object;)Ljava/util/List;" => stringskt_split_strings_default;
        static "split$default" "(Ljava/lang/CharSequence;[CZIILjava/lang/Object;)Ljava/util/List;" => stringskt_split_chars_default;
        static "substringBeforeLast$default" "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;ILjava/lang/Object;)Ljava/lang/String;" => |vm, args| Substring::BeforeLast.string(vm, args);
        static "substringBeforeLast$default" "(Ljava/lang/String;CLjava/lang/String;ILjava/lang/Object;)Ljava/lang/String;" => |vm, args| Substring::BeforeLast.character(vm, args);
        static "substringAfterLast$default" "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;ILjava/lang/Object;)Ljava/lang/String;" => |vm, args| Substring::AfterLast.string(vm, args);
        static "substringAfterLast$default" "(Ljava/lang/String;CLjava/lang/String;ILjava/lang/Object;)Ljava/lang/String;" => |vm, args| Substring::AfterLast.character(vm, args);
        static "lastIndexOf" "(Ljava/lang/CharSequence;Ljava/lang/String;IZ)I" => stringskt_last_index_of;
        static "lastIndexOf$default" "(Ljava/lang/CharSequence;Ljava/lang/String;IZILjava/lang/Object;)I" => stringskt_last_index_of;
        static "trimMargin$default" "(Ljava/lang/String;Ljava/lang/String;ILjava/lang/Object;)Ljava/lang/String;" => stringskt_trim_margin_default;
        static "indexOfAny$default" "(Ljava/lang/CharSequence;[CIZILjava/lang/Object;)I" => stringskt_index_of_any_default;
    ["Lkotlin/collections/IndexedValue;"] instance "<init>" "(ILjava/lang/Object;)V" => super::tuples::pair_init;
    ["Lkotlin/text/StringsKt;"]
        static "trimIndent" "(Ljava/lang/String;)Ljava/lang/String;" => stringskt_trim_indent;
        static "substringBefore$default" "(Ljava/lang/String;CLjava/lang/String;ILjava/lang/Object;)Ljava/lang/String;" => |vm, args| Substring::Before.character(vm, args);
        static "equals" "(Ljava/lang/String;Ljava/lang/String;Z)Z" => stringskt_equals;
        static "indexOf$default" "(Ljava/lang/CharSequence;CIZILjava/lang/Object;)I" => stringskt_index_of_char_default;
        static "indexOf$default" "(Ljava/lang/CharSequence;Ljava/lang/String;IZILjava/lang/Object;)I" => stringskt_index_of_string_default;
    ["Lkotlin/text/CharsKt;"]
        static "isWhitespace" "(C)Z" => |_vm, args| {
            let value = char::from_u32(args[0].as_int() as u32).unwrap_or('\u{fffd}');
            Ok(JValue::Int(i32::from(value.is_whitespace())))
        };
        static "checkRadix" "(I)I" => charskt_check_radix;
        static "titlecase" "(CLjava/util/Locale;)Ljava/lang/String;" => charskt_titlecase;
    ["Lkotlin/text/MatchResult;"]
        instance "getValue" "()Ljava/lang/String;" => match_result_get_value;
        instance "getGroupValues" "()Ljava/util/List;" => match_result_get_group_values;
    ["Lkotlin/text/MatcherMatchResult;"]
        instance "getDestructured" "()Lkotlin/text/MatchResult$Destructured;" => match_result_get_destructured;
    ["Lkotlin/text/MatchResult$Destructured;"] instance "toList" "()Ljava/util/List;" => match_result_destructured_to_list;
    ["Lkotlin/text/MatchResult;"] instance "getGroups" "()Lkotlin/text/MatchGroupCollection;" => match_result_get_groups;
    ["Lkotlin/text/MatcherMatchResult$groups$1;"]
        instance "get" "(I)Lkotlin/text/MatchGroup;" => match_groups_get;
        instance "getSize" "()I" => match_groups_size;
        instance "size" "()I" => match_groups_size;
        instance "iterator" "()Ljava/util/Iterator;" => match_groups_iterator;
    ["Lkotlin/text/MatchGroup;"]
        instance "getRange" "()Lkotlin/ranges/IntRange;" => match_result_get_range;
        instance "getValue" "()Ljava/lang/String;" => match_group_get_value;
    ["Lkotlin/text/MatcherMatchResult;"]
        instance "getValue" "()Ljava/lang/String;" => match_result_get_value;
        instance "getRange" "()Lkotlin/ranges/IntRange;" => match_result_get_range;
    ["Lkotlin/text/MatchResult;"] instance "getRange" "()Lkotlin/ranges/IntRange;" => match_result_get_range;
    ["Lkotlin/text/StringsKt;"]
        static "contains$default" "(Ljava/lang/CharSequence;Ljava/lang/CharSequence;ZILjava/lang/Object;)Z" => CONTAINS_DEFAULT;
        static "contains$default" "(Ljava/lang/CharSequence;CZILjava/lang/Object;)Z" => stringskt_contains_char_default;
        static "substringAfter" "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;" => |vm, args| Substring::After.string(vm, args);
        static "substringAfter$default" "(Ljava/lang/String;CLjava/lang/String;ILjava/lang/Object;)Ljava/lang/String;" => |vm, args| Substring::After.character(vm, args);
        static "take" "(Ljava/lang/String;I)Ljava/lang/String;" =>
            typed!(|s: str, n: i32| s.chars().take(n.max(0) as usize).collect::<String>());
        static "padStart" "(Ljava/lang/String;IC)Ljava/lang/String;" => stringskt_pad_start;
        static "dropLast" "(Ljava/lang/String;I)Ljava/lang/String;" => typed!(|s: str, n: i32| s[..tail_start(s, n)].to_owned());
        static "replaceFirst$default" "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;ZILjava/lang/Object;)Ljava/lang/String;" => stringskt_replace_first_default;
        static "replace$default" "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;ZILjava/lang/Object;)Ljava/lang/String;" => stringskt_replace_default;
        static "replace$default" "(Ljava/lang/String;CCZILjava/lang/Object;)Ljava/lang/String;" => stringskt_replace_char_default;
        static "trimStart" "(Ljava/lang/String;[C)Ljava/lang/String;" => stringskt_trim_start;
        static "trimStart" "(Ljava/lang/CharSequence;)Ljava/lang/CharSequence;" => typed!(|s: seq| s.trim_start().to_owned());
    ["Lkotlin/text/Regex;"] instance "replaceFirst" "(Ljava/lang/CharSequence;Ljava/lang/String;)Ljava/lang/String;" => regex_replace_first;
    ["Lkotlin/text/StringsKt;"]
        static "encodeToByteArray" "(Ljava/lang/String;)[B" => |vm, args| {
            let s = jstr(vm, args[0])?;
            let bytes = s.into_bytes();
            byte_array(vm, bytes)
        };
        static "substringAfter$default" "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;ILjava/lang/Object;)Ljava/lang/String;" => substring_after_default;
        static "trim" "(Ljava/lang/CharSequence;)Ljava/lang/CharSequence;" => stringskt_trim;
        static "substringBeforeLast" "(Ljava/lang/String;CLjava/lang/String;)Ljava/lang/String;" => |vm, args| Substring::BeforeLast.character(vm, args);
        static "substringAfterLast" "(Ljava/lang/String;CLjava/lang/String;)Ljava/lang/String;" => |vm, args| Substring::AfterLast.character(vm, args);
        static "substringAfterLast" "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;" => |vm, args| Substring::AfterLast.string(vm, args);
        static "substringBefore" "(Ljava/lang/String;CLjava/lang/String;)Ljava/lang/String;" => |vm, args| Substring::Before.character(vm, args);
        static "substringBefore" "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;" => |vm, args| Substring::Before.string(vm, args);
        static "substringAfter" "(Ljava/lang/String;CLjava/lang/String;)Ljava/lang/String;" => |vm, args| Substring::After.character(vm, args);
        static "startsWith$default" "(Ljava/lang/CharSequence;CZILjava/lang/Object;)Z" => stringskt_starts_with_char_default;
        static "endsWith$default" "(Ljava/lang/CharSequence;CZILjava/lang/Object;)Z" => stringskt_ends_with_char_default;
        static "toDoubleOrNull" "(Ljava/lang/String;)Ljava/lang/Double;" => |vm, a| parse_or_null::<f64>(vm, a[0], peek_str);
        static "takeLast" "(Ljava/lang/String;I)Ljava/lang/String;" => typed!(|s: str, n: i32| s[tail_start(s, n)..].to_owned());
        static "repeat" "(Ljava/lang/CharSequence;I)Ljava/lang/String;" => stringskt_repeat;
        static "reversed" "(Ljava/lang/CharSequence;)Ljava/lang/CharSequence;" => typed!(|s: seq| s.chars().rev().collect::<String>());
        static "append" "(Ljava/lang/StringBuilder;[Ljava/lang/Object;)Ljava/lang/StringBuilder;" => strings_append_array;
        static "lastIndexOf$default" "(Ljava/lang/CharSequence;CIZILjava/lang/Object;)I" => stringskt_last_index_of_char_default;
        static "lines" "(Ljava/lang/CharSequence;)Ljava/util/List;" => stringskt_lines;
        static "chunked" "(Ljava/lang/CharSequence;I)Ljava/util/List;" => stringskt_chunked;
        static "first" "(Ljava/lang/CharSequence;)C" => stringskt_first;
        static "last" "(Ljava/lang/CharSequence;)C" => stringskt_last;
        static "zip" "(Ljava/lang/CharSequence;Ljava/lang/CharSequence;)Ljava/util/List;" => stringskt_zip;
        static "firstOrNull" "(Ljava/lang/CharSequence;)Ljava/lang/Character;" =>
            typed!(|s: seq| s.chars().next().map(|ch| Boxed(ch as u16)));
        static "getOrNull" "(Ljava/lang/CharSequence;I)Ljava/lang/Character;" =>
            typed!(|s: seq, i: i32| s.chars().nth(i.max(0) as usize).map(|ch| Boxed(ch as u16)));
        static "trimEnd" "(Ljava/lang/CharSequence;)Ljava/lang/CharSequence;" => stringskt_trim_end;
        static "capitalize" "(Ljava/lang/String;)Ljava/lang/String;" => stringskt_capitalize;
        static "capitalize" "(Ljava/lang/String;Ljava/util/Locale;)Ljava/lang/String;" => stringskt_capitalize;
        static "clear" "(Ljava/lang/StringBuilder;)Ljava/lang/StringBuilder;" => |vm, args| {
            require_payload!(mut vm, args[0] => Native::StringBuilder(dst));
            dst.clear();
            Ok(args[0])
        };
        static "drop" "(Ljava/lang/String;I)Ljava/lang/String;" =>
            typed!(|s: str, n: i32| s.chars().skip(n.max(0) as usize).collect::<String>());
        static "padEnd" "(Ljava/lang/String;IC)Ljava/lang/String;" => stringskt_pad_end;
        static "prependIndent" "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;" =>
            typed!(|s: str, indent: str| format!("{indent}{}", s.replace('\n', &format!("\n{indent}"))));
        static "replace" "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Z)Ljava/lang/String;" => stringskt_replace_ignore_case;
        static "replaceRange" "(Ljava/lang/CharSequence;Lkotlin/ranges/IntRange;Ljava/lang/CharSequence;)Ljava/lang/CharSequence;" => stringskt_replace_range;
        static "removeRange" "(Ljava/lang/CharSequence;Lkotlin/ranges/IntRange;)Ljava/lang/CharSequence;" => stringskt_remove_range;
        static "removeRange" "(Ljava/lang/CharSequence;II)Ljava/lang/CharSequence;" => stringskt_remove_range_indices;
        static "indexOf" "(Ljava/lang/CharSequence;Ljava/lang/String;IZ)I" => stringskt_index_of;
        static "withIndex" "(Ljava/lang/CharSequence;)Ljava/lang/Iterable;" => stringskt_with_index;
        static "slice" "(Ljava/lang/String;Lkotlin/ranges/IntRange;)Ljava/lang/String;" => stringskt_slice;
        static "findAnyOf$default" "(Ljava/lang/CharSequence;Ljava/util/Collection;IZILjava/lang/Object;)Lkotlin/Pair;" => stringskt_find_any_of_default;
        static "equals$default" "(Ljava/lang/String;Ljava/lang/String;ZILjava/lang/Object;)Z" => |vm, args| {
            let ignore = args[2].as_int() != 0 && args[3].as_int() & 2 == 0;
            stringskt_equals(vm, &[args[0], args[1], JValue::Int(i32::from(ignore))])
        };
        static "decodeToString" "([B)Ljava/lang/String;" => stringskt_decode_to_string;
        static "decodeToString$default" "([BIIZILjava/lang/Object;)Ljava/lang/String;" => stringskt_decode_to_string;
        static "replaceBefore$default" "(Ljava/lang/String;CLjava/lang/String;Ljava/lang/String;ILjava/lang/Object;)Ljava/lang/String;" => stringskt_replace_before_default;
        static "replaceAfterLast$default" "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;ILjava/lang/Object;)Ljava/lang/String;" => stringskt_replace_after_last_default;
        static "concatToString" "([C)Ljava/lang/String;" => |vm, args| {
            let chars = chars_from_array(vm, args[0])?;
            Ok(new_str(vm, &chars.iter().collect::<String>()))
        };
        static "concatToString" "([CII)Ljava/lang/String;" => stringskt_concat_to_string_range;
    ["Lkotlin/text/CharsKt;"]
        static "titlecase" "(C)Ljava/lang/String;" => charskt_titlecase;
        static "uppercase" "(CLjava/util/Locale;)Ljava/lang/String;" => |vm, args| {
            let value = char::from_u32(args[0].as_int() as u32).unwrap_or('\u{fffd}');
            Ok(new_str(vm, &value.to_uppercase().collect::<String>()))
        };
        static "digitToIntOrNull" ["(C)Ljava/lang/Integer;", "(CI)Ljava/lang/Integer;"] => digit_to_int_or_null;
        static "digitToInt" "(C)I" => charskt_digit_to_int;
    ["Lkotlin/text/HexExtensionsKt;"]
        static "toHexString$default" "([BLkotlin/text/HexFormat;ILjava/lang/Object;)Ljava/lang/String;" => hex_extensions_to_hex_string_default;
        static "toHexString" "([BLkotlin/text/HexFormat;)Ljava/lang/String;" => hex_extensions_to_hex_string_default;
        static "toHexString" "(BLkotlin/text/HexFormat;)Ljava/lang/String;" => |vm, args| {
            let byte = int_of(vm, args[0]) as u8;
            let state = hex_state_of(vm, args[1])?;
            Ok(new_str(vm, &hex_format_bytes(&[byte], &state)))
        };
    ["Lkotlin/text/HexFormat$Builder;"]
        instance "getBytes" "()Lkotlin/text/HexFormat$BytesHexFormat$Builder;" => hex_format_builder_get_bytes;
        instance "build" "()Lkotlin/text/HexFormat;" => |vm, args| {
            let state = hex_state_of(vm, args[0])?;
            alloc(vm, "Lkotlin/text/HexFormat;", Native::HexFormat(state))
        };
        instance "setUpperCase" "(Z)V" => hex_format_builder_set_uppercase;
    ["Lkotlin/text/HexFormat$BytesHexFormat$Builder;"]
        instance "setBytePrefix" "(Ljava/lang/String;)V" => hex_bytes_builder_set_byte_prefix;
        instance "setByteSeparator" "(Ljava/lang/String;)V" => hex_bytes_builder_set_byte_separator;
    ["Lkotlin/text/HexFormat$Companion;"] instance "getDefault" "()Lkotlin/text/HexFormat;" => hex_format_companion_get_default;
    ["Lkotlin/text/Regex;"]
        instance "find" "(Ljava/lang/CharSequence;I)Lkotlin/text/MatchResult;" => regex_find;
        instance "getPattern" "()Ljava/lang/String;" => regex_to_string;
        instance "<init>" "(Ljava/lang/String;Ljava/util/Set;)V" => regex_init;
    ["Lkotlin/text/Regex$Companion;"] instance "escape" "(Ljava/lang/String;)Ljava/lang/String;" => regex_companion_escape;
    ["Lkotlin/text/MatchResult$Destructured;"] instance "getMatch" "()Lkotlin/text/MatchResult;" => match_result_destructured_get_match;
    ["Lkotlin/collections/IndexedValue;"]
        instance "getIndex" "()I" => indexed_value_get_index;
        instance "getValue" "()Ljava/lang/Object;" => indexed_value_get_value;
        instance "component1" "()I" => indexed_value_get_index;
        instance "component2" "()Ljava/lang/Object;" => indexed_value_get_value;
    ["Lkotlin/text/UStringsKt;"]
        static "toString-V7xB4Y4" "(II)Ljava/lang/String;" => |vm,a| unsigned_string(vm, a[0].as_int() as u32 as u64, a[1]);
        static "toString-JSWoG40" "(JI)Ljava/lang/String;" => ustrings_to_string_radix;
    ["Lkotlin/text/StringsKt;"]
        static "replaceFirst" "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Z)Ljava/lang/String;" => stringskt_replace_first_default;
        static "substringBeforeLast" "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;" => |vm, args| Substring::BeforeLast.string(vm, args);
        static "toBooleanStrictOrNull" "(Ljava/lang/String;)Ljava/lang/Boolean;" => |vm,a| {
            match jstr(vm,a[0])?.as_str() {
                "true" => box_value::<bool>(vm, true),
                "false" => box_value::<bool>(vm, false),
                _ => Ok(JValue::Null),
            }
        };
        static "replaceBefore$default" "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;ILjava/lang/Object;)Ljava/lang/String;" => |vm,a| {
            let text = jstr(vm,a[0])?;
            let delim = jstr(vm,a[1])?;
            let Some(i) = text.find(&delim) else { return Ok(if a[4].as_int() & 4 != 0 { a[0] } else { a[3] }) };
            let replacement = jstr(vm,a[2])?;
            Ok(new_str(vm,&format!("{replacement}{}", &text[i..])))
        };
    ["Lkotlin/text/UStringsKt;"]
        static "toUInt" "(Ljava/lang/String;)I" => ustrings_to_uint;
        static "toString-LxnNnR4" "(BI)Ljava/lang/String;" => ustrings_to_string_radix;
    ["Lkotlin/text/StringsKt;"] static "random" "(Ljava/lang/CharSequence;Lkotlin/random/Random;)C" => stringskt_random;
};

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
