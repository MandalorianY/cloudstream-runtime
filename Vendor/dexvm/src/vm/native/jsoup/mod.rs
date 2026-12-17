//! org.jsoup host shims on top of dom_query.

use super::*;
use dom_query::{Document, Matcher, NodeId, NodeRef, Selection};

use crate::vm::object::JsoupDocRef;

// ---------------------------------------------------------------------------
// org.jsoup on top of dom_query (mirrors rakuyuki html_element.rs)
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// org.jsoup on top of dom_query (mirrors rakuyomi's html_element.rs)
// ---------------------------------------------------------------------------

fn select_selector(selector: &str) -> Option<Matcher> {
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
fn normalize_attr_values(selector: &str) -> String {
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
fn normalize_contains(selector: &str) -> String {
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

fn node_ref_of<'a>(doc: &'a Document, id: NodeId) -> NodeRef<'a> {
    NodeRef::new(id, &doc.tree)
}

// A terminal Jsoup data predicate applies to raw script/style contents,
// not ordinary visible text. Keep the CSS prefix scoped to the caller's root.
fn data_selector(selector: &str) -> Option<(&str, String)> {
    let (base, argument) = selector.trim().strip_suffix(')')?.rsplit_once(":containsData(")?;
    let argument = argument.trim();
    if argument.is_empty() || base.contains(',') || base.ends_with(char::is_whitespace) {
        return None;
    }
    Some((if base.is_empty() { "*" } else { base }, argument.to_lowercase()))
}

fn retain_data_matches(root: NodeRef, needle: &str, ids: &mut Vec<NodeId>) {
    // Visit each raw script/style only once, including for broad selectors.
    let mut matched = std::collections::HashSet::new();
    for child in std::iter::once(root).chain(root.descendants_it()) {
        if !child.node_name().is_some_and(|tag| {
            tag.eq_ignore_ascii_case("script") || tag.eq_ignore_ascii_case("style")
        }) || !child.text().to_lowercase().contains(needle) {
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
fn select_matches(_doc: &Document, root: NodeRef, selector: &str) -> Vec<NodeId> {
    let Some((matcher, needle)) = compile_selector(selector) else {
        return Vec::new();
    };
    matching_nodes(root, &matcher, needle.as_deref())
}

fn compile_selector(selector: &str) -> Option<(Matcher, Option<String>)> {
    let data = data_selector(selector);
    let base = data.as_ref().map_or(selector, |(base, _)| *base);
    Some((select_selector(base)?, data.map(|(_, needle)| needle)))
}

fn matching_nodes(root: NodeRef, matcher: &Matcher, needle: Option<&str>) -> Vec<NodeId> {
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

/// jsoup Element.text(): descendant text with script/style content dropped,
/// each text node trimmed and joined by a single space.
fn soup_text(node: NodeRef) -> String {
    fn collect(node: NodeRef, out: &mut Vec<String>) {
        if node.is_text() {
            out.push(node.text().to_string());
            return;
        }
        if let Some(tag) = node.node_name() {
            if tag.eq_ignore_ascii_case("script") || tag.eq_ignore_ascii_case("style") {
                return;
            }
        }
        for child in node.children() {
            collect(child, out);
        }
    }
    let mut parts = Vec::new();
    collect(node, &mut parts);
    parts
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn jsoup_element(vm: &mut Vm, doc: JsoupDocRef, id: NodeId) -> R {
    alloc(vm, "Lorg/jsoup/nodes/Element;", Native::JsoupElement { doc, id })
}

fn jsoup_elements(vm: &mut Vm, doc: JsoupDocRef, ids: Vec<NodeId>) -> R {
    alloc(
        vm,
        "Lorg/jsoup/select/Elements;",
        Native::JsoupElements { doc, ids },
    )
}

/// `Jsoup.parse(html, baseUri)`.
pub(crate) fn jsoup_parse_string(vm: &mut Vm, args: &[JValue]) -> R {
    parse_document(vm, args[0], args[1], "Lorg/jsoup/nodes/Document;")
}

// Keep the Kotlin and Java ABI types distinct while sharing the bounded DOM cache.
fn parse_document(vm: &mut Vm, html: JValue, uri: JValue, class: &str) -> R {
    let text = jstr(vm, html)?;
    let base = jstr(vm, uri)?;
    let mut doc = JsoupDocRef::from_html(text, &vm.document_cache);
    doc.base = Some(base);
    alloc(vm, class, Native::JsoupDoc(doc))
}

fn ksoup_parse(vm: &mut Vm, args: &[JValue]) -> R {
    if args[0].is_null_ref() { return Err(npe(vm)); }
    let base = if args.get(3).is_some_and(|mask| mask.as_int() & 2 != 0) {
        new_str(vm, "")
    } else {
        args[2]
    };
    parse_document(vm, args[1], base, "Lcom/fleeksoft/ksoup/nodes/Document;")
}

fn ksoup_first(vm: &mut Vm, args: &[JValue]) -> R {
    let selector = jsoup_first_selector_arg(vm, args)?;
    let (doc, ids) = document_matches(vm, args[0], &selector)?;
    match ids.first() {
        Some(&id) => alloc(vm, "Lcom/fleeksoft/ksoup/nodes/Element;", Native::JsoupElement { doc, id }),
        None => Ok(JValue::Null),
    }
}

fn ksoup_iterator(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::JsoupElements { doc, ids });
    let (doc, ids) = (doc.clone(), ids.clone());
    let mut values = Vec::with_capacity(ids.len());
    for id in ids {
        values.push(alloc(vm, "Lcom/fleeksoft/ksoup/nodes/Element;",
            Native::JsoupElement { doc: doc.clone(), id })?);
    }
    let list = list_alloc(vm, values)?;
    list_iterator(vm, &[list])
}

fn ksoup_select(vm: &mut Vm, args: &[JValue]) -> R {
    let selector = jsoup_first_selector_arg(vm, args)?;
    let (doc, ids) = document_matches(vm, args[0], &selector)?;
    alloc(vm, "Lcom/fleeksoft/ksoup/select/Elements;", Native::JsoupElements { doc, ids })
}

/// `Jsoup.parse(InputStream, charsetName, baseUri)` consumes an OkHttp body
/// stream. Keep its current cursor and the supplied base URI, since callers
/// such as extensions read `Document.location()` after parsing.
fn jsoup_parse_stream(vm: &mut Vm, args: &[JValue]) -> R {
    let charset = if args[1].is_null_ref() {
        None
    } else {
        Some(jstr(vm, args[1])?)
    };
    let base = jstr(vm, args[2])?;
    require_payload!(mut vm, args[0] => Native::ByteArrayInputStream { bytes, pos });
    let remaining = &bytes[*pos..];
    let (charset, remaining) = match charset.as_deref() {
        None if remaining.starts_with(&[0xFF, 0xFE]) => ("UTF-16LE", &remaining[2..]),
        None if remaining.starts_with(&[0xFE, 0xFF]) => ("UTF-16BE", &remaining[2..]),
        None if remaining.starts_with(&[0xEF, 0xBB, 0xBF]) => ("UTF-8", &remaining[3..]),
        Some(charset) => (charset, remaining),
        None => ("UTF-8", remaining),
    };
    let text =
        if charset.eq_ignore_ascii_case("UTF-16LE") || charset.eq_ignore_ascii_case("UTF-16BE") {
            let units = remaining.as_chunks::<2>().0.iter().map(|pair| {
                if charset.eq_ignore_ascii_case("UTF-16LE") {
                    u16::from_le_bytes([pair[0], pair[1]])
                } else {
                    u16::from_be_bytes([pair[0], pair[1]])
                }
            });
            String::from_utf16_lossy(&units.collect::<Vec<_>>())
        } else if charset.to_ascii_uppercase().contains("8859")
            || charset.eq_ignore_ascii_case("LATIN1")
        {
            remaining.iter().map(|&byte| char::from(byte)).collect()
        } else {
            String::from_utf8_lossy(remaining).into_owned()
        };
    *pos = bytes.len();
    let mut doc = JsoupDocRef::from_html(text, &vm.document_cache);
    doc.base = Some(base);
    alloc(vm, "Lorg/jsoup/nodes/Document;", Native::JsoupDoc(doc))
}

fn jsoup_parse_body_fragment(vm: &mut Vm, args: &[JValue]) -> R {
    let base = if args.len() > 1 {
        args[1]
    } else {
        new_str(vm, "")
    };
    jsoup_parse_string(vm, &[args[0], base])
}

fn jsoup_first_selector_arg(vm: &mut Vm, args: &[JValue]) -> Result<String, NatErr> {
    jstr(vm, args[1]).map_err(|_| npe(vm))
}

fn doc_of(vm: &mut Vm, v: JValue) -> Result<JsoupDocRef, NatErr> {
    require_payload!(vm, v => n);
    let Some(doc) = doc_of_payload(n) else {
        return Err(npe(vm));
    };
    Ok(doc)
}

pub(crate) fn doc_of_payload(n: &Native) -> Option<JsoupDocRef> {
    match n {
        Native::JsoupDoc(doc) => Some(doc.clone()),
        Native::JsoupElement { doc, .. } | Native::JsoupElements { doc, .. } => Some(doc.clone()),
        _ => None,
    }
}

fn element_parts(vm: &mut Vm, value: JValue) -> Result<(JsoupDocRef, NodeId), NatErr> {
    let doc = doc_of(vm, value)?;
    let id = payload(vm, value).and_then(element_id_of).ok_or_else(|| npe(vm))?;
    Ok((doc, id))
}

pub(crate) fn element_id_of(n: &Native) -> Option<NodeId> {
    match n {
        Native::JsoupElement { id, .. } => Some(*id),
        Native::JsoupDoc(doc) => Some(doc.document().root().id),
        _ => None,
    }
}

pub(crate) fn document_select(vm: &mut Vm, args: &[JValue]) -> R {
    let selector = jsoup_first_selector_arg(vm, args)?;
    document_select_impl(vm, args, selector)
}

fn document_select_impl(vm: &mut Vm, args: &[JValue], selector: String) -> R {
    let (doc, ids) = document_matches(vm, args[0], &selector)?;
    jsoup_elements(vm, doc, ids)
}

fn document_matches(vm: &mut Vm, value: JValue, selector: &str) -> Result<(JsoupDocRef, Vec<NodeId>), NatErr> {
    let doc = doc_of(vm, value)?;
    let ids = {
        let d = &*doc.document();
        select_matches(d, d.root(), selector)
    };
    Ok((doc, ids))
}

pub(crate) fn document_text(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc,) = (doc_of(vm, args[0])?,);
    let document = doc.document();
    let root = document.root();
    let text = soup_text(root);
    Ok(vm.alloc_string(&text))
}

pub(crate) fn document_location(vm: &mut Vm, args: &[JValue]) -> R {
    let doc = doc_of(vm, args[0])?;
    Ok(vm.alloc_string(doc.base.as_deref().unwrap_or("")))
}

pub(crate) fn document_title(vm: &mut Vm, args: &[JValue]) -> R {
    let doc = doc_of(vm, args[0])?;
    let title = {
        let document = doc.document();
        let root = document.root();
        select_matches(&document, root, "title")
            .first()
            .map(|id| soup_text(node_ref_of(&document, *id)))
            .unwrap_or_default()
    };
    Ok(vm.alloc_string(&title))
}

pub(crate) fn element_select(vm: &mut Vm, args: &[JValue]) -> R {
    let selector = jsoup_first_selector_arg(vm, args)?;
    element_select_impl(vm, args, selector)
}

fn element_select_impl(vm: &mut Vm, args: &[JValue], selector: String) -> R {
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

pub(crate) fn element_select_first(vm: &mut Vm, args: &[JValue]) -> R {
    let doc = doc_of(vm, args[0])?;
    let node = payload(vm, args[0])
        .and_then(element_id_of)
        .ok_or_else(|| npe(vm))?;
    let selector = jsoup_first_selector_arg(vm, args)?;
    select_first_at(vm, doc, node, &selector)
}

fn select_first_at(vm: &mut Vm, doc: JsoupDocRef, node: NodeId, selector: &str) -> R {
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

pub(crate) fn element_text(vm: &mut Vm, args: &[JValue]) -> R {
    let doc = doc_of(vm, args[0])?;
    let payload0 = payload(vm, args[0]);
    let id = payload0.and_then(element_id_of).ok_or_else(|| npe(vm))?;
    let d = &*doc.document();
    let node = node_ref_of(d, id);
    Ok(vm.alloc_string(&soup_text(node)))
}

pub(crate) fn element_data(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_parts(vm, args[0])?;
    let data = node_ref_of(&doc.document(), id).text().to_string();
    Ok(vm.alloc_string(&data))
}

pub(crate) fn element_val(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_parts(vm, args[0])?;
    let document = doc.document();
    let node = node_ref_of(&document, id);
    let value = if node
        .node_name()
        .is_some_and(|name| name.eq_ignore_ascii_case("textarea"))
    {
        node.text().to_string()
    } else {
        node.attr("value").unwrap_or_default().to_string()
    };
    Ok(vm.alloc_string(&value))
}

pub(crate) fn element_attr(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, name) = (doc_of(vm, args[0])?, jsoup_first_selector_arg(vm, args)?);
    let payload0 = payload(vm, args[0]);
    let id = payload0.and_then(element_id_of).ok_or_else(|| npe(vm))?;
    let d = &*doc.document();
    let node = node_ref_of(d, id);
    let (abs, name) = match name.strip_prefix("abs:") {
        Some(n) => (true, n.to_string()),
        None => (false, name),
    };
    let v = node.attr(&name).map(|value| if abs {
        jsoup_abs_attr(&doc, &value)
    } else { value.to_string() }).unwrap_or_default();
    Ok(vm.alloc_string(&v))
}

/// The parser resolves the first HTML base element against the response URL.
fn jsoup_base_uri(doc: &JsoupDocRef) -> String {
    if let Some(value) = doc.override_base.borrow().as_ref() {
        return value.clone();
    }
    let location = doc.base.as_deref().unwrap_or("");
    match doc.html_base() {
        Some(base) => http_resolve(location, base.trim()),
        None => location.to_owned(),
    }
}

fn jsoup_abs_attr(doc: &JsoupDocRef, raw: &str) -> String {
    let base = jsoup_base_uri(doc);
    let raw = raw.trim();
    if doc.base.is_some() && !has_uri_scheme(&base) && !has_uri_scheme(raw) {
        return String::new();
    }
    http_resolve(&base, raw)
}

fn unwrap_element(vm: &mut Vm, a: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, a[0])?;
    let first = {
        let d = doc.mutable_document();
        let wrapper = node_ref_of(&d, id);
        if wrapper.parent().is_none() {
            return Err(iae(vm, "cannot unwrap a detached node"));
        }
        let children = wrapper.children();
        for child in &children {
            child.remove_from_parent();
            wrapper.insert_before(&child.id);
        }
        wrapper.remove_from_parent();
        children.first().map(|n| n.id)
    };
    let Some(id) = first else { return Ok(JValue::Null) };
    let d = doc.document();
    let node = node_ref_of(&d, id);
    if node.is_text() {
        return textnode_alloc(vm, node.text().as_ref());
    }
    jsoup_element(vm, doc.clone(), id)
}

fn collection_parents(vm: &mut Vm, a: &[JValue]) -> R {
    let (doc, ids) = elements_payload(vm, a[0])?;
    let d = doc.document();
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for id in ids {
        for parent in node_ref_of(&d, id).ancestors(None) {
            if !seen.insert(parent.id) {
                break;
            }
            if parent.is_element() {
                out.push(parent.id);
            }
        }
    }
    jsoup_elements(vm, doc.clone(), out)
}

fn siblings(vm: &mut Vm, a: &[JValue], index: bool) -> R {
    let (doc, id) = element_payload(vm, a[0])?;
    let d = doc.document();
    let mut ids = Vec::new();
    if let Some(parent) = node_ref_of(&d, id).parent() {
        for child in parent.element_children() {
            if child.id != id {
                ids.push(child.id);
            } else if index {
                return Ok(JValue::Int(ids.len() as i32));
            }
        }
    }
    if index {
        return Ok(JValue::Int(0));
    }
    jsoup_elements(vm, doc.clone(), ids)
}

pub(crate) fn element_children(vm: &mut Vm, args: &[JValue]) -> R {
    let doc = doc_of(vm, args[0])?;
    let payload0 = payload(vm, args[0]);
    let id = payload0.and_then(element_id_of).ok_or_else(|| npe(vm))?;
    let d = &*doc.document();
    let node = node_ref_of(d, id);
    let ids: Vec<dom_query::NodeId> = node.children().iter().map(|c| c.id).collect();
    jsoup_elements(vm, doc, ids)
}

pub(crate) fn element_parent(vm: &mut Vm, args: &[JValue]) -> R {
    let doc = doc_of(vm, args[0])?;
    let payload0 = payload(vm, args[0]);
    let id = payload0.and_then(element_id_of).ok_or_else(|| npe(vm))?;
    let d = &*doc.document();
    let node = node_ref_of(d, id);
    match node.parent() {
        Some(p) => jsoup_element(vm, doc.clone(), p.id),
        None => Ok(JValue::Null),
    }
}

pub(crate) fn element_parents(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_parts(vm, args[0])?;
    let ids = node_ref_of(&doc.document(), id)
        .ancestors(None)
        .into_iter()
        .filter(|node| node.is_element())
        .map(|node| node.id)
        .collect();
    jsoup_elements(vm, doc, ids)
}

fn element_sibling(vm: &mut Vm, args: &[JValue], previous: bool) -> R {
    let (doc, id) = element_parts(vm, args[0])?;
    let sibling = {
        let document = doc.document();
        let node = node_ref_of(&document, id);
        if previous { node.prev_element_sibling() } else { node.next_element_sibling() }
            .map(|node| node.id)
    };
    match sibling {
        Some(id) => jsoup_element(vm, doc, id),
        None => Ok(JValue::Null),
    }
}

pub(crate) fn element_abs_url(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, name) = (doc_of(vm, args[0])?, jsoup_first_selector_arg(vm, args)?);
    let payload0 = payload(vm, args[0]);
    let id = payload0.and_then(element_id_of).ok_or_else(|| npe(vm))?;
    let d = &*doc.document();
    let node = node_ref_of(d, id);
    let v = node.attr(&name).map(|value| jsoup_abs_attr(&doc, &value)).unwrap_or_default();
    Ok(vm.alloc_string(&v))
}

pub(crate) fn element_has_attr(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, name) = (doc_of(vm, args[0])?, jsoup_first_selector_arg(vm, args)?);
    let payload0 = payload(vm, args[0]);
    let id = payload0.and_then(element_id_of).ok_or_else(|| npe(vm))?;
    let d = &*doc.document();
    let node = node_ref_of(d, id);
    Ok(JValue::Int(i32::from(node.has_attr(&name))))
}

pub(crate) fn element_id_attr(vm: &mut Vm, args: &[JValue]) -> R {
    let doc = doc_of(vm, args[0])?;
    let payload0 = payload(vm, args[0]);
    let id = payload0.and_then(element_id_of).ok_or_else(|| npe(vm))?;
    let d = &*doc.document();
    let node = node_ref_of(d, id);
    Ok(vm.alloc_string(&node.attr("id").unwrap_or_default()))
}

pub(crate) fn element_tag_name(vm: &mut Vm, args: &[JValue]) -> R {
    let doc = doc_of(vm, args[0])?;
    let payload0 = payload(vm, args[0]);
    let id = payload0.and_then(element_id_of).ok_or_else(|| npe(vm))?;
    let d = &*doc.document();
    let node = node_ref_of(d, id);
    let tag = node.node_name().unwrap_or_default().to_lowercase();
    Ok(vm.alloc_string(&tag))
}

pub(crate) fn element_own_text(vm: &mut Vm, args: &[JValue]) -> R {
    let doc = doc_of(vm, args[0])?;
    let payload0 = payload(vm, args[0]);
    let id = payload0.and_then(element_id_of).ok_or_else(|| npe(vm))?;
    let d = &*doc.document();
    let node = node_ref_of(d, id);
    Ok(vm.alloc_string(node.immediate_text().as_ref()))
}

// Only separate adjacent block children. Rewriting serialized HTML with
// string substitutions would change text, attributes and embedded scripts.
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
                    "div" | "section" | "article" | "p" | "ul" | "ol" | "li" | "table" | "tr" | "head" | "body"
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

fn inner_html(node: NodeRef<'_>) -> String {
    // Serializing children in isolation loses the raw-text parent context.
    // Script/style data is already literal; decoding entities also corrupts it.
    if node.node_name().is_some_and(|tag| {
        tag.eq_ignore_ascii_case("script") || tag.eq_ignore_ascii_case("style")
    }) {
        node.text().to_string()
    } else {
        node.inner_html().to_string()
    }
}

pub(crate) fn element_html(vm: &mut Vm, args: &[JValue]) -> R {
    let doc = doc_of(vm, args[0])?;
    let payload0 = payload(vm, args[0]);
    let id = payload0.and_then(element_id_of).ok_or_else(|| npe(vm))?;
    let d = &*doc.document();
    let node = node_ref_of(d, id);
    Ok(vm.alloc_owned_string(output_html(&doc, node)))
}

pub(crate) fn element_outer_html(vm: &mut Vm, args: &[JValue]) -> R {
    let doc = doc_of(vm, args[0])?;
    let payload0 = payload(vm, args[0]);
    let id = payload0.and_then(element_id_of).ok_or_else(|| npe(vm))?;
    let d = &*doc.document();
    let node = node_ref_of(d, id);
    Ok(vm.alloc_string(node.html().as_ref()))
}

pub(crate) fn elements_first(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, ids) = match payload(vm, args[0]) {
        Some(Native::JsoupElements { doc, ids }) => (doc.clone(), ids.clone()),
        _ => return Err(npe(vm)),
    };
    match ids.first() {
        Some(id) => jsoup_element(vm, doc, *id),
        None => Ok(JValue::Null),
    }
}

pub(crate) fn elements_get(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, ids) = match payload(vm, args[0]) {
        Some(Native::JsoupElements { doc, ids }) => (doc.clone(), ids.clone()),
        _ => return Err(npe(vm)),
    };
    let idx = int_of(vm, args[1]);
    match ids.get(idx as usize) {
        Some(id) => jsoup_element(vm, doc, *id),
        None => Err(aioobe(vm, idx, ids.len() as i32)),
    }
}

