//! Kotlin collections bridge registrations.
use crate::vm::native::kotlin::sequences::sequence_as_sequence;
use crate::vm::native::*;
use crate::vm::object::ArrayElement;

pub(super) fn collections_list_of_single(vm: &mut Vm, args: &[JValue]) -> R {
    let items = if args[0].is_null_ref() {
        Vec::new()
    } else {
        vec![args[0]]
    };
    list_alloc(vm, items)
}

pub(super) fn kotlin_empty_list(vm: &mut Vm, _args: &[JValue]) -> R {
    list_alloc(vm, Vec::new())
}

pub(super) fn collections_reversed(vm: &mut Vm, args: &[JValue]) -> R {
    let mut items = coll_elems(vm, args[0])?;
    items.reverse();
    list_alloc(vm, items)
}

pub(super) fn collections_remove_all(vm: &mut Vm, args: &[JValue]) -> R {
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

pub(super) fn collections_to_list_iterable(vm: &mut Vm, args: &[JValue]) -> R {
    let values = coll_elems(vm, args[0])?;
    list_alloc(vm, values)
}

fn collections_sum_int(vm: &mut Vm, args: &[JValue]) -> R {
    with_elements(vm, args[0], |vm, items| {
        items.iter().try_fold(0i32, |sum, &item| {
            (!item.is_null_ref()).then(|| sum.wrapping_add(int_of(vm, item)))
        })
    })?
    .map(JValue::Int)
    .ok_or_else(|| npe(vm))
}

/// Eager operations share traversal; the declared result type chooses the guest wrapper.
pub(super) trait CollectionOutput {
    fn finish(vm: &mut Vm, items: Vec<JValue>) -> R;

    fn sorted<const DESCENDING: bool>(vm: &mut Vm, args: &[JValue]) -> R {
        let mut items = coll_elems(vm, args[0])?;
        sort_snapshot(vm, &mut items, |vm, a, b| {
            if DESCENDING {
                java_cmp(vm, b, a)
            } else {
                java_cmp(vm, a, b)
            }
        })?;
        Self::finish(vm, items)
    }

    fn sorted_with(vm: &mut Vm, args: &[JValue]) -> R {
        let mut items = coll_elems(vm, args[0])?;
        sort_with_comparator(vm, &mut items, args[1])?;
        Self::finish(vm, items)
    }

    fn distinct(vm: &mut Vm, args: &[JValue]) -> R {
        let items = ordered_unique(vm, args[0])?;
        Self::finish(vm, items)
    }

    fn filter_not_null(vm: &mut Vm, args: &[JValue]) -> R {
        let mut items = coll_elems(vm, args[0])?;
        items.retain(|v| !v.is_null_ref());
        Self::finish(vm, items)
    }

    fn flatten(vm: &mut Vm, args: &[JValue]) -> R {
        Self::expand(vm, args, |_, value| Ok(value), None)
    }

    fn expand(
        vm: &mut Vm,
        args: &[JValue],
        map: impl Fn(&mut Vm, JValue) -> R,
        limit: Option<usize>,
    ) -> R {
        let mut out = Vec::new();
        for value in coll_elems(vm, args[0])? {
            let nested = map(vm, value)?;
            out.extend(coll_elems(vm, nested)?);
            if limit.is_some_and(|max| out.len() > max) {
                return Err(iae(vm, "sequence limit"));
            }
        }
        Self::finish(vm, out)
    }

    fn zip(vm: &mut Vm, args: &[JValue]) -> R {
        let left = coll_elems(vm, args[0])?;
        let right = coll_elems(vm, args[1])?;
        let mut out = Vec::with_capacity(left.len().min(right.len()));
        for (x, y) in left.into_iter().zip(right) {
            out.push(match args.get(2) {
                Some(&transform) => invoke_two(vm, transform, x, y)?,
                None => alloc(vm, "Lkotlin/Pair;", Native::Pair(x, y))?,
            });
        }
        Self::finish(vm, out)
    }
}

pub(super) struct ListOutput;
impl CollectionOutput for ListOutput {
    fn finish(vm: &mut Vm, items: Vec<JValue>) -> R {
        list_alloc(vm, items)
    }
}

fn list_range(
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

pub(super) fn collections_take(vm: &mut Vm, args: &[JValue]) -> R {
    list_range(vm, args, |_, n| (0, n))
}

fn trace_classes(vm: &Vm, values: &[JValue]) -> String {
    values
        .iter()
        .map(|value| match value {
            JValue::Obj(id) => vm
                .class_desc_str(vm.arena.objects[*id as usize].class)
                .rsplit('/')
                .next()
                .unwrap_or("?")
                .to_owned(),
            other => format!("{other:?}"),
        })
        .collect::<Vec<_>>()
        .join(",")
}

pub(super) fn collections_plus_iterable(vm: &mut Vm, args: &[JValue]) -> R {
    let mut items = coll_elems(vm, args[0])?;
    items.extend(coll_elems(vm, args[1])?);
    if vm.trace_enabled {
        let classes = trace_classes(vm, &items);
        eprintln!("DEXVM_TRACE plus len={} elems=[{classes}]", items.len());
    }
    list_alloc(vm, items)
}

pub(super) fn collections_get_last_index(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(JValue::Int(collection_len(vm, args[0])? as i32 - 1))
}

fn collections_minus_iterable(vm: &mut Vm, args: &[JValue]) -> R {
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

pub(super) fn arrayskt_reversed_bytes(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Array(ArrayData::Byte(bytes)));
    let reversed = bytes.iter().rev().copied().collect::<Vec<_>>();
    alloc_arr(vm, "B", reversed.len(), || ArrayData::Byte(reversed))
}

pub(super) fn collections_plus_obj(vm: &mut Vm, args: &[JValue]) -> R {
    let mut items = coll_elems(vm, args[0])?;
    items.push(args[1]);
    list_alloc(vm, items)
}

pub(super) fn collections_contains(vm: &mut Vm, args: &[JValue]) -> R {
    let items = coll_elems(vm, args[0])?;
    Ok(JValue::Int(i32::from(
        find_equal(vm, items, args[1], false)?.is_some(),
    )))
}

pub(super) fn collections_first(vm: &mut Vm, args: &[JValue]) -> R {
    with_elements(vm, args[0], |_, items| items.first().copied())?.ok_or_else(|| no_such_elem(vm))
}

pub(super) fn collections_first_or_null(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(with_elements(vm, args[0], |_, items| items.first().copied())?.unwrap_or(JValue::Null))
}

pub(super) fn collections_last(vm: &mut Vm, args: &[JValue]) -> R {
    with_elements(vm, args[0], |_, items| items.last().copied())?.ok_or_else(|| no_such_elem(vm))
}

pub(super) fn collections_get_or_null(vm: &mut Vm, args: &[JValue]) -> R {
    let index = int_of(vm, args[1]);
    if index < 0 {
        return Ok(JValue::Null);
    }
    with_elements(vm, args[0], |_, items| {
        items.get(index as usize).copied().unwrap_or(JValue::Null)
    })
}

fn collections_to_collection(vm: &mut Vm, args: &[JValue]) -> R {
    let destination = args[1];
    if destination.is_null_ref() {
        return Err(npe(vm));
    }
    let items = coll_elems(vm, args[0])?;
    add_via_guest(vm, destination, items)?;
    Ok(destination)
}

pub(super) fn collections_add_all(vm: &mut Vm, args: &[JValue]) -> R {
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

pub(super) fn collections_throw_index_overflow(vm: &mut Vm, _args: &[JValue]) -> R {
    Err(guest_exception(
        vm,
        "Ljava/lang/ArithmeticException;",
        "Index overflow has happened.",
    ))
}

pub(super) fn collections_size_or_default(vm: &mut Vm, args: &[JValue]) -> R {
    let n = collection_len(vm, args[0])? as i32;
    Ok(JValue::Int(if n < 10 { n } else { int_of(vm, args[1]) }))
}

pub(super) fn collections_join_to_string_default(vm: &mut Vm, args: &[JValue]) -> R {
    let items = coll_elems(vm, args[0])?;
    join_to_string_with_items(vm, &items, args)
}

/// Shared joinToString machinery over an explicit item list; `args` carry
/// the trailing `$default` parameters (separator, prefix, postfix, limit,
/// truncated, transform).
fn join_to_string_with_items(vm: &mut Vm, items: &[JValue], args: &[JValue]) -> R {
    let mask = if args.len() > 7 {
        int_of(vm, args[7])
    } else {
        0
    };
    let has = |bit: i32| (mask >> bit) & 1 == 0;
    let separator = if has(0) {
        charseq_of(vm, args[1])?
    } else {
        ", ".to_string()
    };
    let prefix = if has(1) {
        charseq_of(vm, args[2])?
    } else {
        String::new()
    };
    let postfix = if has(2) {
        charseq_of(vm, args[3])?
    } else {
        String::new()
    };
    let limit = if has(3) { int_of(vm, args[4]) } else { -1 };
    let truncated = if has(4) {
        charseq_of(vm, args[5])?
    } else {
        "...".to_string()
    };
    let transform = if has(5) { args[6] } else { JValue::Null };
    if vm.trace_enabled {
        eprintln!(
            "DEXTRACE join_to_string: n={} mask={} sep_null={} first={:?}",
            items.len(),
            mask,
            args[1].is_null_ref(),
            items.first()
        );
    }
    let mut out = String::new();
    out.push_str(&prefix);
    let n = items.len();
    let cut = limit >= 0 && (n as i32) > limit;
    let shown = if cut { limit as usize } else { n };
    for (i, v) in items.iter().take(shown).enumerate() {
        if i > 0 {
            out.push_str(&separator);
        }
        let s = if transform.is_null_ref() {
            to_string_of(vm, *v)?
        } else {
            let r = invoke_one(vm, transform, *v)?;
            charseq_of(vm, r)?
        };
        out.push_str(&s);
    }
    if cut {
        out.push_str(&separator);
        out.push_str(&truncated);
    }
    out.push_str(&postfix);
    Ok(new_str(vm, &out))
}

pub(super) fn setskt_plus(vm: &mut Vm, args: &[JValue]) -> R {
    let mut values = coll_elems(vm, args[0])?;
    extend_unique(vm, &mut values, [args[1]])?;
    set_alloc(vm, values)
}

pub(super) fn mapskt_map_capacity(vm: &mut Vm, args: &[JValue]) -> R {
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

pub(super) fn collections_last_or_null(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(with_elements(vm, args[0], |_, items| items.last().copied())?.unwrap_or(JValue::Null))
}

pub(super) fn sort_with_comparator(
    vm: &mut Vm,
    values: &mut [JValue],
    comparator: JValue,
) -> Result<(), NatErr> {
    vm.check_array_allocation("Ljava/lang/Object;", values.len())
        .map_err(nat_fatal)?;
    let floor = vm.arena.generation;
    let mut collect_at = vm.arena.live_count().saturating_add(1024);
    sort_snapshot(vm, values, |vm, left, right| {
        if vm.arena.live_count() >= collect_at {
            // The input handles predate the sort. Reclaim temporary objects from completed comparisons.
            vm.collect_since(floor, &[]);
            collect_at = vm.arena.live_count().saturating_add(1024);
        }
        let result = guest_compare(vm, comparator, left, right)?;
        Ok(int_of(vm, result).cmp(&0))
    })
}

pub(super) fn setskt_to_set(vm: &mut Vm, args: &[JValue]) -> R {
    let values = ordered_unique(vm, args[0])?;
    set_alloc(vm, values)
}

fn sorted_set_of(vm: &mut Vm, args: &[JValue]) -> R {
    let set = alloc(vm, "Ljava/util/TreeSet;", Native::Set(Vec::new()))?;
    vm.retain_native_values(&[set]);
    set_add_all(vm, &[set, args[0]])?;
    Ok(set)
}

fn linked_set_of(vm: &mut Vm, args: &[JValue]) -> R {
    let values = ordered_unique(vm, args[0])?;
    alloc(vm, "Ljava/util/LinkedHashSet;", Native::Set(values))
}

pub(super) fn ordered_unique(vm: &mut Vm, collection: JValue) -> Result<Vec<JValue>, NatErr> {
    let values = coll_elems(vm, collection)?;
    vm.retain_native_values(&values);
    let mut unique = Vec::new();
    extend_unique(vm, &mut unique, values)?;
    Ok(unique)
}

fn grouping_each_count(vm: &mut Vm, args: &[JValue]) -> R {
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

pub(super) fn collections_list_of_not_null(vm: &mut Vm, args: &[JValue]) -> R {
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

pub(super) fn arrayskt_plus_bytes(vm: &mut Vm, args: &[JValue]) -> R {
    let mut left =
        require_payload!(vm, args[0] => Native::Array(ArrayData::Byte(values)) => values.clone());
    require_payload!(vm, args[1] => Native::Array(ArrayData::Byte(right)));
    left.extend_from_slice(right);
    alloc_arr(vm, "B", left.len(), move || ArrayData::Byte(left))
}

pub(super) fn mapskt_map_of(vm: &mut Vm, args: &[JValue]) -> R {
    let pairs = coll_elems(vm, args[0])?;
    let map = alloc(vm, "Ljava/util/LinkedHashMap;", Native::Map(Vec::new()))?;
    put_pairs(vm, map, pairs)?;
    Ok(map)
}

fn put_pairs(vm: &mut Vm, map: JValue, pairs: Vec<JValue>) -> Result<(), NatErr> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vm::error::JvmError;

    fn get_value(vm: &mut Vm, map: JValue, key: JValue) -> Result<JValue, JvmError> {
        vm.invoke_static(
            "Lkotlin/collections/MapsKt;",
            "getValue",
            "(Ljava/util/Map;Ljava/lang/Object;)Ljava/lang/Object;",
            vec![map, key],
        )
    }

    fn assert_missing(vm: &mut Vm, map: JValue, key: JValue) {
        let Err(JvmError::Uncaught(exception)) = get_value(vm, map, key) else {
            panic!("expected missing map entry");
        };
        let class = vm.object_class(JValue::Obj(exception)).unwrap();
        assert_eq!(vm.class_desc_str(class), "java.util.NoSuchElementException");
    }

    #[test]
    fn maps_get_value_respects_comparators_and_present_nulls() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let agent = vm.alloc_string("user-agent");
        let language = vm.alloc_string("accept-language");
        let title_case = vm.alloc_string("User-Agent");
        let null_title_case = vm.alloc_string("Accept-Language");
        let value = vm.alloc_string("fixture");
        let missing = vm.alloc_string("absent");
        let entries = vec![(agent, value), (language, JValue::Null)];
        let ordinary = alloc(&mut vm, "Ljava/util/LinkedHashMap;", Native::Map(entries)).unwrap();
        assert_eq!(get_value(&mut vm, ordinary, agent).unwrap(), value);
        assert!(get_value(&mut vm, ordinary, language)
            .unwrap()
            .is_null_ref());
        assert_missing(&mut vm, ordinary, title_case);

        let cmp = lazy_string_case_insensitive_order(&mut vm);
        let sorted = vm
            .invoke_static(
                "Lkotlin/collections/MapsKt;",
                "toSortedMap",
                "(Ljava/util/Map;Ljava/util/Comparator;)Ljava/util/SortedMap;",
                vec![ordinary, cmp],
            )
            .unwrap();
        assert_eq!(get_value(&mut vm, sorted, title_case).unwrap(), value);
        assert!(get_value(&mut vm, sorted, null_title_case)
            .unwrap()
            .is_null_ref());
        assert_missing(&mut vm, sorted, missing);
    }

    #[test]
    fn maps_get_value_dispatches_guest_maps_and_the_default_contract() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let map_descriptor = "Lfixture/GuestMap;";
        let default_descriptor = MAP_WITH_DEFAULT;
        let signature = "(Ljava/lang/Object;)Ljava/lang/Object;";
        let methods: [(&str, &str, NativeFn); 3] = [
            (map_descriptor, "get", |_, args| Ok(args[1])),
            (map_descriptor, "getOrImplicitDefault", |vm, _| {
                Ok(new_str(vm, "default"))
            }),
            (default_descriptor, "getOrImplicitDefault", return_void),
        ];
        for (class, name, f) in methods {
            vm.register_native(NativeEntry {
                class,
                name,
                sig: signature,
                instance: true,
                f,
            })
            .unwrap();
        }
        let map = alloc(&mut vm, map_descriptor, Native::Opaque).unwrap();
        let class = vm.object_class(map).unwrap();
        let marker = vm.ensure_class_by_desc(default_descriptor).unwrap();
        let key = vm.alloc_string("computed by get");
        assert_eq!(get_value(&mut vm, map, key).unwrap(), key);
        vm.classes[class as usize].interfaces.push(marker);
        let result = get_value(&mut vm, map, key).unwrap();
        assert_eq!(peek_str(&vm, result), Some("default"));
    }

    #[test]
    fn extrema_keep_the_first_tie_and_return_null_for_empty_inputs() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let empty = list_alloc(&mut vm, Vec::new()).unwrap();
        assert_eq!(
            collections_min_or_null(&mut vm, &[empty]).unwrap(),
            JValue::Null
        );
        let first = vm.alloc_string("same");
        let second = vm.alloc_string("same");
        let list = list_alloc(&mut vm, vec![first, second]).unwrap();
        assert_eq!(collections_max_or_null(&mut vm, &[list]).unwrap(), first);
        assert_eq!(collections_min_or_null(&mut vm, &[list]).unwrap(), first);
    }

    #[test]
    fn maps_put_all_from_iterable_updates_existing_map() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let key = vm.alloc_string("existing");
        let new_key = vm.alloc_string("new");
        let replacement = JValue::Int(2);
        let new_value = JValue::Int(3);
        let map = alloc(
            &mut vm,
            "Ljava/util/LinkedHashMap;",
            Native::Map(vec![(key, JValue::Int(1))]),
        )
        .unwrap();
        let updated = alloc(&mut vm, "Lkotlin/Pair;", Native::Pair(key, replacement)).unwrap();
        let added = alloc(&mut vm, "Lkotlin/Pair;", Native::Pair(new_key, new_value)).unwrap();
        let pairs = list_alloc(&mut vm, vec![updated, added]).unwrap();

        assert_eq!(
            vm.invoke_static(
                "Lkotlin/collections/MapsKt;",
                "putAll",
                "(Ljava/util/Map;Ljava/lang/Iterable;)V",
                vec![map, pairs],
            )
            .unwrap(),
            JValue::Null
        );
        assert!(matches!(
            payload(&vm, map),
            Some(Native::Map(entries)) if entries == &[(key, replacement), (new_key, new_value)]
        ));
    }
}

pub(super) fn mapskt_to_list(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Map(entries));
    let entries = entries.clone();
    let mut pairs = Vec::with_capacity(entries.len());
    for (key, value) in entries {
        pairs.push(alloc(vm, "Lkotlin/Pair;", Native::Pair(key, value))?);
    }
    list_alloc(vm, pairs)
}

