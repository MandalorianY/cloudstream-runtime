//! List mutation, indexing, and element operations.

use super::*;

pub(in super::super) fn collections_list_of_single(vm: &mut Vm, args: &[JValue]) -> R {
    let items = if args[0].is_null_ref() {
        Vec::new()
    } else {
        vec![args[0]]
    };
    list_alloc(vm, items)
}

pub(in super::super) fn kotlin_empty_list(vm: &mut Vm, _args: &[JValue]) -> R {
    list_alloc(vm, Vec::new())
}

pub(in super::super) fn collections_reversed(vm: &mut Vm, args: &[JValue]) -> R {
    let mut items = coll_elems(vm, args[0])?;
    items.reverse();
    list_alloc(vm, items)
}

pub(in super::super) fn collections_remove_all(vm: &mut Vm, args: &[JValue]) -> R {
    if !matches!(
        payload(vm, args[0]),
        Some(
            Native::List(_) | Native::PriorityQueue { .. } | Native::Set(_) | Native::ArrayDeque(_)
        )
    ) {
        return remove_matching_iterable(vm, args);
    }
    let values = coll_elems(vm, args[0])?;
    let (kept, removed) = filter_snapshot(vm, values, |vm, value| {
        let result = invoke_one(vm, args[1], value)?;
        Ok(!bool_of(vm, result))
    })?;
    match payload_mut(vm, args[0]) {
        Some(
            Native::List(items)
            | Native::PriorityQueue { items, .. }
            | Native::Set(items)
            | Native::ArrayDeque(items),
        ) => *items = kept,
        _ => return Err(iae(vm, "collection changed during iteration")),
    }
    Ok(JValue::Int(removed as i32))
}

fn remove_matching_iterable(vm: &mut Vm, args: &[JValue]) -> R {
    let iterator = inv_virt(vm, args[0], "iterator", "()Ljava/util/Iterator;", &[])?;
    let mut removed = false;
    for _ in 0..20_000 {
        let has_next = inv_virt(vm, iterator, "hasNext", "()Z", &[])?;
        if !bool_of(vm, has_next) {
            return Ok(JValue::Int(i32::from(removed)));
        }
        let value = inv_virt(vm, iterator, "next", "()Ljava/lang/Object;", &[])?;
        let matched = invoke_one(vm, args[1], value)?;
        if bool_of(vm, matched) {
            inv_virt(vm, iterator, "remove", "()V", &[])?;
            removed = true;
        }
    }
    Err(iae(vm, "collection iteration limit"))
}

pub(in super::super) fn collections_to_list_iterable(vm: &mut Vm, args: &[JValue]) -> R {
    let values = coll_elems(vm, args[0])?;
    list_alloc(vm, values)
}

pub(super) fn list_range(
    vm: &mut Vm,
    args: &[JValue],
    bounds: impl FnOnce(usize, usize) -> (usize, usize),
) -> R {
    let count = int_of(vm, args[1]).max(0) as usize;
    let values = with_elements(vm, args[0], |_, items| {
        let (start, end) = bounds(items.len(), count.min(items.len()));
        items[start..end].to_vec()
    })?;
    list_alloc(vm, values)
}

pub(in super::super) fn collections_take(vm: &mut Vm, args: &[JValue]) -> R {
    list_range(vm, args, |_, n| (0, n))
}

pub(in super::super) fn collections_plus_iterable(vm: &mut Vm, args: &[JValue]) -> R {
    let mut items = coll_elems(vm, args[0])?;
    items.extend(coll_elems(vm, args[1])?);
    if vm.trace_enabled {
        let classes = trace_classes(vm, &items);
        eprintln!("DEXVM_TRACE plus len={} elems=[{classes}]", items.len());
    }
    list_alloc(vm, items)
}

pub(in super::super) fn collections_get_last_index(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(JValue::Int(collection_len(vm, args[0])? as i32 - 1))
}

pub(in super::super) fn collections_plus_obj(vm: &mut Vm, args: &[JValue]) -> R {
    let mut items = coll_elems(vm, args[0])?;
    items.push(args[1]);
    list_alloc(vm, items)
}

pub(in super::super) fn collections_contains(vm: &mut Vm, args: &[JValue]) -> R {
    let items = coll_elems(vm, args[0])?;
    Ok(JValue::Int(i32::from(
        find_equal(vm, items, args[1], false)?.is_some(),
    )))
}

pub(in super::super) fn collections_first(vm: &mut Vm, args: &[JValue]) -> R {
    with_elements(vm, args[0], |_, items| items.first().copied())?.ok_or_else(|| no_such_elem(vm))
}

pub(in super::super) fn collections_first_or_null(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(with_elements(vm, args[0], |_, items| items.first().copied())?.unwrap_or(JValue::Null))
}

pub(in super::super) fn collections_last(vm: &mut Vm, args: &[JValue]) -> R {
    with_elements(vm, args[0], |_, items| items.last().copied())?.ok_or_else(|| no_such_elem(vm))
}

pub(in super::super) fn collections_get_or_null(vm: &mut Vm, args: &[JValue]) -> R {
    let index = int_of(vm, args[1]);
    if index < 0 {
        return Ok(JValue::Null);
    }
    with_elements(vm, args[0], |_, items| {
        items.get(index as usize).copied().unwrap_or(JValue::Null)
    })
}

