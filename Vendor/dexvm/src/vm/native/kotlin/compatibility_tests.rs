//! Invoke Kotlin overloads by their published DEX descriptors, not their host functions.
use crate::vm::native::*;

fn vm() -> Vm {
    Vm::new(vec![], Box::new(std::io::sink())).unwrap()
}

const COMPARE: &str = "Lkotlin/comparisons/ComparisonsKt;";

#[test]
fn comparator_extrema_prefer_first_on_ties_and_honor_null_order() {
    let mut vm = vm();
    let natural = vm
        .invoke_static(COMPARE, "naturalOrder", "()Ljava/util/Comparator;", vec![])
        .unwrap();
    let chained = vm
        .invoke_static(
            COMPARE,
            "then",
            "(Ljava/util/Comparator;Ljava/util/Comparator;)Ljava/util/Comparator;",
            vec![natural, natural],
        )
        .unwrap();
    let nulls_last = vm
        .invoke_static(
            COMPARE,
            "nullsLast",
            "(Ljava/util/Comparator;)Ljava/util/Comparator;",
            vec![chained],
        )
        .unwrap();
    let first = vm.alloc_string("a");
    let equal = vm.alloc_string("a");
    let last = vm.alloc_string("b");
    let sig = "(Ljava/lang/Object;Ljava/lang/Object;Ljava/util/Comparator;)Ljava/lang/Object;";
    for (name, b, expected) in [
        ("minOf", equal, first),
        ("maxOf", equal, first),
        ("maxOf", JValue::Null, JValue::Null),
        ("minOf", last, first),
        ("maxOf", last, last),
    ] {
        assert_eq!(
            vm.invoke_static(COMPARE, name, sig, vec![first, b, nulls_last])
                .unwrap(),
            expected
        );
    }
}

#[test]
fn nullable_type_keeps_its_invariant_projection() {
    let mut vm = vm();
    let list = vm.ensure_class_by_desc("Ljava/util/List;").unwrap();
    let list = vm.class_obj(list).unwrap();
    let string = vm.ensure_class_by_desc("Ljava/lang/String;").unwrap();
    let string = vm.class_obj(string).unwrap();
    let reflection = "Lkotlin/jvm/internal/Reflection;";
    let arg = vm
        .invoke_static(
            reflection,
            "typeOf",
            "(Ljava/lang/Class;)Lkotlin/reflect/KType;",
            vec![string],
        )
        .unwrap();
    let companion = opaque_object(&mut vm, "Lkotlin/reflect/KTypeProjection$Companion;").unwrap();
    let projection = vm
        .invoke_virtual_args(
            companion,
            "invariant",
            "(Lkotlin/reflect/KType;)Lkotlin/reflect/KTypeProjection;",
            vec![arg],
        )
        .unwrap();
    let ty = vm
        .invoke_static(
            reflection,
            "nullableTypeOf",
            "(Ljava/lang/Class;Lkotlin/reflect/KTypeProjection;)Lkotlin/reflect/KType;",
            vec![list, projection],
        )
        .unwrap();
    assert!(
        matches!(payload(&vm, ty), Some(Native::Type { desc }) if desc == "Ljava/util/List<Ljava/lang/String;>;?")
    );
}

#[test]
fn try_receive_distinguishes_empty_from_successful_null() {
    let mut vm = vm();
    let channel = vm.invoke_static("Lkotlinx/coroutines/channels/ChannelKt;", "Channel$default", "(ILkotlinx/coroutines/channels/BufferOverflow;Lkotlin/jvm/functions/Function1;ILjava/lang/Object;)Lkotlinx/coroutines/channels/Channel;", vec![JValue::Int(2), JValue::Null,JValue::Null,JValue::Int(6),JValue::Null]).unwrap();
    let item = vm.alloc_string("queued");
    for value in [item, JValue::Null] {
        vm.invoke_virtual_args(
            channel,
            "trySend-JP2dKIU",
            "(Ljava/lang/Object;)Ljava/lang/Object;",
            vec![value],
        )
        .unwrap();
    }
    for (expected, success) in [(item, 1), (JValue::Null, 1), (JValue::Null, 0)] {
        let v = vm
            .invoke_virtual_args(
                channel,
                "tryReceive-PtdJZtk",
                "()Ljava/lang/Object;",
                vec![],
            )
            .unwrap();
        let result = "Lkotlinx/coroutines/channels/ChannelResult;";
        assert_eq!(
            vm.invoke_static(result, "isSuccess-impl", "(Ljava/lang/Object;)Z", vec![v])
                .unwrap(),
            JValue::Int(success)
        );
        assert_eq!(
            vm.invoke_static(
                result,
                "getOrNull-impl",
                "(Ljava/lang/Object;)Ljava/lang/Object;",
                vec![v]
            )
            .unwrap(),
            expected
        );
    }
}

