//! java.util.regex.Matcher host shims.

use crate::vm::native::*;

/// fancy_regex has no `find_at`; emulate it with find_iter.
fn find_at(re: &fancy_regex::Regex, text: &str, pos: usize) -> Option<(usize, usize)> {
    for m in re.find_iter(text).flatten() {
        if m.start() >= pos {
            return Some((m.start(), m.end()));
        }
    }
    None
}

/// fancy_regex has no `captures_at`; emulate it with captures_iter. Returns
/// every group as `(start, end)`, avoiding the version-specific
/// `Captures<'t, S>` type from the fancy-regex crate.
fn captures_at(
    re: &fancy_regex::Regex,
    text: &str,
    pos: usize,
) -> Option<Vec<Option<(usize, usize)>>> {
    for c in re.captures_iter(text).flatten() {
        if c.get(0).map(|m| m.start()) == Some(pos) {
            return Some(
                (0..c.len())
                    .map(|i| c.get(i).map(|m| (m.start(), m.end())))
                    .collect(),
            );
        }
    }
    None
}

pub(crate) fn matcher_matches(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => n);
    match n {
        Native::Matcher(ms) => {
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
            if let Some(p) = from {
                ms.pos = p;
            }
            let hit = find_at(&ms.pattern, &ms.text, ms.pos);
            match hit {
                Some((s, e)) => {
                    ms.last = Some((s, e));
                    ms.pos = if e == s { e.saturating_add(1) } else { e };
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

pub(crate) fn matcher_looking_at(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => n);
    match n {
        Native::Matcher(ms) => {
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
    let idx = int_of(vm, args[1]);
    let mut out: Option<String> = None;
    let mut no_match = false;
    match payload(vm, args[0]) {
        Some(Native::Matcher(ms)) => match ms.last {
            Some((s, _)) => match captures_at(&ms.pattern, &ms.text, s) {
                Some(c) => match c.get(idx as usize).and_then(|m| *m) {
                    Some((gs, ge)) => out = Some(ms.text[gs..ge].to_string()),
                    None => no_match = true,
                },
                None => no_match = true,
            },
            None => no_match = true,
        },
        _ => return Err(npe(vm)),
    }
    match out {
        Some(s) => Ok(new_str(vm, &s)),
        None => Err(iae(
            vm,
            if no_match {
                "No match found"
            } else {
                "No group"
            },
        )),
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
        Some(Native::Matcher(ms)) => match ms.last {
            Some((s, e)) if idx <= 0 => Some((s, e)),
            Some((s, _)) => match captures_at(&ms.pattern, &ms.text, s) {
                Some(c) => c.get(idx as usize).and_then(|m| *m),
                None => None,
            },
            None => None,
        },
        _ => None,
    }
}

fn quote_replacement(vm: &mut Vm, args: &[JValue]) -> R {
    let input = jstr(vm, args[0])?;
    if !input.contains(['$', '\\']) { return Ok(args[0]); }
    let mut quoted = String::new();
    for ch in input.chars() {
        if matches!(ch, '$' | '\\') { quoted.push('\\'); }
        quoted.push(ch);
    }
    Ok(vm.alloc_owned_string(quoted))
}

/// Java consumes only valid capture digits after '$'. In particular, a
/// following letter is literal text, not part of a named capture.
pub(crate) fn java_replacement(vm: &mut Vm, value: JValue, groups: usize) -> Result<String, NatErr> {
    let input = jstr(vm, value)?;
    if !input.contains(['\\', '$']) { return Ok(input); }
    let mut chars = input.chars().peekable();
    let mut result = String::new();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => {
                let literal = chars.next().ok_or_else(|| iae(vm, "trailing replacement escape"))?;
                if literal == '$' { result.push('$'); }
                result.push(literal);
            }
            '$' if chars.peek().is_some_and(char::is_ascii_digit) => {
                let mut index = 0usize;
                let mut consumed = false;
                while let Some(digit) = chars.peek().and_then(|c| c.to_digit(10)) {
                    let next = index.saturating_mul(10).saturating_add(digit as usize);
                    if next >= groups { break; }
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
    Ok(args[0])
}

pub(crate) fn matcher_reset_seq(vm: &mut Vm, args: &[JValue]) -> R {
    let text = charseq_of(vm, args[1])?;
    require_payload!(mut vm, args[0] => Native::Matcher(ms));
    ms.text = text.into();
    ms.pos = 0;
    ms.last = None;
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