// Kotlin clamps both bounds; Java Arrays.copyOfRange rejects invalid ranges.
fn clamped_copy(vm: &mut Vm, args: &[JValue]) -> R {
    let from = int_of(vm, args[1]).max(0) as usize;
    let to = int_of(vm, args[2]).max(0) as usize;
    require_payload!(vm, args[0] => Native::Array(data));
    let end = to.min(data.len());
    let range = from.min(end)..end;
    let (element, copy) = match data {
        ArrayData::Byte(bytes) => ("B", ArrayData::Byte(bytes[range].to_vec())),
        ArrayData::Int(ints) => ("I", ArrayData::Int(ints[range].to_vec())),
        _ => return Err(npe(vm)),
    };
    alloc_arr(vm, element, copy.len(), move || copy)
}

pub(super) fn arrayskt_int_to_list(vm: &mut Vm, args: &[JValue]) -> R {
    let values = require_payload!(vm, args[0] => Native::Array(ArrayData::Int(v)) =>
        v.iter().map(|x| JValue::Int(*x)).collect());
    list_alloc(vm, values)
}

// kotlin.collections audit-gap bridges
// ---------------------------------------------------------------------------

/// Shared random-index picker: `nextInt(n)` through the Random receiver.
pub(super) fn kotlin_random_index(vm: &mut Vm, random: JValue, n: i32) -> Result<i32, NatErr> {
    if n <= 0 {
        return Err(iae(vm, "Random range is empty."));
    }
    let r = inv_virt(vm, random, "nextInt", "(I)I", &[JValue::Int(n)])?;
    Ok(int_of(vm, r).max(0).min(n - 1))
}

