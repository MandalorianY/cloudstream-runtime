//! JVM signature registrations for Kotlin collection bridges.

use super::*;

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
        static "plus" "(Ljava/util/Collection;[Ljava/lang/Object;)Ljava/util/List;" => collections_plus_iterable;
        static "plus" "(Ljava/util/Collection;Ljava/lang/Iterable;)Ljava/util/List;" => collections_plus_iterable;
        static "plus" "(Ljava/util/Collection;Ljava/lang/Object;)Ljava/util/List;" => collections_plus_obj;
        static "minus" "(Ljava/lang/Iterable;Ljava/lang/Object;)Ljava/util/List;" => rooted_native!(lists::minus_first);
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
        static "setOfNotNull" "([Ljava/lang/Object;)Ljava/util/Set;" => rooted_native!(maps_and_sets::set_of_not_null);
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