pub(crate) fn elements_size(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::JsoupElements { ids, .. });
    Ok(JValue::Int(ids.len() as i32))
}

pub(crate) fn elements_is_empty(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::JsoupElements { ids, .. });
    Ok(JValue::Int(i32::from(ids.is_empty())))
}

pub(crate) fn elements_text(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, ids) = match payload(vm, args[0]) {
        Some(Native::JsoupElements { doc, ids }) => (doc.clone(), ids.clone()),
        _ => return Err(npe(vm)),
    };
    let d = &*doc.document();
    let mut parts = Vec::new();
    for id in &ids {
        parts.push(soup_text(node_ref_of(d, *id)));
    }
    let s = parts
        .iter()
        .map(|p| p.trim())
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    Ok(vm.alloc_string(&s))
}

pub(crate) fn elements_last(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, ids) = match payload(vm, args[0]) {
        Some(Native::JsoupElements { doc, ids }) => (doc.clone(), ids.clone()),
        _ => return Err(npe(vm)),
    };
    match ids.last() {
        Some(id) => jsoup_element(vm, doc, *id),
        None => Ok(JValue::Null),
    }
}

pub(crate) fn elements_each_text(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, ids) = match payload(vm, args[0]) {
        Some(Native::JsoupElements { doc, ids }) => (doc.clone(), ids.clone()),
        _ => return Err(npe(vm)),
    };
    let d = &*doc.document();
    let items = ids
        .iter()
        .map(|id| vm.alloc_string(&soup_text(node_ref_of(d, *id))))
        .collect();
    list_alloc(vm, items)
}

