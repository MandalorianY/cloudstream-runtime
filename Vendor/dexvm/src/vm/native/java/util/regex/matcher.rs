//! java.util.regex.Matcher host shims.

use crate::vm::native::*;

/// Retain the existing full-match and lookingAt selection semantics.
fn find_at(re: &fancy_regex::Regex, text: &str, pos: usize) -> Option<(usize, usize)> {
    re.find_iter(text)
        .flatten()
        .find(|m| m.start() >= pos)
        .map(|m| (m.start(), m.end()))
}

/// Keep the entire haystack for anchors and lookbehind. After an empty match
/// the cursor may be inside the next UTF-8 scalar, or past the end.
fn find_from(ms: &mut MatcherState, pos: usize, continued: bool) -> Option<(usize, usize)> {
    ms.groups.clear();
    let text = ms.text.as_str();
    let pos = (pos..=text.len()).find(|&p| text.is_char_boundary(p))?;
    let input = fancy_regex::RegexInput::new(text)
        .from_pos(pos)
        .continue_from_previous_match_end(continued);
    if ms.pattern.captures_len() == 1 {
        return ms
            .pattern
            .find_input(input)
            .ok()?
            .map(|m| (m.start(), m.end()));
    }
    // A second search from the match start could select a different branch
    // of a pattern containing \G. Keep the groups from the actual search.
    let caps = ms.pattern.captures_input(input).ok()??;
    ms.groups
        .extend((0..caps.len()).map(|i| caps.get(i).map(|m| (m.start(), m.end()))));
    ms.groups[0]
}

fn group_at(ms: &MatcherState, index: usize) -> Option<(usize, usize)> {
    let last = ms.last?;
    if index == 0 {
        return Some(last);
    }
    if !ms.groups.is_empty() {
        return ms.groups.get(index).copied().flatten();
    }
    // matches() and lookingAt() still use the original match iterator.
    ms.pattern
        .captures_iter(ms.text.as_str())
        .flatten()
        .find(|c| c.get(0).is_some_and(|m| m.start() == last.0))?
        .get(index)
        .map(|m| (m.start(), m.end()))
}

pub(crate) fn matcher_matches(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => n);
    match n {
        Native::Matcher(ms) => {
            ms.groups.clear();
            let hit =
                find_at(&ms.pattern, &ms.text, 0).filter(|(s, e)| *s == 0 && *e == ms.text.len());
            match hit {
                Some((s, e)) => {
                    ms.last = Some((s, e));
                    ms.pos = e;
                    Ok(JValue::Int(1))
                }
                None => {
                    ms.last = None;
                    Ok(JValue::Int(0))
                }
            }
        }
        _ => Err(npe(vm)),
    }
}

pub(crate) fn matcher_find(vm: &mut Vm, args: &[JValue]) -> R {
    matcher_find_at(vm, args, None)
}

pub(crate) fn matcher_find_at(vm: &mut Vm, args: &[JValue], from: Option<usize>) -> R {
    require_payload!(mut vm, args[0] => n);
    match n {
        Native::Matcher(ms) => {
            let pos = from.unwrap_or(ms.pos);
            // \G starts at an explicit find(int) cursor, but must not move
            // along with the cursor after a zero-width match.
            let continued =
                from.is_some() || pos == 0 || ms.last.is_some_and(|(_, end)| end == pos);
            ms.pos = pos;
            let hit = find_from(ms, pos, continued);
            match hit {
                Some((s, e)) => {
                    ms.last = Some((s, e));
                    ms.pos = if e == s { e.saturating_add(1) } else { e };
                    Ok(JValue::Int(1))
                }
                None => {
                    ms.last = None;
                    ms.pos = ms.text.len().saturating_add(1);
                    Ok(JValue::Int(0))
                }
            }
        }
        _ => Err(npe(vm)),
    }
}

pub(crate) fn matcher_looking_at(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => n);
    match n {
        Native::Matcher(ms) => {
            ms.groups.clear();
            let pos = ms.pos;
            let hit = find_at(&ms.pattern, &ms.text, pos).filter(|(s, _)| *s == pos);
            match hit {
                Some((s, e)) => {
                    ms.last = Some((s, e));
                    Ok(JValue::Int(1))
                }
                None => {
                    ms.last = None;
                    Ok(JValue::Int(0))
                }
            }
        }
        _ => Err(npe(vm)),
    }
}

