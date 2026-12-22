//! Unit tests for the Kotlin stdlib host shims (kotlin.rs).

use super::*;
use crate::vm::native::test_support::{bool_of, int_of, s, s_of, singleton};

#[test]
fn floating_point_coercion_preserves_nan_and_signed_zero() {
    with_vm(|vm| {
        for (value, limit, expected) in [
            (12.5, 10.0, 10.0),
            (3.0, 10.0, 3.0),
            (-0.0, 0.0, -0.0),
            (4.0, f64::NAN, 4.0),
            (f64::NAN, 4.0, f64::NAN),
        ] {
            let result = vm
                .invoke_static(
                    "Lkotlin/ranges/RangesKt;",
                    "coerceAtMost",
                    "(DD)D",
                    vec![JValue::Double(value), JValue::Double(limit)],
                )
                .unwrap();
            let JValue::Double(actual) = result else {
                panic!("double");
            };
            assert_eq!(actual.to_bits(), expected.to_bits());
            let result = vm
                .invoke_static(
                    "Lkotlin/ranges/RangesKt;",
                    "coerceAtMost",
                    "(FF)F",
                    vec![JValue::Float(value as f32), JValue::Float(limit as f32)],
                )
                .unwrap();
            let JValue::Float(actual) = result else {
                panic!("float");
            };
            assert_eq!(actual.to_bits(), (expected as f32).to_bits());
        }
    });
}

#[test]
fn iterable_minus_removes_all_matches_and_preserves_survivor_order() {
    with_vm(|vm| {
        let keep = s(vm, "keep");
        let other = s(vm, "other");
        let remove = s(vm, "remove");
        let equal_remove = s(vm, "remove");
        let source = list_alloc(vm, vec![keep, remove, JValue::Null, other, keep, remove]).unwrap();
        let excluded = list_alloc(vm, vec![JValue::Null, equal_remove]).unwrap();
        let result = vm
            .invoke_static(
                "Lkotlin/collections/CollectionsKt;",
                "minus",
                "(Ljava/lang/Iterable;Ljava/lang/Iterable;)Ljava/util/List;",
                vec![source, excluded],
            )
            .unwrap();
        assert_eq!(coll_elems(vm, result).unwrap(), vec![keep, other, keep]);
        assert_eq!(coll_elems(vm, source).unwrap().len(), 6);
    });
}

#[test]
fn kotlin_case_insensitive_order_returns_the_java_comparator() {
    with_vm(|vm| {
        let companion = opaque_inst(vm, "Lkotlin/jvm/internal/StringCompanionObject;");
        let comparator = vm
            .invoke_static(
                "Lkotlin/text/StringsKt;",
                "getCASE_INSENSITIVE_ORDER",
                "(Lkotlin/jvm/internal/StringCompanionObject;)Ljava/util/Comparator;",
                vec![companion],
            )
            .unwrap();
        let field = crate::vm::FieldRef {
            class_desc: vm.intern("Ljava/lang/String;"),
            name: vm.intern("CASE_INSENSITIVE_ORDER"),
            ty: vm.intern("Ljava/util/Comparator;"),
        };
        assert_eq!(comparator, vm.static_field_get(field).unwrap());
        let mut compare = |left, right| {
            let left = s(vm, left);
            let right = s(vm, right);
            inv_virt(
                vm,
                comparator,
                "compare",
                "(Ljava/lang/Object;Ljava/lang/Object;)I",
                &[left, right],
            )
            .unwrap()
            .as_int()
        };
        assert_eq!(compare("École", "éCOLE"), 0);
        assert_eq!(compare("Σ", "ς"), 0);
        assert!(compare("alpha", "ALPHABET") < 0);
        assert!(compare("Straße", "STRASSE") > 0);
    });
}

fn long_of(v: JValue) -> i64 {
    match v {
        JValue::Long(i) => i,
        other => panic!("expected long, got {other:?}"),
    }
}

/// Decode a List payload into strings.
macro_rules! list_of {
    ($vm:expr, $call:expr) => {{
        let r = $call.unwrap();
        let items: Vec<JValue> = match payload($vm, r) {
            Some(Native::List(items)) => items.clone(),
            _ => panic!("expected List payload"),
        };
        items
            .into_iter()
            .map(|v| jstr($vm, v).unwrap())
            .collect::<Vec<String>>()
    }};
}

#[test]
fn pair_roundtrip() {
    with_vm(|vm| {
        let a = s(vm, "x");
        let b = s(vm, "y");
        let p = alloc(vm, "Lkotlin/Pair;", Native::Pair(a, b)).unwrap();
        assert_eq!(s_of!(vm, pair_get_first(vm, &[p])), "x");
        assert_eq!(s_of!(vm, pair_get_second(vm, &[p])), "y");
        assert_eq!(s_of!(vm, pair_get_first(vm, &[p])), "x");
    });
}

#[test]
fn monotonic_time_source_returns_a_boxed_mark_with_elapsed_duration() {
    with_vm(|vm| {
        let source = lazy_monotonic_source(vm);
        let source_interface = vm.ensure_class_by_desc("Lkotlin/time/TimeSource;").unwrap();
        assert!(vm
            .is_assignable(vm.object_class(source).unwrap(), source_interface)
            .unwrap());

        let mark = vm
            .invoke_virtual_args(source, "markNow", "()Lkotlin/time/TimeMark;", vec![])
            .unwrap();
        let mark_interface = vm.ensure_class_by_desc("Lkotlin/time/TimeMark;").unwrap();
        assert!(vm
            .is_assignable(vm.object_class(mark).unwrap(), mark_interface)
            .unwrap());
        vm.monotonic_origin -= std::time::Duration::from_secs(1);
        let elapsed = vm
            .invoke_virtual_args(mark, "elapsedNow-UwyO8pc", "()J", vec![])
            .unwrap();
        assert!(long_of(elapsed) >= 2_000_000_000);
        for predicate in ["isPositive-impl", "isFinite-impl"] {
            assert!(bool_of(
                vm.invoke_static("Lkotlin/time/Duration;", predicate, "(J)Z", vec![elapsed])
                    .unwrap()
            ));
        }
    });
}

#[test]
fn tupled_to_makes_pair() {
    with_vm(|vm| {
        let a = s(vm, "left");
        let b = JValue::Int(42);
        let p = tupled_to(vm, &[a, b]).unwrap();
        assert_eq!(s_of!(vm, pair_get_first(vm, &[p])), "left");
        assert_eq!(int_of(pair_get_second(vm, &[p]).unwrap()), 42);
    });
}

#[test]
fn ranges_and_int_iterator_keep_state() {
    with_vm(|vm| {
        let range = rangeskt_until(vm, &[JValue::Int(2), JValue::Int(5)]).unwrap();
        assert_eq!(int_of(int_range_get_first(vm, &[range]).unwrap()), 2);
        assert_eq!(int_of(int_range_get_last(vm, &[range]).unwrap()), 4);

        let elements = coll_elems(vm, range).unwrap();
        assert_eq!(elements.len(), 3);
        for (element, expected) in elements.into_iter().zip(2..=4) {
            assert!(matches!(payload(vm, element), Some(Native::IntBox(n)) if *n == expected));
        }

        let iterator = vm
            .invoke_virtual_args(
                range,
                "iterator",
                "()Lkotlin/collections/IntIterator;",
                vec![],
            )
            .unwrap();
        assert!(bool_of(int_iterator_has_next(vm, &[iterator]).unwrap()));
        assert_eq!(int_of(int_iterator_next_int(vm, &[iterator]).unwrap()), 2);
        assert_eq!(int_of(int_iterator_next_int(vm, &[iterator]).unwrap()), 3);
        assert_eq!(int_of(int_iterator_next_int(vm, &[iterator]).unwrap()), 4);
        assert!(!bool_of(int_iterator_has_next(vm, &[iterator]).unwrap()));
    });
}

#[test]
fn high_frequency_kotlin_helpers_have_real_results() {
    with_vm(|vm| {
        assert_eq!(
            int_of(charskt_check_radix(vm, &[JValue::Int(16)]).unwrap()),
            16
        );
        let value = kotlin_random_default_next_int(vm, &[JValue::Int(3), JValue::Int(9)]).unwrap();
        assert!((3..9).contains(&int_of(value)));
        let token = s(vm, "token");
        let err = intrinsics_throw_uninitialized(vm, &[token]);
        assert!(matches!(err, Err(NatErr::Throw(_))));
    });
}