pub(crate) fn elements_attr(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, ids) = match payload(vm, args[0]) {
        Some(Native::JsoupElements { doc, ids }) => (doc.clone(), ids.clone()),
        _ => return Err(npe(vm)),
    };
    let name = jsoup_first_selector_arg(vm, args)?;
    let (abs, name) = match name.strip_prefix("abs:") {
        Some(n) => (true, n.to_string()),
        None => (false, name),
    };
    let d = &*doc.document();
    let mut value = String::new();
    for id in &ids {
        if let Some(v) = node_ref_of(d, *id).attr(&name) {
            value = if abs { jsoup_abs_attr(&doc, &v) } else { v.to_string() };
            break;
        }
    }
    Ok(vm.alloc_string(&value))
}

pub(crate) fn elements_each_attr(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, ids) = match payload(vm, args[0]) {
        Some(Native::JsoupElements { doc, ids }) => (doc.clone(), ids.clone()),
        _ => return Err(npe(vm)),
    };
    let name = jsoup_first_selector_arg(vm, args)?;
    let (abs, name) = match name.strip_prefix("abs:") {
        Some(n) => (true, n.to_string()),
        None => (false, name),
    };
    let d = &*doc.document();
    let items = ids.iter().filter_map(|id| node_ref_of(d, *id).attr(&name))
        .map(|raw| {
            let v = if abs { jsoup_abs_attr(&doc, &raw) } else { raw.to_string() };
            vm.alloc_string(&v)
        }).collect();
    list_alloc(vm, items)
}

pub(crate) fn elements_select(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, ids) = match payload(vm, args[0]) {
        Some(Native::JsoupElements { doc, ids }) => (doc.clone(), ids.clone()),
        _ => return Err(npe(vm)),
    };
    let selector = jsoup_first_selector_arg(vm, args)?;
    let d = &*doc.document();
    let mut out = Vec::new();
    if let Some((matcher, needle)) = compile_selector(&selector) {
        for id in ids {
            out.extend(matching_nodes(node_ref_of(d, id), &matcher, needle.as_deref()));
        }
    }
    jsoup_elements(vm, doc, out)
}

// ---------------------------------------------------------------------------
// audit-gap natives: parser/entities, evaluators, text nodes, attributes,
// element & elements mutations
// ---------------------------------------------------------------------------

fn elements_payload(vm: &mut Vm, v: JValue) -> Result<(JsoupDocRef, Vec<NodeId>), NatErr> {
    require_payload!(vm, v => Native::JsoupElements { doc, ids });
    Ok((doc.clone(), ids.clone()))
}

fn element_payload(vm: &mut Vm, v: JValue) -> Result<(JsoupDocRef, NodeId), NatErr> {
    let doc = doc_of(vm, v)?;
    let id = payload(vm, v)
        .and_then(element_id_of)
        .ok_or_else(|| npe(vm))?;
    Ok((doc, id))
}

fn obj_class_desc(vm: &Vm, v: JValue) -> Option<String> {
    let id = match v {
        JValue::Obj(id) => id,
        _ => return None,
    };
    let o = vm.arena.get(id)?;
    let cl = vm.classes.get(o.class as usize)?;
    Some(vm.str_of(cl.descriptor).to_string())
}

fn eval_selector_of(vm: &mut Vm, v: JValue) -> Result<String, NatErr> {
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

fn textnode_alloc(vm: &mut Vm, text: &str) -> R {
    alloc(
        vm,
        "Lorg/jsoup/nodes/TextNode;",
        Native::Str(text.to_string()),
    )
}

fn attribute_alloc(vm: &mut Vm, key: &str, value: &str) -> R {
    let k = new_str(vm, key);
    let v = new_str(vm, value);
    alloc(vm, "Lorg/jsoup/nodes/Attribute;", Native::Pair(k, v))
}

fn fragment_first_element(doc: &Document) -> Option<NodeId> {
    doc.html_root().element_children().first().map(|n| n.id)
}

fn whole_text_of(node: NodeRef) -> String {
    fn collect(node: NodeRef, out: &mut String) {
        if node.is_text() {
            out.push_str(node.text().as_ref());
            return;
        }
        for child in node.children() {
            collect(child, out);
        }
    }
    let mut s = String::new();
    collect(node, &mut s);
    s
}

fn elements_matching(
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

fn unescape_entities(s: &str, strict: bool) -> String {
    let b = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] != b'&' {
            let c = s[i..].chars().next().unwrap();
            out.push(c);
            i += c.len_utf8();
            continue;
        }
        let start = i + 1;
        let mut j = start;
        if j < b.len() && b[j] == b'#' {
            j += 1;
            while j < b.len() && b[j].is_ascii_hexdigit() {
                j += 1;
            }
        } else {
            while j < b.len() && b[j].is_ascii_alphanumeric() {
                j += 1;
            }
        }
        let terminated = j < b.len() && b[j] == b';';
        let name = &s[start..j];
        let lenient = !strict && j > start;
        let decoded = if terminated || lenient {
            named_entity(name)
        } else {
            None
        };
        match decoded {
            Some(repl) => {
                out.push_str(&repl);
                i = j + usize::from(terminated);
            }
            None => {
                out.push('&');
                i += 1;
            }
        }
    }
    out
}

