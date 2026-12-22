//! HTML parsing and document-level operations.

use super::*;

/// `Jsoup.parse(html, baseUri)`.
pub(super) fn jsoup_parse_string(vm: &mut Vm, args: &[JValue]) -> R {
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

pub(super) fn ksoup_parse(vm: &mut Vm, args: &[JValue]) -> R {
    if args[0].is_null_ref() {
        return Err(npe(vm));
    }
    let base = if args.get(3).is_some_and(|mask| mask.as_int() & 2 != 0) {
        new_str(vm, "")
    } else {
        args[2]
    };
    parse_document(vm, args[1], base, "Lcom/fleeksoft/ksoup/nodes/Document;")
}

pub(super) fn ksoup_first(vm: &mut Vm, args: &[JValue]) -> R {
    let selector = jsoup_first_selector_arg(vm, args)?;
    let (doc, ids) = document_matches(vm, args[0], &selector)?;
    match ids.first() {
        Some(&id) => alloc(
            vm,
            "Lcom/fleeksoft/ksoup/nodes/Element;",
            Native::JsoupElement { doc, id },
        ),
        None => Ok(JValue::Null),
    }
}

pub(super) fn ksoup_iterator(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::JsoupElements { doc, ids });
    let (doc, ids) = (doc.clone(), ids.clone());
    let mut values = Vec::with_capacity(ids.len());
    for id in ids {
        values.push(alloc(
            vm,
            "Lcom/fleeksoft/ksoup/nodes/Element;",
            Native::JsoupElement {
                doc: doc.clone(),
                id,
            },
        )?);
    }
    let list = list_alloc(vm, values)?;
    list_iterator(vm, &[list])
}

pub(super) fn ksoup_select(vm: &mut Vm, args: &[JValue]) -> R {
    let selector = jsoup_first_selector_arg(vm, args)?;
    let (doc, ids) = document_matches(vm, args[0], &selector)?;
    alloc(
        vm,
        "Lcom/fleeksoft/ksoup/select/Elements;",
        Native::JsoupElements { doc, ids },
    )
}

/// `Jsoup.parse(InputStream, charsetName, baseUri)` consumes an OkHttp body
/// stream. Keep its current cursor and the supplied base URI, since callers
/// such as extensions read `Document.location()` after parsing.
pub(super) fn jsoup_parse_stream(vm: &mut Vm, args: &[JValue]) -> R {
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

pub(super) fn jsoup_parse_body_fragment(vm: &mut Vm, args: &[JValue]) -> R {
    let base = if args.len() > 1 {
        args[1]
    } else {
        new_str(vm, "")
    };
    jsoup_parse_string(vm, &[args[0], base])
}

pub(super) fn doc_of(vm: &mut Vm, v: JValue) -> Result<JsoupDocRef, NatErr> {
    require_payload!(vm, v => n);
    let Some(doc) = doc_of_payload(n) else {
        return Err(npe(vm));
    };
    Ok(doc)
}

pub(super) fn doc_of_payload(n: &Native) -> Option<JsoupDocRef> {
    match n {
        Native::JsoupDoc(doc) => Some(doc.clone()),
        Native::JsoupElement { doc, .. } | Native::JsoupElements { doc, .. } => Some(doc.clone()),
        _ => None,
    }
}

pub(super) fn document_text(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc,) = (doc_of(vm, args[0])?,);
    let document = doc.document();
    let root = document.root();
    let text = soup_text(root);
    Ok(vm.alloc_string(&text))
}

pub(super) fn document_location(vm: &mut Vm, args: &[JValue]) -> R {
    let doc = doc_of(vm, args[0])?;
    Ok(vm.alloc_string(doc.base.as_deref().unwrap_or("")))
}

pub(super) fn document_title(vm: &mut Vm, args: &[JValue]) -> R {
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

/// The parser resolves the first HTML base element against the response URL.
pub(super) fn jsoup_base_uri(doc: &JsoupDocRef) -> String {
    if let Some(value) = doc.override_base.borrow().as_ref() {
        return value.clone();
    }
    let location = doc.base.as_deref().unwrap_or("");
    match doc.html_base() {
        Some(base) => http_resolve(location, base.trim()),
        None => location.to_owned(),
    }
}

pub(super) fn jsoup_abs_attr(doc: &JsoupDocRef, raw: &str) -> String {
    let base = jsoup_base_uri(doc);
    let raw = raw.trim();
    if doc.base.is_some() && !has_uri_scheme(&base) && !has_uri_scheme(raw) {
        return String::new();
    }
    http_resolve(&base, raw)
}

pub(super) fn fragment_first_element(doc: &Document) -> Option<NodeId> {
    doc.html_root().element_children().first().map(|n| n.id)
}

pub(super) fn parser_factory(vm: &mut Vm, _args: &[JValue]) -> R {
    opaque_object(vm, "Lorg/jsoup/parser/Parser;")
}

pub(super) fn document_body(vm: &mut Vm, args: &[JValue]) -> R {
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

pub(super) fn document_head(vm: &mut Vm, args: &[JValue]) -> R {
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

pub(super) fn document_create_element(vm: &mut Vm, args: &[JValue]) -> R {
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

pub(super) fn jsoup_clean(vm: &mut Vm, args: &[JValue]) -> R {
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

pub(super) fn document_by_attribute(vm: &mut Vm, args: &[JValue]) -> R {
    let doc = doc_of(vm, args[0])?;
    let name = jstr(vm, args[1])?.trim().to_ascii_lowercase();
    if name.is_empty() {
        return Err(iae(vm, "empty attribute name"));
    }
    let ids = doc
        .document()
        .root()
        .descendants()
        .into_iter()
        .filter(|node| node.is_element() && node.has_attr(&name))
        .map(|node| node.id)
        .collect();
    jsoup_elements(vm, doc, ids)
}

pub(super) fn document_get_element_by_id(vm: &mut Vm, args: &[JValue]) -> R {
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

pub(super) fn document_set_base_uri(vm: &mut Vm, args: &[JValue]) -> R {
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

pub(super) fn document_clone(vm: &mut Vm, args: &[JValue]) -> R {
    let doc = doc_of(vm, args[0])?;
    let html = doc.document().html().to_string();
    let mut nd = JsoupDocRef::from_html(html, &vm.document_cache);
    nd.base = doc.base.clone();
    *nd.override_base.borrow_mut() = Some(jsoup_base_uri(&doc));
    alloc(vm, "Lorg/jsoup/nodes/Document;", Native::JsoupDoc(nd))
}