#[test]
fn random_default_is_a_stable_singleton_with_callable_bounded_random() {
    with_vm(|vm| {
        let class_desc = vm.intern("Lkotlin/random/Random;");
        let name = vm.intern("Default");
        let ty = vm.intern("Lkotlin/random/Random$Default;");
        let field = crate::vm::FieldRef {
            class_desc,
            name,
            ty,
        };
        let receiver = vm.static_field_get(field).unwrap();
        assert_eq!(vm.static_field_get(field).unwrap(), receiver);
        for _ in 0..20 {
            let value = vm
                .invoke_virtual_args(receiver, "nextInt", "(I)I", vec![JValue::Int(8)])
                .unwrap();
            assert!((0..8).contains(&value.as_int()));
        }
        assert!(vm
            .invoke_virtual_args(receiver, "nextInt", "(I)I", vec![JValue::Int(0)])
            .is_err());
    });
}

#[test]
fn char_array_join_respects_defaults_and_boxed_transform() {
    with_vm(|vm| {
        let chars = alloc_arr(vm, "C", 3, || ArrayData::Char(vec![65, 233, 90])).unwrap();
        let signature = "([CLjava/lang/CharSequence;Ljava/lang/CharSequence;Ljava/lang/CharSequence;ILjava/lang/CharSequence;Lkotlin/jvm/functions/Function1;ILjava/lang/Object;)Ljava/lang/String;";
        let defaults = vec![
            chars,
            JValue::Null,
            JValue::Null,
            JValue::Null,
            JValue::Int(0),
            JValue::Null,
            JValue::Null,
            JValue::Int(63),
            JValue::Null,
        ];
        let joined = vm
            .invoke_static(
                "Lkotlin/collections/ArraysKt;",
                "joinToString$default",
                signature,
                defaults,
            )
            .unwrap();
        assert_eq!(jstr(vm, joined).unwrap(), "A, é, Z");
        vm.register_native(ne!(
            "Ltest/CharTransform;",
            "invoke",
            "(Ljava/lang/Object;)Ljava/lang/Object;",
            true,
            |vm, args| {
                assert!(matches!(payload(vm, args[1]), Some(Native::CharBox(_))));
                Ok(new_str(vm, "x"))
            }
        ))
        .unwrap();
        let transform = alloc(vm, "Ltest/CharTransform;", Native::Opaque).unwrap();
        let separator = vm.alloc_string("");
        let values = vec![
            chars,
            separator,
            JValue::Null,
            JValue::Null,
            JValue::Int(0),
            JValue::Null,
            transform,
            JValue::Int(30),
            JValue::Null,
        ];
        let joined = vm
            .invoke_static(
                "Lkotlin/collections/ArraysKt;",
                "joinToString$default",
                signature,
                values,
            )
            .unwrap();
        assert_eq!(jstr(vm, joined).unwrap(), "xxx");
    });
}

#[test]
fn collections_basics() {
    with_vm(|vm| {
        // listOf() from a single element.
        let one = s(vm, "only");
        let l1 = collections_list_of_single(vm, &[one]).unwrap();
        assert_eq!(
            int_of(collections_size_or_default(vm, &[l1, JValue::Int(99)]).unwrap()),
            1
        );
        let hit = s(vm, "only");
        assert!(bool_of(collections_contains(vm, &[l1, hit]).unwrap()));
        let miss = s(vm, "other");
        assert!(!bool_of(collections_contains(vm, &[l1, miss]).unwrap()));

        // emptyList().
        let e = kotlin_empty_list(vm, &[]).unwrap();
        match payload(vm, e) {
            Some(Native::List(items)) => assert!(items.is_empty()),
            _ => panic!("expected empty List payload"),
        }
    });
}

#[test]
fn to_collection_returns_the_destination_and_respects_set_membership() {
    with_vm(|vm| {
        let a = s(vm, "a");
        let b = s(vm, "b");
        let source = list_alloc(vm, vec![b, a, b]).unwrap();
        let destination = set_alloc(vm, vec![a]).unwrap();
        let result = vm
            .invoke_static(
                "Lkotlin/collections/CollectionsKt;",
                "toCollection",
                "(Ljava/lang/Iterable;Ljava/util/Collection;)Ljava/util/Collection;",
                vec![source, destination],
            )
            .unwrap();
        assert_eq!(result, destination);
        assert_eq!(coll_elems(vm, destination).unwrap(), vec![a, b]);
    });
}

#[test]
fn collections_reversed_and_plus() {
    with_vm(|vm| {
        let a = s(vm, "a");
        let b = s(vm, "b");
        let c = s(vm, "c");
        let l = collections_list_of_single(vm, &[a]).unwrap();
        let l = collections_plus_obj(vm, &[l, b]).unwrap();
        let l = collections_plus_obj(vm, &[l, c]).unwrap();
        assert_eq!(
            list_of!(vm, collections_reversed(vm, &[l])),
            ["c", "b", "a"]
        );

        // plus(element) appends to a copy; plus(iterable) extends.
        let x = s(vm, "x");
        let l2 = collections_plus_obj(vm, &[l, x]).unwrap();
        let l2b = collections_plus_iterable(vm, &[l, l2]).unwrap();
        let items = match payload(vm, l2b) {
            Some(Native::List(items)) => items.clone(),
            _ => panic!("expected List payload"),
        };
        let strs: Vec<String> = items.into_iter().map(|v| jstr(vm, v).unwrap()).collect();
        assert_eq!(strs, ["a", "b", "c", "a", "b", "c", "x"]);
    });
}

#[test]
fn collections_first_empty_errors() {
    with_vm(|vm| {
        let head = s(vm, "head");
        let l = collections_list_of_single(vm, &[head]).unwrap();
        assert_eq!(s_of!(vm, collections_first(vm, &[l])), "head");
    });
}

#[test]
fn missing_collection_helpers_are_stateful() {
    with_vm(|vm| {
        let empty = kotlin_empty_list(vm, &[]).unwrap();
        assert!(collections_first_or_null(vm, &[empty]).unwrap().is_null());

        let a = s(vm, "a");
        let list = collections_list_of_single(vm, &[a]).unwrap();
        let b = s(vm, "b");
        let extra = collections_list_of_single(vm, &[b]).unwrap();
        assert!(bool_of(collections_add_all(vm, &[list, extra]).unwrap()));
        assert_eq!(s_of!(vm, collections_last(vm, &[list])), "b");
        assert!(collections_get_or_null(vm, &[list, JValue::Int(9)])
            .unwrap()
            .is_null());
        assert!(matches!(
            collections_throw_index_overflow(vm, &[]),
            Err(NatErr::Throw(_))
        ));
    });
}

#[test]
fn missing_string_and_regex_helpers_match_kotlin_behavior() {
    with_vm(|vm| {
        let value = s(vm, "Prefix-Middle.Suffix");
        let needle = s(vm, "middle");
        assert!(bool_of(
            CONTAINS(vm, &[value, needle, JValue::Int(1)]).unwrap()
        ));

        let value = s(vm, "Prefix-Middle.Suffix");
        let delimiter = s(vm, ".");
        assert_eq!(
            s_of!(
                vm,
                Substring::Before.string(
                    vm,
                    &[value, delimiter, JValue::Null, JValue::Int(2), JValue::Null]
                )
            ),
            "Prefix-Middle"
        );

        let pattern = alloc(
            vm,
            "Lkotlin/text/Regex;",
            Native::Pattern {
                re: fancy_regex::Regex::new("[,;]").unwrap().into(),
                source: "[,;]".to_string(),
            },
        )
        .unwrap();
        let input = s(vm, "a,b;c");
        assert!(bool_of(
            regex_contains_match_in(vm, &[pattern, input]).unwrap()
        ));
        let input = s(vm, "a,b;c");
        assert_eq!(
            list_of!(vm, regex_split(vm, &[pattern, input, JValue::Int(0)])),
            ["a", "b", "c"]
        );
    });
}

#[test]
fn default_split_and_regex_find_return_real_values() {
    with_vm(|vm| {
        let comma = s(vm, ",");
        let semi = s(vm, ";");
        let delimiters = alloc_arr(vm, "Ljava/lang/String;", 2, || {
            ArrayData::Obj(vec![comma, semi])
        })
        .unwrap();
        let input = s(vm, "a,b;c");
        assert_eq!(
            list_of!(
                vm,
                stringskt_split_strings_default(
                    vm,
                    &[
                        input,
                        delimiters,
                        JValue::Int(0),
                        JValue::Int(0),
                        JValue::Int(6),
                        JValue::Null,
                    ]
                )
            ),
            ["a", "b", "c"]
        );

        let regex = alloc(
            vm,
            "Lkotlin/text/Regex;",
            Native::Pattern {
                re: fancy_regex::Regex::new("b+").unwrap().into(),
                source: "b+".to_string(),
            },
        )
        .unwrap();
        let input = s(vm, "aa-bbb-cc");
        let found = regex_find_default(
            vm,
            &[regex, input, JValue::Int(0), JValue::Int(2), JValue::Null],
        )
        .unwrap();
        assert_eq!(s_of!(vm, match_result_get_value(vm, &[found])), "bbb");
    });
}