fn named_entity(name: &str) -> Option<String> {
    if let Some(digits) = name.strip_prefix('#') {
        let code = if let Some(hex) = digits
            .strip_prefix('x')
            .or_else(|| digits.strip_prefix('X'))
        {
            u32::from_str_radix(hex, 16)
        } else {
            digits.parse::<u32>()
        };
        return code.ok().and_then(char::from_u32).map(|c| c.to_string());
    }
    let s = match name {
        "amp" => "&",
        "lt" => "<",
        "gt" => ">",
        "quot" => "\"",
        "apos" => "'",
        "nbsp" => "\u{a0}",
        "copy" => "\u{a9}",
        "reg" => "\u{ae}",
        "trade" => "\u{2122}",
        "hellip" => "\u{2026}",
        "mdash" => "\u{2014}",
        "ndash" => "\u{2013}",
        "lsquo" => "\u{2018}",
        "rsquo" => "\u{2019}",
        "ldquo" => "\u{201c}",
        "rdquo" => "\u{201d}",
        "sbquo" => "\u{201a}",
        "bdquo" => "\u{201e}",
        "laquo" => "\u{ab}",
        "raquo" => "\u{bb}",
        "bull" => "\u{2022}",
        "middot" => "\u{b7}",
        "dagger" => "\u{2020}",
        "Dagger" => "\u{2021}",
        "permil" => "\u{2030}",
        "prime" => "\u{2032}",
        "Prime" => "\u{2033}",
        "larr" => "\u{2190}",
        "uarr" => "\u{2191}",
        "rarr" => "\u{2192}",
        "darr" => "\u{2193}",
        "harr" => "\u{2194}",
        "prop" => "\u{221d}",
        "infin" => "\u{221e}",
        "sum" => "\u{2211}",
        "prod" => "\u{220f}",
        "radic" => "\u{221a}",
        "le" => "\u{2264}",
        "ge" => "\u{2265}",
        "ne" => "\u{2260}",
        "asymp" => "\u{2248}",
        "equiv" => "\u{2261}",
        "sub" => "\u{2282}",
        "sup" => "\u{2283}",
        "nsub" => "\u{2284}",
        "sube" => "\u{2286}",
        "supe" => "\u{2287}",
        "oplus" => "\u{2295}",
        "otimes" => "\u{2297}",
        "cap" => "\u{2229}",
        "cup" => "\u{222a}",
        "in" => "\u{2208}",
        "notin" => "\u{2209}",
        "empty" => "\u{2205}",
        "exists" => "\u{2203}",
        "forall" => "\u{2200}",
        "and" => "\u{2227}",
        "or" => "\u{2228}",
        "not" => "\u{ac}",
        "plusmn" => "\u{b1}",
        "times" => "\u{d7}",
        "divide" => "\u{f7}",
        "deg" => "\u{b0}",
        "para" => "\u{b6}",
        "sect" => "\u{a7}",
        "micro" => "\u{b5}",
        "cent" => "\u{a2}",
        "pound" => "\u{a3}",
        "euro" => "\u{20ac}",
        "yen" => "\u{a5}",
        "curren" => "\u{a4}",
        "brvbar" => "\u{a6}",
        "frac12" => "\u{bd}",
        "frac14" => "\u{bc}",
        "frac34" => "\u{be}",
        "sup2" => "\u{b2}",
        "sup3" => "\u{b3}",
        "sup1" => "\u{b9}",
        "shy" => "\u{ad}",
        "auml" => "\u{e4}",
        "ouml" => "\u{f6}",
        "uuml" => "\u{fc}",
        "aacute" => "\u{e1}",
        "eacute" => "\u{e9}",
        "iacute" => "\u{ed}",
        "oacute" => "\u{f3}",
        "uacute" => "\u{fa}",
        "acirc" => "\u{e2}",
        "ecirc" => "\u{ea}",
        "icirc" => "\u{ee}",
        "ocirc" => "\u{f4}",
        "ucirc" => "\u{fb}",
        "atilde" => "\u{e3}",
        "otilde" => "\u{f5}",
        "ntilde" => "\u{f1}",
        "ccedil" => "\u{e7}",
        "szlig" => "\u{df}",
        "agrave" => "\u{e0}",
        "egrave" => "\u{e8}",
        "igrave" => "\u{ec}",
        "ograve" => "\u{f2}",
        "ugrave" => "\u{f9}",
        "AElig" => "\u{c6}",
        "Aacute" => "\u{c1}",
        "Eacute" => "\u{c9}",
        "Iacute" => "\u{cd}",
        "Oacute" => "\u{d3}",
        "Uacute" => "\u{da}",
        "Acirc" => "\u{c2}",
        "Ecirc" => "\u{ca}",
        "Icirc" => "\u{ce}",
        "Ocirc" => "\u{d4}",
        "Ucirc" => "\u{db}",
        "Atilde" => "\u{c3}",
        "Otilde" => "\u{d5}",
        "Ntilde" => "\u{d1}",
        "Ccedil" => "\u{c7}",
        "Aring" => "\u{c5}",
        "aring" => "\u{e5}",
        "Oslash" => "\u{d8}",
        "oslash" => "\u{f8}",
        "ETH" => "\u{d0}",
        "eth" => "\u{f0}",
        "THORN" => "\u{de}",
        "thorn" => "\u{fe}",
        "yuml" => "\u{ff}",
        "iexcl" => "\u{a1}",
        "iquest" => "\u{bf}",
        "uml" => "\u{a8}",
        "acute" => "\u{b4}",
        "cedil" => "\u{b8}",
        "macr" => "\u{af}",
        "tilde" => "\u{2dc}",
        "circ" => "\u{2c6}",
        "zwnj" => "\u{200c}",
        "zwj" => "\u{200d}",
        "lrm" => "\u{200e}",
        "rlm" => "\u{200f}",
        "alpha" => "\u{3b1}",
        "beta" => "\u{3b2}",
        "gamma" => "\u{3b3}",
        "delta" => "\u{3b4}",
        "epsilon" => "\u{3b5}",
        "zeta" => "\u{3b6}",
        "eta" => "\u{3b7}",
        "theta" => "\u{3b8}",
        "iota" => "\u{3b9}",
        "kappa" => "\u{3ba}",
        "lambda" => "\u{3bb}",
        "mu" => "\u{3bc}",
        "nu" => "\u{3bd}",
        "xi" => "\u{3be}",
        "omicron" => "\u{3bf}",
        "pi" => "\u{3c0}",
        "rho" => "\u{3c1}",
        "sigma" => "\u{3c3}",
        "tau" => "\u{3c4}",
        "upsilon" => "\u{3c5}",
        "phi" => "\u{3c6}",
        "chi" => "\u{3c7}",
        "psi" => "\u{3c8}",
        "omega" => "\u{3c9}",
        "Alpha" => "\u{391}",
        "Beta" => "\u{392}",
        "Gamma" => "\u{393}",
        "Delta" => "\u{394}",
        "Epsilon" => "\u{395}",
        "Zeta" => "\u{396}",
        "Eta" => "\u{397}",
        "Theta" => "\u{398}",
        "Iota" => "\u{399}",
        "Kappa" => "\u{39a}",
        "Lambda" => "\u{39b}",
        "Mu" => "\u{39c}",
        "Nu" => "\u{39d}",
        "Xi" => "\u{39e}",
        "Omicron" => "\u{39f}",
        "Pi" => "\u{3a0}",
        "Rho" => "\u{3a1}",
        "Sigma" => "\u{3a3}",
        "Tau" => "\u{3a4}",
        "Upsilon" => "\u{3a5}",
        "Phi" => "\u{3a6}",
        "Chi" => "\u{3a7}",
        "Psi" => "\u{3a8}",
        "Omega" => "\u{3a9}",
        "sigmaf" => "\u{3c2}",
        "thetasym" => "\u{3d1}",
        "upsih" => "\u{3d2}",
        "piv" => "\u{3d6}",
        _ => return None,
    };
    Some(s.to_string())
}

pub(crate) fn parser_factory(vm: &mut Vm, _args: &[JValue]) -> R {
    opaque_object(vm, "Lorg/jsoup/parser/Parser;")
}

pub(crate) fn validate_not_empty(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    if s.is_empty() {
        return Err(iae(vm, "String must not be empty"));
    }
    Ok(JValue::Null)
}

pub(crate) fn validate_not_null(vm: &mut Vm, args: &[JValue]) -> R {
    if args[0] == JValue::Null {
        return Err(iae(vm, "Object must not be null"));
    }
    Ok(JValue::Null)
}

pub(crate) fn evaluator_init(vm: &mut Vm, args: &[JValue]) -> R {
    let this = args[0].as_obj();
    let s = jstr(vm, args[1])?;
    vm.arena.objects[this as usize].native = Some(Native::Str(s));
    Ok(JValue::Null)
}

pub(crate) fn textnode_init(vm: &mut Vm, args: &[JValue]) -> R {
    let this = args[0].as_obj();
    let s = jstr(vm, args[1])?;
    vm.arena.objects[this as usize].native = Some(Native::Str(s));
    Ok(JValue::Null)
}

pub(crate) fn elements_init(vm: &mut Vm, args: &[JValue]) -> R {
    let this = args[0].as_obj();
    vm.arena.objects[this as usize].native = Some(Native::JsoupElements {
        doc: JsoupDocRef::new(Document::from("")),
        ids: Vec::new(),
    });
    Ok(JValue::Null)
}

pub(crate) fn textnode_text(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    Ok(new_str(vm, &s))
}

pub(crate) fn jsoup_node_name(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::JsoupElement { doc, id }) => {
            let document = doc.document();
            let n = node_ref_of(&document, *id);
            let name = if n.is_text() {
                "#text".to_string()
            } else {
                n.node_name().unwrap_or_default().to_lowercase()
            };
            Ok(new_str(vm, &name))
        }
        Some(Native::JsoupDoc(_)) => Ok(new_str(vm, "#document")),
        Some(Native::Str(_)) => Ok(new_str(vm, "#text")),
        _ => Err(npe(vm)),
    }
}

pub(crate) fn element_whole_own_text(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let d = &*doc.document();
    let node = node_ref_of(d, id);
    let text: String = node
        .children()
        .iter()
        .filter(|c| c.is_text())
        .map(|c| c.text().to_string())
        .collect();
    Ok(new_str(vm, &text))
}

pub(crate) fn element_has_class(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let cls = jstr(vm, args[1])?;
    let has = node_ref_of(&doc.document(), id).has_class(&cls);
    Ok(JValue::Int(i32::from(has)))
}

pub(crate) fn elements_has_class(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, ids) = elements_payload(vm, args[0])?;
    let cls = jstr(vm, args[1])?;
    let d = &*doc.document();
    let has = ids.iter().any(|id| node_ref_of(d, *id).has_class(&cls));
    Ok(JValue::Int(i32::from(has)))
}

