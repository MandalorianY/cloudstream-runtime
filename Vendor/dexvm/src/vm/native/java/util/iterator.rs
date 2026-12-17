//! java.util.Iterator host shims.

use crate::vm::native::*;

pub(crate) fn iter_has_next(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Iter(k));
    let idx = match &k {
        IterKind::List { idx, .. }
        | IterKind::Set { idx, .. }
        | IterKind::MapEntries { idx, .. }
        | IterKind::MapKeys { idx, .. }
        | IterKind::MapValues { idx, .. } => *idx,
        #[cfg(feature = "jsoup")]
        IterKind::Jsoup { idx, .. } => *idx,
    };
    let len = match &k {
        IterKind::List { list, .. } => match payload(vm, JValue::Obj(*list)) {
            Some(Native::List(items) | Native::ArrayDeque(items)) => items.len(),
            _ => return Err(npe(vm)),
        },
        IterKind::Set { set, .. } => match payload(vm, JValue::Obj(*set)) {
            Some(Native::Set(items)) => items.len(),
            _ => return Err(npe(vm)),
        },
        IterKind::MapEntries { map, .. }
        | IterKind::MapKeys { map, .. }
        | IterKind::MapValues { map, .. } => match payload(vm, JValue::Obj(*map)) {
            Some(Native::Map(entries)) => entries.len(),
            _ => return Err(npe(vm)),
        },
        #[cfg(feature = "jsoup")]
        IterKind::Jsoup { ids, .. } => ids.len(),
    };
    Ok(JValue::Int(i32::from(idx < len)))
}

pub(crate) fn iter_next(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Iter(k));
    let k = k.clone();
    let item = match &k {
        IterKind::List { list, idx } => match payload(vm, JValue::Obj(*list)) {
            Some(Native::List(items) | Native::ArrayDeque(items)) => {
                items.get(*idx).copied().ok_or_else(|| no_such_elem(vm))
            }
            _ => Err(npe(vm)),
        },
        IterKind::Set { set, idx } => match payload(vm, JValue::Obj(*set)) {
            Some(Native::Set(items)) => items.get(*idx).copied().ok_or_else(|| no_such_elem(vm)),
            _ => Err(npe(vm)),
        },
        IterKind::MapEntries { map, idx } => alloc(
            vm,
            "Ljava/util/Map$Entry;",
            Native::MapEntry {
                map: *map,
                idx: *idx,
            },
        ),
        IterKind::MapKeys { map, idx } => match payload(vm, JValue::Obj(*map)) {
            Some(Native::Map(entries)) => entries
                .get(*idx)
                .map(|(k, _)| *k)
                .ok_or_else(|| no_such_elem(vm)),
            _ => Err(npe(vm)),
        },
        IterKind::MapValues { map, idx } => match payload(vm, JValue::Obj(*map)) {
            Some(Native::Map(entries)) => entries
                .get(*idx)
                .map(|(_, v)| *v)
                .ok_or_else(|| no_such_elem(vm)),
            _ => Err(npe(vm)),
        },
        #[cfg(feature = "jsoup")]
        IterKind::Jsoup { doc, ids, idx } => match ids.get(*idx) {
            Some(id) => alloc(
                vm,
                "Lorg/jsoup/nodes/Element;",
                Native::JsoupElement {
                    doc: doc.clone(),
                    id: *id,
                },
            ),
            None => Err(no_such_elem(vm)),
        },
    }?;
    let next_idx = match &k {
        IterKind::List { idx, .. }
        | IterKind::Set { idx, .. }
        | IterKind::MapEntries { idx, .. }
        | IterKind::MapKeys { idx, .. }
        | IterKind::MapValues { idx, .. } => *idx,
        #[cfg(feature = "jsoup")]
        IterKind::Jsoup { idx, .. } => *idx,
    } + 1;
    require_payload!(mut vm, args[0] => n);
    match n {
        Native::Iter(k2) => match k2 {
            IterKind::List { idx: i, .. }
            | IterKind::Set { idx: i, .. }
            | IterKind::MapEntries { idx: i, .. }
            | IterKind::MapKeys { idx: i, .. }
            | IterKind::MapValues { idx: i, .. } => *i = next_idx,
            #[cfg(feature = "jsoup")]
            IterKind::Jsoup { idx: i, .. } => *i = next_idx,
        },
        _ => return Err(npe(vm)),
    }
    Ok(item)
}

pub(crate) fn iter_remove(_vm: &mut Vm, _args: &[JValue]) -> R {
    Err(uoe(_vm, "Iterator.remove"))
}

#[cfg(feature = "jsoup")]
pub(crate) fn abstract_collection_iterator(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::JsoupElements { doc, ids });
    alloc(
        vm,
        "Ljava/util/Iterator;",
        Native::Iter(IterKind::Jsoup {
            doc: doc.clone(),
            ids: ids.clone(),
            idx: 0,
        }),
    )
}

/// Native methods for Ljava/util/Iterator;
pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/util/Iterator;"]
        instance "hasNext" "()Z" => iter_has_next;
        instance "next" "()Ljava/lang/Object;" => iter_next;
        instance "remove" "()V" => iter_remove;
    ["Ljava/util/AbstractCollection;"]
        #[cfg(feature = "jsoup")]
        instance "iterator" "()Ljava/util/Iterator;" => abstract_collection_iterator;
};