pub(crate) fn matcher_group(vm: &mut Vm, args: &[JValue]) -> R {
    let sub = require_payload!(vm, args[0] => Native::Matcher(ms) =>
        ms.last.map(|(s, e)| ms.text[s..e].to_string()));
    match sub {
        Some(s) => Ok(new_str(vm, &s)),
        None => Err(iae(vm, "No match found")),
    }
}

pub(crate) fn matcher_group_n(vm: &mut Vm, args: &[JValue]) -> R {
    let index = int_of(vm, args[1]) as usize;
    let group = require_payload!(vm, args[0] => Native::Matcher(ms) =>
        group_at(ms, index).map(|(s, e)| ms.text[s..e].to_string()));
    match group {
        Some(text) => Ok(new_str(vm, &text)),
        None => Err(iae(vm, "No match found")),
    }
}

pub(crate) fn matcher_group_count(vm: &mut Vm, args: &[JValue]) -> R {
    let c = require_payload!(vm, args[0] => Native::Matcher(ms) =>
        ms.pattern.captures_len().saturating_sub(1) as i32);
    Ok(JValue::Int(c))
}

pub(crate) fn matcher_start(vm: &mut Vm, args: &[JValue]) -> R {
    let b = matcher_bound_pair(vm, args[0], 0);
    match b {
        Some((s, _)) => Ok(JValue::Int(s as i32)),
        None => Err(iae(vm, "No match found")),
    }
}

pub(crate) fn matcher_end(vm: &mut Vm, args: &[JValue]) -> R {
    let b = matcher_bound_pair(vm, args[0], 0);
    match b {
        Some((_, e)) => Ok(JValue::Int(e as i32)),
        None => Err(iae(vm, "No match found")),
    }
}

pub(crate) fn matcher_start_n(vm: &mut Vm, args: &[JValue]) -> R {
    let b = matcher_bound_pair(vm, args[0], int_of(vm, args[1]));
    match b {
        Some((s, _)) => Ok(JValue::Int(s as i32)),
        None => Err(iae(vm, "No match found")),
    }
}

pub(crate) fn matcher_end_n(vm: &mut Vm, args: &[JValue]) -> R {
    let b = matcher_bound_pair(vm, args[0], int_of(vm, args[1]));
    match b {
        Some((_, e)) => Ok(JValue::Int(e as i32)),
        None => Err(iae(vm, "No match found")),
    }
}

pub(crate) fn matcher_bound_pair(vm: &mut Vm, v: JValue, idx: i32) -> Option<(usize, usize)> {
    match payload(vm, v) {
        Some(Native::Matcher(ms)) => group_at(ms, idx.max(0) as usize),
        _ => None,
    }
}

fn quote_replacement(vm: &mut Vm, args: &[JValue]) -> R {
    let input = jstr(vm, args[0])?;
    if !input.contains(['$', '\\']) {
        return Ok(args[0]);
    }
    let mut quoted = String::new();
    for ch in input.chars() {
        if matches!(ch, '$' | '\\') {
            quoted.push('\\');
        }
        quoted.push(ch);
    }
    Ok(vm.alloc_owned_string(quoted))
}

/// Java consumes only valid capture digits after '$'. In particular, a
/// following letter is literal text, not part of a named capture.
pub(crate) fn java_replacement(
    vm: &mut Vm,
    value: JValue,
    groups: usize,
) -> Result<String, NatErr> {
    let input = jstr(vm, value)?;
    if !input.contains(['\\', '$']) {
        return Ok(input);
    }
    let mut chars = input.chars().peekable();
    let mut result = String::new();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => {
                let literal = chars
                    .next()
                    .ok_or_else(|| iae(vm, "trailing replacement escape"))?;
                if literal == '$' {
                    result.push('$');
                }
                result.push(literal);
            }
            '$' if chars.peek().is_some_and(char::is_ascii_digit) => {
                let mut index = 0usize;
                let mut consumed = false;
                while let Some(digit) = chars.peek().and_then(|c| c.to_digit(10)) {
                    let next = index.saturating_mul(10).saturating_add(digit as usize);
                    if next >= groups {
                        break;
                    }
                    index = next;
                    consumed = true;
                    chars.next();
                }
                if !consumed {
                    return Err(iae(vm, "invalid capture group"));
                }
                result.push_str(&format!("${{{index}}}"));
            }
            _ => result.push(ch),
        }
    }
    Ok(result)
}