pub(crate) fn elements_remove(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, ids) = elements_payload(vm, args[0])?;
    let d = &*doc.mutable_document();
    for id in &ids {
        node_ref_of(d, *id).remove_from_parent();
    }
    Ok(args[0])
}

pub(crate) fn element_child(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let idx = int_of(vm, args[1]);
    let document = doc.document();
    let kids = node_ref_of(&document, id).element_children();
    match kids.get(idx as usize) {
        Some(k) => jsoup_element(vm, doc.clone(), k.id),
        None => Err(aioobe(vm, idx, kids.len() as i32)),
    }
}

pub(crate) fn document_body(vm: &mut Vm, args: &[JValue]) -> R {
    let doc = doc_of(vm, args[0])?;
    let body = {
        let d = &*doc.document();
        d.body().map(|n| n.id)
    };
    match body {
        Some(id) => jsoup_element(vm, doc, id),
        None => Ok(JValue::Null),
    }
}

pub(crate) fn document_head(vm: &mut Vm, args: &[JValue]) -> R {
    let doc = doc_of(vm, args[0])?;
    let head = {
        let d = &*doc.document();
        d.head().map(|n| n.id)
    };
    match head {
        Some(id) => jsoup_element(vm, doc, id),
        None => Ok(JValue::Null),
    }
}

pub(crate) fn select_first_eval(vm: &mut Vm, args: &[JValue]) -> R {
    let doc = doc_of(vm, args[0])?;
    let node = payload(vm, args[0])
        .and_then(element_id_of)
        .ok_or_else(|| npe(vm))?;
    let selector = eval_selector_of(vm, args[1])?;
    select_first_at(vm, doc, node, &selector)
}

pub(crate) fn collector_find_first(vm: &mut Vm, args: &[JValue]) -> R {
    let selector = eval_selector_of(vm, args[0])?;
    let doc = doc_of(vm, args[1])?;
    let node = payload(vm, args[1])
        .and_then(element_id_of)
        .ok_or_else(|| npe(vm))?;
    select_first_at(vm, doc, node, &selector)
}

pub(crate) fn element_next_sibling_node(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let d = &*doc.document();
    let node = node_ref_of(d, id);
    match node.next_sibling() {
        Some(s) if s.is_element() => jsoup_element(vm, doc.clone(), s.id),
        Some(s) if s.is_text() => textnode_alloc(vm, s.text().as_ref()),
        Some(s) => jsoup_element(vm, doc.clone(), s.id),
        None => Ok(JValue::Null),
    }
}

pub(crate) fn element_closest(vm: &mut Vm, args: &[JValue]) -> R {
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

pub(crate) fn element_set_attr(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let name = jstr(vm, args[1])?;
    let value = jstr(vm, args[2])?;
    node_ref_of(&doc.mutable_document(), id).set_attr(&name, &value);
    Ok(args[0])
}

pub(crate) fn elements_set_attr(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, ids) = elements_payload(vm, args[0])?;
    let name = jstr(vm, args[1])?;
    let value = jstr(vm, args[2])?;
    let d = &*doc.mutable_document();
    for id in &ids {
        node_ref_of(d, *id).set_attr(&name, &value);
    }
    Ok(args[0])
}

pub(crate) fn elements_html(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, ids) = elements_payload(vm, args[0])?;
    let d = &*doc.document();
    let mut html = String::new();
    for (index, id) in ids.iter().enumerate() {
        let part = output_html(&doc,node_ref_of(d, *id));
        let size = html.len().saturating_add(part.len()).saturating_add(usize::from(index > 0));
        vm.execution.check_allocation(size).map_err(nat_fatal)?;
        if index > 0 {
            html.push('\n');
        }
        html.push_str(&part);
    }
    Ok(vm.alloc_owned_string(html))
}

pub(crate) fn element_text_nodes(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let d = &*doc.document();
    let items = node_ref_of(d, id)
        .children()
        .iter()
        .filter(|c| c.is_text())
        .map(|c| textnode_alloc(vm, c.text().as_ref()))
        .collect::<Result<Vec<_>, _>>()?;
    list_alloc(vm, items)
}

pub(crate) fn element_child_nodes(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let d = &*doc.document();
    let mut items = Vec::new();
    for c in node_ref_of(d, id).children() {
        if c.is_element() {
            items.push(jsoup_element(vm, doc.clone(), c.id)?);
        } else if c.is_text() {
            items.push(textnode_alloc(vm, c.text().as_ref())?);
        }
    }
    list_alloc(vm, items)
}

pub(crate) fn document_create_element(vm: &mut Vm, args: &[JValue]) -> R {
    let tag = jstr(vm, args[1])?;
    let frag = Document::fragment(format!("<{tag}></{tag}>"));
    let id = fragment_first_element(&frag).ok_or_else(|| iae(vm, format!("bad tag {tag}")))?;
    alloc(
        vm,
        "Lorg/jsoup/nodes/Element;",
        Native::JsoupElement {
            doc: JsoupDocRef::new(frag),
            id,
        },
    )
}

pub(crate) fn elements_clone(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, ids) = elements_payload(vm, args[0])?;
    if ids.len() > 1 {
        log::warn!(
            "jsoup Elements.clone: {} elements, only the first is cloned",
            ids.len()
        );
    }
    match ids.first() {
        Some(id) => {
            let frag = node_ref_of(&doc.document(), *id).to_fragment();
            let refd = JsoupDocRef::new(frag);
            let Some(cid) = fragment_first_element(&refd.document()) else {
                return jsoup_elements(vm, refd, Vec::new());
            };
            jsoup_elements(vm, refd, vec![cid])
        }
        None => jsoup_elements(vm, doc, Vec::new()),
    }
}

pub(crate) fn element_attributes(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let d = &*doc.document();
    let mut items = Vec::new();
    for a in node_ref_of(d, id).attrs() {
        items.push(attribute_alloc(
            vm,
            a.name.local.as_ref(),
            a.value.as_ref(),
        )?);
    }
    alloc(vm, "Lorg/jsoup/nodes/Attributes;", Native::List(items))
}

pub(crate) fn element_class_names(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let classes = node_ref_of(&doc.document(), id)
        .class()
        .map(|c| {
            c.split_whitespace()
                .map(|s| new_str(vm, s))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    set_alloc(vm, classes)
}

pub(crate) fn elements_has_text(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, ids) = elements_payload(vm, args[0])?;
    let d = &*doc.document();
    let has = ids
        .iter()
        .any(|id| !soup_text(node_ref_of(d, *id)).trim().is_empty());
    Ok(JValue::Int(i32::from(has)))
}

pub(crate) fn elements_prepend(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, ids) = elements_payload(vm, args[0])?;
    let html = jstr(vm, args[1])?;
    let d = &*doc.mutable_document();
    for id in &ids {
        node_ref_of(d, *id).prepend_html(html.as_str());
    }
    Ok(args[0])
}

pub(crate) fn jsoup_clean(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    let doc = Document::from(s.as_str());
    let root = doc.root();
    // Match the security-critical part of Jsoup's Cleaner: unsafe executable
    // and embedded-content nodes are discarded, while ordinary markup stays.
    for selector in [
        "script", "style", "iframe", "object", "embed", "applet", "form",
    ] {
        if let Some(matcher) = select_selector(selector) {
            let ids: Vec<_> = Selection::from(root)
                .select_matcher(&matcher)
                .nodes()
                .iter()
                .map(|n| n.id)
                .collect();
            for id in ids {
                NodeRef::new(id, &doc.tree).remove_from_parent();
            }
        }
    }
    Ok(new_str(
        vm,
        doc.body()
            .map(|b| b.inner_html().to_string())
            .unwrap_or_default()
            .as_str(),
    ))
}

pub(crate) fn document_get_element_by_id(vm: &mut Vm, args: &[JValue]) -> R {
    let doc = doc_of(vm, args[0])?;
    let want = jstr(vm, args[1])?;
    let d = &*doc.document();
    let root = d.root();
    let candidates = std::iter::once(root).chain(root.descendants());
    for node in candidates {
        if node.id_attr().as_deref() == Some(want.as_str()) {
            return jsoup_element(vm, doc.clone(), node.id);
        }
    }
    Ok(JValue::Null)
}

pub(crate) fn elements_has_attr(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, ids) = elements_payload(vm, args[0])?;
    let name = jstr(vm, args[1])?;
    let name = name.strip_prefix("abs:").unwrap_or(&name);
    let d = &*doc.document();
    let has = ids.iter().any(|id| node_ref_of(d, *id).has_attr(name));
    Ok(JValue::Int(i32::from(has)))
}

fn elements_by_class(vm: &mut Vm, args: &[JValue], include_self: bool) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let cls = jstr(vm, args[1])?;
    elements_matching(vm, doc, id, include_self, |n| n.has_class(&cls))
}

fn elements_by_tag(vm: &mut Vm, args: &[JValue], include_self: bool) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let tag = jstr(vm, args[1])?;
    elements_matching(vm, doc, id, include_self, |n| {
        n.node_name().is_some_and(|t| t.eq_ignore_ascii_case(&tag))
    })
}

pub(crate) fn document_set_base_uri(vm: &mut Vm, args: &[JValue]) -> R {
    let base = jstr(vm, args[1])?;
    require_payload!(mut vm, args[0] => n);
    match n {
        Native::JsoupDoc(doc) => {
            *doc.override_base.borrow_mut() = Some(base);
            Ok(JValue::Null)
        }
        _ => Err(npe(vm)),
    }
}

pub(crate) fn element_append(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let html = jstr(vm, args[1])?;
    node_ref_of(&doc.mutable_document(), id).append_html(html.as_str());
    Ok(args[0])
}

pub(crate) fn element_prepend(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let html = jstr(vm, args[1])?;
    node_ref_of(&doc.mutable_document(), id).prepend_html(html.as_str());
    Ok(args[0])
}

pub(crate) fn element_dataset(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let d = &*doc.document();
    let mut entries = Vec::new();
    for a in node_ref_of(d, id).attrs() {
        let key: &str = a.name.local.as_ref();
        if let Some(data_key) = key.strip_prefix("data-") {
            entries.push((new_str(vm, data_key), new_str(vm, a.value.as_ref())));
        }
    }
    alloc(vm, "Ljava/util/HashMap;", Native::Map(entries))
}

