//! Selector normalization, compilation and DOM matching.

use super::*;

pub(super) fn select_selector(selector: &str) -> Option<Matcher> {
    let normalized;
    let selector = if selector.contains(":contains(") {
        normalized = normalize_contains(selector);
        normalized.as_str()
    } else {
        selector
    };
    if selector.contains('[') {
        Matcher::new(&normalize_attr_values(selector)).ok()
    } else {
        Matcher::new(selector).ok()
    }
}

/// Quote unquoted attribute values inside `[...]` so dom_query accepts the
/// lenient jsoup syntax (e.g. `a[href*=/truyen/]` -> `a[href*="/truyen/"]`).
pub(super) fn normalize_attr_values(selector: &str) -> String {
    let mut out = String::with_capacity(selector.len());
    let char_indices: Vec<(usize, char)> = selector.char_indices().collect();
    let mut i = 0;
    while i < char_indices.len() {
        if char_indices[i].1 == '[' {
            let start = i;
            i += 1;
            while i < char_indices.len() && char_indices[i].1 != ']' {
                i += 1;
            }
            let end = i;
            let start_byte = char_indices[start].0;
            let end_byte = if end < char_indices.len() {
                char_indices[end].0
            } else {
                selector.len()
            };
            let frag = &selector[start_byte + 1..end_byte];
            if let Some(eq) = frag.find('=') {
                let value = &frag[eq + 1..];
                let unquoted =
                    !value.trim_start().starts_with('"') && !value.trim_start().starts_with('\'');
                if unquoted {
                    out.push('[');
                    out.push_str(&frag[..eq + 1]);
                    out.push('"');
                    out.push_str(value);
                    out.push('"');
                    out.push(']');
                    i += 1;
                    continue;
                }
            }
            out.push_str(&selector[start_byte..=end_byte.min(selector.len() - 1)]);
            i += 1;
            continue;
        }
        out.push(char_indices[i].1);
        i += 1;
    }
    out
}

/// jsoup `:contains(...)` is not W3C; quote the argument inside `:contains`.
pub(super) fn normalize_contains(selector: &str) -> String {
    let mut out = String::with_capacity(selector.len());
    let chars: Vec<char> = selector.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i..].starts_with(&[':', 'c', 'o', 'n', 't', 'a', 'i', 'n', 's', '(']) {
            out.push_str(":contains(");
            i += 10;
            let mut inner = String::new();
            let mut depth = 1;
            while i < chars.len() && depth > 0 {
                let c = chars[i];
                if c == '(' {
                    depth += 1;
                } else if c == ')' {
                    depth -= 1;
                    if depth == 0 {
                        i += 1;
                        break;
                    }
                }
                inner.push(c);
                i += 1;
            }
            let inner_trim = inner.trim();
            if inner_trim.starts_with('"') && inner_trim.ends_with('"') {
                out.push_str(inner_trim);
            } else {
                out.push('"');
                out.push_str(inner_trim);
                out.push('"');
            }
            out.push(')');
            continue;
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

pub(super) fn node_ref_of<'a>(doc: &'a Document, id: NodeId) -> NodeRef<'a> {
    NodeRef::new(id, &doc.tree)
}

// A terminal Jsoup data predicate applies to raw script/style contents,
// not ordinary visible text. Keep the CSS prefix scoped to the caller's root.
fn data_selector(selector: &str) -> Option<(&str, String)> {
    let (base, argument) = selector
        .trim()
        .strip_suffix(')')?
        .rsplit_once(":containsData(")?;
    let argument = argument.trim();
    if argument.is_empty() || base.contains(',') || base.ends_with(char::is_whitespace) {
        return None;
    }
    Some((
        if base.is_empty() { "*" } else { base },
        argument.to_lowercase(),
    ))
}

