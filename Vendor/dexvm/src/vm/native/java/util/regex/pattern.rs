//! java.util.regex.Pattern host shims.

use crate::vm::native::*;

/// Java's Unicode block syntax is not understood by the host regex engine.
/// Preserve this block's exact range, rather than removing all Unicode marks.
pub(crate) fn compile_java_pattern(source: &str) -> Result<Regex, fancy_regex::Error> {
    let translated = source
        .replace(r"\p{InCombiningDiacriticalMarks}", r"[\x{0300}-\x{036F}]")
        .replace(r"\P{InCombiningDiacriticalMarks}", r"[^\x{0300}-\x{036F}]");
    fancy_regex::RegexBuilder::new(&translated)
        // A zero-width match moves the next find cursor, not the \G anchor.
        .allow_input_assertion_overrides(translated.contains(r"\G"))
        .delegate_dfa_size_limit(128 * 1024)
        .build()
}

/// Share live compiled expressions within this VM. The cache never keeps a regex alive.
pub(crate) fn cached_java_pattern(
    vm: &mut Vm,
    source: &str,
) -> Result<std::rc::Rc<Regex>, fancy_regex::Error> {
    if let Some(pattern) = vm
        .compiled_patterns
        .get(source)
        .and_then(std::rc::Weak::upgrade)
    {
        return Ok(pattern);
    }
    let pattern = std::rc::Rc::new(compile_java_pattern(source)?);
    if vm.compiled_patterns.len() >= 256 {
        vm.compiled_patterns
            .retain(|_, pattern| pattern.strong_count() > 0);
    }
    if vm.compiled_patterns.len() < 256 {
        vm.compiled_patterns
            .insert(source.to_owned(), std::rc::Rc::downgrade(&pattern));
    }
    Ok(pattern)
}

// java.util.regex.Pattern / Matcher
// ---------------------------------------------------------------------------

pub(crate) fn pattern_init(vm: &mut Vm, args: &[JValue]) -> R {
    let src = jstr(vm, args[1])?;
    let re = cached_java_pattern(vm, &src)
        .map_err(|e| iae(vm, format!("PatternSyntaxException: {e}")))?;
    require_payload!(mut vm, args[0] => n);
    match n {
        Native::Pattern {
            re: dst,
            source: dst_src,
        } => {
            *dst = re;
            *dst_src = src;
        }
        _ => return Err(npe(vm)),
    }
    Ok(JValue::Null)
}

pub(crate) fn pattern_matcher(vm: &mut Vm, args: &[JValue]) -> R {
    let (re, _src) = match payload(vm, args[0]) {
        Some(Native::Pattern { re, source }) => (re.clone(), source.clone()),
        _ => return Err(npe(vm)),
    };
    let text = charseq_of(vm, args[1])?;
    alloc(
        vm,
        "Ljava/util/regex/Matcher;",
        Native::Matcher(MatcherState {
            pattern: re,
            text: text.into(),
            pos: 0,
            last: None,
            groups: Vec::new(),
        }),
    )
}

pub(crate) fn pattern_matches_static(vm: &mut Vm, args: &[JValue]) -> R {
    let re_str = jstr(vm, args[0])?;
    let input = charseq_of(vm, args[1])?;
    let re = cached_java_pattern(vm, &re_str)
        .map_err(|e| iae(vm, format!("PatternSyntaxException: {e}")))?;
    let full = re
        .find(&input)
        .ok()
        .flatten()
        .is_some_and(|m| m.start() == 0 && m.end() == input.len());
    Ok(JValue::Int(i32::from(full)))
}

pub(crate) fn pattern_compile(vm: &mut Vm, args: &[JValue]) -> R {
    let src = jstr(vm, args[0])?;
    let re = cached_java_pattern(vm, &src)
        .map_err(|e| iae(vm, format!("PatternSyntaxException: {e}")))?;
    alloc(
        vm,
        "Ljava/util/regex/Pattern;",
        Native::Pattern { re, source: src },
    )
}

pub(crate) fn pattern_source(vm: &mut Vm, args: &[JValue]) -> R {
    let src = require_payload!(vm, args[0] => Native::Pattern { source, .. } => source.clone());
    Ok(new_str(vm, &src))
}

pub(crate) fn pattern_flags(_vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(JValue::Int(0))
}

pub(crate) fn pattern_split_seq(vm: &mut Vm, args: &[JValue]) -> R {
    let (re, _src) = match payload(vm, args[0]) {
        Some(Native::Pattern { re, source }) => (re.clone(), source.clone()),
        _ => return Err(npe(vm)),
    };
    let text = charseq_of(vm, args[1])?;
    str_array(vm, split_java(&re, &text, 0))
}

pub(crate) fn pattern_split_seq_limit(vm: &mut Vm, args: &[JValue]) -> R {
    let (re, _src) = match payload(vm, args[0]) {
        Some(Native::Pattern { re, source }) => (re.clone(), source.clone()),
        _ => return Err(npe(vm)),
    };
    let text = charseq_of(vm, args[1])?;
    let limit = int_of(vm, args[2]);
    str_array(vm, split_java(&re, &text, limit))
}

pub(crate) fn pattern_quote(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    Ok(new_str(vm, &fancy_regex::escape(&s)))
}

/// Native methods for Ljava/util/regex/Pattern;
pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/util/regex/Pattern;"]
        instance "<init>" ["(Ljava/lang/String;)V", "(Ljava/lang/String;I)V"] => pattern_init;
        instance "matcher" "(Ljava/lang/CharSequence;)Ljava/util/regex/Matcher;" => pattern_matcher;
        static "matches" "(Ljava/lang/String;Ljava/lang/CharSequence;)Z" => pattern_matches_static;
        static "compile" "(Ljava/lang/String;)Ljava/util/regex/Pattern;" => pattern_compile;
        static "compile" "(Ljava/lang/String;I)Ljava/util/regex/Pattern;" => pattern_compile;
        instance "pattern" "()Ljava/lang/String;" => pattern_source;
        instance "toString" "()Ljava/lang/String;" => pattern_source;
        instance "flags" "()I" => pattern_flags;
        instance "split" "(Ljava/lang/CharSequence;)[Ljava/lang/String;" => pattern_split_seq;
        instance "split" "(Ljava/lang/CharSequence;I)[Ljava/lang/String;" => pattern_split_seq_limit;
        static "quote" "(Ljava/lang/String;)Ljava/lang/String;" => pattern_quote;
};