pub(crate) fn element_replace_with(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let other_html = match payload(vm, args[1]) {
        Some(Native::JsoupElement { doc: odoc, id: oid }) => {
            node_ref_of(&odoc.document(), *oid).html().to_string()
        }
        Some(Native::JsoupDoc(odoc)) => odoc.document().root().html().to_string(),
        Some(Native::Str(s)) => s.clone(),
        _ => return Err(npe(vm)),
    };
    node_ref_of(&doc.mutable_document(), id).replace_with_html(other_html.as_str());
    Ok(JValue::Null)
}

pub(crate) fn elements_not(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, ids) = elements_payload(vm, args[0])?;
    let sel = jstr(vm, args[1])?;
    let Some(matcher) = select_selector(&sel) else {
        return Err(iae(vm, format!("invalid selector {sel}")));
    };
    let d = &*doc.document();
    let out = ids
        .iter()
        .filter(|id| {
            let n = node_ref_of(d, **id);
            !(n.is_element() && matcher.match_element(&n))
        })
        .copied()
        .collect();
    jsoup_elements(vm, doc, out)
}

pub(crate) fn elements_next(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, ids) = elements_payload(vm, args[0])?;
    let d = &*doc.document();
    let mut out = Vec::new();
    for id in &ids {
        if let Some(n) = node_ref_of(d, *id).next_element_sibling() {
            if !out.contains(&n.id) {
                out.push(n.id);
            }
        }
    }
    jsoup_elements(vm, doc, out)
}

pub(crate) fn element_get_elements_containing_text(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let needle = jstr(vm, args[1])?.to_lowercase();
    elements_matching(vm, doc, id, false, |n| {
        soup_text(*n).to_lowercase().contains(&needle)
    })
}

pub(crate) fn element_next_element_siblings(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let d = &*doc.document();
    let mut ids = Vec::new();
    let mut cur = node_ref_of(d, id).next_element_sibling();
    while let Some(n) = cur {
        ids.push(n.id);
        cur = n.next_element_sibling();
    }
    jsoup_elements(vm, doc, ids)
}

pub(crate) fn element_previous_element_siblings(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let d = &*doc.document();
    let mut ids = Vec::new();
    let mut cur = node_ref_of(d, id).prev_element_sibling();
    while let Some(n) = cur {
        ids.push(n.id);
        cur = n.prev_element_sibling();
    }
    jsoup_elements(vm, doc, ids)
}

pub(crate) fn elements_select_first(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, ids) = elements_payload(vm, args[0])?;
    let sel = jsoup_first_selector_arg(vm, args)?;
    for id in &ids {
        let hit = select_first_at(vm, doc.clone(), *id, &sel)?;
        if hit != JValue::Null {
            return Ok(hit);
        }
    }
    Ok(JValue::Null)
}

pub(crate) fn document_clone(vm: &mut Vm, args: &[JValue]) -> R {
    let doc = doc_of(vm, args[0])?;
    let html = doc.document().html().to_string();
    let mut nd = JsoupDocRef::from_html(html, &vm.document_cache);
    nd.base = doc.base.clone();
    *nd.override_base.borrow_mut() = Some(jsoup_base_uri(&doc));
    alloc(vm, "Lorg/jsoup/nodes/Document;", Native::JsoupDoc(nd))
}

pub(crate) fn element_clone(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let frag = node_ref_of(&doc.document(), id).to_fragment();
    let refd = JsoupDocRef::new(frag);
    let cid = fragment_first_element(&refd.document()).ok_or_else(|| iae(vm, "clone failed"))?;
    alloc(
        vm,
        "Lorg/jsoup/nodes/Element;",
        Native::JsoupElement { doc: refd, id: cid },
    )
}

pub(crate) fn element_set_html(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let html = jstr(vm, args[1])?;
    node_ref_of(&doc.mutable_document(), id).set_html(html.as_str());
    Ok(args[0])
}

pub(crate) fn element_is(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let sel = jstr(vm, args[1])?;
    let document = doc.document();
    let node = node_ref_of(&document, id);
    let matched = node.is_element() && node.is(&normalize_contains(&sel));
    Ok(JValue::Int(i32::from(matched)))
}

pub(crate) fn element_normal_name(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let name = node_ref_of(&doc.document(), id)
        .node_name()
        .unwrap_or_default()
        .to_lowercase();
    Ok(new_str(vm, &name))
}

pub(crate) fn element_prepend_element(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let tag = jstr(vm, args[1])?;
    let frag = Document::fragment(format!("<{tag}></{tag}>"));
    let fid = fragment_first_element(&frag).ok_or_else(|| iae(vm, format!("bad tag {tag}")))?;
    let html = node_ref_of(&frag, fid).html().to_string();
    node_ref_of(&doc.mutable_document(), id).prepend_html(html.as_str());
    alloc(
        vm,
        "Lorg/jsoup/nodes/Element;",
        Native::JsoupElement {
            doc: JsoupDocRef::new(frag),
            id: fid,
        },
    )
}

pub(crate) fn element_tag(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let name = node_ref_of(&doc.document(), id)
        .node_name()
        .unwrap_or_default()
        .to_lowercase();
    alloc(vm, "Lorg/jsoup/parser/Tag;", Native::Str(name))
}

pub(crate) fn elements_remove_first(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, ids) = elements_payload(vm, args[0])?;
    match ids.first() {
        Some(id) => {
            node_ref_of(&doc.mutable_document(), *id).remove_from_parent();
            jsoup_element(vm, doc, *id)
        }
        None => Ok(JValue::Null),
    }
}

// ---------------------------------------------------------------------------
// org.jsoup native table
// ---------------------------------------------------------------------------

fn elements_append(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, ids) = elements_payload(vm, args[0])?;
    let html = jstr(vm, args[1])?;
    vm.execution.check_allocation(ids.len().saturating_mul(html.len().saturating_add(64))).map_err(nat_fatal)?;
    if !ids.is_empty() && !html.is_empty() {
        let document = doc.mutable_document();
        for id in ids {
            vm.execution.check().map_err(nat_fatal)?;
            node_ref_of(&document, id).append_html(html.as_str());
        }
    }
    Ok(args[0])
}