fn retain_data_matches(root: NodeRef, needle: &str, ids: &mut Vec<NodeId>) {
    // Visit each raw script/style only once, including for broad selectors.
    let mut matched = std::collections::HashSet::new();
    for child in std::iter::once(root).chain(root.descendants_it()) {
        if !child.node_name().is_some_and(|tag| {
            tag.eq_ignore_ascii_case("script") || tag.eq_ignore_ascii_case("style")
        }) || !child.text().to_lowercase().contains(needle)
        {
            continue;
        }
        for node in std::iter::once(child).chain(child.ancestors_it(None)) {
            if !matched.insert(node.id) || node.id == root.id {
                break;
            }
        }
    }
    ids.retain(|id| matched.contains(id));
}

/// jsoup element().select: includes the node itself when it matches
/// (mirroring rakuyomi's compatibility layer).
pub(super) fn select_matches(_doc: &Document, root: NodeRef, selector: &str) -> Vec<NodeId> {
    let Some((matcher, needle)) = compile_selector(selector) else {
        return Vec::new();
    };
    matching_nodes(root, &matcher, needle.as_deref())
}

pub(super) fn compile_selector(selector: &str) -> Option<(Matcher, Option<String>)> {
    let data = data_selector(selector);
    let base = data.as_ref().map_or(selector, |(base, _)| *base);
    Some((select_selector(base)?, data.map(|(_, needle)| needle)))
}

pub(super) fn matching_nodes(
    root: NodeRef,
    matcher: &Matcher,
    needle: Option<&str>,
) -> Vec<NodeId> {
    let mut out = Vec::new();
    if matcher.match_element(&root) {
        out.push(root.id);
    }
    out.extend(
        Selection::from(root)
            .select_matcher(matcher)
            .nodes()
            .iter()
            .map(|n| n.id),
    );
    if let Some(needle) = needle {
        retain_data_matches(root, needle, &mut out);
    }
    out
}

pub(super) fn jsoup_first_selector_arg(vm: &mut Vm, args: &[JValue]) -> Result<String, NatErr> {
    jstr(vm, args[1]).map_err(|_| npe(vm))
}

pub(super) fn document_select(vm: &mut Vm, args: &[JValue]) -> R {
    let selector = jsoup_first_selector_arg(vm, args)?;
    document_select_impl(vm, args, selector)
}

pub(super) fn document_select_impl(vm: &mut Vm, args: &[JValue], selector: String) -> R {
    let (doc, ids) = document_matches(vm, args[0], &selector)?;
    jsoup_elements(vm, doc, ids)
}

pub(super) fn document_matches(
    vm: &mut Vm,
    value: JValue,
    selector: &str,
) -> Result<(JsoupDocRef, Vec<NodeId>), NatErr> {
    let doc = doc_of(vm, value)?;
    let ids = {
        let d = &*doc.document();
        let root = payload(vm, value)
            .and_then(element_id_of)
            .map_or_else(|| d.root(), |id| node_ref_of(d, id));
        select_matches(d, root, selector)
    };
    Ok((doc, ids))
}

pub(super) fn element_select(vm: &mut Vm, args: &[JValue]) -> R {
    let selector = jsoup_first_selector_arg(vm, args)?;
    element_select_impl(vm, args, selector)
}

pub(super) fn element_select_impl(vm: &mut Vm, args: &[JValue], selector: String) -> R {
    let doc = doc_of(vm, args[0])?;
    let node_id = payload(vm, args[0])
        .and_then(element_id_of)
        .ok_or_else(|| npe(vm))?;
    let ids = {
        let d = &*doc.document();
        let node = NodeRef::new(node_id, &d.tree);
        select_matches(d, node, &selector)
    };
    jsoup_elements(vm, doc, ids)
}

pub(super) fn element_select_first(vm: &mut Vm, args: &[JValue]) -> R {
    let doc = doc_of(vm, args[0])?;
    let node = payload(vm, args[0])
        .and_then(element_id_of)
        .ok_or_else(|| npe(vm))?;
    let selector = jsoup_first_selector_arg(vm, args)?;
    select_first_at(vm, doc, node, &selector)
}

