//! Associative collection operations and Kotlin map defaults.

use super::*;

pub(in super::super) fn setskt_plus(vm: &mut Vm, args: &[JValue]) -> R {
    let mut values = coll_elems(vm, args[0])?;
    extend_unique(vm, &mut values, [args[1]])?;
    set_alloc(vm, values)
}

pub(in super::super) fn mapskt_map_capacity(vm: &mut Vm, args: &[JValue]) -> R {
    let expected = int_of(vm, args[0]);
    let capacity = if expected < 3 {
        expected + 1
    } else if expected < 1_073_741_824 {
        expected / 3 * 4 + 1
    } else {
        i32::MAX
    };
    Ok(JValue::Int(capacity))
}

pub(in super::super) fn setskt_to_set(vm: &mut Vm, args: &[JValue]) -> R {
    let values = ordered_unique(vm, args[0])?;
    set_alloc(vm, values)
}

pub(super) fn sorted_set_of(vm: &mut Vm, args: &[JValue]) -> R {
    let set = alloc(vm, "Ljava/util/TreeSet;", Native::Set(Vec::new()))?;
    vm.retain_native_values(&[set]);
    set_add_all(vm, &[set, args[0]])?;
    Ok(set)
}

pub(super) fn set_of_not_null(vm: &mut Vm, args: &[JValue]) -> R {
    let mut values = ordered_unique(vm, args[0])?;
    values.retain(|v| !v.is_null_ref());
    alloc(vm, "Ljava/util/LinkedHashSet;", Native::Set(values))
}

pub(super) fn linked_set_of(vm: &mut Vm, args: &[JValue]) -> R {
    let values = ordered_unique(vm, args[0])?;
    alloc(vm, "Ljava/util/LinkedHashSet;", Native::Set(values))
}

pub(in super::super) fn ordered_unique(
    vm: &mut Vm,
    collection: JValue,
) -> Result<Vec<JValue>, NatErr> {
    let values = coll_elems(vm, collection)?;
    vm.retain_native_values(&values);
    let mut unique = Vec::new();
    extend_unique(vm, &mut unique, values)?;
    Ok(unique)
}

pub(super) fn grouping_each_count(vm: &mut Vm, args: &[JValue]) -> R {
    let grouping = args[0];
    let iterator = inv_virt(
        vm,
        grouping,
        "sourceIterator",
        "()Ljava/util/Iterator;",
        &[],
    )?;
    vm.retain_native_values(&[iterator]);
    let values = crate::vm::native::java::iterator_elems(vm, iterator)?;
    vm.retain_native_values(&values);
    let mut counts = Vec::new();
    for value in values {
        let key = inv_virt(
            vm,
            grouping,
            "keyOf",
            "(Ljava/lang/Object;)Ljava/lang/Object;",
            &[value],
        )?;
        vm.retain_native_values(&[key]);
        match KeyPolicy::Hashed.position(vm, &counts, key)? {
            Some(index) => counts[index].1 = JValue::Int(counts[index].1.as_int() + 1),
            None => counts.push((key, JValue::Int(1))),
        }
    }
    for (_, count) in &mut counts {
        *count = box_value::<i32>(vm, count.as_int())?;
    }
    alloc(vm, "Ljava/util/LinkedHashMap;", Native::Map(counts))
}

pub(in super::super) fn mapskt_map_of(vm: &mut Vm, args: &[JValue]) -> R {
    let pairs = coll_elems(vm, args[0])?;
    let map = alloc(vm, "Ljava/util/LinkedHashMap;", Native::Map(Vec::new()))?;
    put_pairs(vm, map, pairs)?;
    Ok(map)
}

pub(super) fn put_pairs(vm: &mut Vm, map: JValue, pairs: Vec<JValue>) -> Result<(), NatErr> {
    for pair in pairs {
        let (key, value) = match payload(vm, pair) {
            Some(Native::Pair(key, value)) => (*key, *value),
            _ => return Err(iae(vm, "mapOf element is not a Pair")),
        };
        inv_virt(
            vm,
            map,
            "put",
            "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
            &[key, value],
        )?;
    }
    Ok(())
}

pub(in super::super) fn mapskt_to_list(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Map(entries));
    let entries = entries.clone();
    let mut pairs = Vec::with_capacity(entries.len());
    for (key, value) in entries {
        pairs.push(alloc(vm, "Lkotlin/Pair;", Native::Pair(key, value))?);
    }
    list_alloc(vm, pairs)
}

pub(in super::super) fn collections_intersect(vm: &mut Vm, args: &[JValue]) -> R {
    let first = coll_elems(vm, args[0])?;
    let second = coll_elems(vm, args[1])?;
    let mut out = Vec::new();
    for value in first {
        if contains_key_value(vm, &second, value)? && !contains_key_value(vm, &out, value)? {
            out.push(value);
        }
    }
    set_alloc(vm, out)
}

pub(in super::super) fn collections_union(vm: &mut Vm, args: &[JValue]) -> R {
    let mut out = Vec::new();
    for source in [args[0], args[1]] {
        for value in coll_elems(vm, source)? {
            if !contains_key_value(vm, &out, value)? {
                out.push(value);
            }
        }
    }
    set_alloc(vm, out)
}