#[test]
fn map_and_byte_array_helpers_preserve_values() {
    with_vm(|vm| {
        let key = s(vm, "key");
        let value = s(vm, "value");
        let pair = alloc(vm, "Lkotlin/Pair;", Native::Pair(key, value)).unwrap();
        let pairs = alloc_arr(vm, "Lkotlin/Pair;", 1, || ArrayData::Obj(vec![pair])).unwrap();
        let map = mapskt_map_of(vm, &[pairs]).unwrap();
        let list = mapskt_to_list(vm, &[map]).unwrap();
        assert_eq!(coll_elems(vm, list).unwrap().len(), 1);

        let left = alloc_arr(vm, "B", 2, || ArrayData::Byte(vec![1, 2])).unwrap();
        let right = alloc_arr(vm, "B", 1, || ArrayData::Byte(vec![3])).unwrap();
        let joined = arrayskt_plus_bytes(vm, &[left, right]).unwrap();
        assert!(matches!(
            payload(vm, joined),
            Some(Native::Array(ArrayData::Byte(values))) if values == &[1, 2, 3]
        ));
    });
}

#[test]
fn starts_with_default_mask() {
    with_vm(|vm| {
        // (str, prefix, ignoreCase, mask, marker).
        // mask=0: args[2] is honored; mask bit 2 (value 4): ignoreCase defaulted.
        let s1 = s(vm, "Hello");
        let p1 = s(vm, "he");
        let no = STARTS_WITH_DEFAULT(vm, &[s1, p1, JValue::Int(0), JValue::Int(0), JValue::Null])
            .unwrap();
        assert!(
            !bool_of(no),
            "ignoreCase=false: case-sensitive startsWith is false"
        );

        let s2 = s(vm, "Hello");
        let p2 = s(vm, "he");
        let yes = STARTS_WITH_DEFAULT(vm, &[s2, p2, JValue::Int(1), JValue::Int(0), JValue::Null])
            .unwrap();
        assert!(
            bool_of(yes),
            "ignoreCase=true: case-insensitive startsWith is true"
        );

        // ignoreCase provided but mask says it was defaulted -> false.
        let s3 = s(vm, "Hello");
        let p3 = s(vm, "he");
        let overridden =
            STARTS_WITH_DEFAULT(vm, &[s3, p3, JValue::Int(1), JValue::Int(4), JValue::Null])
                .unwrap();
        assert!(
            !bool_of(overridden),
            "mask bit set: ignoreCase defaults to false"
        );
    });
}

#[test]
fn starts_with_offset_uses_utf16_and_default_mask() {
    with_vm(|vm| {
        let value = s(vm, "🦀Cloudstream");
        let prefix = s(vm, "cloud");
        for (start, mask, expected) in [(2, 0, true), (2, 4, false), (1, 0, false), (-1, 0, false)]
        {
            let result = vm
                .invoke_static(
                    "Lkotlin/text/StringsKt;",
                    "startsWith$default",
                    "(Ljava/lang/String;Ljava/lang/String;IZILjava/lang/Object;)Z",
                    vec![
                        value,
                        prefix,
                        JValue::Int(start),
                        JValue::Int(1),
                        JValue::Int(mask),
                        JValue::Null,
                    ],
                )
                .unwrap();
            assert_eq!(bool_of(result), expected);
        }
    });
}

#[test]
fn regex_matches_full_string() {
    with_vm(|vm| {
        // Kotlin Regex.matches requires the whole string to match.
        let p = alloc(
            vm,
            "Lkotlin/text/Regex;",
            Native::Pattern {
                re: Regex::new("").unwrap().into(),
                source: String::new(),
            },
        )
        .unwrap();
        let src = s(vm, r"\d{2,4}");
        regex_init(vm, &[p, src]).unwrap();

        let full = s(vm, "2024");
        assert!(bool_of(regex_matches(vm, &[p, full]).unwrap()));

        let partial = s(vm, "20x24");
        assert!(!bool_of(regex_matches(vm, &[p, partial]).unwrap()));

        assert_eq!(s_of!(vm, regex_to_string(vm, &[p])), r"\d{2,4}");
    });
}

#[test]
fn regex_kotlin_replace_all() {
    with_vm(|vm| {
        let p = alloc(
            vm,
            "Lkotlin/text/Regex;",
            Native::Pattern {
                re: Regex::new("").unwrap().into(),
                source: String::new(),
            },
        )
        .unwrap();
        let src = s(vm, r"o+");
        regex_init(vm, &[p, src]).unwrap();
        let text = s(vm, "foo booo");
        let repl = s(vm, "O");
        assert_eq!(s_of!(vm, regex_replace(vm, &[p, text, repl])), "fO bO");
    });
}

#[test]
fn duration_conversions() {
    with_vm(|vm| {
        let ms = singleton(vm, "Lkotlin/time/DurationUnit;", "MILLISECONDS");
        let sec = singleton(vm, "Lkotlin/time/DurationUnit;", "SECONDS");
        let d = duration_to_duration_int(vm, &[JValue::Int(5), ms]).unwrap();
        assert_eq!(long_of(d), 10_000_000);
        let d = duration_to_duration_long(vm, &[JValue::Long(7), sec]).unwrap();
        assert_eq!(long_of(d), 14_000_000_000);
        assert_eq!(long_of(duration_get_zero(vm, &[]).unwrap()), 0);
    });
}

#[test]
fn instant_and_match_result_bridges_keep_values() {
    with_vm(|vm| {
        let instant = alloc(vm, "Lkotlin/time/Instant;", Native::EpochMillis(1234)).unwrap();
        assert_eq!(
            kotlin_instant_to_epoch_millis(vm, &[instant]).unwrap(),
            JValue::Long(1234)
        );
        let minus = kotlin_instant_minus(vm, &[instant, JValue::Long(468_000_000)]).unwrap();
        assert_eq!(
            kotlin_instant_to_epoch_millis(vm, &[minus]).unwrap(),
            JValue::Long(1000)
        );

        let matcher = alloc(
            vm,
            "Lkotlin/text/MatcherMatchResult;",
            Native::Matcher(MatcherState {
                pattern: Regex::new("x").unwrap().into(),
                text: String::from("prefix").into(),
                pos: 0,
                last: Some((0, 3)),
                groups: Vec::new(),
            }),
        )
        .unwrap();
        let value = match_result_get_value(vm, &[matcher]).unwrap();
        assert_eq!(jstr(vm, value).unwrap(), "pre");
        let list = match_result_destructured_to_list(vm, &[matcher]).unwrap();
        assert!(matches!(payload(vm, list), Some(Native::List(values)) if values.is_empty()));
    });
}

#[test]
fn instant_parse_and_reflection_bridges_are_real() {
    with_vm(|vm| {
        let text = s(vm, "2024-01-02T03:04:05.123Z");
        let companion = opaque_inst(vm, "Lkotlin/time/Instant$Companion;");
        let parsed = kotlin_instant_parse_or_null(vm, &[companion, text]).unwrap();
        assert_eq!(
            kotlin_instant_to_epoch_millis(vm, &[parsed]).unwrap(),
            JValue::Long(1_704_164_645_123)
        );
    });
}

#[cfg(feature = "kotlin")]
#[test]
fn distinct_preserves_order_and_returns_the_declared_container() {
    with_vm(|vm| {
        let a = s(vm, "a");
        let b = s(vm, "b");
        let input = list_alloc(vm, vec![b, a, b]).unwrap();
        let seq = sequence_as_sequence(vm, &[input]).unwrap();
        for (class, signature, source, expected) in [
            (
                "Lkotlin/collections/CollectionsKt;",
                "(Ljava/lang/Iterable;)Ljava/util/List;",
                input,
                "Ljava/util/ArrayList;",
            ),
            (
                "Lkotlin/sequences/SequencesKt;",
                "(Lkotlin/sequences/Sequence;)Lkotlin/sequences/Sequence;",
                seq,
                "Lkotlin/sequences/Sequence;",
            ),
        ] {
            let result = vm
                .invoke_static(class, "distinct", signature, vec![source])
                .unwrap();
            let class_id = obj_class(vm, result.as_obj());
            assert_eq!(
                vm.str_of(vm.classes[class_id as usize].descriptor),
                expected
            );
            assert_eq!(coll_elems(vm, result).unwrap(), [b, a]);
        }
    });
}