pub(crate) const JSOUP_TABLE: &[NativeEntry] = binding_table! {
    ["Lorg/jsoup/select/Elements;"] instance "append" "(Ljava/lang/String;)Lorg/jsoup/select/Elements;" => elements_append;
    ["Lorg/jsoup/nodes/Document;"]
        instance "outputSettings" "()Lorg/jsoup/nodes/Document$OutputSettings;" => |vm,a| {
            let doc = doc_of(vm,a[0])?;
            alloc(vm,"Lorg/jsoup/nodes/Document$OutputSettings;",Native::JsoupDoc(doc))
        };
    ["Lorg/jsoup/nodes/Document$OutputSettings;"]
        instance "prettyPrint" "(Z)Lorg/jsoup/nodes/Document$OutputSettings;" => |vm,a| {
            doc_of(vm,a[0])?.pretty_print.set(a[1].as_int()!=0);
            Ok(a[0])
        };
        instance "prettyPrint" "()Z" => |vm,a| {
            Ok(JValue::Int(i32::from(doc_of(vm,a[0])?.pretty_print.get())))
        };
    ["Lorg/jsoup/nodes/Node;"] instance "childNodes" "()Ljava/util/List;" => element_child_nodes;
    ["Lorg/jsoup/nodes/Element;"]
        instance "unwrap" "()Lorg/jsoup/nodes/Node;" => unwrap_element;
        instance "elementSiblingIndex" "()I" => |vm,a| siblings(vm,a,true);
        instance "siblingElements" "()Lorg/jsoup/select/Elements;" => |vm,a| siblings(vm,a,false);
        instance "childrenSize" "()I" => |vm,a| {
            let (doc,id) = element_payload(vm,a[0])?;
            let count = node_ref_of(&doc.document(),id).element_children().len();
            Ok(JValue::Int(count as i32))
        };
        instance "removeAttr" "(Ljava/lang/String;)Lorg/jsoup/nodes/Element;" => |vm,a| {
            let (doc,id) = element_payload(vm,a[0])?;
            let name = jstr(vm,a[1])?;
            node_ref_of(&doc.mutable_document(),id).remove_attr(&name);
            Ok(a[0])
        };
    ["Lorg/jsoup/select/Elements;"] instance "parents" "()Lorg/jsoup/select/Elements;" => collection_parents;
    ["Lorg/jsoup/nodes/Document;"]
        instance "<init>" "(Ljava/lang/String;)V" => |vm,a| {
            let mut doc = JsoupDocRef::new(Document::default());
            doc.base = Some(jstr(vm,a[1])?);
            vm.arena.objects[a[0].as_obj() as usize].native = Some(Native::JsoupDoc(doc));
            Ok(JValue::Null)
        };
    ["Lcom/fleeksoft/ksoup/Ksoup;"]
        static "parse$default" "(Lcom/fleeksoft/ksoup/Ksoup;Ljava/lang/String;Ljava/lang/String;ILjava/lang/Object;)Lcom/fleeksoft/ksoup/nodes/Document;" => ksoup_parse;
        instance "parse" "(Ljava/lang/String;Ljava/lang/String;)Lcom/fleeksoft/ksoup/nodes/Document;" => ksoup_parse;
    ["Lcom/fleeksoft/ksoup/nodes/Document;"] instance "selectFirst" "(Ljava/lang/String;)Lcom/fleeksoft/ksoup/nodes/Element;" => ksoup_first;
    ["Lcom/fleeksoft/ksoup/nodes/Element;"]
        instance "attr" "(Ljava/lang/String;)Ljava/lang/String;" => element_attr;
        instance "text" "()Ljava/lang/String;" => element_text;
    ["Lcom/fleeksoft/ksoup/select/Elements;"]
        instance "iterator" "()Ljava/util/Iterator;" => ksoup_iterator;
        instance "size" "()I" => elements_size;
    ["Lcom/fleeksoft/ksoup/nodes/Document;"] instance "select" "(Ljava/lang/String;)Lcom/fleeksoft/ksoup/select/Elements;" => ksoup_select;
    ["Lcom/fleeksoft/ksoup/select/Elements;"] instance "attr" "(Ljava/lang/String;)Ljava/lang/String;" => elements_attr;
    ["Lorg/jsoup/Jsoup;"]
        static "parse" "(Ljava/io/InputStream;Ljava/lang/String;Ljava/lang/String;)Lorg/jsoup/nodes/Document;" => jsoup_parse_stream;
        static "parse" "(Ljava/lang/String;Ljava/lang/String;)Lorg/jsoup/nodes/Document;" => jsoup_parse_string;
        static "parse" "(Ljava/lang/String;)Lorg/jsoup/nodes/Document;" => |vm, args| {
            let base = new_str(vm, "");
            jsoup_parse_string(vm, &[args[0], base])
        };
        static "parseBodyFragment" "(Ljava/lang/String;)Lorg/jsoup/nodes/Document;" => jsoup_parse_body_fragment;
        static "parseBodyFragment" "(Ljava/lang/String;Ljava/lang/String;)Lorg/jsoup/nodes/Document;" => jsoup_parse_body_fragment;
    ["Lorg/jsoup/nodes/Document;"]
        instance "select" "(Ljava/lang/String;)Lorg/jsoup/select/Elements;" => document_select;
        instance "text" "()Ljava/lang/String;" => document_text;
        instance "location" "()Ljava/lang/String;" => document_location;
        instance "title" "()Ljava/lang/String;" => document_title;
    ["Lorg/jsoup/nodes/Element;"]
        instance "select" "(Ljava/lang/String;)Lorg/jsoup/select/Elements;" => element_select;
        instance "selectFirst" "(Ljava/lang/String;)Lorg/jsoup/nodes/Element;" => element_select_first;
        instance "text" "()Ljava/lang/String;" => element_text;
        instance "data" "()Ljava/lang/String;" => element_data;
        instance "val" "()Ljava/lang/String;" => element_val;
        instance "attr" "(Ljava/lang/String;)Ljava/lang/String;" => element_attr;
        instance "absUrl" "(Ljava/lang/String;)Ljava/lang/String;" => element_abs_url;
        instance "parent" "()Lorg/jsoup/nodes/Element;" => element_parent;
        instance "parents" "()Lorg/jsoup/select/Elements;" => element_parents;
        instance "previousElementSibling" "()Lorg/jsoup/nodes/Element;" => |vm, args| element_sibling(vm, args, true);
        instance "nextElementSibling" "()Lorg/jsoup/nodes/Element;" => |vm, args| element_sibling(vm, args, false);
        instance "children" "()Lorg/jsoup/select/Elements;" => element_children;
        instance "hasAttr" "(Ljava/lang/String;)Z" => element_has_attr;
        instance "id" "()Ljava/lang/String;" => element_id_attr;
        instance "tagName" "()Ljava/lang/String;" => element_tag_name;
        instance "ownText" "()Ljava/lang/String;" => element_own_text;
        instance "html" "()Ljava/lang/String;" => element_html;
        instance "outerHtml" "()Ljava/lang/String;" => element_outer_html;
    ["Lorg/jsoup/select/Elements;"]
        instance "first" "()Lorg/jsoup/nodes/Element;" => elements_first;
        instance "get" ["(I)Lorg/jsoup/nodes/Element;", "(I)Ljava/lang/Object;"] => elements_get;
        instance "size" "()I" => elements_size;
        instance "isEmpty" "()Z" => elements_is_empty;
        instance "iterator" "()Ljava/util/Iterator;" => |vm, args| {
            let values = coll_elems(vm, args[0])?;
            let list = list_alloc(vm, values)?;
            list_iterator(vm, &[list])
        };
        instance "text" "()Ljava/lang/String;" => elements_text;
        instance "last" "()Lorg/jsoup/nodes/Element;" => elements_last;
        instance "eachText" "()Ljava/util/List;" => elements_each_text;
        instance "attr" "(Ljava/lang/String;)Ljava/lang/String;" => elements_attr;
        instance "eachAttr" "(Ljava/lang/String;)Ljava/util/List;" => elements_each_attr;
        instance "select" "(Ljava/lang/String;)Lorg/jsoup/select/Elements;" => elements_select;
    ["Lorg/jsoup/parser/Parser;"]
        static "unescapeEntities" "(Ljava/lang/String;Z)Ljava/lang/String;" => |vm, args| {
            let s = jstr(vm, args[0])?;
            let strict = bool_of(vm, args[1]);
            Ok(new_str(vm, &unescape_entities(&s, strict)))
        };
        static "xmlParser" "()Lorg/jsoup/parser/Parser;" => parser_factory;
        static "htmlParser" "()Lorg/jsoup/parser/Parser;" => parser_factory;
    ["Lorg/jsoup/nodes/Entities;"]
        static "unescape" "(Ljava/lang/String;)Ljava/lang/String;" => |vm, args| {
            let s = jstr(vm, args[0])?;
            Ok(new_str(vm, &unescape_entities(&s, false)))
        };
    ["Lorg/jsoup/helper/Validate;"]
        static "notEmpty" "(Ljava/lang/String;)V" => validate_not_empty;
        static "notNull" "(Ljava/lang/Object;)V" => validate_not_null;
    ["Lorg/jsoup/safety/Safelist;"] static "none" "()Lorg/jsoup/safety/Safelist;" => |vm, _| opaque_object(vm, "Lorg/jsoup/safety/Safelist;");
    ["Lorg/jsoup/select/QueryParser;"]
        static "parse" "(Ljava/lang/String;)Lorg/jsoup/select/Evaluator;" => |vm, args| {
            let sel = jstr(vm, args[0])?;
            alloc(vm, "Lorg/jsoup/select/Evaluator;", Native::Str(sel))
        };
    ["Lorg/jsoup/select/Collector;"]
        static "findFirst" "(Lorg/jsoup/select/Evaluator;Lorg/jsoup/nodes/Element;)Lorg/jsoup/nodes/Element;" => collector_find_first;
    ["Lorg/jsoup/select/Evaluator;"]
        instance "toString" "()Ljava/lang/String;" => |vm, args| {
            let s = jstr(vm, args[0])?;
            Ok(new_str(vm, &s))
        };
    ["Lorg/jsoup/select/Evaluator$Tag;"] instance "<init>" "(Ljava/lang/String;)V" => evaluator_init;
    ["Lorg/jsoup/select/Evaluator$Class;"] instance "<init>" "(Ljava/lang/String;)V" => evaluator_init;
    ["Lorg/jsoup/select/Evaluator$Id;"] instance "<init>" "(Ljava/lang/String;)V" => evaluator_init;
    ["Lorg/jsoup/nodes/TextNode;"]
        instance "<init>" "(Ljava/lang/String;)V" => textnode_init;
        instance "text" "()Ljava/lang/String;" => textnode_text;
        instance "getWholeText" "()Ljava/lang/String;" => textnode_text;
    ["Lorg/jsoup/nodes/Attribute;"]
        instance "getKey" "()Ljava/lang/String;" => getter!(Pair(k, _) => *k);
        instance "getValue" "()Ljava/lang/String;" => getter!(Pair(_, v) => *v);
    ["Lorg/jsoup/nodes/Attributes;"]
        instance "iterator" "()Ljava/util/Iterator;" => java::list_iterator;
        instance "asList" "()Ljava/util/List;" => |vm, args| {
            require_payload!(vm, args[0] => Native::List(items));
            list_alloc(vm, items.clone())
        };
    ["Lorg/jsoup/nodes/Node;"] instance "nodeName" "()Ljava/lang/String;" => jsoup_node_name;
    ["Lorg/jsoup/nodes/Document;"] instance "nodeName" "()Ljava/lang/String;" => jsoup_node_name;
    ["Lorg/jsoup/nodes/Element;"]
        instance "nodeName" "()Ljava/lang/String;" => jsoup_node_name;
        instance "wholeText" "()Ljava/lang/String;" => |vm, args| {
            let (doc, id) = element_payload(vm, args[0])?;
            let text = whole_text_of(node_ref_of(&doc.document(), id));
            Ok(new_str(vm, &text))
        };
    ["Lorg/jsoup/nodes/Document;"]
        instance "wholeText" "()Ljava/lang/String;" => |vm, args| {
            let doc = doc_of(vm, args[0])?;
            let text = whole_text_of(doc.document().root());
            Ok(new_str(vm, &text))
        };
    ["Lorg/jsoup/nodes/Element;"]
        instance "wholeOwnText" "()Ljava/lang/String;" => element_whole_own_text;
        instance "hasClass" "(Ljava/lang/String;)Z" => element_has_class;
    ["Lorg/jsoup/select/Elements;"]
        instance "hasClass" "(Ljava/lang/String;)Z" => elements_has_class;
        instance "remove" "()Lorg/jsoup/select/Elements;" => elements_remove;
        instance "<init>" "()V" => elements_init;
    ["Lorg/jsoup/nodes/Element;"] instance "child" "(I)Lorg/jsoup/nodes/Element;" => element_child;
    ["Lorg/jsoup/nodes/Document;"]
        instance "body" "()Lorg/jsoup/nodes/Element;" => document_body;
        instance "head" "()Lorg/jsoup/nodes/Element;" => document_head;
    ["Lorg/jsoup/nodes/Element;"]
        instance "select" "(Lorg/jsoup/select/Evaluator;)Lorg/jsoup/select/Elements;" => |vm, args| {
            let selector = eval_selector_of(vm, args[1])?;
            element_select_impl(vm, args, selector)
        };
    ["Lorg/jsoup/nodes/Document;"]
        instance "select" "(Lorg/jsoup/select/Evaluator;)Lorg/jsoup/select/Elements;" => |vm, args| {
            let selector = eval_selector_of(vm, args[1])?;
            document_select_impl(vm, args, selector)
        };
    ["Lorg/jsoup/nodes/Element;"] instance "selectFirst" "(Lorg/jsoup/select/Evaluator;)Lorg/jsoup/nodes/Element;" => select_first_eval;
    ["Lorg/jsoup/nodes/Document;"] instance "selectFirst" "(Lorg/jsoup/select/Evaluator;)Lorg/jsoup/nodes/Element;" => select_first_eval;
    ["Lorg/jsoup/nodes/Element;"]
        instance "nextSibling" "()Lorg/jsoup/nodes/Node;" => element_next_sibling_node;
        instance "closest" "(Ljava/lang/String;)Lorg/jsoup/nodes/Element;" => element_closest;
        instance "attr" "(Ljava/lang/String;Ljava/lang/String;)Lorg/jsoup/nodes/Element;" => element_set_attr;
    ["Lorg/jsoup/select/Elements;"]
        instance "attr" "(Ljava/lang/String;Ljava/lang/String;)Lorg/jsoup/select/Elements;" => elements_set_attr;
        instance "html" "()Ljava/lang/String;" => elements_html;
    ["Lorg/jsoup/nodes/Element;"]
        instance "textNodes" "()Ljava/util/List;" => element_text_nodes;
        instance "childNodes" "()Ljava/util/List;" => element_child_nodes;
        instance "ownerDocument" "()Lorg/jsoup/nodes/Document;" => |vm, args| {
            let doc = doc_of(vm, args[0])?;
            alloc(vm, "Lorg/jsoup/nodes/Document;", Native::JsoupDoc(doc))
        };
    ["Lorg/jsoup/nodes/Document;"] instance "createElement" "(Ljava/lang/String;)Lorg/jsoup/nodes/Element;" => document_create_element;
    ["Lorg/jsoup/select/Elements;"] instance "clone" "()Lorg/jsoup/select/Elements;" => elements_clone;
    ["Lorg/jsoup/nodes/Element;"]
        instance "attributes" "()Lorg/jsoup/nodes/Attributes;" => element_attributes;
        instance "remove" "()V" => |vm, args| {
            let (doc, id) = element_payload(vm, args[0])?;
            node_ref_of(&doc.mutable_document(), id).remove_from_parent();
            Ok(JValue::Null)
        };
        instance "classNames" "()Ljava/util/Set;" => element_class_names;
        instance "className" "()Ljava/lang/String;" => |vm, args| {
            let (doc, id) = element_payload(vm, args[0])?;
            let classes = node_ref_of(&doc.document(), id).class().unwrap_or_default();
            Ok(new_str(vm, classes.trim()))
        };
    ["Lorg/jsoup/select/Elements;"]
        instance "hasText" "()Z" => elements_has_text;
        instance "prepend" "(Ljava/lang/String;)Lorg/jsoup/select/Elements;" => elements_prepend;
    ["Lorg/jsoup/Jsoup;"]
        static "parse" "(Ljava/lang/String;Ljava/lang/String;Lorg/jsoup/parser/Parser;)Lorg/jsoup/nodes/Document;" =>
            |vm, args| jsoup_parse_string(vm, &[args[0], args[1]]);
        static "clean" "(Ljava/lang/String;Lorg/jsoup/safety/Safelist;)Ljava/lang/String;" => jsoup_clean;
    ["Lorg/jsoup/nodes/Document;"]
        instance "baseUri" "()Ljava/lang/String;" => |vm, args| {
            let doc = doc_of(vm, args[0])?;
            Ok(new_str(vm, &jsoup_base_uri(&doc)))
        };
    ["Lorg/jsoup/nodes/Element;"]
        instance "baseUri" "()Ljava/lang/String;" => |vm, args| {
            let doc = doc_of(vm, args[0])?;
            Ok(new_str(vm, &jsoup_base_uri(&doc)))
        };
    ["Lorg/jsoup/nodes/Document;"] instance "getElementById" "(Ljava/lang/String;)Lorg/jsoup/nodes/Element;" => document_get_element_by_id;
    ["Lorg/jsoup/select/Elements;"] instance "hasAttr" "(Ljava/lang/String;)Z" => elements_has_attr;
    ["Lorg/jsoup/nodes/Document;"]
        instance "getElementsByClass" "(Ljava/lang/String;)Lorg/jsoup/select/Elements;" => |vm, args| elements_by_class(vm, args, false);
    ["Lorg/jsoup/nodes/Element;"]
        instance "getElementsByClass" "(Ljava/lang/String;)Lorg/jsoup/select/Elements;" => |vm, args| elements_by_class(vm, args, true);
    ["Lorg/jsoup/nodes/Document;"]
        instance "getElementsByTag" "(Ljava/lang/String;)Lorg/jsoup/select/Elements;" => |vm, args| elements_by_tag(vm, args, false);
        instance "setBaseUri" "(Ljava/lang/String;)V" => document_set_base_uri;
    ["Lorg/jsoup/nodes/Element;"]
        instance "append" "(Ljava/lang/String;)Lorg/jsoup/nodes/Element;" => element_append;
        instance "prepend" "(Ljava/lang/String;)Lorg/jsoup/nodes/Element;" => element_prepend;
        instance "dataset" "()Ljava/util/Map;" => element_dataset;
        instance "replaceWith" "(Lorg/jsoup/nodes/Node;)V" => element_replace_with;
    ["Lorg/jsoup/select/Elements;"]
        instance "not" "(Ljava/lang/String;)Lorg/jsoup/select/Elements;" => elements_not;
        instance "next" "()Lorg/jsoup/select/Elements;" => elements_next;
    ["Lorg/jsoup/nodes/Element;"]
        instance "getElementsContainingText" "(Ljava/lang/String;)Lorg/jsoup/select/Elements;" => element_get_elements_containing_text;
        instance "nextElementSiblings" "()Lorg/jsoup/select/Elements;" => element_next_element_siblings;
        instance "previousElementSiblings" "()Lorg/jsoup/select/Elements;" => element_previous_element_siblings;
    ["Lorg/jsoup/select/Elements;"] instance "selectFirst" "(Ljava/lang/String;)Lorg/jsoup/nodes/Element;" => elements_select_first;
    ["Lorg/jsoup/nodes/Document;"]
        instance "clone" "()Lorg/jsoup/nodes/Document;" => document_clone;
        instance "selectXpath" "(Ljava/lang/String;)Lorg/jsoup/select/Elements;" => |vm, args| {
            let doc = doc_of(vm, args[0])?;
            log::warn!("jsoup selectXpath is not supported; returning empty Elements");
            jsoup_elements(vm, doc, Vec::new())
        };
    ["Lorg/jsoup/nodes/Element;"]
        instance "clone" "()Lorg/jsoup/nodes/Element;" => element_clone;
        instance "getAllElements" "()Lorg/jsoup/select/Elements;" => |vm, args| {
            let (doc, id) = element_payload(vm, args[0])?;
            elements_matching(vm, doc, id, true, |_| true)
        };
        instance "html" "(Ljava/lang/String;)Lorg/jsoup/nodes/Element;" => element_set_html;
        instance "is" "(Ljava/lang/String;)Z" => element_is;
        instance "normalName" "()Ljava/lang/String;" => element_normal_name;
        instance "prependElement" "(Ljava/lang/String;)Lorg/jsoup/nodes/Element;" => element_prepend_element;
        instance "tag" "()Lorg/jsoup/parser/Tag;" => element_tag;
    ["Lorg/jsoup/parser/Tag;"]
        instance "normalName" "()Ljava/lang/String;" => |vm, args| {
            let s = jstr(vm, args[0])?;
            Ok(new_str(vm, &s))
        };
    ["Lorg/jsoup/select/Elements;"] instance "removeFirst" "()Ljava/lang/Object;" => elements_remove_first;
};