pub(in super::super) fn setskt_set_of_single(vm: &mut Vm, args: &[JValue]) -> R {
    if args[0].is_null_ref() {
        set_alloc(vm, Vec::new())
    } else {
        set_alloc(vm, vec![args[0]])
    }
}

pub(in super::super) fn setskt_plus_iterable(vm: &mut Vm, args: &[JValue]) -> R {
    let mut values = coll_elems(vm, args[0])?;
    let extra = coll_elems(vm, args[1])?;
    extend_unique(vm, &mut values, extra)?;
    set_alloc(vm, values)
}

pub(in super::super) fn setskt_minus_iterable(vm: &mut Vm, args: &[JValue]) -> R {
    let remove = coll_elems(vm, args[1])?;
    let values = coll_elems(vm, args[0])?;
    let (kept, _) = filter_snapshot(vm, values, |vm, value| {
        Ok(!contains_key_value(vm, &remove, value)?)
    })?;
    set_alloc(vm, kept)
}

pub(in super::super) fn setskt_minus_elem(vm: &mut Vm, args: &[JValue]) -> R {
    let values = coll_elems(vm, args[0])?;
    let (kept, _) = filter_snapshot(vm, values, |vm, value| {
        Ok(!java_equals(vm, value, args[1])?)
    })?;
    set_alloc(vm, kept)
}

// kotlin.collections.MapsKt audit-gap bridges
// ---------------------------------------------------------------------------

pub(super) const MAP_WITH_DEFAULT: &str = "Lkotlin/collections/MapWithDefault;";

pub(in super::super) fn mapskt_get_value(vm: &mut Vm, args: &[JValue]) -> R {
    let map = args[0];
    let key = &args[1..2];
    let JValue::Obj(receiver) = map else {
        return Err(npe(vm));
    };
    // Guest wrappers load this interface before their instances can exist.
    let default = vm
        .intern_map
        .get(MAP_WITH_DEFAULT)
        .and_then(|id| vm.class_by_desc.get(id))
        .copied();
    let class = vm.arena.objects[receiver as usize].class;
    if let Some(default) = default {
        if vm.is_assignable(class, default).map_err(nat_fatal)? {
            return inv_virt(
                vm,
                map,
                "getOrImplicitDefault",
                "(Ljava/lang/Object;)Ljava/lang/Object;",
                key,
            );
        }
    }

    let value = inv_virt(
        vm,
        map,
        "get",
        "(Ljava/lang/Object;)Ljava/lang/Object;",
        key,
    )?;
    if !value.is_null_ref() {
        return Ok(value);
    }
    let present = inv_virt(vm, map, "containsKey", "(Ljava/lang/Object;)Z", key)?;
    if bool_of(vm, present) {
        return Ok(value);
    }
    Err(guest_exception(
        vm,
        "Ljava/util/NoSuchElementException;",
        "Key is missing in the map.",
    ))
}

pub(super) fn mapskt_minus_key(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Map(entries));
    let mut copy = entries.clone();
    if let Some(i) = KeyPolicy::Equality.position(vm, &copy, args[1])? {
        copy.remove(i);
    }
    alloc(vm, "Ljava/util/LinkedHashMap;", Native::Map(copy))
}

pub(super) fn map_plus<const PAIR: bool>(vm: &mut Vm, args: &[JValue]) -> R {
    let mut entries = require_payload!(vm, args[0] => Native::Map(entries) => entries.clone());
    if PAIR {
        let Some(Native::Pair(key, value)) = payload(vm, args[1]) else {
            return Err(iae(vm, "plus element is not a Pair"));
        };
        KeyPolicy::Equality.merge(vm, &mut entries, [(*key, *value)])?;
    } else {
        require_payload!(vm, args[1] => Native::Map(extra));
        KeyPolicy::Equality.merge(vm, &mut entries, extra.clone())?;
    }
    alloc(vm, "Ljava/util/LinkedHashMap;", Native::Map(entries))
}

pub(in super::super) fn mapskt_to_mutable_map(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Map(entries));
    let entries = entries.clone();
    alloc(vm, "Ljava/util/LinkedHashMap;", Native::Map(entries))
}

pub(in super::super) fn mapskt_map_of_single(vm: &mut Vm, args: &[JValue]) -> R {
    let (key, value) = match payload(vm, args[0]) {
        Some(Native::Pair(key, value)) => (*key, *value),
        _ => return Err(iae(vm, "mapOf element is not a Pair")),
    };
    alloc(
        vm,
        "Ljava/util/LinkedHashMap;",
        Native::Map(vec![(key, value)]),
    )
}

pub(in super::super) fn mapskt_sorted_map_of(vm: &mut Vm, args: &[JValue]) -> R {
    let pairs = coll_elems(vm, args[0])?;
    let mut entries = Vec::with_capacity(pairs.len());
    for pair in pairs {
        match payload(vm, pair) {
            Some(Native::Pair(key, value)) => entries.push((*key, *value)),
            _ => return Err(iae(vm, "mapOf element is not a Pair")),
        }
    }
    entries.sort_by(|(a, _), (b, _)| java_cmp(vm, *a, *b).unwrap_or(Ordering::Equal));
    alloc(vm, "Ljava/util/TreeMap;", Native::Map(entries))
}

// kotlin.collections.ArrayDeque audit-gap bridges
// ---------------------------------------------------------------------------