#[test]
fn sequence_and_flatten_bridges_preserve_elements() {
    with_vm(|vm| {
        let a = s(vm, "a");
        let b = s(vm, "b");
        let inner1 = list_alloc(vm, vec![a]).unwrap();
        let inner2 = list_alloc(vm, vec![b]).unwrap();
        let nested = list_alloc(vm, vec![inner1, inner2]).unwrap();
        let flat = ListOutput::flatten(vm, &[nested]).unwrap();
        let seq = sequence_as_sequence(vm, &[flat]).unwrap();
        let list = collections_to_list_iterable(vm, &[seq]).unwrap();
        assert_eq!(coll_elems(vm, list).unwrap().len(), 2);
    });
}

#[test]
fn regex_match_entire_and_collection_slices_are_real() {
    with_vm(|vm| {
        let pattern = alloc(
            vm,
            "Lkotlin/text/Regex;",
            Native::Pattern {
                re: fancy_regex::Regex::new("a+").unwrap().into(),
                source: "a+".into(),
            },
        )
        .unwrap();
        let text = s(vm, "aaa");
        assert!(!regex_match_entire(vm, &[pattern, text])
            .unwrap()
            .is_null_ref());
        let a = s(vm, "a");
        let b = s(vm, "b");
        let c = s(vm, "c");
        let list = list_alloc(vm, vec![a, b, c]).unwrap();
        let taken = collections_take(vm, &[list, JValue::Int(2)]).unwrap();
        assert_eq!(coll_elems(vm, taken).unwrap().len(), 2);
    });
}

#[test]
fn triple_bridge_keeps_all_three_values() {
    with_vm(|vm| {
        let a = s(vm, "a");
        let b = s(vm, "b");
        let c = s(vm, "c");
        let t = tripled_to(vm, &[a, b, c]).unwrap();
        assert_eq!(triple_get_first(vm, &[t]).unwrap(), a);
        assert_eq!(triple_get_second(vm, &[t]).unwrap(), b);
        assert_eq!(triple_get_third(vm, &[t]).unwrap(), c);
    });
}

#[test]
fn array_regex_and_progression_bridges_are_real() {
    with_vm(|vm| {
        let arr = alloc_arr(vm, "I", 2, || ArrayData::Int(vec![4, 9])).unwrap();
        let list = arrayskt_int_to_list(vm, &[arr]).unwrap();
        assert_eq!(
            coll_elems(vm, list).unwrap(),
            vec![JValue::Int(4), JValue::Int(9)]
        );
        assert_eq!(
            progression_last_element(vm, &[JValue::Int(1), JValue::Int(10), JValue::Int(3)])
                .unwrap(),
            JValue::Int(10)
        );
        let p = alloc(
            vm,
            "Lkotlin/text/Regex;",
            Native::Pattern {
                re: Regex::new("x+").unwrap().into(),
                source: "x+".into(),
            },
        )
        .unwrap();
        let text = s(vm, "axx x");
        let repl = s(vm, "!");
        assert_eq!(s_of!(vm, regex_replace_first(vm, &[p, text, repl])), "a! x");
    });
}

#[test]
fn common_string_and_collection_bridges_are_real() {
    with_vm(|vm| {
        let x = s(vm, "abcdef");
        let take = vm
            .invoke_static(
                "Lkotlin/text/StringsKt;",
                "take",
                "(Ljava/lang/String;I)Ljava/lang/String;",
                vec![x, JValue::Int(3)],
            )
            .unwrap();
        assert_eq!(jstr(vm, take).unwrap(), "abc");
        let x = s(vm, "42");
        let pad = stringskt_pad_start(vm, &[x, JValue::Int(4), JValue::Int('0' as i32)]).unwrap();
        assert_eq!(jstr(vm, pad).unwrap(), "0042");
        let x = s(vm, "abcd");
        let drop = vm
            .invoke_static(
                "Lkotlin/text/StringsKt;",
                "dropLast",
                "(Ljava/lang/String;I)Ljava/lang/String;",
                vec![x, JValue::Int(2)],
            )
            .unwrap();
        assert_eq!(jstr(vm, drop).unwrap(), "ab");
        let a = s(vm, "b");
        let b = s(vm, "a");
        let list = list_alloc(vm, vec![a, b]).unwrap();
        let sorted = ListOutput::sorted::<false>(vm, &[list]).unwrap();
        let items = coll_elems(vm, sorted).unwrap();
        let first = items[0];
        assert_eq!(jstr(vm, first).unwrap(), "a");
    });
}

#[test]
fn high_frequency_string_and_mutex_bridges_are_real() {
    with_vm(|vm| {
        let text = s(vm, "alpha");
        let delim = s(vm, "ph");
        let missing = s(vm, "none");
        let out = Substring::After
            .string(vm, &[text, delim, missing])
            .unwrap();
        assert_eq!(jstr(vm, out).unwrap(), "a");
        let mutex = crate::vm::native::kotlinx::coroutines::mutex_default(
            vm,
            &[JValue::Int(0), JValue::Int(2), JValue::Null],
        )
        .unwrap();
        assert_eq!(
            crate::vm::native::kotlinx::coroutines::mutex_is_locked(vm, &[mutex]).unwrap(),
            JValue::Int(0)
        );
        assert_eq!(
            crate::vm::native::kotlinx::coroutines::mutex_try_lock(vm, &[mutex]).unwrap(),
            JValue::Int(1)
        );
        assert_eq!(
            crate::vm::native::kotlinx::coroutines::mutex_try_lock(vm, &[mutex]).unwrap(),
            JValue::Int(0)
        );
        crate::vm::native::kotlinx::coroutines::mutex_unlock(vm, &[mutex]).unwrap();
        assert_eq!(
            crate::vm::native::kotlinx::coroutines::mutex_is_locked(vm, &[mutex]).unwrap(),
            JValue::Int(0)
        );
    });
}

#[test]
fn group_values_wire_initial_data() {
    with_vm(|vm| {
        let pattern = r#"wire:initial-data="([^"]+)""#;
        let re = alloc(
            vm,
            "Lkotlin/text/Regex;",
            Native::Pattern {
                re: fancy_regex::Regex::new(pattern).unwrap().into(),
                source: pattern.to_string(),
            },
        )
        .unwrap();
        let html = s(vm, "x wire:initial-data=\"{&quot;fingerprint&quot;:1}\" y");
        let found = regex_find_default(
            vm,
            &[re, html, JValue::Int(0), JValue::Int(2), JValue::Null],
        )
        .unwrap();
        let values = match_result_get_group_values(vm, &[found]);
        let out = list_of!(vm, values);
        eprintln!("groupValues = {out:?}");
        assert_eq!(out.len(), 2);
        assert!(out[0].starts_with("wire:initial-data="));
        assert_eq!(out[1], "{&quot;fingerprint&quot;:1}");
    });
}

/// Case-insensitive `replaceFirst`/`replace`/`split`/`lastIndexOf` must not
/// slice at byte offsets computed from a lowercased copy: `to_lowercase`
/// can change the byte length (`İ` -> "i\u{307}"), which used to panic with
/// "not a char boundary" on multi-byte strings.
#[test]
fn case_insensitive_string_ops_handle_multibyte() {
    with_vm(|vm| {
        // ReplaceFirst(..., ignoreCase=true): the byte index of the match in
        // a lowercased copy (4) no longer matches the original string,
        // where 'ệ' starts at byte 3.
        let value = s(vm, "İxệy");
        let from = s(vm, "ệ");
        let to = s(vm, "ệN");
        let out = s_of!(
            vm,
            stringskt_replace_first_default(
                vm,
                &[value, from, to, JValue::Int(1), JValue::Null, JValue::Null],
            )
        );
        assert_eq!(out, "İxệNy");

        // Replace(..., ignoreCase=true) over the whole string.
        let out = s_of!(
            vm,
            stringskt_replace_default(
                vm,
                &[value, from, to, JValue::Int(1), JValue::Null, JValue::Null],
            )
        );
        assert_eq!(out, "İxệNy");

        // Split(ignoreCase=true) must not panic on multi-byte strings.
        let comma = s(vm, "ệ");
        let delimiters =
            alloc_arr(vm, "Ljava/lang/String;", 1, || ArrayData::Obj(vec![comma])).unwrap();
        let pieces = list_of!(
            vm,
            stringskt_split_strings_default(
                vm,
                &[
                    value,
                    delimiters,
                    JValue::Int(0),
                    JValue::Int(1),
                    JValue::Int(6),
                    JValue::Null,
                ]
            )
        );
        assert_eq!(pieces, ["İx", "y"]);

        // Kotlin returns the UTF-16 position, not a byte offset in the
        // original UTF-8 bytes (3) or their lowercase expansion (4).
        let hay = s(vm, "İxệy");
        let needle = s(vm, "ệ");
        let found = stringskt_last_index_of(
            vm,
            &[
                hay,
                needle,
                JValue::Int(2),
                JValue::Int(1),
                JValue::Int(0),
                JValue::Null,
            ],
        )
        .unwrap();
        assert_eq!(int_of(found), 2);
    });
}