pub(super) fn collections_random_or_null(vm: &mut Vm, args: &[JValue]) -> R {
    let items = coll_elems(vm, args[0])?;
    if items.is_empty() {
        return Ok(JValue::Null);
    }
    let index = kotlin_random_index(vm, args[1], items.len() as i32)?;
    Ok(items[index as usize])
}

pub(super) fn collections_sort_with_mut(vm: &mut Vm, args: &[JValue]) -> R {
    let mut values = match payload(vm, args[0]) {
        Some(Native::List(items)) => items.clone(),
        _ => return Err(iae(vm, "not a mutable list")),
    };
    sort_with_comparator(vm, &mut values, args[1])?;
    let Some(Native::List(dst)) = payload_mut(vm, args[0]) else {
        return Err(iae(vm, "not a mutable list"));
    };
    *dst = values;
    Ok(JValue::Null)
}

pub(super) fn collections_max_or_null(vm: &mut Vm, args: &[JValue]) -> R {
    select_extreme(vm, args[0], Ordering::Less, java_cmp, false)
}

pub(super) fn collections_min_or_null(vm: &mut Vm, args: &[JValue]) -> R {
    select_extreme(vm, args[0], Ordering::Greater, java_cmp, false)
}

fn required_extreme<const MAX: bool>(vm: &mut Vm, args: &[JValue]) -> R {
    let order = if MAX {
        Ordering::Less
    } else {
        Ordering::Greater
    };
    let best = select_extreme(vm, args[0], order, java_cmp, true)?;
    if MAX && best.is_null() {
        return Err(no_such_elem(vm));
    }
    Ok(best)
}

pub(super) fn collections_single(vm: &mut Vm, args: &[JValue]) -> R {
    match with_elements(vm, args[0], |_, items| {
        (items.len(), items.first().copied())
    })? {
        (1, Some(item)) => Ok(item),
        (0, _) => Err(no_such_elem(vm)),
        _ => Err(iae(vm, "Collection has more than one element.")),
    }
}

pub(super) fn collections_single_or_null(vm: &mut Vm, args: &[JValue]) -> R {
    with_elements(vm, args[0], |_, items| match items {
        [item] => *item,
        _ => JValue::Null,
    })
}

fn primitive_array<T>(
    vm: &mut Vm,
    source: JValue,
    descriptor: &str,
    convert: impl Fn(&Vm, JValue) -> Option<T>,
    wrap: impl FnOnce(Vec<T>) -> ArrayData,
) -> R {
    let values = with_elements(vm, source, |vm, items| {
        items
            .iter()
            .map(|&item| convert(vm, item))
            .collect::<Option<Vec<_>>>()
    })?
    .ok_or_else(|| npe(vm))?;
    alloc_arr(vm, descriptor, values.len(), move || wrap(values))
}

fn collections_to_boolean_array(vm: &mut Vm, args: &[JValue]) -> R {
    primitive_array(
        vm,
        args[0],
        "Z",
        |vm, v| (!v.is_null_ref()).then(|| bool_of(vm, v)),
        ArrayData::Bool,
    )
}

/// `CollectionsKt.reverse(List)` — in-place.
pub(super) fn collections_reverse(vm: &mut Vm, args: &[JValue]) -> R {
    reverse_list(vm, args[0], |vm| iae(vm, "not a mutable list"))
}

pub(super) fn collections_chunked(vm: &mut Vm, args: &[JValue]) -> R {
    let size = int_of(vm, args[1]);
    if size <= 0 {
        return Err(iae(vm, format!("Size must be greater than zero: {size}")));
    }
    let items = coll_elems(vm, args[0])?;
    let mut out = Vec::new();
    for chunk in items.chunks(size as usize) {
        out.push(list_alloc(vm, chunk.to_vec())?);
    }
    list_alloc(vm, out)
}

/// `CollectionsKt.retainAll(List, Function1)` — keep matching elements.
pub(super) fn collections_retain_all(vm: &mut Vm, args: &[JValue]) -> R {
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

pub(super) fn collections_intersect(vm: &mut Vm, args: &[JValue]) -> R {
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

pub(super) fn collections_union(vm: &mut Vm, args: &[JValue]) -> R {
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

fn shuffled_with_random(vm: &mut Vm, args: &[JValue]) -> R {
    if args[1].is_null_ref() {
        return Err(npe(vm));
    }
    let mut items = coll_elems(vm, args[0])?;
    vm.retain_native_values(&items);
    for i in (1..items.len()).rev() {
        let j = kotlin_random_index(vm, args[1], (i + 1) as i32)?;
        items.swap(i, j as usize);
    }
    list_alloc(vm, items)
}

#[test]
fn seeded_shuffle_matches_java_and_preserves_input_and_rng_position() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let rng = alloc(&mut vm, "Ljava/util/Random;", Native::Random(0)).unwrap();
    vm.invoke_virtual_args(rng, "<init>", "(J)V", vec![JValue::Long(42)])
        .unwrap();
    let items = (0..10).map(JValue::Int).collect::<Vec<_>>();
    let original = list_alloc(&mut vm, items.clone()).unwrap();
    let copy = shuffled_with_random(&mut vm, &[original, rng]).unwrap();
    assert_eq!(coll_elems(&mut vm, original).unwrap(), items);
    assert_eq!(
        coll_elems(&mut vm, copy).unwrap(),
        [4, 6, 2, 1, 7, 9, 8, 5, 3, 0].map(JValue::Int)
    );
    assert_eq!(
        vm.invoke_virtual_args(rng, "nextInt", "()I", vec![])
            .unwrap(),
        JValue::Int(392236186)
    );
    assert_eq!(
        vm.invoke_virtual_args(rng, "nextLong", "()J", vec![])
            .unwrap(),
        JValue::Long(-1782466964123969572)
    );
    assert_eq!(
        vm.invoke_virtual_args(rng, "nextDouble", "()D", vec![])
            .unwrap(),
        JValue::Double(0.36878291341130565)
    );
    assert_eq!(
        vm.invoke_virtual_args(rng, "nextFloat", "()F", vec![])
            .unwrap(),
        JValue::Float(0.275748)
    );
    assert_eq!(
        vm.invoke_virtual_args(rng, "nextBoolean", "()Z", vec![])
            .unwrap(),
        JValue::Int(1)
    );
    let bytes = alloc_arr(&mut vm, "B", 6, || ArrayData::Byte(vec![0; 6])).unwrap();
    vm.invoke_virtual_args(rng, "nextBytes", "([B)V", vec![bytes])
        .unwrap();
    assert!(
        matches!(payload(&vm, bytes), Some(Native::Array(ArrayData::Byte(data))) if data[..] == [17, 0, -78, 118, 84, 87])
    );
    assert_eq!(
        vm.invoke_virtual_args(rng, "nextInt", "()I", vec![])
            .unwrap(),
        JValue::Int(-932429809)
    );
}

pub(super) fn collections_shuffled(vm: &mut Vm, args: &[JValue]) -> R {
    let mut items = coll_elems(vm, args[0])?;
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos()) as u64;
    let mut state = seed
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    for i in (1..items.len()).rev() {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let j = (state % (i as u64 + 1)) as usize;
        items.swap(i, j);
    }
    list_alloc(vm, items)
}

pub(super) fn collections_with_index(vm: &mut Vm, args: &[JValue]) -> R {
    let items = coll_elems(vm, args[0])?;
    let mut out = Vec::new();
    for (index, value) in items.into_iter().enumerate() {
        out.push(alloc(
            vm,
            "Lkotlin/collections/IndexedValue;",
            Native::Pair(JValue::Int(index as i32), value),
        )?);
    }
    list_alloc(vm, out)
}

pub(super) fn collections_binary_search_default(vm: &mut Vm, args: &[JValue]) -> R {
    let items = coll_elems(vm, args[0])?;
    let key = args[1];
    let mask = int_of(vm, args[4]);
    let from = if mask & 2 != 0 {
        0
    } else {
        int_of(vm, args[2]).max(0) as usize
    };
    let to = if mask & 4 != 0 {
        items.len()
    } else {
        int_of(vm, args[3]).max(0) as usize
    };
    let mut lo = from;
    let mut hi = to;
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        match java_cmp(vm, items[mid], key)? {
            Ordering::Less => lo = mid + 1,
            Ordering::Greater => hi = mid,
            Ordering::Equal => {
                let mut first = mid;
                while first > from && java_cmp(vm, items[first - 1], key)? == Ordering::Equal {
                    first -= 1;
                }
                return Ok(JValue::Int(first as i32));
            }
        }
    }
    Ok(JValue::Int(-(lo as i32) - 1))
}

pub(super) fn collections_windowed_default(vm: &mut Vm, args: &[JValue]) -> R {
    let items = coll_elems(vm, args[0])?;
    let size = int_of(vm, args[1]).max(1) as usize;
    let step = int_of(vm, args[2]).max(1) as usize;
    let partial = int_of(vm, args[5]) & 8 != 0 || int_of(vm, args[3]) != 0;
    let mut out = Vec::new();
    let mut i = 0;
    while i < items.len() {
        let end = i + size;
        if end <= items.len() || partial {
            out.push(list_alloc(vm, items[i..end.min(items.len())].to_vec())?);
        }
        i += step;
    }
    list_alloc(vm, out)
}

// Snapshot before boxing: guest allocation can move storage. Preserve the
// primitive wrapper type for callbacks (Byte and Character are not Integer).
fn boxed_prefix<T: ArrayElement + GuestPrimitive>(
    vm: &mut Vm,
    array: JValue,
    limit: usize,
) -> Result<Vec<JValue>, NatErr> {
    require_payload!(vm, array => Native::Array(data));
    let Some(values) = T::slice(data) else {
        return Err(npe(vm));
    };
    let snapshot = values[..limit.min(values.len())].to_vec();
    snapshot
        .into_iter()
        .map(|value| box_value(vm, value))
        .collect()
}

fn join_array<T: ArrayElement + GuestPrimitive>(vm: &mut Vm, args: &[JValue]) -> R {
    let items = boxed_prefix::<T>(vm, args[0], usize::MAX)?;
    join_to_string_with_items(vm, &items, args)
}