pub(crate) fn matcher_replace_all(vm: &mut Vm, args: &[JValue]) -> R {
    let groups = require_payload!(vm, args[0] => Native::Matcher(ms) => ms.pattern.captures_len());
    let repl = java_replacement(vm, args[1], groups)?;
    let out = match payload(vm, args[0]) {
        Some(Native::Matcher(ms)) => Some(ms.pattern.replace_all(&ms.text, &repl).into_owned()),
        _ => None,
    };
    match out {
        Some(s) => Ok(new_str(vm, &s)),
        None => Err(npe(vm)),
    }
}

pub(crate) fn matcher_replace_first(vm: &mut Vm, args: &[JValue]) -> R {
    let groups = require_payload!(vm, args[0] => Native::Matcher(ms) => ms.pattern.captures_len());
    let repl = java_replacement(vm, args[1], groups)?;
    let out = match payload(vm, args[0]) {
        Some(Native::Matcher(ms)) => Some(ms.pattern.replace(&ms.text, &repl).into_owned()),
        _ => None,
    };
    match out {
        Some(s) => Ok(new_str(vm, &s)),
        None => Err(npe(vm)),
    }
}

pub(crate) fn matcher_reset(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::Matcher(ms));
    ms.pos = 0;
    ms.last = None;
    ms.groups.clear();
    Ok(args[0])
}

pub(crate) fn matcher_reset_seq(vm: &mut Vm, args: &[JValue]) -> R {
    let text = charseq_of(vm, args[1])?;
    require_payload!(mut vm, args[0] => Native::Matcher(ms));
    ms.text = text.into();
    ms.pos = 0;
    ms.last = None;
    ms.groups.clear();
    Ok(args[0])
}

pub(crate) fn matcher_pattern(vm: &mut Vm, args: &[JValue]) -> R {
    let (re, src) = match payload(vm, args[0]) {
        Some(Native::Matcher(ms)) => (ms.pattern.clone(), ms.pattern.to_string()),
        _ => return Err(npe(vm)),
    };
    alloc(
        vm,
        "Ljava/util/regex/Pattern;",
        Native::Pattern { re, source: src },
    )
}

// ---------------------------------------------------------------------------

/// Native methods for Ljava/util/regex/Matcher;
pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/util/regex/Matcher;"]
        static "quoteReplacement" "(Ljava/lang/String;)Ljava/lang/String;" => quote_replacement;
        instance "matches" "()Z" => matcher_matches;
        instance "find" "()Z" => matcher_find;
        instance "find" "(I)Z" => |vm, args| matcher_find_at(vm, args, Some(int_of(vm, args[1]) as usize));
        instance "lookingAt" "()Z" => matcher_looking_at;
        instance "group" "()Ljava/lang/String;" => matcher_group;
        instance "group" "(I)Ljava/lang/String;" => matcher_group_n;
        instance "groupCount" "()I" => matcher_group_count;
        instance "start" "()I" => matcher_start;
        instance "start" "(I)I" => matcher_start_n;
        instance "end" "()I" => matcher_end;
        instance "end" "(I)I" => matcher_end_n;
        instance "replaceAll" "(Ljava/lang/String;)Ljava/lang/String;" => matcher_replace_all;
        instance "replaceFirst" "(Ljava/lang/String;)Ljava/lang/String;" => matcher_replace_first;
        instance "reset" "()Ljava/util/regex/Matcher;" => matcher_reset;
        instance "reset" "(Ljava/lang/CharSequence;)Ljava/util/regex/Matcher;" => matcher_reset_seq;
        instance "region" "(II)Ljava/util/regex/Matcher;" => return_first;
        instance "pattern" "()Ljava/util/regex/Pattern;" => matcher_pattern;
        instance "toString" "()Ljava/lang/String;" => |vm, _| Ok(new_str(vm, "java.util.regex.Matcher[...]"));
};
