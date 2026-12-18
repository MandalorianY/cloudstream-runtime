//! Editing nodes and collections in the underlying document.

use super::*;

pub(super) fn unwrap_element(vm: &mut Vm, a: &[JValue]) -> R {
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
    let Some(id) = first else {
        return Ok(JValue::Null);
    };
    let d = doc.document();
    let node = node_ref_of(&d, id);
    if node.is_text() {
        return textnode_alloc(vm, node.text().as_ref());
    }
    jsoup_element(vm, doc.clone(), id)
}

pub(super) fn elements_remove(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, ids) = elements_payload(vm, args[0])?;
    let d = &*doc.mutable_document();
    for id in &ids {
        node_ref_of(d, *id).remove_from_parent();
    }
    Ok(args[0])
}

pub(super) fn element_set_attr(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let name = jstr(vm, args[1])?;
    let value = jstr(vm, args[2])?;
    node_ref_of(&doc.mutable_document(), id).set_attr(&name, &value);
    Ok(args[0])
}

pub(super) fn elements_set_attr(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, ids) = elements_payload(vm, args[0])?;
    let name = jstr(vm, args[1])?;
    let value = jstr(vm, args[2])?;
    let d = &*doc.mutable_document();
    for id in &ids {
        node_ref_of(d, *id).set_attr(&name, &value);
    }
    Ok(args[0])
}

pub(super) fn elements_prepend(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, ids) = elements_payload(vm, args[0])?;
    let html = jstr(vm, args[1])?;
    let d = &*doc.mutable_document();
    for id in &ids {
        node_ref_of(d, *id).prepend_html(html.as_str());
    }
    Ok(args[0])
}

pub(super) fn element_append(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let html = jstr(vm, args[1])?;
    node_ref_of(&doc.mutable_document(), id).append_html(html.as_str());
    Ok(args[0])
}

pub(super) fn element_prepend(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let html = jstr(vm, args[1])?;
    node_ref_of(&doc.mutable_document(), id).prepend_html(html.as_str());
    Ok(args[0])
}

pub(super) fn element_replace_with(vm: &mut Vm, args: &[JValue]) -> R {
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

pub(super) fn element_set_html(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, id) = element_payload(vm, args[0])?;
    let html = jstr(vm, args[1])?;
    node_ref_of(&doc.mutable_document(), id).set_html(html.as_str());
    Ok(args[0])
}

pub(super) fn element_prepend_element(vm: &mut Vm, args: &[JValue]) -> R {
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

pub(super) fn elements_remove_first(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, ids) = elements_payload(vm, args[0])?;
    match ids.first() {
        Some(id) => {
            node_ref_of(&doc.mutable_document(), *id).remove_from_parent();
            jsoup_element(vm, doc, *id)
        }
        None => Ok(JValue::Null),
    }
}

pub(super) fn elements_append(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, ids) = elements_payload(vm, args[0])?;
    let html = jstr(vm, args[1])?;
    vm.execution
        .check_allocation(ids.len().saturating_mul(html.len().saturating_add(64)))
        .map_err(nat_fatal)?;
    if !ids.is_empty() && !html.is_empty() {
        let document = doc.mutable_document();
        for id in ids {
            vm.execution.check().map_err(nat_fatal)?;
            node_ref_of(&document, id).append_html(html.as_str());
        }
    }
    Ok(args[0])
}