fn append_reference_array(vm: &mut Vm, left: JValue, tail: &[JValue]) -> R {
    require_payload!(vm, left => Native::Array(ArrayData::Obj(values)));
    let len = values.len().saturating_add(tail.len());
    let class = vm.object_class(left).ok_or_else(|| npe(vm))?;
    let descriptor = vm.str_of(vm.classes[class as usize].descriptor).to_owned();
    let component = descriptor.strip_prefix('[').ok_or_else(|| npe(vm))?;
    vm.execution.check().map_err(nat_fatal)?;
    vm.check_array_allocation(component, len)
        .map_err(nat_fatal)?;

    // Kotlin copies the left array with its actual JVM class before appending.
    // Validate new stores against that component, not the erased signature.
    let mut component_class = None;
    for (i, &item) in tail.iter().enumerate() {
        if i % 256 == 0 {
            vm.execution.check().map_err(nat_fatal)?;
        }
        if item.is_null_ref() {
            continue;
        }
        let target = match component_class {
            Some(target) => target,
            None => {
                let target = vm.ensure_class_by_desc(component).map_err(nat_fatal)?;
                component_class = Some(target);
                target
            }
        };
        let actual = match item {
            JValue::Obj(id) => vm.arena.get(id).map(|object| object.class),
            _ => None,
        };
        if !matches!(actual, Some(actual) if vm.is_assignable(actual, target).map_err(nat_fatal)?) {
            return Err(NatErr::Throw(vm.throwable_of(
                "Ljava/lang/ArrayStoreException;",
                "incompatible array element",
            )));
        }
    }

    require_payload!(vm, left => Native::Array(ArrayData::Obj(values)));
    let mut result = Vec::with_capacity(len);
    result.extend_from_slice(values);
    result.extend_from_slice(tail);
    Ok(JValue::Obj(vm.arena.alloc(
        class,
        Vec::new(),
        Some(Native::Array(ArrayData::Obj(result))),
    )))
}

pub(super) fn arrayskt_plus_all(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Array(ArrayData::Obj(_)));
    let tail = coll_elems(vm, args[1])?;
    append_reference_array(vm, args[0], &tail)
}

pub(super) fn arrayskt_plus_elem(vm: &mut Vm, args: &[JValue]) -> R {
    append_reference_array(vm, args[0], &args[1..2])
}

#[test]
fn kotlin_array_plus_preserves_the_runtime_array_type_and_checks_stores() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let first = vm.alloc_string("first");
    let second = vm.alloc_string("second");
    let left = object_array(&mut vm, "Ljava/lang/String;", vec![first]).unwrap();
    let rhs_array = object_array(&mut vm, "Ljava/lang/Object;", vec![second]).unwrap();
    let rhs_list = list_alloc(&mut vm, vec![second]).unwrap();
    let class = vm.object_class(left).unwrap();
    let owner = "Lkotlin/collections/ArraysKt;";
    let element = "([Ljava/lang/Object;Ljava/lang/Object;)[Ljava/lang/Object;";
    let array = "([Ljava/lang/Object;[Ljava/lang/Object;)[Ljava/lang/Object;";
    let collection = "([Ljava/lang/Object;Ljava/util/Collection;)[Ljava/lang/Object;";
    for (sig, rhs) in [
        (element, second),
        (array, rhs_array),
        (collection, rhs_list),
    ] {
        let added = vm
            .invoke_static(owner, "plus", sig, vec![left, rhs])
            .unwrap();
        assert_ne!(left, added);
        assert_eq!(vm.object_class(added), Some(class), "{sig}");
        assert!(
            matches!(payload(&vm, added), Some(Native::Array(ArrayData::Obj(values))) if values == &[first, second])
        );
    }

    let wrong = opaque_object(&mut vm, "Ljava/lang/Object;").unwrap();
    let wrong_array = object_array(&mut vm, "Ljava/lang/Object;", vec![second, wrong]).unwrap();
    let wrong_list = list_alloc(&mut vm, vec![second, wrong]).unwrap();
    for (sig, rhs) in [
        (element, wrong),
        (array, wrong_array),
        (collection, wrong_list),
    ] {
        let error = vm
            .invoke_static(owner, "plus", sig, vec![left, rhs])
            .unwrap_err();
        let JvmError::Uncaught(exception) = error else {
            panic!("expected a Java exception: {error}")
        };
        let thrown = vm.object_class(JValue::Obj(exception)).unwrap();
        assert_eq!(vm.class_desc_str(thrown), "java.lang.ArrayStoreException");
    }
    let added_null = vm
        .invoke_static(owner, "plus", element, vec![left, JValue::Null])
        .unwrap();
    assert_eq!(vm.object_class(added_null), Some(class));
    assert!(
        matches!(payload(&vm, added_null), Some(Native::Array(ArrayData::Obj(values))) if values == &[first, JValue::Null])
    );
    assert!(
        matches!(payload(&vm, left), Some(Native::Array(ArrayData::Obj(values))) if values == &[first])
    );
}

pub(super) fn arrayskt_plus_byte_elem(vm: &mut Vm, args: &[JValue]) -> R {
    let mut left =
        require_payload!(vm, args[0] => Native::Array(ArrayData::Byte(values)) => values.clone());
    left.push(int_of(vm, args[1]) as i8);
    alloc_arr(vm, "B", left.len(), move || ArrayData::Byte(left))
}

pub(super) fn arrayskt_sum_int(vm: &mut Vm, args: &[JValue]) -> R {
    let sum = require_payload!(vm, args[0] => Native::Array(ArrayData::Int(values)) =>
        values.iter().copied().fold(0i32, i32::wrapping_add));
    Ok(JValue::Int(sum))
}

fn slice_bounds(vm: &mut Vm, range: JValue) -> Result<(usize, usize), NatErr> {
    require_payload!(vm, range => Native::IntRange(first, last));
    Ok((*first as usize, (i64::from(*last) + 1).max(0) as usize))
}

pub(super) fn arrayskt_slice_obj(vm: &mut Vm, args: &[JValue]) -> R {
    let (first, last) = slice_bounds(vm, args[1])?;
    let slice = with_elements(vm, args[0], |_, items| {
        let end = last.min(items.len());
        items[first.min(end)..end].to_vec()
    })?;
    list_alloc(vm, slice)
}

pub(super) fn arrayskt_slice_array_bytes(vm: &mut Vm, args: &[JValue]) -> R {
    let (first, last) = slice_bounds(vm, args[1])?;
    require_payload!(vm, args[0] => Native::Array(ArrayData::Byte(data)));
    let end = last.min(data.len());
    let slice = data[first.min(end)..end].to_vec();
    alloc_arr(vm, "B", slice.len(), move || ArrayData::Byte(slice))
}

/// Plain and default-argument overloads share the same bounds policy.
fn copy_into<T: ArrayElement>(vm: &mut Vm, args: &[JValue]) -> R {
    let (src, dst) = (args[0], args[1]);
    require_payload!(vm, src => Native::Array(a));
    require_payload!(vm, dst => Native::Array(b));
    let (Some(a), Some(b)) = (T::slice(a), T::slice(b)) else {
        return Err(npe(vm));
    };
    let (src_len, dst_len) = (a.len(), b.len());
    let mask = args.get(5).map_or(0, |&v| int_of(vm, v));
    let index = |i: usize, bit, default| {
        if mask & bit != 0 {
            default
        } else {
            int_of(vm, args[i]).max(0) as usize
        }
    };
    let offset = index(2, 2, 0);
    let start = index(3, 4, 0);
    let end = index(4, 8, src_len).min(src_len);
    let len = end
        .saturating_sub(start)
        .min(dst_len.saturating_sub(offset));
    copy_array_region(vm, src, start, dst, offset, len)?;
    Ok(dst)
}

fn fill_default<T: ArrayElement>(vm: &mut Vm, args: &[JValue], value: JValue) -> R {
    let mask = int_of(vm, args[4]);
    let from = if mask & 2 != 0 {
        0
    } else {
        int_of(vm, args[2]).max(0) as usize
    };
    let to = if mask & 4 != 0 {
        usize::MAX
    } else {
        int_of(vm, args[3]).max(0) as usize
    };
    require_payload!(mut vm, args[0] => Native::Array(data));
    if T::slice(data).is_none() {
        return Err(npe(vm));
    }
    let end = to.min(data.len());
    data.fill(from.min(end)..end, value);
    Ok(JValue::Null)
}

fn boxed_list<T: ArrayElement + GuestPrimitive>(vm: &mut Vm, array: JValue, limit: usize) -> R {
    let items = boxed_prefix::<T>(vm, array, limit)?;
    list_alloc(vm, items)
}

fn arrayskt_take_objects(vm: &mut Vm, args: &[JValue]) -> R {
    let count = usize::try_from(int_of(vm, args[1])).map_err(|_| iae(vm, "negative item count"))?;
    let items = coll_elems(vm, args[0])?;
    list_alloc(vm, items.into_iter().take(count).collect())
}

// kotlin.collections.SetsKt audit-gap bridges
// ---------------------------------------------------------------------------

pub(super) fn setskt_set_of_single(vm: &mut Vm, args: &[JValue]) -> R {
    if args[0].is_null_ref() {
        set_alloc(vm, Vec::new())
    } else {
        set_alloc(vm, vec![args[0]])
    }
}

pub(super) fn setskt_plus_iterable(vm: &mut Vm, args: &[JValue]) -> R {
    let mut values = coll_elems(vm, args[0])?;
    let extra = coll_elems(vm, args[1])?;
    extend_unique(vm, &mut values, extra)?;
    set_alloc(vm, values)
}

pub(super) fn setskt_minus_iterable(vm: &mut Vm, args: &[JValue]) -> R {
    let remove = coll_elems(vm, args[1])?;
    let values = coll_elems(vm, args[0])?;
    let (kept, _) = filter_snapshot(vm, values, |vm, value| {
        Ok(!contains_key_value(vm, &remove, value)?)
    })?;
    set_alloc(vm, kept)
}

pub(super) fn setskt_minus_elem(vm: &mut Vm, args: &[JValue]) -> R {
    let values = coll_elems(vm, args[0])?;
    let (kept, _) = filter_snapshot(vm, values, |vm, value| {
        Ok(!java_equals(vm, value, args[1])?)
    })?;
    set_alloc(vm, kept)
}

// kotlin.collections.MapsKt audit-gap bridges
// ---------------------------------------------------------------------------

const MAP_WITH_DEFAULT: &str = "Lkotlin/collections/MapWithDefault;";

pub(super) fn mapskt_get_value(vm: &mut Vm, args: &[JValue]) -> R {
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

fn mapskt_minus_key(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Map(entries));
    let mut copy = entries.clone();
    if let Some(i) = KeyPolicy::Equality.position(vm, &copy, args[1])? {
        copy.remove(i);
    }
    alloc(vm, "Ljava/util/LinkedHashMap;", Native::Map(copy))
}