pub(super) fn select_first_at(vm: &mut Vm, doc: JsoupDocRef, node: NodeId, selector: &str) -> R {
    let out_id = {
        let d = &*doc.document();
        let node_ref = NodeRef::new(node, &d.tree);
        if data_selector(selector).is_some() {
            select_matches(d, node_ref, selector).first().copied()
        } else {
            let Some(matcher) = select_selector(selector) else {
                return Ok(JValue::Null);
            };
            if matcher.match_element(&node_ref) {
                Some(node)
            } else {
                Selection::from(node_ref)
                    .select_single_matcher(&matcher)
                    .nodes()
                    .first()
                    .map(|n| n.id)
            }
        }
    };
    match out_id {
        Some(id) => jsoup_element(vm, doc, id),
        None => Ok(JValue::Null),
    }
}

pub(super) fn eval_selector_of(vm: &mut Vm, v: JValue) -> Result<String, NatErr> {
    let Some(Native::Str(s)) = payload(vm, v) else {
        return Err(iae(vm, "not an Evaluator"));
    };
    let desc = obj_class_desc(vm, v);
    if desc.as_deref().is_some_and(|d| d.ends_with("$Class")) {
        Ok(s.split_whitespace()
            .map(|c| format!(".{c}"))
            .collect::<Vec<_>>()
            .join(""))
    } else if desc.as_deref().is_some_and(|d| d.ends_with("$Id")) {
        Ok(format!("#{s}"))
    } else {
        Ok(s.clone())
    }
}

pub(super) fn elements_matching(
    vm: &mut Vm,
    doc: JsoupDocRef,
    root_id: NodeId,
    include_self: bool,
    mut pred: impl FnMut(&NodeRef<'_>) -> bool,
) -> R {
    let d = &*doc.document();
    let root = node_ref_of(d, root_id);
    let mut ids = Vec::new();
    if include_self && root.is_element() && pred(&root) {
        ids.push(root.id);
    }
    for node in root.descendants() {
        if node.is_element() && pred(&node) {
            ids.push(node.id);
        }
    }
    jsoup_elements(vm, doc, ids)
}

pub(super) fn select_first_eval(vm: &mut Vm, args: &[JValue]) -> R {
    let doc = doc_of(vm, args[0])?;
    let node = payload(vm, args[0])
        .and_then(element_id_of)
        .ok_or_else(|| npe(vm))?;
    let selector = eval_selector_of(vm, args[1])?;
    select_first_at(vm, doc, node, &selector)
}

pub(super) fn collector_find_first(vm: &mut Vm, args: &[JValue]) -> R {
    let selector = eval_selector_of(vm, args[0])?;
    let doc = doc_of(vm, args[1])?;
    let node = payload(vm, args[1])
        .and_then(element_id_of)
        .ok_or_else(|| npe(vm))?;
    select_first_at(vm, doc, node, &selector)
}

pub(super) fn element_closest(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let sel = jstr(vm, args[1])?;
    let Some(matcher) = select_selector(&sel) else {
        return Ok(JValue::Null);
    };
    let d = &*doc.document();
    let mut cur = Some(node_ref_of(d, id));
    while let Some(n) = cur {
        if n.is_element() && matcher.match_element(&n) {
            return jsoup_element(vm, doc.clone(), n.id);
        }
        cur = n.parent();
    }
    Ok(JValue::Null)
}

pub(super) fn elements_by_class(vm: &mut Vm, args: &[JValue], include_self: bool) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let cls = jstr(vm, args[1])?;
    elements_matching(vm, doc, id, include_self, |n| n.has_class(&cls))
}

pub(super) fn elements_by_tag(vm: &mut Vm, args: &[JValue], include_self: bool) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let tag = jstr(vm, args[1])?;
    elements_matching(vm, doc, id, include_self, |n| {
        n.node_name().is_some_and(|t| t.eq_ignore_ascii_case(&tag))
    })
}

pub(super) fn element_get_elements_containing_text(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let needle = jstr(vm, args[1])?.to_lowercase();
    elements_matching(vm, doc, id, false, |n| {
        soup_text(*n).to_lowercase().contains(&needle)
    })
}

pub(super) fn element_is(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let sel = jstr(vm, args[1])?;
    let document = doc.document();
    let node = node_ref_of(&document, id);
    let matched = node.is_element() && node.is(&normalize_contains(&sel));
    Ok(JValue::Int(i32::from(matched)))
}
