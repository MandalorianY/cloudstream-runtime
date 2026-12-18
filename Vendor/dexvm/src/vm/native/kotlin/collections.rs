//! Kotlin collections bridge registrations.
use crate::vm::native::kotlin::sequences::sequence_as_sequence;
use crate::vm::native::*;
use crate::vm::object::ArrayElement;

mod lists;
use lists::{add_array, collections_minus_iterable, collections_to_collection, list_range};
pub(super) use lists::{
    collections_add_all, collections_contains, collections_first, collections_first_or_null,
    collections_get_last_index, collections_get_or_null, collections_last,
    collections_last_or_null, collections_list_of_not_null, collections_list_of_single,
    collections_plus_iterable, collections_plus_obj, collections_remove_all,
    collections_retain_all, collections_reverse, collections_reversed, collections_single,
    collections_single_or_null, collections_size_or_default, collections_take,
    collections_throw_index_overflow, collections_to_list_iterable, kotlin_empty_list,
};

mod ordering;
use ordering::{
    average_int, collections_max_double_or_null, collections_sum_int, double_extreme, extreme,
    required_extreme, shuffled_with_random,
};
pub(super) use ordering::{
    collections_binary_search_default, collections_max_or_null, collections_min_or_null,
    collections_random_or_null, collections_shuffled, collections_sort_with_mut,
    kotlin_random_index, sort_with_comparator,
};

mod transforms;
pub(super) use transforms::{
    CollectionOutput, ListOutput, collections_chunked, collections_join_to_string_default,
    collections_windowed_default, collections_with_index,
};
use transforms::{adjacent_pairs, join_to_string_with_items, trace_classes};

mod arrays;
use arrays::{
    arrays_require_no_nulls, arrayskt_take_objects, boxed_list, clamped_copy,
    collections_to_boolean_array, copy_into, fill_default, join_array, primitive_array,
};
pub(super) use arrays::{
    arrayskt_int_to_list, arrayskt_plus_all, arrayskt_plus_byte_elem, arrayskt_plus_bytes,
    arrayskt_plus_elem, arrayskt_reversed_bytes, arrayskt_slice_array_bytes, arrayskt_slice_obj,
    arrayskt_sum_int,
};

mod maps_and_sets;
#[cfg(test)]
use maps_and_sets::MAP_WITH_DEFAULT;
pub(super) use maps_and_sets::{
    collections_intersect, collections_union, mapskt_get_value, mapskt_map_capacity, mapskt_map_of,
    mapskt_map_of_single, mapskt_sorted_map_of, mapskt_to_list, mapskt_to_mutable_map,
    ordered_unique, setskt_minus_elem, setskt_minus_iterable, setskt_plus, setskt_plus_iterable,
    setskt_set_of_single, setskt_to_set,
};
use maps_and_sets::{
    grouping_each_count, linked_set_of, map_plus, mapskt_minus_key, put_pairs, sorted_set_of,
};

mod deque;
use deque::{arraydeque_get, arraydeque_iterator, remove_last};
pub(super) use deque::{arraydeque_init, arraydeque_set};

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
        assert!(
            get_value(&mut vm, ordinary, language)
                .unwrap()
                .is_null_ref()
        );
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
        assert!(
            get_value(&mut vm, sorted, null_title_case)
                .unwrap()
                .is_null_ref()
        );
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

mod bindings;
pub(crate) use bindings::TABLE;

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
            assert!(
                vm.invoke_static("Ljava/util/Arrays;", "fill", java, bad)
                    .is_err()
            );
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