fn map_plus<const PAIR: bool>(vm: &mut Vm, args: &[JValue]) -> R {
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

pub(super) fn mapskt_to_mutable_map(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Map(entries));
    let entries = entries.clone();
    alloc(vm, "Ljava/util/LinkedHashMap;", Native::Map(entries))
}

pub(super) fn mapskt_map_of_single(vm: &mut Vm, args: &[JValue]) -> R {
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

pub(super) fn mapskt_sorted_map_of(vm: &mut Vm, args: &[JValue]) -> R {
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

pub(super) fn arraydeque_init(vm: &mut Vm, args: &[JValue]) -> R {
    let items = if args.len() > 1 && !args[1].is_null() {
        coll_elems(vm, args[1]).unwrap_or_default()
    } else {
        Vec::new()
    };
    let JValue::Obj(id) = args[0] else {
        return Err(npe(vm));
    };
    vm.arena.objects[id as usize].native = Some(Native::ArrayDeque(items));
    Ok(JValue::Null)
}
pub(super) fn arraydeque_set(vm: &mut Vm, args: &[JValue]) -> R {
    let i = int_of(vm, args[1]);
    let value = args[2];
    require_payload!(mut vm, args[0] => Native::ArrayDeque(items));
    match items.get_mut(i as usize) {
        Some(slot) => {
            let old = *slot;
            *slot = value;
            Ok(old)
        }
        None => Err(ioobe(vm, i)),
    }
}
fn arraydeque_get(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::ArrayDeque(items));
    let index = int_of(vm, args[1]);
    items
        .get(index as usize)
        .copied()
        .ok_or_else(|| ioobe(vm, index))
}

fn arraydeque_iterator(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::ArrayDeque(_));
    let list = args[0].as_obj();
    alloc(
        vm,
        "Ljava/util/Iterator;",
        Native::Iter(IterKind::List { list, idx: 0 }),
    )
}

fn remove_last(vm: &mut Vm, list: JValue, nullable: bool) -> R {
    match collection_len(vm, list)? {
        0 if nullable => Ok(JValue::Null),
        0 => Err(no_such_elem(vm)),
        len => list_remove_at(vm, &[list, JValue::Int((len - 1) as i32)]),
    }
}

fn arrays_require_no_nulls(vm: &mut Vm, args: &[JValue]) -> R {
    if with_elements(vm, args[0], |_, values| {
        values.iter().any(JValue::is_null_ref)
    })? {
        return Err(iae(vm, "null element in array"));
    }
    Ok(args[0])
}

fn double_extreme(vm: &mut Vm, source: JValue, max: bool) -> Result<Option<f64>, NatErr> {
    with_elements(vm, source, |vm, items| {
        items
            .iter()
            .map(|&item| double_of(vm, item))
            .reduce(|a, b| {
                if a.is_nan() || b.is_nan() {
                    f64::NAN
                } else if a == 0.0 && b == 0.0 {
                    // Kotlin orders -0.0 below +0.0, independent of operand order.
                    f64::from_bits(if max {
                        a.to_bits() & b.to_bits()
                    } else {
                        a.to_bits() | b.to_bits()
                    })
                } else if max {
                    a.max(b)
                } else {
                    a.min(b)
                }
            })
    })
}

fn collections_max_double_or_null(vm: &mut Vm, args: &[JValue]) -> R {
    match double_extreme(vm, args[0], true)? {
        Some(value) => box_value::<f64>(vm, value),
        None => Ok(JValue::Null),
    }
}

fn add_array(vm: &mut Vm, args: &[JValue]) -> R {
    let values = coll_elems(vm, args[1])?;
    add_via_guest(vm, args[0], values)
}

fn adjacent_pairs(vm: &mut Vm, args: &[JValue]) -> R {
    let mut out = Vec::new();
    for pair in coll_elems(vm, args[0])?.windows(2) {
        out.push(alloc(vm, "Lkotlin/Pair;", Native::Pair(pair[0], pair[1]))?);
    }
    list_alloc(vm, out)
}

fn average_int(vm: &mut Vm, args: &[JValue]) -> R {
    with_elements(vm, args[0], |vm, values| {
        let sum: f64 = values.iter().map(|&v| f64::from(int_of(vm, v))).sum();
        JValue::Double(sum / values.len() as f64)
    })
}

fn select_extreme(
    vm: &mut Vm,
    collection: JValue,
    replace_on: Ordering,
    compare: impl Fn(&mut Vm, JValue, JValue) -> Result<Ordering, NatErr>,
    required: bool,
) -> R {
    let snapshot = coll_elems(vm, collection)?;
    vm.retain_native_values(&snapshot);
    let mut values = snapshot.into_iter();
    let Some(mut best) = values.next() else {
        return if required {
            Err(no_such_elem(vm))
        } else {
            Ok(JValue::Null)
        };
    };
    for value in values {
        if compare(vm, best, value)? == replace_on {
            best = value;
        }
    }
    Ok(best)
}