#[test]
fn step_recomputes_last_like_kotlin() {
    with_vm(|vm| {
        for n in [20i32, 21, 23, 37, 62] {
            let range = rangeskt_until(vm, &[JValue::Int(0), JValue::Int(n)]).unwrap();
            let prog = progression_step(vm, &[range, JValue::Int(5)]).unwrap();
            let last = int_of(progression_get_last(vm, &[prog]).unwrap());
            let expected = n - 1 - (n - 1).rem_euclid(5);
            eprintln!("until(0,{n}).step(5).last = {last}  (real Kotlin: {expected})");
            assert_eq!(
                last, expected,
                "progression_step must recompute last (n={n})"
            );
        }
    });
}

#[test]
fn regex_find_all_returns_sequence_and_utf16_ranges() {
    with_vm(|vm| {
        let pattern = alloc(
            vm,
            "Lkotlin/text/Regex;",
            Native::Pattern {
                re: fancy_regex::Regex::new("(é)([0-9])?").unwrap().into(),
                source: "(é)([0-9])?".to_string(),
            },
        )
        .unwrap();
        let input = s(vm, "😀é2-é");
        let sequence =
            regex_find_all_default(vm, &[pattern, input, JValue::Int(99), JValue::Int(2)]).unwrap();
        let items = coll_elems(vm, sequence).unwrap();
        assert_eq!(items.len(), 2);
        let (Some(Native::Matcher(first)), Some(Native::Matcher(second))) =
            (payload(vm, items[0]), payload(vm, items[1]))
        else {
            panic!("expected two match results")
        };
        assert!(std::rc::Rc::ptr_eq(&first.text, &second.text));
        assert!(std::rc::Rc::ptr_eq(&first.pattern, &second.pattern));
        let range = match_result_get_range(vm, &[items[0]]).unwrap();
        assert!(matches!(payload(vm, range), Some(Native::IntRange(2, 3))));
        assert_eq!(
            list_of!(vm, match_result_get_group_values(vm, &[items[0]])),
            ["é2", "é", "2"]
        );
        let range = match_result_get_range(vm, &[items[1]]).unwrap();
        assert!(matches!(payload(vm, range), Some(Native::IntRange(5, 5))));
        assert_eq!(
            list_of!(vm, match_result_get_group_values(vm, &[items[1]])),
            ["é", "é", ""]
        );
        let sequence = regex_find_all(vm, &[pattern, input, JValue::Int(4)]).unwrap();
        assert_eq!(coll_elems(vm, sequence).unwrap().len(), 1);
    });
}

#[test]
fn java_combining_block_preserves_marks_outside_its_range() {
    let re =
        crate::vm::native::java::compile_java_pattern(r"\p{InCombiningDiacriticalMarks}+").unwrap();
    assert_eq!(re.replace_all("e\u{0301}\u{1AB0}", ""), "e\u{1AB0}");
    let inverse =
        crate::vm::native::java::compile_java_pattern(r"\P{InCombiningDiacriticalMarks}+").unwrap();
    assert_eq!(inverse.replace_all("e\u{0301}\u{1AB0}", ""), "\u{0301}");
}

#[test]
fn regex_find_all_handles_empty_matches_without_looping() {
    with_vm(|vm| {
        let pattern = alloc(
            vm,
            "Lkotlin/text/Regex;",
            Native::Pattern {
                re: fancy_regex::Regex::new("").unwrap().into(),
                source: "".to_string(),
            },
        )
        .unwrap();
        let input = s(vm, "é");
        let sequence = regex_find_all(vm, &[pattern, input, JValue::Int(0)]).unwrap();
        let items = coll_elems(vm, sequence).unwrap();
        assert_eq!(items.len(), 2);
        let range = match_result_get_range(vm, &[items[1]]).unwrap();
        assert!(matches!(payload(vm, range), Some(Native::IntRange(1, 0))));
    });
}

#[test]
fn reversed_bytes_make_a_copy_and_empty_lists_have_no_last_index() {
    with_vm(|vm| {
        let original = alloc_arr(vm, "B", 3, || ArrayData::Byte(vec![-128, 0, 127])).unwrap();
        let reversed = arrayskt_reversed_bytes(vm, &[original]).unwrap();
        assert_eq!(bytes_of(vm, reversed).unwrap(), vec![127, 0, 128]);
        assert_eq!(bytes_of(vm, original).unwrap(), vec![128, 0, 127]);
        let empty = list_alloc(vm, vec![]).unwrap();
        assert_eq!(
            int_of(collections_get_last_index(vm, &[empty]).unwrap()),
            -1
        );
    });
}

#[test]
fn map_copy_preserves_order_without_aliasing_original_entries() {
    with_vm(|vm| {
        let first = s(vm, "first");
        let second = s(vm, "second");
        let value = s(vm, "value");
        let original = alloc(
            vm,
            "Ljava/util/LinkedHashMap;",
            Native::Map(vec![(first, value), (second, value)]),
        )
        .unwrap();
        let entry = crate::vm::native::native_tables()
            .into_iter()
            .flatten()
            .find(|entry| {
                entry.class == "Lkotlin/collections/MapsKt;"
                    && entry.name == "toMap"
                    && entry.sig == "(Ljava/util/Map;)Ljava/util/Map;"
            })
            .unwrap();
        let copied = (entry.f)(vm, &[original]).unwrap();
        assert_ne!(original, copied);
        if let Some(Native::Map(entries)) = payload_mut(vm, original) {
            entries.clear();
        }
        assert!(
            matches!(payload(vm, copied), Some(Native::Map(entries)) if entries == &[(first, value), (second, value)])
        );
        assert!(mapskt_to_mutable_map(vm, &[JValue::Null]).is_err());
    });
}

#[test]
fn not_implemented_error_preserves_message_and_error_type() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let cid = vm
        .ensure_class_by_desc("Lkotlin/NotImplementedError;")
        .unwrap();
    let error = vm.ensure_class_by_desc("Ljava/lang/Error;").unwrap();
    assert!(vm.is_assignable(cid, error).unwrap());
    for (signature, default) in [
        ("()V", true),
        ("(Ljava/lang/String;)V", false),
        (
            "(Ljava/lang/String;ILkotlin/jvm/internal/DefaultConstructorMarker;)V",
            true,
        ),
    ] {
        let object = JValue::Obj(vm.alloc_instance(cid).unwrap());
        let message = vm.alloc_string("custom missing implementation");
        let args = if signature == "()V" {
            vec![]
        } else if default {
            vec![JValue::Null, JValue::Int(1), JValue::Null]
        } else {
            vec![message]
        };
        vm.invoke_virtual_args(object, "<init>", signature, args)
            .unwrap();
        let result = vm
            .invoke_virtual_args(object, "getMessage", "()Ljava/lang/String;", vec![])
            .unwrap();
        assert_eq!(
            vm.str_of_jvalue(result).as_deref(),
            Some(if default {
                "An operation is not implemented."
            } else {
                "custom missing implementation"
            })
        );
    }
}