pub(super) fn collections_to_collection(vm: &mut Vm, args: &[JValue]) -> R {
    let destination = args[1];
    if destination.is_null_ref() {
        return Err(npe(vm));
    }
    let items = coll_elems(vm, args[0])?;
    add_via_guest(vm, destination, items)?;
    Ok(destination)
}

pub(in super::super) fn collections_add_all(vm: &mut Vm, args: &[JValue]) -> R {
    let additions = coll_elems(vm, args[1])?;
    if additions.is_empty() {
        return Ok(JValue::Int(0));
    }
    if vm.trace_enabled {
        let classes = trace_classes(vm, &additions);
        eprintln!("DEXVM_TRACE addAll n={} elems=[{classes}]", additions.len());
    }
    append_elements(vm, args[0], additions)
}

pub(in super::super) fn collections_throw_index_overflow(vm: &mut Vm, _args: &[JValue]) -> R {
    Err(guest_exception(
        vm,
        "Ljava/lang/ArithmeticException;",
        "Index overflow has happened.",
    ))
}

pub(in super::super) fn collections_size_or_default(vm: &mut Vm, args: &[JValue]) -> R {
    let n = collection_len(vm, args[0])? as i32;
    Ok(JValue::Int(if n < 10 { n } else { int_of(vm, args[1]) }))
}

pub(in super::super) fn collections_last_or_null(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(with_elements(vm, args[0], |_, items| items.last().copied())?.unwrap_or(JValue::Null))
}

pub(in super::super) fn collections_list_of_not_null(vm: &mut Vm, args: &[JValue]) -> R {
    let values = if matches!(payload(vm, args[0]), Some(Native::Array(_))) {
        coll_elems(vm, args[0])?
    } else {
        vec![args[0]]
    };
    if vm.trace_enabled {
        let classes = trace_classes(vm, &values);
        eprintln!(
            "DEXVM_TRACE listOfNotNull n={} elems=[{classes}]",
            values.len()
        );
    }
    list_alloc(
        vm,
        values
            .into_iter()
            .filter(|value| !value.is_null_ref())
            .collect(),
    )
}

pub(in super::super) fn collections_single(vm: &mut Vm, args: &[JValue]) -> R {
    match with_elements(vm, args[0], |_, items| {
        (items.len(), items.first().copied())
    })? {
        (1, Some(item)) => Ok(item),
        (0, _) => Err(no_such_elem(vm)),
        _ => Err(iae(vm, "Collection has more than one element.")),
    }
}

pub(in super::super) fn collections_single_or_null(vm: &mut Vm, args: &[JValue]) -> R {
    with_elements(vm, args[0], |_, items| match items {
        [item] => *item,
        _ => JValue::Null,
    })
}

/// `CollectionsKt.reverse(List)` — in-place.
pub(in super::super) fn collections_reverse(vm: &mut Vm, args: &[JValue]) -> R {
    reverse_list(vm, args[0], |vm| iae(vm, "not a mutable list"))
}

/// `CollectionsKt.retainAll(List, Function1)` — keep matching elements.
pub(in super::super) fn collections_retain_all(vm: &mut Vm, args: &[JValue]) -> R {
    let values = coll_elems(vm, args[0])?;
    let (kept, changed) = filter_snapshot(vm, values, |vm, value| {
        let result = invoke_one(vm, args[1], value)?;
        Ok(int_of(vm, result) != 0)
    })?;
    let Some(Native::List(dst)) = payload_mut(vm, args[0]) else {
        return Err(iae(vm, "not a mutable list"));
    };
    *dst = kept;
    Ok(JValue::Int(i32::from(changed)))
}

pub(super) fn add_array(vm: &mut Vm, args: &[JValue]) -> R {
    let values = coll_elems(vm, args[1])?;
    add_via_guest(vm, args[0], values)
}

pub(super) fn minus_first(vm: &mut Vm, args: &[JValue]) -> R {
    let mut items = coll_elems(vm, args[0])?;
    vm.retain_native_values(&items);
    if let Some(index) = find_equal(vm, &items, args[1], false)? {
        items.remove(index);
    }
    list_alloc(vm, items)
}

pub(super) fn collections_minus_iterable(vm: &mut Vm, args: &[JValue]) -> R {
    let collection = vm
        .ensure_class_by_desc("Ljava/util/Collection;")
        .map_err(nat_fatal)?;
    let excluded_class = vm.object_class(args[1]).ok_or_else(|| npe(vm))?;
    let excluded = if vm
        .is_assignable(excluded_class, collection)
        .map_err(nat_fatal)?
    {
        args[1]
    } else {
        let items = coll_elems(vm, args[1])?;
        list_alloc(vm, items)?
    };
    let source = coll_elems(vm, args[0])?;
    let (result, _) = filter_snapshot(vm, source, |vm, item| {
        vm.check_coroutine_deadlines()?;
        let contains = inv_virt(vm, excluded, "contains", "(Ljava/lang/Object;)Z", &[item])?;
        Ok(contains.as_int() == 0)
    })?;
    list_alloc(vm, result)
}