fn extreme<const MAX: bool>(vm: &mut Vm, args: &[JValue]) -> R {
    let replace_on = if MAX {
        Ordering::Less
    } else {
        Ordering::Greater
    };
    select_extreme(
        vm,
        args[0],
        replace_on,
        |vm, best, value| {
            let cmp = guest_compare(vm, args[1], best, value)?;
            Ok(int_of(vm, cmp).cmp(&0))
        },
        false,
    )
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Lkotlin/collections/ArrayDeque;"]
        instance "removeLastOrNull" "()Ljava/lang/Object;" => |vm, args| {
            require_payload!(mut vm, args[0] => Native::ArrayDeque(items));
            Ok(items.pop().unwrap_or(JValue::Null))
        };
    ["Lkotlin/collections/CollectionsKt;"]
        static "addAll" "(Ljava/util/Collection;[Ljava/lang/Object;)Z" => rooted_native!(add_array);
        static "averageOfInt" "(Ljava/lang/Iterable;)D" => average_int;
        static "zipWithNext" "(Ljava/lang/Iterable;)Ljava/util/List;" => adjacent_pairs;
        static "maxWithOrNull" "(Ljava/lang/Iterable;Ljava/util/Comparator;)Ljava/lang/Object;" => extreme::<true>;
    ["Lkotlin/sequences/SequencesKt;"]
        static "minWithOrNull" "(Lkotlin/sequences/Sequence;Ljava/util/Comparator;)Ljava/lang/Object;" => extreme::<false>;
    ["Lkotlin/collections/ArraysKt;"] static "toMutableList" "([C)Ljava/util/List;" => |vm, a| boxed_list::<u16>(vm, a[0], usize::MAX);
    ["Lkotlin/collections/CollectionsKt;"]
        static "maxOrNull" "(Ljava/lang/Iterable;)Ljava/lang/Double;" => collections_max_double_or_null;
        static "sumOfInt" "(Ljava/lang/Iterable;)I" => rooted_native!(collections_sum_int);
    ["Lkotlin/collections/ArraysKt;"]
        static "filterNotNull" "([Ljava/lang/Object;)Ljava/util/List;" => ListOutput::filter_not_null;
        static "requireNoNulls" "([Ljava/lang/Object;)[Ljava/lang/Object;" => arrays_require_no_nulls;
    ["Lkotlin/collections/CollectionsKt;"]
        static "addAll" "(Ljava/util/Collection;Lkotlin/sequences/Sequence;)Z" => rooted_native!(collections_add_all);
        static "removeLast" "(Ljava/util/List;)Ljava/lang/Object;" => |vm, args| remove_last(vm, args[0], false);
        static "removeLastOrNull" "(Ljava/util/List;)Ljava/lang/Object;" => |vm, args| remove_last(vm, args[0], true);
        static "listOf" "([Ljava/lang/Object;)Ljava/util/List;" => collections_to_list_iterable;
        static "listOf" "(Ljava/lang/Object;)Ljava/util/List;" => collections_list_of_single;
        static "mutableListOf" "([Ljava/lang/Object;)Ljava/util/List;" => collections_to_list_iterable;
        static "emptyList" "()Ljava/util/List;" => kotlin_empty_list;
        static "createListBuilder" ["()Ljava/util/List;", "(I)Ljava/util/List;"] => kotlin_empty_list;
        static "build" "(Ljava/util/List;)Ljava/util/List;" => return_first;
        static "plus" "(Ljava/util/Collection;Lkotlin/sequences/Sequence;)Ljava/util/List;" => collections_plus_iterable;
        static "plus" "(Ljava/util/Collection;Ljava/lang/Iterable;)Ljava/util/List;" => collections_plus_iterable;
        static "plus" "(Ljava/util/Collection;Ljava/lang/Object;)Ljava/util/List;" => collections_plus_obj;
        static "minus" "(Ljava/lang/Iterable;Ljava/lang/Iterable;)Ljava/util/List;" => collections_minus_iterable;
        static "contains" "(Ljava/lang/Iterable;Ljava/lang/Object;)Z" => collections_contains;
        static "first" ["(Ljava/lang/Iterable;)Ljava/lang/Object;", "(Ljava/util/List;)Ljava/lang/Object;"] => collections_first;
        static "firstOrNull" "(Ljava/util/List;)Ljava/lang/Object;" => collections_first_or_null;
        static "last" "(Ljava/util/List;)Ljava/lang/Object;" => collections_last;
        static "getOrNull" "(Ljava/util/List;I)Ljava/lang/Object;" => collections_get_or_null;
        static "toMutableList" "(Ljava/util/Collection;)Ljava/util/List;" => collections_to_list_iterable;
        static "addAll" "(Ljava/util/Collection;Ljava/lang/Iterable;)Z" => rooted_native!(collections_add_all);
        static "toCollection" "(Ljava/lang/Iterable;Ljava/util/Collection;)Ljava/util/Collection;" => rooted_native!(collections_to_collection);
        static "throwIndexOverflow" "()V" => collections_throw_index_overflow;
        static "listOfNotNull" "(Ljava/lang/Object;)Ljava/util/List;" => collections_list_of_not_null;
        static "listOfNotNull" "([Ljava/lang/Object;)Ljava/util/List;" => collections_list_of_not_null;
        static "distinct" "(Ljava/lang/Iterable;)Ljava/util/List;" => ListOutput::distinct;
        static "filterNotNull" "(Ljava/lang/Iterable;)Ljava/util/List;" => ListOutput::filter_not_null;
        static "lastOrNull" "(Ljava/util/List;)Ljava/lang/Object;" => collections_last_or_null;
        static "sortedWith" "(Ljava/lang/Iterable;Ljava/util/Comparator;)Ljava/util/List;" => ListOutput::sorted_with;
    ["Lkotlin/collections/MapsKt;"] static "minus" "(Ljava/util/Map;Ljava/lang/Object;)Ljava/util/Map;" => mapskt_minus_key;
    ["Lkotlin/collections/SetsKt;"]
        static "sortedSetOf" "([Ljava/lang/Object;)Ljava/util/TreeSet;" => rooted_native!(sorted_set_of);
        static "setOf" "([Ljava/lang/Object;)Ljava/util/Set;" => setskt_to_set;
        static "emptySet" "()Ljava/util/Set;" => |vm, _| set_alloc(vm, Vec::new());
        static "plus" "(Ljava/util/Set;Ljava/lang/Object;)Ljava/util/Set;" => setskt_plus;
    ["Lkotlin/collections/CollectionsKt;"] static "toSet" "(Ljava/lang/Iterable;)Ljava/util/Set;" => setskt_to_set;
    ["Lkotlin/collections/MapsKt;"]
        static "mapOf" "([Lkotlin/Pair;)Ljava/util/Map;" => mapskt_map_of;
        static "emptyMap" "()Ljava/util/Map;" => |vm, _| alloc(vm, "Ljava/util/LinkedHashMap;", Native::Map(Vec::new()));
        static "toList" "(Ljava/util/Map;)Ljava/util/List;" => mapskt_to_list;
        static "asSequence" "(Ljava/util/Map;)Lkotlin/sequences/Sequence;" => |vm, args| {
            let entries = inv_virt(vm, args[0], "entrySet", "()Ljava/util/Set;", &[])?;
            sequence_as_sequence(vm, &[entries])
        };
        static "mapCapacity" "(I)I" => mapskt_map_capacity;
    ["Lkotlin/collections/ArraysKt;"]
        static "plus" "([B[B)[B" => arrayskt_plus_bytes;
        static "reversedArray" "([B)[B" => arrayskt_reversed_bytes;
        static "contains" "([Ljava/lang/Object;Ljava/lang/Object;)Z" => collections_contains;
    ["Lkotlin/collections/CollectionsKt;"]
        static "collectionSizeOrDefault" "(Ljava/lang/Iterable;I)I" => collections_size_or_default;
        static "joinToString$default" "(Ljava/lang/Iterable;Ljava/lang/CharSequence;Ljava/lang/CharSequence;Ljava/lang/CharSequence;ILjava/lang/CharSequence;Lkotlin/jvm/functions/Function1;ILjava/lang/Object;)Ljava/lang/String;" => collections_join_to_string_default;
        static "joinTo$default" "(Ljava/lang/Iterable;Ljava/lang/Appendable;Ljava/lang/CharSequence;Ljava/lang/CharSequence;Ljava/lang/CharSequence;ILjava/lang/CharSequence;Lkotlin/jvm/functions/Function1;ILjava/lang/Object;)Ljava/lang/Appendable;" => collections_join_to_string_default;
    ["Lkotlin/collections/ArraysKt;"]
        static "copyOfRange" "([BII)[B" => clamped_copy;
        static "toList" "([I)Ljava/util/List;" => arrayskt_int_to_list;
    ["Lkotlin/collections/CollectionsKt;"]
        static "asSequence" "(Ljava/lang/Iterable;)Lkotlin/sequences/Sequence;" => sequence_as_sequence;
        static "flatten" "(Ljava/lang/Iterable;)Ljava/util/List;" => ListOutput::flatten;
        static "toList" "(Ljava/lang/Iterable;)Ljava/util/List;" => collections_to_list_iterable;
        static "sorted" "(Ljava/lang/Iterable;)Ljava/util/List;" => rooted_native!(ListOutput::sorted::<false>);
        static "take" "(Ljava/lang/Iterable;I)Ljava/util/List;" => collections_take;
        static "drop" "(Ljava/lang/Iterable;I)Ljava/util/List;" => |vm, args| list_range(vm, args, |len, n| (n, len));
        static "asReversed" "(Ljava/util/List;)Ljava/util/List;" => collections_reversed;
        static "reversed" "(Ljava/lang/Iterable;)Ljava/util/List;" => collections_reversed;
        static "removeAll" "(Ljava/util/List;Lkotlin/jvm/functions/Function1;)Z" => rooted_native!(collections_remove_all);
        static "removeAll" "(Ljava/lang/Iterable;Lkotlin/jvm/functions/Function1;)Z" => rooted_native!(collections_remove_all);
        static "plus" "(Ljava/lang/Iterable;Ljava/lang/Iterable;)Ljava/util/List;" => collections_plus_iterable;
        static "getLastIndex" "(Ljava/util/List;)I" => collections_get_last_index;
        static "random" "(Ljava/util/Collection;Lkotlin/random/Random;)Ljava/lang/Object;" => |vm, args| {
            let items = coll_elems(vm, args[0])?;
            let index = kotlin_random_index(vm, args[1], items.len() as i32)?;
            Ok(items[index as usize])
        };
        static "randomOrNull" "(Ljava/util/Collection;Lkotlin/random/Random;)Ljava/lang/Object;" => collections_random_or_null;
        static "sortWith" "(Ljava/util/List;Ljava/util/Comparator;)V" => collections_sort_with_mut;
        static "dropLast" "(Ljava/util/List;I)Ljava/util/List;" => |vm, args| list_range(vm, args, |len, n| (0, len - n));
        static "asReversedMutable" "(Ljava/util/List;)Ljava/util/List;" => collections_reversed;
        static "maxOrThrow" "(Ljava/lang/Iterable;)Ljava/lang/Comparable;" => rooted_native!(required_extreme::<true>);
    ["Lkotlin/collections/ArrayDeque;"] instance "removeFirstOrNull" "()Ljava/lang/Object;" => deque_end::<false, false>;
    ["Lkotlin/collections/CollectionsKt;"]
        static "maxOrNull" "(Ljava/lang/Iterable;)Ljava/lang/Comparable;" => collections_max_or_null;
        static "minOrNull" "(Ljava/lang/Iterable;)Ljava/lang/Comparable;" => collections_min_or_null;
        static "minOrThrow" "(Ljava/lang/Iterable;)Ljava/lang/Comparable;" => rooted_native!(required_extreme::<false>);
        static "minOrThrow" "(Ljava/lang/Iterable;)D" =>
            |vm, args| double_extreme(vm, args[0], false)?.map(JValue::Double).ok_or_else(|| no_such_elem(vm));
        static "maxOrThrow" "(Ljava/lang/Iterable;)D" =>
            |vm, args| double_extreme(vm, args[0], true)?.map(JValue::Double).ok_or_else(|| no_such_elem(vm));
        static "single" ["(Ljava/util/List;)Ljava/lang/Object;", "(Ljava/lang/Iterable;)Ljava/lang/Object;"] => collections_single;
        static "singleOrNull" "(Ljava/util/List;)Ljava/lang/Object;" => collections_single_or_null;
        static "singleOrNull" "(Ljava/lang/Iterable;)Ljava/lang/Object;" => collections_single_or_null;
        static "toCharArray" "(Ljava/util/Collection;)[C" =>
            |vm, args| primitive_array(vm, args[0], "C", |vm, v| Some(int_of(vm, v) as u16), ArrayData::Char);
        static "toBooleanArray" "(Ljava/util/Collection;)[Z" => collections_to_boolean_array;
        static "toIntArray" "(Ljava/util/Collection;)[I" =>
            |vm, args| primitive_array(vm, args[0], "I", |vm, v| Some(int_of(vm, v)), ArrayData::Int);
        static "toByteArray" "(Ljava/util/Collection;)[B" =>
            |vm, args| primitive_array(vm, args[0], "B", |vm, v| Some(int_of(vm, v) as i8), ArrayData::Byte);
        static "reverse" "(Ljava/util/List;)V" => collections_reverse;
        static "chunked" "(Ljava/lang/Iterable;I)Ljava/util/List;" => collections_chunked;
        static "indexOf" "(Ljava/util/List;Ljava/lang/Object;)I" => |vm, args| {
            let items = coll_elems(vm, args[0])?;
            Ok(JValue::Int(find_equal(vm, items, args[1], false)?.map_or(-1, |i| i as i32)))
        };
        static "retainAll" "(Ljava/util/List;Lkotlin/jvm/functions/Function1;)Z" => rooted_native!(collections_retain_all);
        static "getIndices" "(Ljava/util/Collection;)Lkotlin/ranges/IntRange;" => |vm, args| {
            let last = collection_len(vm, args[0])? as i32 - 1;
            alloc(vm, "Lkotlin/ranges/IntRange;", Native::IntRange(0, last))
        };
        static "intersect" "(Ljava/lang/Iterable;Ljava/lang/Iterable;)Ljava/util/Set;" => collections_intersect;
        static "union" "(Ljava/lang/Iterable;Ljava/lang/Iterable;)Ljava/util/Set;" => collections_union;
        static "shuffled" "(Ljava/lang/Iterable;)Ljava/util/List;" => collections_shuffled;
        static "shuffled" "(Ljava/lang/Iterable;Ljava/util/Random;)Ljava/util/List;" => rooted_native!(shuffled_with_random);
        static "shuffled" "(Ljava/lang/Iterable;Lkotlin/random/Random;)Ljava/util/List;" => rooted_native!(shuffled_with_random);
        static "takeLast" "(Ljava/util/List;I)Ljava/util/List;" => |vm, args| list_range(vm, args, |len, n| (len - n, len));
        static "arrayListOf" "([Ljava/lang/Object;)Ljava/util/ArrayList;" => collections_to_list_iterable;
        static "throwCountOverflow" "()V" =>
            |vm, _| Err(guest_exception(vm, "Ljava/lang/ArithmeticException;", "Count overflow has happened."));
        static "zip" "(Ljava/lang/Iterable;Ljava/lang/Iterable;)Ljava/util/List;" => ListOutput::zip;
        static "withIndex" "(Ljava/lang/Iterable;)Ljava/lang/Iterable;" => collections_with_index;
        static "sortedDescending" "(Ljava/lang/Iterable;)Ljava/util/List;" => rooted_native!(ListOutput::sorted::<true>);
        static "binarySearch$default" "(Ljava/util/List;Ljava/lang/Comparable;IIILjava/lang/Object;)I" => collections_binary_search_default;
        static "any" "(Ljava/lang/Iterable;)Z" => |vm, args| Ok(JValue::Int(i32::from(collection_len(vm, args[0])? != 0)));
        static "windowed$default" "(Ljava/lang/Iterable;IIZILjava/lang/Object;)Ljava/util/List;" => collections_windowed_default;
        static "toHashSet" "(Ljava/lang/Iterable;)Ljava/util/HashSet;" => setskt_to_set;
        static "toSortedSet" "(Ljava/lang/Iterable;)Ljava/util/SortedSet;" => rooted_native!(sorted_set_of);
        static "toMutableSet" "(Ljava/lang/Iterable;)Ljava/util/Set;" => setskt_to_set;
        static "firstOrNull" "(Ljava/lang/Iterable;)Ljava/lang/Object;" => collections_first_or_null;
        static "toMutableList" "(Ljava/lang/Iterable;)Ljava/util/List;" => collections_to_list_iterable;
    ["Lkotlin/collections/ArraysKt;"]
        static "joinToString$default" "([BLjava/lang/CharSequence;Ljava/lang/CharSequence;Ljava/lang/CharSequence;ILjava/lang/CharSequence;Lkotlin/jvm/functions/Function1;ILjava/lang/Object;)Ljava/lang/String;" => join_array::<i8>;
        static "joinToString$default" "([CLjava/lang/CharSequence;Ljava/lang/CharSequence;Ljava/lang/CharSequence;ILjava/lang/CharSequence;Lkotlin/jvm/functions/Function1;ILjava/lang/Object;)Ljava/lang/String;" => join_array::<u16>;
        static "joinToString$default" "([Ljava/lang/Object;Ljava/lang/CharSequence;Ljava/lang/CharSequence;Ljava/lang/CharSequence;ILjava/lang/CharSequence;Lkotlin/jvm/functions/Function1;ILjava/lang/Object;)Ljava/lang/String;" => collections_join_to_string_default;
        static "plus" "([Ljava/lang/Object;[Ljava/lang/Object;)[Ljava/lang/Object;" => arrayskt_plus_all;
        static "plus" "([Ljava/lang/Object;Ljava/lang/Object;)[Ljava/lang/Object;" => arrayskt_plus_elem;
        static "plus" "([Ljava/lang/Object;Ljava/util/Collection;)[Ljava/lang/Object;" => arrayskt_plus_all;
        static "plus" "([BB)[B" => arrayskt_plus_byte_elem;
        static "sum" "([I)I" => arrayskt_sum_int;
        static "toList" "([Ljava/lang/Object;)Ljava/util/List;" => collections_to_list_iterable;
        static "toMutableList" "([Ljava/lang/Object;)Ljava/util/List;" => collections_to_list_iterable;
        static "toList" "([B)Ljava/util/List;" => |vm, a| boxed_list::<i8>(vm, a[0], usize::MAX);
        static "take" "([BI)Ljava/util/List;" => |vm, args| {
            let count = usize::try_from(int_of(vm, args[1])).map_err(|_| iae(vm, "negative item count"))?;
            boxed_list::<i8>(vm, args[0], count)
        };
        static "take" "([Ljava/lang/Object;I)Ljava/util/List;" => arrayskt_take_objects;
        static "firstOrNull" "([Ljava/lang/Object;)Ljava/lang/Object;" =>
            getter!(Array(ArrayData::Obj(values)) => values.first().copied().unwrap_or(JValue::Null));
        static "toSet" "([Ljava/lang/Object;)Ljava/util/Set;" => setskt_to_set;
        static "asList" "([Ljava/lang/Object;)Ljava/util/List;" => collections_to_list_iterable;
        static "asSequence" "([Ljava/lang/Object;)Lkotlin/sequences/Sequence;" => sequence_as_sequence;
        static "first" "([Ljava/lang/Object;)Ljava/lang/Object;" => collections_first;
        static "first" "([I)I" => |vm, args| {
            require_payload!(vm, args[0] => Native::Array(ArrayData::Int(values)));
            values.first().copied().map(JValue::Int).ok_or_else(|| no_such_elem(vm))
        };
        static "getOrNull" "([Ljava/lang/Object;I)Ljava/lang/Object;" => collections_get_or_null;
        static "last" "([B)B" => |vm, args| {
            require_payload!(vm, args[0] => Native::Array(ArrayData::Byte(values)));
            values.last().map(|&v| JValue::Int(i32::from(v))).ok_or_else(|| no_such_elem(vm))
        };
        static "slice" "([Ljava/lang/Object;Lkotlin/ranges/IntRange;)Ljava/util/List;" => arrayskt_slice_obj;
        static "sliceArray" "([BLkotlin/ranges/IntRange;)[B" => arrayskt_slice_array_bytes;
        static "zip" "([Ljava/lang/Object;[Ljava/lang/Object;)Ljava/util/List;" => ListOutput::zip;
        static "copyInto" "([B[BIII)[B" => copy_into::<i8>;
        static "copyInto$default" "([B[BIIIILjava/lang/Object;)[B" => copy_into::<i8>;
        static "copyInto" "([J[JIII)[J" => copy_into::<i64>;
        static "copyInto$default" "([J[JIIIILjava/lang/Object;)[J" => copy_into::<i64>;
        static "fill$default" "([BBIIILjava/lang/Object;)V" => |vm, a| fill_default::<i8>(vm, a, JValue::Int(int_of(vm, a[1])));
        static "fill$default" "([JJIIILjava/lang/Object;)V" => |vm, a| fill_default::<i64>(vm, a, JValue::Long(long_of(vm, a[1])));
        static "copyOfRange" "([III)[I" => clamped_copy;
    ["Lkotlin/collections/SetsKt;"]
        static "setOf" "(Ljava/lang/Object;)Ljava/util/Set;" => setskt_set_of_single;
        static "hashSetOf" "([Ljava/lang/Object;)Ljava/util/HashSet;" => setskt_to_set;
        static "mutableSetOf" "([Ljava/lang/Object;)Ljava/util/Set;" => setskt_to_set;
        static "linkedSetOf" "([Ljava/lang/Object;)Ljava/util/LinkedHashSet;" => rooted_native!(linked_set_of);
    ["Lkotlin/collections/GroupingKt;"]
        static "eachCount" "(Lkotlin/collections/Grouping;)Ljava/util/Map;" => rooted_native!(grouping_each_count);
    ["Lkotlin/collections/SetsKt;"]
        static "plus" "(Ljava/util/Set;Ljava/lang/Iterable;)Ljava/util/Set;" => setskt_plus_iterable;
        static "minus" "(Ljava/util/Set;Ljava/lang/Iterable;)Ljava/util/Set;" => setskt_minus_iterable;
        static "minus" "(Ljava/util/Set;Ljava/lang/Object;)Ljava/util/Set;" => setskt_minus_elem;
        static "build" "(Ljava/util/Set;)Ljava/util/Set;" => return_first;
        static "createSetBuilder" "()Ljava/util/Set;" => |vm, _| set_alloc(vm, Vec::new());
    ["Lkotlin/collections/MapsKt;"]
        static "getValue" "(Ljava/util/Map;Ljava/lang/Object;)Ljava/lang/Object;" => rooted_native!(mapskt_get_value);
        static "toMap" "(Lkotlin/sequences/Sequence;)Ljava/util/Map;" => mapskt_map_of;
        static "toMap" "(Ljava/lang/Iterable;)Ljava/util/Map;" => mapskt_map_of;
        static "toMap" "([Lkotlin/Pair;)Ljava/util/Map;" => mapskt_map_of;
        static "toMap" "(Ljava/util/Map;)Ljava/util/Map;" => mapskt_to_mutable_map;
        static "putAll" "(Ljava/util/Map;Ljava/lang/Iterable;)V" => |vm, args| {
            let pairs = coll_elems(vm, args[1])?;
            put_pairs(vm, args[0], pairs)?;
            Ok(JValue::Null)
        };
        static "toMutableMap" "(Ljava/util/Map;)Ljava/util/Map;" => mapskt_to_mutable_map;
        static "build" "(Ljava/util/Map;)Ljava/util/Map;" => return_first;
        static "createMapBuilder" "()Ljava/util/Map;" => |vm, _| alloc(vm, "Ljava/util/LinkedHashMap;", Native::Map(Vec::new()));
        static "mapOf" "(Lkotlin/Pair;)Ljava/util/Map;" => mapskt_map_of_single;
        static "mutableMapOf" "([Lkotlin/Pair;)Ljava/util/Map;" => mapskt_map_of;
        static "plus" "(Ljava/util/Map;Lkotlin/Pair;)Ljava/util/Map;" => map_plus::<true>;
        static "plus" "(Ljava/util/Map;Ljava/util/Map;)Ljava/util/Map;" => map_plus::<false>;
        static "sortedMapOf" "([Lkotlin/Pair;)Ljava/util/SortedMap;" => mapskt_sorted_map_of;
        static "toSortedMap" "(Ljava/util/Map;)Ljava/util/SortedMap;" => rooted_native!(java::sorted_map_copy);
        static "toSortedMap" "(Ljava/util/Map;Ljava/util/Comparator;)Ljava/util/SortedMap;" => rooted_native!(java::sorted_map_copy);
        static "linkedMapOf" "([Lkotlin/Pair;)Ljava/util/LinkedHashMap;" => mapskt_map_of;
        static "hashMapOf" "([Lkotlin/Pair;)Ljava/util/HashMap;" => mapskt_map_of;
    ["Lkotlin/collections/ArrayDeque;"]
        instance "<init>" ["()V", "(I)V", "(Ljava/util/Collection;)V"] => arraydeque_init;
        instance "firstOrNull" "()Ljava/lang/Object;" => deque_peek::<false, false>;
        instance "set" "(ILjava/lang/Object;)Ljava/lang/Object;" => arraydeque_set;
        instance "get" "(I)Ljava/lang/Object;" => arraydeque_get;
        instance "iterator" "()Ljava/util/Iterator;" => arraydeque_iterator;
        instance "isEmpty" "()Z" => DEQUE_IS_EMPTY;
        instance "size" "()I" => DEQUE_SIZE;
        instance "getSize" "()I" => DEQUE_SIZE;
        instance "addLast" "(Ljava/lang/Object;)V" => deque_add_last;
        instance "add" "(Ljava/lang/Object;)Z" => deque_add;
        instance "addFirst" "(Ljava/lang/Object;)V" => deque_add_first;
        instance "removeFirst" "()Ljava/lang/Object;" => deque_end::<false, true>;
        instance "removeLast" "()Ljava/lang/Object;" => deque_end::<true, true>;
        instance "clear" "()V" => deque_init;
        instance "lastOrNull" "()Ljava/lang/Object;" => deque_peek::<true, false>;
};

