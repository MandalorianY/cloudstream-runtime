//! Guest element and node access, traversal and payload conversion.

use super::*;

/// jsoup Element.text(): descendant text with script/style content dropped,
/// each text node trimmed and joined by a single space.
pub(super) fn soup_text(node: NodeRef) -> String {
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

fn element_parts(vm: &mut Vm, value: JValue) -> Result<(JsoupDocRef, NodeId), NatErr> {
    let doc = doc_of(vm, value)?;
    let id = payload(vm, value)
        .and_then(element_id_of)
        .ok_or_else(|| npe(vm))?;
    Ok((doc, id))
}

pub(super) fn element_id_of(n: &Native) -> Option<NodeId> {
    match n {
        Native::JsoupElement { id, .. } => Some(*id),
        Native::JsoupDoc(doc) => Some(doc.document().root().id),
        _ => None,
    }
}

pub(super) fn element_text(vm: &mut Vm, args: &[JValue]) -> R {
    let doc = doc_of(vm, args[0])?;
    let payload0 = payload(vm, args[0]);
    let id = payload0.and_then(element_id_of).ok_or_else(|| npe(vm))?;
    let d = &*doc.document();
    let node = node_ref_of(d, id);
    Ok(vm.alloc_string(&soup_text(node)))
}

pub(super) fn element_data(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_parts(vm, args[0])?;
    let data = node_ref_of(&doc.document(), id).text().to_string();
    Ok(vm.alloc_string(&data))
}

pub(super) fn element_val(vm: &mut Vm, args: &[JValue]) -> R {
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

pub(super) fn element_attr(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, name) = (doc_of(vm, args[0])?, jsoup_first_selector_arg(vm, args)?);
    let payload0 = payload(vm, args[0]);
    let id = payload0.and_then(element_id_of).ok_or_else(|| npe(vm))?;
    let d = &*doc.document();
    let node = node_ref_of(d, id);
    let (abs, name) = match name.strip_prefix("abs:") {
        Some(n) => (true, n.to_string()),
        None => (false, name),
    };
    let v = node
        .attr(&name)
        .map(|value| {
            if abs {
                jsoup_abs_attr(&doc, &value)
            } else {
                value.to_string()
            }
        })
        .unwrap_or_default();
    Ok(vm.alloc_string(&v))
}

pub(super) fn siblings(vm: &mut Vm, a: &[JValue], index: bool) -> R {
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

pub(super) fn element_children(vm: &mut Vm, args: &[JValue]) -> R {
    let doc = doc_of(vm, args[0])?;
    let payload0 = payload(vm, args[0]);
    let id = payload0.and_then(element_id_of).ok_or_else(|| npe(vm))?;
    let d = &*doc.document();
    let node = node_ref_of(d, id);
    let ids: Vec<dom_query::NodeId> = node.children().iter().map(|c| c.id).collect();
    jsoup_elements(vm, doc, ids)
}

pub(super) fn element_parent(vm: &mut Vm, args: &[JValue]) -> R {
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

pub(super) fn element_parents(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_parts(vm, args[0])?;
    let ids = node_ref_of(&doc.document(), id)
        .ancestors(None)
        .into_iter()
        .filter(|node| node.is_element())
        .map(|node| node.id)
        .collect();
    jsoup_elements(vm, doc, ids)
}

pub(super) fn element_sibling(vm: &mut Vm, args: &[JValue], previous: bool) -> R {
    sibling_as(vm, args, previous, "Lorg/jsoup/nodes/Element;")
}

pub(super) fn sibling_as(vm: &mut Vm, args: &[JValue], previous: bool, class: &str) -> R {
    let (doc, id) = element_parts(vm, args[0])?;
    let sibling = {
        let document = doc.document();
        let node = node_ref_of(&document, id);
        if previous {
            node.prev_element_sibling()
        } else {
            node.next_element_sibling()
        }
        .map(|node| node.id)
    };
    match sibling {
        Some(id) => alloc(vm, class, Native::JsoupElement { doc, id }),
        None => Ok(JValue::Null),
    }
}

pub(super) fn element_abs_url(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, name) = (doc_of(vm, args[0])?, jsoup_first_selector_arg(vm, args)?);
    let payload0 = payload(vm, args[0]);
    let id = payload0.and_then(element_id_of).ok_or_else(|| npe(vm))?;
    let d = &*doc.document();
    let node = node_ref_of(d, id);
    let v = node
        .attr(&name)
        .map(|value| jsoup_abs_attr(&doc, &value))
        .unwrap_or_default();
    Ok(vm.alloc_string(&v))
}

pub(super) fn element_has_attr(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, name) = (doc_of(vm, args[0])?, jsoup_first_selector_arg(vm, args)?);
    let payload0 = payload(vm, args[0]);
    let id = payload0.and_then(element_id_of).ok_or_else(|| npe(vm))?;
    let d = &*doc.document();
    let node = node_ref_of(d, id);
    Ok(JValue::Int(i32::from(node.has_attr(&name))))
}

pub(super) fn element_id_attr(vm: &mut Vm, args: &[JValue]) -> R {
    let doc = doc_of(vm, args[0])?;
    let payload0 = payload(vm, args[0]);
    let id = payload0.and_then(element_id_of).ok_or_else(|| npe(vm))?;
    let d = &*doc.document();
    let node = node_ref_of(d, id);
    Ok(vm.alloc_string(&node.attr("id").unwrap_or_default()))
}

pub(super) fn element_tag_name(vm: &mut Vm, args: &[JValue]) -> R {
    let doc = doc_of(vm, args[0])?;
    let payload0 = payload(vm, args[0]);
    let id = payload0.and_then(element_id_of).ok_or_else(|| npe(vm))?;
    let d = &*doc.document();
    let node = node_ref_of(d, id);
    let tag = node.node_name().unwrap_or_default().to_lowercase();
    Ok(vm.alloc_string(&tag))
}

pub(super) fn element_own_text(vm: &mut Vm, args: &[JValue]) -> R {
    let doc = doc_of(vm, args[0])?;
    let payload0 = payload(vm, args[0]);
    let id = payload0.and_then(element_id_of).ok_or_else(|| npe(vm))?;
    let d = &*doc.document();
    let node = node_ref_of(d, id);
    Ok(vm.alloc_string(node.immediate_text().as_ref()))
}

// Only separate adjacent block children. Rewriting serialized HTML with
// string substitutions would change text, attributes and embedded scripts.

pub(super) fn element_payload(vm: &mut Vm, v: JValue) -> Result<(JsoupDocRef, NodeId), NatErr> {
    let doc = doc_of(vm, v)?;
    let id = payload(vm, v)
        .and_then(element_id_of)
        .ok_or_else(|| npe(vm))?;
    Ok((doc, id))
}

pub(super) fn obj_class_desc(vm: &Vm, v: JValue) -> Option<String> {
    let id = match v {
        JValue::Obj(id) => id,
        _ => return None,
    };
    let o = vm.arena.get(id)?;
    let cl = vm.classes.get(o.class as usize)?;
    Some(vm.str_of(cl.descriptor).to_string())
}

pub(super) fn textnode_alloc(vm: &mut Vm, text: &str) -> R {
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

pub(super) fn whole_text_of(node: NodeRef) -> String {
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

pub(super) fn textnode_init(vm: &mut Vm, args: &[JValue]) -> R {
    let this = args[0].as_obj();
    let s = jstr(vm, args[1])?;
    vm.arena.objects[this as usize].native = Some(Native::Str(s));
    Ok(JValue::Null)
}

pub(super) fn textnode_text(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    Ok(new_str(vm, &s))
}

pub(super) fn jsoup_node_name(vm: &mut Vm, args: &[JValue]) -> R {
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

pub(super) fn element_whole_own_text(vm: &mut Vm, args: &[JValue]) -> R {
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

pub(super) fn element_has_class(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let cls = jstr(vm, args[1])?;
    let has = node_ref_of(&doc.document(), id).has_class(&cls);
    Ok(JValue::Int(i32::from(has)))
}

pub(super) fn element_child(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let idx = int_of(vm, args[1]);
    let document = doc.document();
    let kids = node_ref_of(&document, id).element_children();
    match kids.get(idx as usize) {
        Some(k) => jsoup_element(vm, doc.clone(), k.id),
        None => Err(aioobe(vm, idx, kids.len() as i32)),
    }
}

pub(super) fn element_next_sibling_node(vm: &mut Vm, args: &[JValue]) -> R {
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

pub(super) fn element_text_nodes(vm: &mut Vm, args: &[JValue]) -> R {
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

pub(super) fn element_child_nodes(vm: &mut Vm, args: &[JValue]) -> R {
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

pub(super) fn element_attributes(vm: &mut Vm, args: &[JValue]) -> R {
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

pub(super) fn element_class_names(vm: &mut Vm, args: &[JValue]) -> R {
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

pub(super) fn element_dataset(vm: &mut Vm, args: &[JValue]) -> R {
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

pub(super) fn element_next_element_siblings(vm: &mut Vm, args: &[JValue]) -> R {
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

pub(super) fn element_previous_element_siblings(vm: &mut Vm, args: &[JValue]) -> R {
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

pub(super) fn element_clone(vm: &mut Vm, args: &[JValue]) -> R {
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

pub(super) fn element_normal_name(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let name = node_ref_of(&doc.document(), id)
        .node_name()
        .unwrap_or_default()
        .to_lowercase();
    Ok(new_str(vm, &name))
}

pub(super) fn element_tag(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let name = node_ref_of(&doc.document(), id)
        .node_name()
        .unwrap_or_default()
        .to_lowercase();
    alloc(vm, "Lorg/jsoup/parser/Tag;", Native::Str(name))
}