#[test]
fn float_range_returns_float_endpoints_and_excludes_nan() {
    let mut vm = vm();
    let range = vm
        .invoke_static(
            "Lkotlin/ranges/RangesKt;",
            "rangeTo",
            "(FF)Lkotlin/ranges/ClosedFloatingPointRange;",
            vec![JValue::Float(1.0), JValue::Float(2.0)],
        )
        .unwrap();
    let end = vm
        .invoke_virtual_args(range, "getEndInclusive", "()Ljava/lang/Comparable;", vec![])
        .unwrap();
    assert_eq!(
        vm.invoke_virtual_args(end, "floatValue", "()F", vec![])
            .unwrap(),
        JValue::Float(2.0)
    );
    for (value, expected) in [(1.0, 1), (2.0, 1), (f32::NAN, 0)] {
        assert_eq!(
            vm.invoke_virtual_args(range, "contains", "(F)Z", vec![JValue::Float(value)])
                .unwrap(),
            JValue::Int(expected)
        );
    }
}

#[test]
fn abstract_map_overloads_distinguish_nulls_and_absent_keys() {
    let mut vm = vm();
    let key = vm.alloc_string("key");
    let other = vm.alloc_string("other");
    let map = alloc(
        &mut vm,
        "Ljava/util/AbstractMap;",
        Native::Map(vec![(key, JValue::Null)]),
    )
    .unwrap();
    let get = "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;";
    let remove = "(Ljava/lang/Object;Ljava/lang/Object;)Z";
    assert_eq!(
        vm.invoke_virtual_args(
            map,
            "containsValue",
            "(Ljava/lang/Object;)Z",
            vec![JValue::Null]
        )
        .unwrap(),
        JValue::Int(1)
    );
    assert_eq!(
        vm.invoke_virtual_args(map, "getOrDefault", get, vec![key, other])
            .unwrap(),
        JValue::Null
    );
    for (k, v, expected) in [
        (other, JValue::Null, 0),
        (key, other, 0),
        (key, JValue::Null, 1),
    ] {
        assert_eq!(
            vm.invoke_virtual_args(map, "remove", remove, vec![k, v])
                .unwrap(),
            JValue::Int(expected)
        );
    }
    assert_eq!(
        vm.invoke_virtual_args(map, "getOrDefault", get, vec![key, other])
            .unwrap(),
        other
    );
}

#[test]
fn minus_removes_only_one_match_and_set_of_not_null_preserves_order() {
    let mut vm = vm();
    let a = vm.alloc_string("a");
    let duplicate = vm.alloc_string("a");
    let b = vm.alloc_string("b");
    let list = list_alloc(&mut vm, vec![a, b]).unwrap();
    let more = object_array(
        &mut vm,
        "Ljava/lang/Object;",
        vec![duplicate, JValue::Null, b],
    )
    .unwrap();
    let owner = "Lkotlin/collections/CollectionsKt;";
    let combined = vm
        .invoke_static(
            owner,
            "plus",
            "(Ljava/util/Collection;[Ljava/lang/Object;)Ljava/util/List;",
            vec![list, more],
        )
        .unwrap();
    let removed = vm
        .invoke_static(
            owner,
            "minus",
            "(Ljava/lang/Iterable;Ljava/lang/Object;)Ljava/util/List;",
            vec![combined, a],
        )
        .unwrap();
    assert_eq!(
        coll_elems(&mut vm, removed).unwrap(),
        vec![b, duplicate, JValue::Null, b]
    );
    assert_eq!(coll_elems(&mut vm, list).unwrap(), vec![a, b]);
    let input = object_array(
        &mut vm,
        "Ljava/lang/Object;",
        vec![a, JValue::Null, b, duplicate],
    )
    .unwrap();
    let set = vm
        .invoke_static(
            "Lkotlin/collections/SetsKt;",
            "setOfNotNull",
            "([Ljava/lang/Object;)Ljava/util/Set;",
            vec![input],
        )
        .unwrap();
    assert_eq!(coll_elems(&mut vm, set).unwrap(), vec![a, b]);
}

#[test]
fn both_charset_owners_expose_explicit_byte_orders() {
    let mut vm = vm();
    for owner in [
        "Lkotlin/text/Charsets;",
        "Ljava/nio/charset/StandardCharsets;",
    ] {
        for (field, expected) in [("UTF_16BE", "UTF-16BE"), ("UTF_16LE", "UTF-16LE")] {
            let field = crate::vm::FieldRef {
                class_desc: vm.intern(owner),
                name: vm.intern(field),
                ty: vm.intern("Ljava/nio/charset/Charset;"),
            };
            let charset = vm.static_field_get(field).unwrap();
            assert_eq!(jstr(&mut vm, charset).unwrap(), expected);
        }
    }
}