#[test]
fn guest_collection_operations_handle_empty_and_adjacent_values() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let list = list_alloc(&mut vm, vec![]).unwrap();
    assert!(matches!(average_int(&mut vm, &[list]), Ok(JValue::Double(x)) if x.is_nan()));
    let values = alloc_arr(&mut vm, "Ljava/lang/Object;", 3, || {
        ArrayData::Obj(vec![JValue::Int(1), JValue::Int(2), JValue::Int(6)])
    })
    .unwrap();
    let owner = "Lkotlin/collections/CollectionsKt;";
    vm.invoke_static(
        owner,
        "addAll",
        "(Ljava/util/Collection;[Ljava/lang/Object;)Z",
        vec![list, values],
    )
    .unwrap();
    assert!(matches!(
        average_int(&mut vm, &[list]),
        Ok(JValue::Double(3.0))
    ));
    let pairs = adjacent_pairs(&mut vm, &[list]).unwrap();
    let pairs = coll_elems(&mut vm, pairs).unwrap();
    assert_eq!(pairs.len(), 2);
    assert!(matches!(
        payload(&vm, pairs[1]),
        Some(Native::Pair(JValue::Int(2), JValue::Int(6)))
    ));
}

#[test]
fn arrays_copy_defaults_overlap_and_integer_overflow() {
    use JValue::{Int, Null};
    with_vm(|vm| {
        let owner = "Lkotlin/collections/ArraysKt;";
        let a = alloc_arr(vm, "B", 4, || ArrayData::Byte(vec![1, 2, 3, 4])).unwrap();
        let result = vm
            .invoke_static(
                owner,
                "copyInto",
                "([B[BIII)[B",
                vec![a, a, Int(0), Int(1), Int(4)],
            )
            .unwrap();
        assert_eq!(result, a);
        assert!(
            matches!(payload(vm, a), Some(Native::Array(ArrayData::Byte(v))) if v == &[2, 3, 4, 4])
        );
        let src = alloc_arr(vm, "J", 2, || ArrayData::Long(vec![7, 9])).unwrap();
        let dst = alloc_arr(vm, "J", 2, || ArrayData::Long(vec![0; 2])).unwrap();
        vm.invoke_static(
            owner,
            "copyInto$default",
            "([J[JIIIILjava/lang/Object;)[J",
            vec![src, dst, Int(1), Int(1), Int(0), Int(14), Null],
        )
        .unwrap();
        assert!(
            matches!(payload(vm, dst), Some(Native::Array(ArrayData::Long(v))) if v == &[7, 9])
        );
        let ints = alloc_arr(vm, "I", 2, || ArrayData::Int(vec![i32::MAX, 1])).unwrap();
        assert_eq!(arrayskt_sum_int(vm, &[ints]).unwrap(), Int(i32::MIN));
    });
}