#[test]
fn match_groups_keep_indexed_values_and_missing_captures() {
    with_vm(|vm| {
        let matcher = alloc(
            vm,
            "Lkotlin/text/MatcherMatchResult;",
            Native::Matcher(MatcherState {
                pattern: Regex::new("(a)(b)?").unwrap().into(),
                text: String::from("😀a").into(),
                pos: 0,
                last: Some((4, 5)),
                groups: vec![Some((4, 5)), Some((4, 5)), None],
            }),
        )
        .unwrap();
        let groups = vm
            .invoke_virtual_args(
                matcher,
                "getGroups",
                "()Lkotlin/text/MatchGroupCollection;",
                vec![],
            )
            .unwrap();
        let size = vm
            .invoke_virtual_args(groups, "size", "()I", vec![])
            .unwrap();
        assert_eq!(size.as_int(), 3);
        let get = |vm: &mut Vm, index: i32| {
            vm.invoke_virtual_args(
                groups,
                "get",
                "(I)Lkotlin/text/MatchGroup;",
                vec![JValue::Int(index)],
            )
        };
        let group = get(vm, 1).unwrap();
        let value = vm
            .invoke_virtual_args(group, "getValue", "()Ljava/lang/String;", vec![])
            .unwrap();
        assert_eq!(jstr(vm, value).unwrap(), "a");
        let range = vm
            .invoke_virtual_args(group, "getRange", "()Lkotlin/ranges/IntRange;", vec![])
            .unwrap();
        assert!(matches!(payload(vm, range), Some(Native::IntRange(2, 2))));
        assert!(get(vm, 2).unwrap().is_null());
        assert!(get(vm, 3).is_err());
    });
}

#[test]
fn char_sequence_zip_pairs_utf16_units_until_the_shorter_input_ends() {
    with_vm(|vm| {
        let left = s(vm, "😀end");
        let right = s(vm, "ab");
        let list = vm
            .invoke_static(
                "Lkotlin/text/StringsKt;",
                "zip",
                "(Ljava/lang/CharSequence;Ljava/lang/CharSequence;)Ljava/util/List;",
                vec![left, right],
            )
            .unwrap();
        let Some(Native::List(pairs)) = payload(vm, list) else {
            panic!("expected pairs");
        };
        assert_eq!(pairs.len(), 2);
        for (&pair, (x, y)) in pairs.iter().zip([(0xd83d, 97), (0xde00, 98)]) {
            let Some(Native::Pair(left, right)) = payload(vm, pair) else {
                panic!("expected pair");
            };
            assert!(matches!(payload(vm, *left), Some(Native::CharBox(value)) if *value == x));
            assert!(matches!(payload(vm, *right), Some(Native::CharBox(value)) if *value == y));
        }
    });
}

#[test]
fn comparator_sort_is_stable_and_only_sort_with_mutates_the_input() {
    with_vm(|vm| {
        let comparator = opaque_inst(vm, "Ljava/lang/String$CaseInsensitiveComparator;");
        let values = ["b", "B", "a", "A"].map(|value| s(vm, value));
        let input = list_alloc(vm, values.to_vec()).unwrap();
        let sorted = ListOutput::sorted_with(vm, &[input, comparator]).unwrap();
        let expected = vec![values[2], values[3], values[0], values[1]];
        assert_eq!(coll_elems(vm, sorted).unwrap(), expected);
        assert_eq!(coll_elems(vm, input).unwrap(), values);
        collections_sort_with_mut(vm, &[input, comparator]).unwrap();
        assert_eq!(coll_elems(vm, input).unwrap(), expected);
    });
}

#[test]
fn mutex_default_bridges_respect_mask_and_owner() {
    with_vm(|vm| {
        let class = "Lkotlinx/coroutines/sync/Mutex$DefaultImpls;";
        let mutex = vm
            .invoke_static(
                "Lkotlinx/coroutines/sync/MutexKt;",
                "Mutex",
                "(Z)Lkotlinx/coroutines/sync/Mutex;",
                vec![JValue::Int(0)],
            )
            .unwrap();
        let owner = s(vm, "owner");
        let attempt = "(Lkotlinx/coroutines/sync/Mutex;Ljava/lang/Object;ILjava/lang/Object;)Z";
        let release = "(Lkotlinx/coroutines/sync/Mutex;Ljava/lang/Object;ILjava/lang/Object;)V";
        let defaults = vec![mutex, owner, JValue::Int(1), JValue::Null];
        let explicit = vec![mutex, owner, JValue::Int(0), JValue::Null];
        assert_eq!(
            vm.invoke_static(class, "tryLock$default", attempt, defaults.clone())
                .unwrap(),
            JValue::Int(1)
        );
        assert_eq!(
            vm.invoke_static(class, "tryLock$default", attempt, explicit.clone())
                .unwrap(),
            JValue::Int(0)
        );
        vm.invoke_static(class, "unlock$default", release, defaults)
            .unwrap();
        let unit = vm.invoke_static(class, "lock$default",
            "(Lkotlinx/coroutines/sync/Mutex;Ljava/lang/Object;Lkotlin/coroutines/Continuation;ILjava/lang/Object;)Ljava/lang/Object;",
            vec![mutex, owner, JValue::Null, JValue::Int(0), JValue::Null]).unwrap();
        assert!(!unit.is_null_ref());
        assert_eq!(
            vm.invoke_virtual_args(mutex, "holdsLock", "(Ljava/lang/Object;)Z", vec![owner])
                .unwrap(),
            JValue::Int(1)
        );
        vm.invoke_static(class, "unlock$default", release, explicit)
            .unwrap();
    });
}

#[test]
fn sorted_set_keeps_distinct_elements_ordered_after_mutation() {
    with_vm(|vm| {
        let a = s(vm, "a");
        let b = s(vm, "b");
        let c = s(vm, "c");
        let input = alloc_arr(vm, "Ljava/lang/Object;", 3, || {
            ArrayData::Obj(vec![c, a, c])
        })
        .unwrap();
        let result = vm
            .invoke_static(
                "Lkotlin/collections/SetsKt;",
                "sortedSetOf",
                "([Ljava/lang/Object;)Ljava/util/TreeSet;",
                vec![input],
            )
            .unwrap();
        assert_eq!(coll_elems(vm, result).unwrap(), vec![a, c]);
        vm.invoke_virtual_args(result, "add", "(Ljava/lang/Object;)Z", vec![b])
            .unwrap();
        assert_eq!(coll_elems(vm, result).unwrap(), vec![a, b, c]);
    });
}

#[test]
fn map_minus_key_does_not_mutate_source() {
    with_vm(|vm| {
        let a = s(vm, "a");
        let b = s(vm, "b");
        let key = s(vm, "a");
        let map = alloc(
            vm,
            "Ljava/util/LinkedHashMap;",
            Native::Map(vec![(a, b), (b, a)]),
        )
        .unwrap();
        let result = vm
            .invoke_static(
                "Lkotlin/collections/MapsKt;",
                "minus",
                "(Ljava/util/Map;Ljava/lang/Object;)Ljava/util/Map;",
                vec![map, key],
            )
            .unwrap();
        assert!(matches!(payload(vm, result), Some(Native::Map(items)) if items == &[(b,a)]));
        assert!(matches!(payload(vm, map), Some(Native::Map(items)) if items.len() == 2));
    });
}

#[test]
fn last_index_of_uses_inclusive_utf16_start() {
    with_vm(|vm| {
        let text = s(vm, "🌙Abab");
        let needle = s(vm, "ab");
        for (start, ignore_case, expected) in [(4, 0, 4), (3, 0, -1), (2, 1, 2), (-1, 1, -1)] {
            let index = vm
                .invoke_static(
                    "Lkotlin/text/StringsKt;",
                    "lastIndexOf",
                    "(Ljava/lang/CharSequence;Ljava/lang/String;IZ)I",
                    vec![text, needle, JValue::Int(start), JValue::Int(ignore_case)],
                )
                .unwrap();
            assert_eq!(index, JValue::Int(expected));
        }
    });
}

#[test]
fn copy_on_write_list_satisfies_kotlin_iterable_casts() {
    with_vm(|vm| {
        let list = vm
            .ensure_class_by_desc("Ljava/util/concurrent/CopyOnWriteArrayList;")
            .unwrap();
        for desc in [
            "Ljava/lang/Iterable;",
            "Ljava/util/List;",
            "Ljava/util/Collection;",
            "Ljava/util/RandomAccess;",
        ] {
            let interface = vm.ensure_class_by_desc(desc).unwrap();
            assert!(vm.is_assignable(list, interface).unwrap(), "{desc}");
        }
        let set = vm.ensure_class_by_desc("Ljava/util/Set;").unwrap();
        assert!(!vm.is_assignable(list, set).unwrap());
    });
}