#[test]
fn deferred_created_with_a_value_cannot_be_completed_twice() {
    let mut vm = vm();
    let item = vm.alloc_string("done");
    let job = vm
        .invoke_static(
            "Lkotlinx/coroutines/CompletableDeferredKt;",
            "CompletableDeferred",
            "(Ljava/lang/Object;)Lkotlinx/coroutines/CompletableDeferred;",
            vec![item],
        )
        .unwrap();
    assert_eq!(
        vm.invoke_virtual_args(job, "complete", "(Ljava/lang/Object;)Z", vec![JValue::Null])
            .unwrap(),
        JValue::Int(0)
    );
    assert_eq!(
        vm.invoke_virtual_args(
            job,
            "await",
            "(Lkotlin/coroutines/Continuation;)Ljava/lang/Object;",
            vec![JValue::Null]
        )
        .unwrap(),
        item
    );
}

#[test]
fn filter_by_class_skips_null_and_non_instances_preserving_order() {
    let mut vm = vm();
    let a = vm.alloc_string("one");
    let b = vm.alloc_string("two");
    let other = box_value::<i32>(&mut vm, 22).unwrap();
    let sequence = alloc(
        &mut vm,
        "Lkotlin/sequences/Sequence;",
        Native::List(vec![a, other, JValue::Null, b]),
    )
    .unwrap();
    let strings = vm.ensure_class_by_desc("Ljava/lang/CharSequence;").unwrap();
    let strings = vm.class_obj(strings).unwrap();
    let filtered = vm
        .invoke_static(
            "Lkotlin/sequences/SequencesKt;",
            "filterIsInstance",
            "(Lkotlin/sequences/Sequence;Ljava/lang/Class;)Lkotlin/sequences/Sequence;",
            vec![sequence, strings],
        )
        .unwrap();
    assert_eq!(coll_elems(&mut vm, filtered).unwrap(), vec![a, b]);
}

#[test]
fn char_sequence_suffix_respects_case_default_mask() {
    let mut vm = vm();
    let text = vm.alloc_string("Foo");
    let suffix = vm.alloc_string("OO");
    for (mask, expected) in [(0, 1), (2, 0)] {
        assert_eq!(
            vm.invoke_static(
                "Lkotlin/text/StringsKt;",
                "endsWith$default",
                "(Ljava/lang/CharSequence;Ljava/lang/CharSequence;ZILjava/lang/Object;)Z",
                vec![
                    text,
                    suffix,
                    JValue::Int(1),
                    JValue::Int(mask),
                    JValue::Null
                ]
            )
            .unwrap(),
            JValue::Int(expected)
        );
    }
}

#[test]
#[cfg(feature = "android")]
fn file_extension_uses_only_the_final_name() {
    let mut vm = vm();
    let class = vm.ensure_class_by_desc("Ljava/io/File;").unwrap();
    for (path, expected) in [
        ("media.v2/name", ""),
        ("media/episode.fr.vtt", "vtt"),
        (".profile", "profile"),
    ] {
        let file = JValue::Obj(vm.alloc_instance(class).unwrap());
        let path = vm.alloc_string(path);
        vm.invoke_virtual_args(file, "<init>", "(Ljava/lang/String;)V", vec![path])
            .unwrap();
        let extension = vm
            .invoke_static(
                "Lkotlin/io/FilesKt;",
                "getExtension",
                "(Ljava/io/File;)Ljava/lang/String;",
                vec![file],
            )
            .unwrap();
        assert_eq!(jstr(&mut vm, extension).unwrap(), expected);
    }
}

#[test]
fn compiler_only_reification_throws_if_not_inlined() {
    let mut vm = vm();
    for entry in super::intrinsics::TABLE {
        let args = match entry.name {
            "needClassReification" => vec![],
            "reifiedOperationMarker" => vec![JValue::Int(1), vm.alloc_string("T")],
            "checkParameterIsNotNull" => vec![JValue::Null, vm.alloc_string("input")],
            _ => continue,
        };
        let Err(NatErr::Throw(error)) = (entry.f)(&mut vm, &args) else {
            panic!("expected a guest exception")
        };
        let expected = if entry.name == "checkParameterIsNotNull" {
            "java.lang.IllegalArgumentException"
        } else {
            "java.lang.UnsupportedOperationException"
        };
        assert_eq!(vm.class_desc_str(obj_class(&vm, error)), expected);
    }
}
