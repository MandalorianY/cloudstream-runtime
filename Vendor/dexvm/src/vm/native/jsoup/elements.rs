//! Operations on guest collections of selected DOM nodes.

use super::*;

pub(super) fn jsoup_element(vm: &mut Vm, doc: JsoupDocRef, id: NodeId) -> R {
    alloc(
        vm,
        "Lorg/jsoup/nodes/Element;",
        Native::JsoupElement { doc, id },
    )
}

pub(super) fn jsoup_elements(vm: &mut Vm, doc: JsoupDocRef, ids: Vec<NodeId>) -> R {
    alloc(
        vm,
        "Lorg/jsoup/select/Elements;",
        Native::JsoupElements { doc, ids },
    )
}

pub(super) fn collection_parents(vm: &mut Vm, a: &[JValue]) -> R {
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

pub(super) fn elements_first(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, ids) = match payload(vm, args[0]) {
        Some(Native::JsoupElements { doc, ids }) => (doc.clone(), ids.clone()),
        _ => return Err(npe(vm)),
    };
    match ids.first() {
        Some(id) => jsoup_element(vm, doc, *id),
        None => Ok(JValue::Null),
    }
}

pub(super) fn elements_get(vm: &mut Vm, args: &[JValue]) -> R {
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

pub(super) fn elements_size(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::JsoupElements { ids, .. });
    Ok(JValue::Int(ids.len() as i32))
}

pub(super) fn elements_is_empty(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::JsoupElements { ids, .. });
    Ok(JValue::Int(i32::from(ids.is_empty())))
}

pub(super) fn elements_text(vm: &mut Vm, args: &[JValue]) -> R {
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

pub(super) fn elements_last(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, ids) = match payload(vm, args[0]) {
        Some(Native::JsoupElements { doc, ids }) => (doc.clone(), ids.clone()),
        _ => return Err(npe(vm)),
    };
    match ids.last() {
        Some(id) => jsoup_element(vm, doc, *id),
        None => Ok(JValue::Null),
    }
}

pub(super) fn elements_each_text(vm: &mut Vm, args: &[JValue]) -> R {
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

pub(super) fn elements_attr(vm: &mut Vm, args: &[JValue]) -> R {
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
            value = if abs {
                jsoup_abs_attr(&doc, &v)
            } else {
                v.to_string()
            };
            break;
        }
    }
    Ok(vm.alloc_string(&value))
}

pub(super) fn elements_each_attr(vm: &mut Vm, args: &[JValue]) -> R {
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
    let items = ids
        .iter()
        .filter_map(|id| node_ref_of(d, *id).attr(&name))
        .map(|raw| {
            let v = if abs {
                jsoup_abs_attr(&doc, &raw)
            } else {
                raw.to_string()
            };
            vm.alloc_string(&v)
        })
        .collect();
    list_alloc(vm, items)
}

pub(super) fn elements_select(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, ids) = match payload(vm, args[0]) {
        Some(Native::JsoupElements { doc, ids }) => (doc.clone(), ids.clone()),
        _ => return Err(npe(vm)),
    };
    let selector = jsoup_first_selector_arg(vm, args)?;
    let d = &*doc.document();
    let mut out = Vec::new();
    if let Some((matcher, needle)) = compile_selector(&selector) {
        for id in ids {
            out.extend(matching_nodes(
                node_ref_of(d, id),
                &matcher,
                needle.as_deref(),
            ));
        }
    }
    jsoup_elements(vm, doc, out)
}

pub(super) fn elements_payload(
    vm: &mut Vm,
    v: JValue,
) -> Result<(JsoupDocRef, Vec<NodeId>), NatErr> {
    require_payload!(vm, v => Native::JsoupElements { doc, ids });
    Ok((doc.clone(), ids.clone()))
}

pub(super) fn elements_init(vm: &mut Vm, args: &[JValue]) -> R {
    let this = args[0].as_obj();
    vm.arena.objects[this as usize].native = Some(Native::JsoupElements {
        doc: JsoupDocRef::new(Document::from("")),
        ids: Vec::new(),
    });
    Ok(JValue::Null)
}

pub(super) fn elements_has_class(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, ids) = elements_payload(vm, args[0])?;
    let cls = jstr(vm, args[1])?;
    let d = &*doc.document();
    let has = ids.iter().any(|id| node_ref_of(d, *id).has_class(&cls));
    Ok(JValue::Int(i32::from(has)))
}

pub(super) fn elements_clone(vm: &mut Vm, args: &[JValue]) -> R {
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

pub(super) fn elements_has_text(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, ids) = elements_payload(vm, args[0])?;
    let d = &*doc.document();
    let has = ids
        .iter()
        .any(|id| !soup_text(node_ref_of(d, *id)).trim().is_empty());
    Ok(JValue::Int(i32::from(has)))
}

pub(super) fn elements_has_attr(vm: &mut Vm, args: &[JValue]) -> R {
    let (doc, ids) = elements_payload(vm, args[0])?;
    let name = jstr(vm, args[1])?;
    let name = name.strip_prefix("abs:").unwrap_or(&name);
    let d = &*doc.document();
    let has = ids.iter().any(|id| node_ref_of(d, *id).has_attr(name));
    Ok(JValue::Int(i32::from(has)))
}

pub(super) fn elements_not(vm: &mut Vm, args: &[JValue]) -> R {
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

pub(super) fn elements_next(vm: &mut Vm, args: &[JValue]) -> R {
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

pub(super) fn elements_select_first(vm: &mut Vm, args: &[JValue]) -> R {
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