#[test]
fn native_reads_borrow_storage_and_keep_snapshots_independent() {
    crate::vm::native::test_support::with_vm(|vm| {
        let values = vec![JValue::Int(1), JValue::Int(2)];
        let ptr = values.as_ptr();
        let list = list_alloc(vm, values).unwrap();
        let snapshot = coll_elems(vm, list).unwrap();
        assert!(with_elements(vm, list, |_, items| items.as_ptr() == ptr).unwrap());
        collections_reverse(vm, &[list]).unwrap();
        assert!(with_elements(vm, list, |_, items| items.as_ptr() == ptr).unwrap());
        assert_eq!(collections_first(vm, &[list]).unwrap(), JValue::Int(2));
        assert_eq!(snapshot[0], JValue::Int(1));
        assert!(collections_single(vm, &[list]).is_err());
        let range = alloc(vm, "Lkotlin/ranges/LongRange;", Native::LongRange(4, 6)).unwrap();
        assert_eq!(collections_sum_int(vm, &[range]).unwrap(), JValue::Int(15));
        let null = list_alloc(vm, vec![JValue::Null]).unwrap();
        assert_eq!(collections_single(vm, &[null]).unwrap(), JValue::Null);
        assert!(collections_to_boolean_array(vm, &[null]).is_err());
        assert!(collections_sum_int(vm, &[null]).is_err());
    });
}

#[test]
fn bulk_add_respects_set_identity_order_and_list_aliasing() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let a = new_str(&mut vm, "a");
    let b = new_str(&mut vm, "b");
    let other_a = new_str(&mut vm, "a");
    let source = list_alloc(&mut vm, vec![b, a, other_a]).unwrap();
    let array = object_array(&mut vm, "Ljava/lang/Object;", vec![b, a, other_a]).unwrap();
    let kotlin = "Lkotlin/collections/CollectionsKt;";
    let iterable = "(Ljava/util/Collection;Ljava/lang/Iterable;)Z";
    let varargs = "(Ljava/util/Collection;[Ljava/lang/Object;)Z";
    for (owner, sig, input) in [
        (kotlin, iterable, source),
        ("Ljava/util/Collections;", varargs, array),
    ] {
        for (class, expected) in [
            ("Ljava/util/HashSet;", [b, a]),
            ("Ljava/util/TreeSet;", [a, b]),
        ] {
            let set = alloc(&mut vm, class, Native::Set(Vec::new())).unwrap();
            for changed in [1, 0] {
                let result = vm
                    .invoke_static(owner, "addAll", sig, vec![set, input])
                    .unwrap();
                assert_eq!(result, JValue::Int(changed));
                assert_eq!(coll_elems(&mut vm, set).unwrap(), expected);
            }
        }
    }
    vm.invoke_static(kotlin, "addAll", iterable, vec![source, source])
        .unwrap();
    assert_eq!(
        coll_elems(&mut vm, source).unwrap(),
        [b, a, other_a, b, a, other_a]
    );
}

#[test]
fn map_plus_preserves_original_keys_and_does_not_mutate_input() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let key = vm.alloc_string("key");
    let equal = vm.alloc_string("key");
    let old = JValue::Int(1);
    let new = JValue::Int(2);
    let source = alloc(
        &mut vm,
        "Ljava/util/LinkedHashMap;",
        Native::Map(vec![(key, old)]),
    )
    .unwrap();
    let pair = alloc(&mut vm, "Lkotlin/Pair;", Native::Pair(equal, new)).unwrap();
    let extra = alloc(
        &mut vm,
        "Ljava/util/HashMap;",
        Native::Map(vec![(equal, new)]),
    )
    .unwrap();
    for result in [
        map_plus::<true>(&mut vm, &[source, pair]),
        map_plus::<false>(&mut vm, &[source, extra]),
    ] {
        assert!(
            matches!(payload(&vm, result.unwrap()), Some(Native::Map(items)) if items == &[(key, new)])
        );
    }
    assert!(matches!(payload(&vm, source), Some(Native::Map(items)) if items == &[(key, old)]));
}

#[test]
fn java_and_kotlin_fill_share_storage_but_not_range_policy() {
    use JValue::{Int, Long, Null};
    with_vm(|vm| {
        for (element, java, kotlin, value) in [
            ("B", "([BIIB)V", "([BBIIILjava/lang/Object;)V", Int(-1)),
            (
                "J",
                "([JIIJ)V",
                "([JJIIILjava/lang/Object;)V",
                Long(i64::MAX),
            ),
        ] {
            let array = alloc_arr(vm, element, 3, || ArrayData::new(element, 3)).unwrap();
            let bad = vec![array, Int(-1), Int(2), value];
            assert!(vm
                .invoke_static("Ljava/util/Arrays;", "fill", java, bad)
                .is_err());
            let clamped = vec![array, value, Int(-1), Int(2), Int(0), Null];
            vm.invoke_static(
                "Lkotlin/collections/ArraysKt;",
                "fill$default",
                kotlin,
                clamped,
            )
            .unwrap();
            let Some(Native::Array(data)) = payload(vm, array) else {
                panic!("missing array")
            };
            assert_eq!(
                data.snapshot(),
                [value, value, ArrayData::new(element, 1).get(0)]
            );
            let tail = vec![array, Int(2), Int(3), value];
            vm.invoke_static("Ljava/util/Arrays;", "fill", java, tail)
                .unwrap();
            assert!(
                matches!(payload(vm, array), Some(Native::Array(data)) if data.snapshot() == [value; 3])
            );
        }
    });
}

#[test]
fn kotlin_array_deque_implements_list_and_iterates_in_order() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    vm.register_natives();
    let class = vm
        .ensure_class_by_desc("Lkotlin/collections/ArrayDeque;")
        .unwrap();
    let iterable = vm.ensure_class_by_desc("Ljava/lang/Iterable;").unwrap();
    assert!(vm.is_assignable(class, iterable).unwrap());
    let deque = JValue::Obj(vm.alloc_instance(class).unwrap());
    vm.invoke_virtual_args(deque, "<init>", "()V", vec![])
        .unwrap();
    let first = vm.alloc_string("first");
    let last = vm.alloc_string("last");
    vm.invoke_virtual_args(deque, "addLast", "(Ljava/lang/Object;)V", vec![first])
        .unwrap();
    vm.invoke_virtual_args(deque, "addLast", "(Ljava/lang/Object;)V", vec![last])
        .unwrap();
    assert_eq!(
        vm.invoke_virtual_args(deque, "get", "(I)Ljava/lang/Object;", vec![JValue::Int(1)])
            .unwrap(),
        last
    );
    let iter = vm
        .invoke_virtual_args(deque, "iterator", "()Ljava/util/Iterator;", vec![])
        .unwrap();
    assert_eq!(
        vm.invoke_virtual_args(iter, "next", "()Ljava/lang/Object;", vec![])
            .unwrap(),
        first
    );
    assert_eq!(
        vm.invoke_virtual_args(iter, "next", "()Ljava/lang/Object;", vec![])
            .unwrap(),
        last
    );
    assert_eq!(
        vm.invoke_virtual_args(iter, "hasNext", "()Z", vec![])
            .unwrap(),
        JValue::Int(0)
    );
}