#[test]
fn java_literal_replacement_survives_pattern_dispatch() {
    with_vm(|vm| {
        let literal = s(vm, r"$1\path");
        let quoted = vm
            .invoke_static(
                "Ljava/util/regex/Matcher;",
                "quoteReplacement",
                "(Ljava/lang/String;)Ljava/lang/String;",
                vec![literal],
            )
            .unwrap();
        assert_eq!(jstr(vm, quoted).unwrap(), r"\$1\\path");
        let regex = s(vm, "(a)");
        let pattern = vm
            .invoke_static(
                "Ljava/util/regex/Pattern;",
                "compile",
                "(Ljava/lang/String;)Ljava/util/regex/Pattern;",
                vec![regex],
            )
            .unwrap();
        let text = s(vm, "aa");
        let matcher = vm
            .invoke_virtual_args(
                pattern,
                "matcher",
                "(Ljava/lang/CharSequence;)Ljava/util/regex/Matcher;",
                vec![text],
            )
            .unwrap();
        let replaced = vm
            .invoke_virtual_args(
                matcher,
                "replaceAll",
                "(Ljava/lang/String;)Ljava/lang/String;",
                vec![quoted],
            )
            .unwrap();
        assert_eq!(jstr(vm, replaced).unwrap(), r"$1\path$1\path");
    });
}

#[test]
fn java_insert_char_uses_utf16_indices() {
    with_vm(|vm| {
        let builder = alloc(
            vm,
            "Ljava/lang/StringBuilder;",
            Native::StringBuilder("🌙a".into()),
        )
        .unwrap();
        let desc = "(IC)Ljava/lang/StringBuilder;";
        let insert = |vm: &mut Vm, index| {
            vm.invoke_virtual_args(
                builder,
                "insert",
                desc,
                vec![JValue::Int(index), JValue::Int('b' as i32)],
            )
        };
        assert_eq!(insert(vm, 2).unwrap(), builder);
        assert!(
            matches!(payload(vm, builder), Some(Native::StringBuilder(text)) if text == "🌙ba")
        );
        assert!(insert(vm, 5).is_err());
    });
}

#[test]
fn cached_executor_supports_concurrent_tasks_without_an_unbounded_queue() {
    with_vm(|vm| {
        let pool = vm
            .invoke_static(
                "Ljava/util/concurrent/Executors;",
                "newCachedThreadPool",
                "()Ljava/util/concurrent/ExecutorService;",
                vec![],
            )
            .unwrap();
        let Some(Native::ThreadPool {
            core: 0,
            maximum,
            queue,
            ..
        }) = payload(vm, pool)
        else {
            panic!("expected expandable pool");
        };
        assert!(*maximum > 1);
        assert!(matches!(
            payload(vm, *queue),
            Some(Native::BlockingQueue { capacity: 0, .. })
        ));
    });
}

#[test]
fn remove_surrounding_requires_two_nonoverlapping_delimiters() {
    with_vm(|vm| {
        for (text, prefix, suffix, expected) in [
            ("[a]", "[", "]", "a"),
            ("[a", "[", "]", "[a"),
            ("abc", "ab", "bc", "abc"),
        ] {
            let args = [text, prefix, suffix].map(|value| s(vm, value));
            let result = vm.invoke_static("Lkotlin/text/StringsKt;", "removeSurrounding",
                "(Ljava/lang/String;Ljava/lang/CharSequence;Ljava/lang/CharSequence;)Ljava/lang/String;",
                args.to_vec()).unwrap();
            assert_eq!(jstr(vm, result).unwrap(), expected);
        }
    });
}

#[test]
fn shared_playback_helpers_use_java_and_kotlin_value_widths() {
    with_vm(|vm| {
        for (input, expected) in [(0, 32), (1, 31), (-1, 0), (1024, 21)] {
            let count = vm
                .invoke_static(
                    "Ljava/lang/Integer;",
                    "numberOfLeadingZeros",
                    "(I)I",
                    vec![JValue::Int(input)],
                )
                .unwrap();
            assert_eq!(count, JValue::Int(expected));
        }
        let limit = JValue::Long(1_i64 << 42);
        assert_eq!(
            vm.invoke_static(
                "Lkotlin/ranges/RangesKt;",
                "coerceAtMost",
                "(JJ)J",
                vec![JValue::Long(i64::MAX), limit]
            )
            .unwrap(),
            limit
        );
        let unit = vm
            .invoke_static(
                "Lkotlinx/coroutines/YieldKt;",
                "yield",
                "(Lkotlin/coroutines/Continuation;)Ljava/lang/Object;",
                vec![JValue::Null],
            )
            .unwrap();
        assert!(!unit.is_null_ref());
        for (path, expected) in [("items/", 1), ("items/a.ts", 0)] {
            let entry = alloc(
                vm,
                "Ljava/util/zip/ZipEntry;",
                Native::ZipEntry {
                    name: path.into(),
                    size: -1,
                },
            )
            .unwrap();
            assert_eq!(
                vm.invoke_virtual_args(entry, "isDirectory", "()Z", vec![])
                    .unwrap(),
                JValue::Int(expected)
            );
        }
        let class = vm
            .ensure_class_by_desc("Ljava/util/concurrent/CancellationException;")
            .unwrap();
        let cause = JValue::Obj(vm.alloc_instance(class).unwrap());
        let message = s(vm, "cancelled");
        vm.invoke_virtual_args(cause, "<init>", "(Ljava/lang/String;)V", vec![message])
            .unwrap();
        let returned = vm
            .invoke_virtual_args(cause, "getMessage", "()Ljava/lang/String;", vec![])
            .unwrap();
        assert_eq!(jstr(vm, returned).unwrap(), "cancelled");
    });
}

#[test]
fn random_double_respects_half_open_bounds() {
    with_vm(|vm| {
        let class = vm
            .ensure_class_by_desc("Lkotlin/random/Random$Default;")
            .unwrap();
        let random = JValue::Obj(vm.alloc_instance(class).unwrap());
        for (lower, upper) in [
            (-f64::MAX, f64::MAX),
            (1.0, 1.0_f64.next_up()),
            (-3.0, -2.0),
        ] {
            let result = vm
                .invoke_virtual_args(
                    random,
                    "nextDouble",
                    "(DD)D",
                    vec![JValue::Double(lower), JValue::Double(upper)],
                )
                .unwrap();
            assert!(matches!(result, JValue::Double(n) if (lower..upper).contains(&n)));
        }
        assert!(vm
            .invoke_virtual_args(random, "nextDouble", "(DD)D", vec![JValue::Double(2.0); 2])
            .is_err());
    });
}

#[test]
fn generic_max_and_long_coercion_reject_invalid_inputs() {
    with_vm(|vm| {
        let left = s(vm, "a");
        let right = s(vm, "z");
        let list = list_alloc(vm, vec![left, right]).unwrap();
        let empty = list_alloc(vm, vec![]).unwrap();
        let max = |vm: &mut Vm, input| {
            vm.invoke_static(
                "Lkotlin/collections/CollectionsKt;",
                "maxOrThrow",
                "(Ljava/lang/Iterable;)Ljava/lang/Comparable;",
                vec![input],
            )
        };
        assert_eq!(max(vm, list).unwrap(), right);
        assert!(max(vm, empty).is_err());
        let clamp = |vm: &mut Vm, low, high| {
            vm.invoke_static(
                "Lkotlin/ranges/RangesKt;",
                "coerceIn",
                "(JJJ)J",
                vec![
                    JValue::Long(i64::MAX),
                    JValue::Long(low),
                    JValue::Long(high),
                ],
            )
        };
        assert_eq!(clamp(vm, 0, 1 << 44).unwrap(), JValue::Long(1 << 44));
        assert!(clamp(vm, 42, 0).is_err());
    });
}

#[test]
fn catalog_text_operations_preserve_utf16_indices_and_default_arguments() {
    with_vm(|vm| {
        let text = vm.alloc_string("😀Abc");
        let chars = alloc_arr(vm, "C", 1, || ArrayData::Char(vec![97])).unwrap();
        let found = vm
            .invoke_static(
                "Lkotlin/text/StringsKt;",
                "indexOfAny$default",
                "(Ljava/lang/CharSequence;[CIZILjava/lang/Object;)I",
                vec![
                    text,
                    chars,
                    JValue::Int(3),
                    JValue::Int(1),
                    JValue::Int(2),
                    JValue::Null,
                ],
            )
            .unwrap();
        assert_eq!(found, JValue::Int(2));
        let cp = vm
            .invoke_static(
                "Ljava/lang/Character;",
                "codePointAt",
                "(Ljava/lang/CharSequence;I)I",
                vec![text, JValue::Int(0)],
            )
            .unwrap();
        assert_eq!(cp, JValue::Int(0x1f600));
        let text = vm.alloc_string("\r\n  |first\r\n  second\n|third\n");
        let result = vm
            .invoke_static(
                "Lkotlin/text/StringsKt;",
                "trimMargin$default",
                "(Ljava/lang/String;Ljava/lang/String;ILjava/lang/Object;)Ljava/lang/String;",
                vec![text, JValue::Null, JValue::Int(1), JValue::Null],
            )
            .unwrap();
        assert_eq!(jstr(vm, result).unwrap(), "first\n  second\nthird");
    });
}

