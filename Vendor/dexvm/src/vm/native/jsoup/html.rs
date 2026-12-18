//! HTML output and entity decoding.

use super::*;

fn output_html(doc: &JsoupDocRef, node: NodeRef<'_>) -> String {
    if !doc.pretty_print.get() {
        return inner_html(node);
    }
    let children = node.children();
    if children.len() < 2
        || !children.iter().all(|n| {
            n.node_name().is_some_and(|tag| {
                matches!(
                    tag.as_ref(),
                    "div"
                        | "section"
                        | "article"
                        | "p"
                        | "ul"
                        | "ol"
                        | "li"
                        | "table"
                        | "tr"
                        | "head"
                        | "body"
                )
            })
        })
    {
        return inner_html(node);
    }
    let mut html = String::new();
    for child in children {
        if !html.is_empty() {
            html.push('\n');
        }
        html.push_str(child.html().as_ref());
    }
    html
}

pub(super) fn inner_html(node: NodeRef<'_>) -> String {
    // Serializing children in isolation loses the raw-text parent context.
    // Script/style data is already literal; decoding entities also corrupts it.
    if node
        .node_name()
        .is_some_and(|tag| tag.eq_ignore_ascii_case("script") || tag.eq_ignore_ascii_case("style"))
    {
        node.text().to_string()
    } else {
        node.inner_html().to_string()
    }
}

pub(super) fn element_html(vm: &mut Vm, args: &[JValue]) -> R {
    let doc = doc_of(vm, args[0])?;
    let payload0 = payload(vm, args[0]);
    let id = payload0.and_then(element_id_of).ok_or_else(|| npe(vm))?;
    let d = &*doc.document();
    let node = node_ref_of(d, id);
    Ok(vm.alloc_owned_string(output_html(&doc, node)))
}

pub(super) fn element_outer_html(vm: &mut Vm, args: &[JValue]) -> R {
    let doc = doc_of(vm, args[0])?;
    let payload0 = payload(vm, args[0]);
    let id = payload0.and_then(element_id_of).ok_or_else(|| npe(vm))?;
    let d = &*doc.document();
    let node = node_ref_of(d, id);
    Ok(vm.alloc_string(node.html().as_ref()))
}

pub(super) fn unescape_entities(mut text: &str, in_attribute: bool) -> String {
    let mut out = String::with_capacity(text.len());
    while let Some((literal, tail)) = text.split_once('&') {
        out.push_str(literal);
        if let Some((used, first, second)) = entity_reference(tail, in_attribute) {
            out.push(first);
            if let Some(c) = second {
                out.push(c);
            }
            text = &tail[used..];
        } else {
            out.push('&');
            text = tail;
        }
    }
    out.push_str(text);
    out
}

fn entity_reference(tail: &str, in_attribute: bool) -> Option<(usize, char, Option<char>)> {
    let bytes = tail.as_bytes();
    if let Some(number) = tail.strip_prefix('#') {
        let hex = number.starts_with(['x', 'X']);
        let digits = &number[usize::from(hex)..];
        let n = digits
            .bytes()
            .take_while(|c| {
                if hex {
                    c.is_ascii_hexdigit()
                } else {
                    c.is_ascii_digit()
                }
            })
            .count();
        if n == 0 {
            return None;
        }
        let value =
            u32::from_str_radix(&digits[..n], if hex { 16 } else { 10 }).unwrap_or(u32::MAX);
        let c = match value {
            0x80..=0x9f => {
                web_atoms::C1_REPLACEMENTS[(value - 0x80) as usize].unwrap_or(value as u8 as char)
            }
            // VM strings are UTF-8. Preserve a lone surrogate reference as text.
            0xd800..=0xdfff => return None,
            _ => char::from_u32(value).unwrap_or(char::REPLACEMENT_CHARACTER),
        };
        let used = 1 + usize::from(hex) + n + usize::from(digits.as_bytes().get(n) == Some(&b';'));
        return Some((used, c, None));
    }

    // HTML names have at most 31 ASCII characters; legacy names without ';' at most six.
    let head = web_atoms::NAMED_ENTITIES.get(tail.get(..2)?)?;
    let n = 2 + bytes[2..]
        .iter()
        .take(29)
        .take_while(|b| b.is_ascii_alphanumeric())
        .count();
    let entry = |len| {
        web_atoms::NAMED_ENTITIES
            .get(&tail[..len])
            .map(|&points| (len, points))
    };
    let full = if bytes.get(n) == Some(&b';') {
        entry(n + 1)
    } else {
        None
    };
    let (used, (first, second)) = if let Some(full) = full {
        full
    } else if in_attribute {
        if n > 6
            || bytes
                .get(n)
                .is_some_and(|b| matches!(b, b'=' | b'-' | b'_'))
        {
            return None;
        }
        // A shorter match here would be followed by a letter or digit.
        entry(n)?
    } else {
        let mut matched = (head.0 != 0).then_some((2, *head));
        for len in 3..=n.min(6) {
            // The table includes every prefix; no entry means no longer name can match.
            let Some(candidate) = entry(len) else {
                break;
            };
            let (_, (first, _)) = candidate;
            if first != 0 {
                matched = Some(candidate);
            }
        }
        matched?
    };
    if first == 0 {
        return None;
    }
    Some((
        used,
        char::from_u32(first)?,
        char::from_u32(second).filter(|&c| c != '\0'),
    ))
}

pub(super) fn elements_html(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, ids) = elements_payload(vm, args[0])?;
    let d = &*doc.document();
    let mut html = String::new();
    for (index, id) in ids.iter().enumerate() {
        let part = output_html(&doc, node_ref_of(d, *id));
        let size = html
            .len()
            .saturating_add(part.len())
            .saturating_add(usize::from(index > 0));
        vm.execution.check_allocation(size).map_err(nat_fatal)?;
        if index > 0 {
            html.push('\n');
        }
        html.push_str(&part);
    }
    Ok(vm.alloc_owned_string(html))
}
