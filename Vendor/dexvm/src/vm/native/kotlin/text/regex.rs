//! Kotlin Regex shims and match-result access.

use super::*;

pub(super) fn regex_init(vm: &mut Vm, args: &[JValue]) -> R {
    let src = jstr(vm, args[1])?;
    let re = crate::vm::native::java::cached_java_pattern(vm, &src)
        .map_err(|e| iae(vm, format!("bad regex {src}: {e}")))?;
    require_payload!(mut vm, args[0] => Native::Pattern { re: dst, source });
    *dst = re;
    *source = src;
    Ok(JValue::Null)
}

pub(super) fn regex_init_option(vm: &mut Vm, args: &[JValue]) -> R {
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

pub(super) fn regex_replace(vm: &mut Vm, args: &[JValue]) -> R {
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

pub(super) fn regex_replace_function(vm: &mut Vm, args: &[JValue]) -> R {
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

pub(super) fn regex_matches(vm: &mut Vm, args: &[JValue]) -> R {
    let re = require_payload!(vm, args[0] => Native::Pattern { re, .. } => re.clone());
    let text = charseq_of(vm, args[1])?;
    let full = re
        .find(&text)
        .ok()
        .flatten()
        .is_some_and(|m| m.start() == 0 && m.end() == text.len());
    Ok(JValue::Int(i32::from(full)))
}

pub(super) fn regex_match_entire(vm: &mut Vm, args: &[JValue]) -> R {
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

pub(super) fn regex_contains_match_in(vm: &mut Vm, args: &[JValue]) -> R {
    let re = require_payload!(vm, args[0] => Native::Pattern { re, .. } => re.clone());
    let text = charseq_of(vm, args[1])?;
    Ok(JValue::Int(i32::from(re.is_match(&text).unwrap_or(false))))
}

pub(super) fn regex_find_default(vm: &mut Vm, args: &[JValue]) -> R {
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

pub(super) fn regex_find_all_default(vm: &mut Vm, args: &[JValue]) -> R {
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

pub(super) fn regex_find_all(vm: &mut Vm, args: &[JValue]) -> R {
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

pub(super) fn regex_split(vm: &mut Vm, args: &[JValue]) -> R {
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

pub(super) fn regex_split_default(vm: &mut Vm, args: &[JValue]) -> R {
    let limit = if args[3].as_int() & 2 == 0 {
        args[2]
    } else {
        JValue::Int(0)
    };
    regex_split(vm, &[args[0], args[1], limit])
}

pub(super) fn regex_to_string(vm: &mut Vm, args: &[JValue]) -> R {
    let source = require_payload!(vm, args[0] => Native::Pattern { source, .. } => source.clone());
    Ok(new_str(vm, &source))
}

// kotlin.collections.CollectionsKt (statics)
// ---------------------------------------------------------------------------

// `CollectionsKt.build(list)` — the builder is already the final list.

/// `MatchResult.getValue` — the whole matched text of the last match on a
/// regex-backed value.
pub(super) fn match_result_get_value(vm: &mut Vm, args: &[JValue]) -> R {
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

pub(super) fn match_result_destructured_to_list(vm: &mut Vm, args: &[JValue]) -> R {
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

pub(super) fn match_result_get_destructured(vm: &mut Vm, args: &[JValue]) -> R {
    let state = require_payload!(vm, args[0] => Native::Matcher(ms) => ms.clone());
    alloc(
        vm,
        "Lkotlin/text/MatchResult$Destructured;",
        Native::Matcher(state),
    )
}

pub(super) fn match_result_get_range(vm: &mut Vm, args: &[JValue]) -> R {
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
pub(super) fn match_result_get_group_values(vm: &mut Vm, args: &[JValue]) -> R {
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

pub(super) fn match_result_get_groups(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Matcher(state));
    alloc(
        vm,
        "Lkotlin/text/MatcherMatchResult$groups$1;",
        Native::Matcher(state.clone()),
    )
}

pub(super) fn match_groups_size(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Matcher(state));
    Ok(JValue::Int(state.groups.len().max(1) as i32))
}

pub(super) fn match_groups_get(vm: &mut Vm, args: &[JValue]) -> R {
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

pub(super) fn match_groups_iterator(vm: &mut Vm, args: &[JValue]) -> R {
    let size = match_groups_size(vm, args)?.as_int();
    let groups = (0..size)
        .map(|index| match_groups_get(vm, &[args[0], JValue::Int(index)]))
        .collect::<Result<Vec<_>, _>>()?;
    let list = list_alloc(vm, groups)?;
    vm.invoke_virtual_args(list, "iterator", "()Ljava/util/Iterator;", vec![])
        .map_err(nat_fatal)
}

pub(super) fn match_group_get_value(vm: &mut Vm, args: &[JValue]) -> R {
    let value = match payload(vm, args[0]) {
        Some(Native::Str(value)) => value.clone(),
        Some(Native::Matcher(_)) => return match_result_get_value(vm, args),
        _ => String::new(),
    };
    Ok(new_str(vm, &value))
}

// ---------------------------------------------------------------------------

// kotlin.comparisons.ComparisonsKt
// ---------------------------------------------------------------------------

pub(super) fn regex_replace_first(vm: &mut Vm, args: &[JValue]) -> R {
    let re = require_payload!(vm, args[0] => Native::Pattern { re, .. } => re.clone());
    let text = charseq_of(vm, args[1])?;
    let repl = crate::vm::native::java::java_replacement(vm, args[2], re.captures_len())?;
    Ok(new_str(vm, &re.replace(&text, repl.as_str())))
}

pub(super) fn regex_replace_case_insensitive(s: &str, from: &str, to: &str) -> String {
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

pub(crate) fn lazy_regex_companion(vm: &mut Vm) -> JValue {
    opaque_object(vm, "Lkotlin/text/Regex$Companion;").unwrap_or(JValue::Null)
}

/// `Regex.find(CharSequence, int)` — instance variant of `find$default`.
pub(super) fn regex_find(vm: &mut Vm, args: &[JValue]) -> R {
    regex_find_default(vm, &[args[0], args[1], args[2], JValue::Int(0)])
}

/// `Regex$Companion.escape(String)` — regex-literal escaping.
pub(super) fn regex_companion_escape(vm: &mut Vm, args: &[JValue]) -> R {
    let pattern = jstr(vm, args[1])?;
    Ok(new_str(vm, &fancy_regex::escape(&pattern)))
}

/// `MatchResult$Destructured.getMatch()` — re-materializes the wrapped
/// MatchResult from the shared matcher state.
pub(super) fn match_result_destructured_get_match(vm: &mut Vm, args: &[JValue]) -> R {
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