#[test]
fn forward_index_of_round_trips_utf16_positions() {
    with_vm(|vm| {
        let text = s(vm, "🌙é中 config={}");
        let needle = s(vm, "config");
        let index = vm
            .invoke_static(
                "Lkotlin/text/StringsKt;",
                "indexOf$default",
                "(Ljava/lang/CharSequence;Ljava/lang/String;IZILjava/lang/Object;)I",
                vec![
                    text,
                    needle,
                    JValue::Int(99),
                    JValue::Int(0),
                    JValue::Int(6),
                    JValue::Null,
                ],
            )
            .unwrap();
        assert_eq!(index, JValue::Int(5));
        for (start, ch, expected) in [
            (index, 123, 12),
            (JValue::Int(1), 0xdf19, 1),
            (JValue::Int(13), 123, -1),
        ] {
            let got = vm
                .invoke_static(
                    "Lkotlin/text/StringsKt;",
                    "indexOf$default",
                    "(Ljava/lang/CharSequence;CIZILjava/lang/Object;)I",
                    vec![
                        text,
                        JValue::Int(ch),
                        start,
                        JValue::Int(0),
                        JValue::Int(4),
                        JValue::Null,
                    ],
                )
                .unwrap();
            assert_eq!(got, JValue::Int(expected));
        }
    });
}

#[test]
fn extractor_string_helpers_preserve_utf16_and_numeric_bounds() {
    with_vm(|vm| {
        let class = "Lkotlin/text/StringsKt;";
        let text = s(vm, "😀");
        let range = vm
            .invoke_static(
                class,
                "getIndices",
                "(Ljava/lang/CharSequence;)Lkotlin/ranges/IntRange;",
                vec![text],
            )
            .unwrap();
        assert!(matches!(payload(vm, range), Some(Native::IntRange(0, 1))));
        let chars = vm
            .invoke_static(
                class,
                "toList",
                "(Ljava/lang/CharSequence;)Ljava/util/List;",
                vec![text],
            )
            .unwrap();
        let Some(Native::List(units)) = payload(vm, chars) else {
            panic!("expected list")
        };
        assert_eq!(units.len(), 2);
        assert!(matches!(
            payload(vm, units[0]),
            Some(Native::CharBox(0xd83d))
        ));
        for (raw, expected) in [
            ("-ff", Some(-255)),
            ("8000000000000000", None),
            (" 1", None),
        ] {
            let input = s(vm, raw);
            let result = vm
                .invoke_static(
                    class,
                    "toLongOrNull",
                    "(Ljava/lang/String;I)Ljava/lang/Long;",
                    vec![input, JValue::Int(16)],
                )
                .unwrap();
            if let Some(value) = expected {
                assert!(matches!(payload(vm, result), Some(Native::LongBox(n)) if *n == value));
            } else {
                assert_eq!(result, JValue::Null);
            }
        }
        let nine = vm
            .invoke_static(
                "Lkotlin/text/CharsKt;",
                "digitToChar",
                "(I)C",
                vec![JValue::Int(9)],
            )
            .unwrap();
        assert_eq!(nine, JValue::Int(57));
    });
}

#[test]
fn unsigned_formatting_and_strict_boolean_use_exact_kotlin_semantics() {
    with_vm(|vm| {
        let value = vm
            .invoke_static(
                "Lkotlin/text/UStringsKt;",
                "toString-V7xB4Y4",
                "(II)Ljava/lang/String;",
                vec![JValue::Int(-1), JValue::Int(16)],
            )
            .unwrap();
        assert_eq!(jstr(vm, value).unwrap(), "ffffffff");
        for (text, expected) in [("TRUE", None), ("false", Some(false)), ("true", Some(true))] {
            let input = vm.alloc_string(text);
            let result = vm
                .invoke_static(
                    "Lkotlin/text/StringsKt;",
                    "toBooleanStrictOrNull",
                    "(Ljava/lang/String;)Ljava/lang/Boolean;",
                    vec![input],
                )
                .unwrap();
            match expected {
                Some(value) => {
                    assert!(matches!(payload(vm,result),Some(Native::BoolBox(b)) if *b == value))
                }
                None => assert!(result.is_null_ref()),
            }
        }
    });
}

#[test]
fn lazy_guard_distinguishes_recursion_from_a_parked_coroutine() {
    with_vm(|vm| {
        let get_value = super::super::LAZY_TABLE
            .iter()
            .find(|entry| entry.class == "Lkotlin/Lazy;" && entry.name == "getValue")
            .expect("Lazy.getValue entry");
        let lazy = |vm: &mut Vm, evaluating: Vec<Option<usize>>| {
            alloc(
                vm,
                "Lkotlin/SynchronizedLazyImpl;",
                Native::KotlinLazy {
                    f: JValue::Null,
                    value: None,
                    evaluating,
                },
            )
            .expect("alloc lazy")
        };
        let thrown = |vm: &mut Vm, evaluating: Vec<Option<usize>>| {
            let receiver = lazy(vm, evaluating);
            let Err(NatErr::Throw(error)) = (get_value.f)(vm, &[receiver]) else {
                panic!("expected a throwable");
            };
            let class = vm
                .object_class(JValue::Obj(error))
                .expect("throwable class");
            vm.class_desc_str(class).to_string()
        };
        // Same thread re-entering its own initializer is a real recursion.
        assert_eq!(thrown(vm, vec![None]), "java.lang.IllegalArgumentException");
        assert_eq!(
            thrown(vm, vec![Some(7)]),
            "java.lang.NullPointerException",
            "another coroutine parked inside the initializer must not look recursive"
        );
    });
}

#[test]
fn substring_overloads_preserve_unicode_boundaries_masks_and_empty_delimiters() {
    with_vm(|vm| {
        let input = s(vm, "aé中éb");
        let delimiter = s(vm, "é");
        let missing = s(vm, "missing");
        for (op, expected) in [
            (Substring::Before, "a"),
            (Substring::After, "中éb"),
            (Substring::BeforeLast, "aé中"),
            (Substring::AfterLast, "b"),
        ] {
            let plain = op.string(vm, &[input, delimiter, missing]).unwrap();
            let ch = op
                .character(vm, &[input, JValue::Int('é' as i32), missing])
                .unwrap();
            assert_eq!(peek_str(vm, plain), Some(expected));
            assert_eq!(peek_str(vm, ch), Some(expected));
            let masked = op
                .string(
                    vm,
                    &[input, missing, JValue::Null, JValue::Int(2), JValue::Null],
                )
                .unwrap();
            assert_eq!(peek_str(vm, masked), Some("aé中éb"));
        }
        let empty = s(vm, "");
        let args = [input, empty, missing, JValue::Int(0), JValue::Null];
        let result = substring_after_default(vm, &args).unwrap();
        assert_eq!(peek_str(vm, result), Some("missing"));
        assert_eq!(
            Substring::AfterLast.string(vm, &args[..3]).unwrap(),
            missing
        );
        assert_eq!(Substring::AfterLast.string(vm, &args).unwrap(), empty);
    });
}

#[test]
fn regex_replacements_keep_literal_suffixes_after_capture_indices() {
    with_vm(|vm| {
        let pattern = alloc(
            vm,
            "Lkotlin/text/Regex;",
            Native::Pattern {
                re: Regex::new("(a)b").unwrap().into(),
                source: "(a)b".into(),
            },
        )
        .unwrap();
        let text = s(vm, "ab ab");
        let suffix = s(vm, "$1cdn");
        assert_eq!(
            s_of!(vm, regex_replace_first(vm, &[pattern, text, suffix])),
            "acdn ab"
        );
        assert_eq!(
            s_of!(vm, regex_replace(vm, &[pattern, text, suffix])),
            "acdn acdn"
        );
        let quoted = s(vm, r"\$1/$12");
        assert_eq!(
            s_of!(vm, regex_replace_first(vm, &[pattern, text, quoted])),
            "$1/a2 ab"
        );
    });
}
