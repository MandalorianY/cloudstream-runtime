//! Java UTF-16 and regular-expression string helpers.

use super::*;

// utf16-based string helpers (Java indexes strings by code units)
pub(crate) fn u16(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}
pub(crate) fn u16str(v: &[u16]) -> String {
    String::from_utf16_lossy(v)
}
pub(crate) fn u16len(s: &str) -> usize {
    if s.is_ascii() {
        s.len()
    } else {
        s.encode_utf16().count()
    }
}
// Java exposes the magnitude of the first difference, not just its sign.
pub(crate) fn utf16_cmp(a: &str, b: &str) -> i32 {
    let mut left = a.encode_utf16();
    let mut right = b.encode_utf16();
    loop {
        match (left.next(), right.next()) {
            (None, None) => return 0,
            (None, Some(_)) => return -1 - right.count() as i32,
            (Some(_), None) => return 1 + left.count() as i32,
            (Some(x), Some(y)) if x != y => return i32::from(x) - i32::from(y),
            _ => continue,
        }
    }
}
pub(crate) fn u16_index_of(hay: &str, needle: &str, from: usize) -> Option<usize> {
    let h = u16(hay);
    let n = u16(needle);
    if n.is_empty() {
        return Some(from.min(h.len()));
    }
    let mut i = from;
    while i + n.len() <= h.len() {
        if h[i..i + n.len()] == n[..] {
            return Some(i);
        }
        i += 1;
    }
    None
}
pub(crate) fn u16_last_index_of(hay: &str, needle: &str, from: i64) -> Option<usize> {
    let h = u16(hay);
    let n = u16(needle);
    if from < 0 {
        return None;
    }
    if n.is_empty() {
        return Some((from as usize).min(h.len()));
    }
    let mut i = (from as usize).min(h.len().saturating_sub(n.len()));
    loop {
        if h[i..i + n.len()] == n[..] {
            return Some(i);
        }
        if i == 0 {
            break;
        }
        i -= 1;
    }
    None
}
pub(crate) fn char_at(s: &str, i: usize) -> Option<u16> {
    let bytes = s.as_bytes();
    let byte = *bytes.get(i)?;
    if bytes[..=i].is_ascii() {
        Some(u16::from(byte))
    } else {
        s.encode_utf16().nth(i)
    }
}

/// java.util.regex.Pattern.split semantics for the given limit.
pub(crate) fn split_java(re: &Regex, text: &str, limit: i32) -> Vec<String> {
    let matches: Vec<(usize, usize)> = re
        .find_iter(text)
        .flatten()
        .map(|m| (m.start(), m.end()))
        .collect();
    let mut parts = Vec::new();
    let mut pos = 0usize;
    let mut count = 0usize;
    let max = if limit <= 0 {
        usize::MAX
    } else {
        limit as usize
    };
    for (s, e) in &matches {
        if *s < pos {
            continue;
        }
        if count + 1 >= max {
            break;
        }
        parts.push(text[pos..*s].to_string());
        pos = *e;
        count += 1;
    }
    parts.push(text[pos..].to_string());
    if limit == 0 {
        while parts.last().is_some_and(|p| p.is_empty()) {
            parts.pop();
        }
    }
    parts
}