#[cfg(test)]
mod tests;

#[cfg(test)]
mod ksoup_tests {
    use super::*;

    #[test]
    fn append_updates_every_selected_node_in_the_original_document() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let html = new_str(&mut vm, "<div></div><div></div>");
        let base = new_str(&mut vm, "");
        let doc = jsoup_parse_string(&mut vm, &[html, base]).unwrap();
        let selector = new_str(&mut vm, "div");
        let parents = document_select(&mut vm, &[doc, selector]).unwrap();
        let child = new_str(&mut vm, "<span>child</span>");
        assert_eq!(elements_append(&mut vm, &[parents, child]).unwrap(), parents);
        let selector = new_str(&mut vm, "div > span");
        let children = document_select(&mut vm, &[doc, selector]).unwrap();
        assert_eq!(elements_size(&mut vm, &[children]).unwrap(), JValue::Int(2));
    }

    #[test]
    fn kotlin_defaults_and_explicit_base_use_the_same_selectors() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let receiver = alloc(&mut vm, "Lcom/fleeksoft/ksoup/Ksoup;", Native::Opaque).unwrap();
        let html = new_str(&mut vm, "<iframe src='/episode'></iframe>");
        let base = new_str(&mut vm, "https://fixture.example/title/");
        let selector = new_str(&mut vm, "iframe");
        for (uri, mask, key, expected) in [
            (JValue::Null, 2, "src", "/episode"),
            (base, 0, "abs:src", "https://fixture.example/episode"),
        ] {
            let doc = ksoup_parse(&mut vm, &[receiver, html, uri, JValue::Int(mask), JValue::Null]).unwrap();
            let nodes = ksoup_select(&mut vm, &[doc, selector]).unwrap();
            let first = ksoup_first(&mut vm, &[doc, selector]).unwrap();
            let iterator = ksoup_iterator(&mut vm, &[nodes]).unwrap();
            let item = vm.invoke_virtual_args(iterator, "next", "()Ljava/lang/Object;", vec![]).unwrap();
            assert_eq!(elements_size(&mut vm, &[nodes]).unwrap(), JValue::Int(1));
            for element in [first, item] {
                let name = new_str(&mut vm, key);
                let value = element_attr(&mut vm, &[element, name]).unwrap();
                assert_eq!(jstr(&mut vm, value).unwrap(), expected);
            }
            let attr = new_str(&mut vm, key);
            let result = elements_attr(&mut vm, &[nodes, attr]).unwrap();
            assert_eq!(jstr(&mut vm, result).unwrap(), expected);
        }
    }
}
