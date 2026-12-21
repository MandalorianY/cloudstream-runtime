use super::*;

fn vm() -> Vm {
    Vm::new(vec![], Box::new(std::io::sink())).unwrap()
}

fn wrap(vm: &mut Vm, iterator: JValue) -> JValue {
    vm.invoke_static(
        "Lkotlin/sequences/SequencesKt;",
        "asSequence",
        "(Ljava/util/Iterator;)Lkotlin/sequences/Sequence;",
        vec![iterator],
    )
    .unwrap()
}

fn assert_throw_class(vm: &Vm, error: NatErr, descriptor: &str) {
    let NatErr::Throw(object) = error else {
        panic!("expected a guest exception, got {error:?}");
    };
    let class = vm.arena.objects[object as usize].class;
    assert_eq!(vm.str_of(vm.classes[class as usize].descriptor), descriptor);
}

#[test]
fn first_returns_null_elements_consumes_only_one_and_throws_for_empty_sequence() {
    let mut vm = vm();
    let list = list_alloc(&mut vm, vec![JValue::Null, JValue::Int(2)]).unwrap();
    let iterator = list_iterator(&mut vm, &[list]).unwrap();
    let sequence = wrap(&mut vm, iterator);
    assert_eq!(
        vm.invoke_static(
            "Lkotlin/sequences/SequencesKt;",
            "first",
            "(Lkotlin/sequences/Sequence;)Ljava/lang/Object;",
            vec![sequence]
        )
        .unwrap(),
        JValue::Null
    );
    assert_eq!(iter_next(&mut vm, &[iterator]).unwrap(), JValue::Int(2));
    let empty = list_alloc(&mut vm, vec![]).unwrap();
    let sequence = sequence_as_sequence(&mut vm, &[empty]).unwrap();
    let error = sequence_first(&mut vm, &[sequence]).unwrap_err();
    assert_throw_class(&vm, error, "Ljava/util/NoSuchElementException;");
    let error = sequence_first(&mut vm, &[JValue::Null]).unwrap_err();
    assert_throw_class(&vm, error, "Ljava/lang/NullPointerException;");
}

#[test]
fn single_or_null_checks_cardinality_without_consuming_the_second_element() {
    let mut vm = vm();
    let one = JValue::Int(1);
    let two = JValue::Int(2);
    for (values, expected) in [
        (vec![], JValue::Null),
        (vec![one], one),
        (vec![one, two], JValue::Null),
    ] {
        let multiple = values.len() > 1;
        let list = list_alloc(&mut vm, values).unwrap();
        let iterator = list_iterator(&mut vm, &[list]).unwrap();
        let sequence = wrap(&mut vm, iterator);
        assert_eq!(
            vm.invoke_static(
                "Lkotlin/sequences/SequencesKt;",
                "singleOrNull",
                "(Lkotlin/sequences/Sequence;)Ljava/lang/Object;",
                vec![sequence],
            )
            .unwrap(),
            expected
        );
        if multiple {
            assert_eq!(iter_next(&mut vm, &[iterator]).unwrap(), two);
        }
    }
}

#[test]
fn iterator_sequence_is_lazy_and_keeps_the_original_cursor() {
    let mut vm = vm();
    let list = list_alloc(
        &mut vm,
        vec![JValue::Int(1), JValue::Int(2), JValue::Int(3)],
    )
    .unwrap();
    let iterator = list_iterator(&mut vm, &[list]).unwrap();
    assert_eq!(iter_next(&mut vm, &[iterator]).unwrap(), JValue::Int(1));
    let sequence = wrap(&mut vm, iterator);
    // Wrapping neither snapshots the remaining values nor advances the cursor.
    assert_eq!(iter_next(&mut vm, &[iterator]).unwrap(), JValue::Int(2));
    let acquired = vm
        .invoke_virtual(sequence, "iterator", "()Ljava/util/Iterator;")
        .unwrap();
    assert_eq!(acquired, iterator);
    assert_eq!(iter_next(&mut vm, &[acquired]).unwrap(), JValue::Int(3));
    assert_eq!(iter_has_next(&mut vm, &[acquired]).unwrap(), JValue::Int(0));
    let error = sequence_iterator(&mut vm, &[sequence]).unwrap_err();
    assert_throw_class(&vm, error, "Ljava/lang/IllegalStateException;");
}

#[test]
fn iterator_sequence_materialization_preserves_nulls_and_rejects_reuse() {
    let mut vm = vm();
    let values = vec![JValue::Int(7), JValue::Null, JValue::Int(9)];
    let list = list_alloc(&mut vm, values.clone()).unwrap();
    let iterator = list_iterator(&mut vm, &[list]).unwrap();
    let sequence = wrap(&mut vm, iterator);
    let result = vm
        .invoke_static(
            "Lkotlin/sequences/SequencesKt;",
            "toList",
            "(Lkotlin/sequences/Sequence;)Ljava/util/List;",
            vec![sequence],
        )
        .unwrap();
    assert_eq!(coll_elems(&mut vm, result).unwrap(), values);
    let error = sequence_to_list(&mut vm, &[sequence]).unwrap_err();
    assert_throw_class(&vm, error, "Ljava/lang/IllegalStateException;");
    let empty = list_alloc(&mut vm, vec![]).unwrap();
    let iterator = list_iterator(&mut vm, &[empty]).unwrap();
    let sequence = wrap(&mut vm, iterator);
    assert!(coll_elems(&mut vm, sequence).unwrap().is_empty());
    let error = iterator_as_sequence(&mut vm, &[JValue::Null]).unwrap_err();
    assert_throw_class(&vm, error, "Ljava/lang/NullPointerException;");
}

#[test]
fn iterator_sequence_keeps_gc_references_until_the_iterator_is_handed_out() {
    let mut vm = vm();
    let value = vm.alloc_string("sequence-owned value");
    let list = list_alloc(&mut vm, vec![value]).unwrap();
    let iterator = list_iterator(&mut vm, &[list]).unwrap();
    let sequence = wrap(&mut vm, iterator);
    vm.gc(&[sequence.as_obj()]);
    assert!(vm.arena.is_allocated(iterator.as_obj()));
    assert!(vm.arena.is_allocated(list.as_obj()));
    assert!(vm.arena.is_allocated(value.as_obj()));
    assert_eq!(sequence_iterator(&mut vm, &[sequence]).unwrap(), iterator);
    // The consumed wrapper no longer retains the iterator and its collection.
    vm.gc(&[sequence.as_obj()]);
    assert!(!vm.arena.is_allocated(iterator.as_obj()));
    assert!(!vm.arena.is_allocated(list.as_obj()));
    assert!(!vm.arena.is_allocated(value.as_obj()));
}

#[test]
fn iterator_sequence_materialization_obeys_the_collection_limit() {
    let mut vm = vm();
    let list = list_alloc(&mut vm, vec![JValue::Null; 20_001]).unwrap();
    let iterator = list_iterator(&mut vm, &[list]).unwrap();
    let sequence = wrap(&mut vm, iterator);
    assert!(matches!(coll_elems(&mut vm, sequence),
        Err(NatErr::Fatal(JvmError::Resolution(message))) if message == "collection iteration limit"));
    let error = sequence_iterator(&mut vm, &[sequence]).unwrap_err();
    assert_throw_class(&vm, error, "Ljava/lang/IllegalStateException;");
}

#[test]
fn iterator_sequence_propagates_custom_iterator_exceptions_only_on_consumption() {
    let mut vm = vm();
    vm.register_native(ne!(
        "Ltest/FailingIterator;",
        "hasNext",
        "()Z",
        true,
        |_vm, _args| Ok(JValue::Int(1))
    ))
    .unwrap();
    vm.register_native(ne!(
        "Ltest/FailingIterator;",
        "next",
        "()Ljava/lang/Object;",
        true,
        |vm, _args| Err(iae(vm, "iterator failed"))
    ))
    .unwrap();
    let iterator = alloc(&mut vm, "Ltest/FailingIterator;", Native::Opaque).unwrap();
    let sequence = wrap(&mut vm, iterator);
    let error = coll_elems(&mut vm, sequence).unwrap_err();
    assert_throw_class(&vm, error, "Ljava/lang/IllegalArgumentException;");
}

#[test]
fn generator_yields_lazily_keeps_gc_roots_and_finishes_once() {
    let mut vm = vm();
    vm.register_native(ne!(
        "Ltest/Generator;",
        "invoke",
        "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
        true,
        |vm, args| {
            let value = vm.alloc_string("yielded");
            sequence_yield(vm, &[args[1], value, args[0]])
        }
    ))
    .unwrap();
    vm.register_native(ne!(
        "Ltest/Generator;",
        "invokeSuspend",
        "(Ljava/lang/Object;)Ljava/lang/Object;",
        true,
        |_vm, _args| Ok(JValue::Null)
    ))
    .unwrap();
    let block = alloc(&mut vm, "Ltest/Generator;", Native::Opaque).unwrap();
    let sequence = sequence_builder(&mut vm, &[block]).unwrap();
    let iterator = sequence_iterator(&mut vm, &[sequence]).unwrap();
    assert!(matches!(
        payload(&vm, iterator),
        Some(Native::GeneratorIterator { next: None, .. })
    ));
    assert_eq!(
        generator_has_next(&mut vm, &[iterator]).unwrap(),
        JValue::Int(1)
    );
    // Repeated hasNext must not resume the generator or lose its pending value.
    assert_eq!(
        generator_has_next(&mut vm, &[iterator]).unwrap(),
        JValue::Int(1)
    );
    vm.gc(&[iterator.as_obj()]);
    assert!(vm.arena.is_allocated(block.as_obj()));
    let value = generator_next(&mut vm, &[iterator]).unwrap();
    assert_eq!(jstr(&mut vm, value).unwrap(), "yielded");
    assert_eq!(
        generator_has_next(&mut vm, &[iterator]).unwrap(),
        JValue::Int(0)
    );
    assert_eq!(
        generator_has_next(&mut vm, &[iterator]).unwrap(),
        JValue::Int(0)
    );
    let error = generator_next(&mut vm, &[iterator]).unwrap_err();
    assert_throw_class(&vm, error, "Ljava/util/NoSuchElementException;");
    let fresh = sequence_builder(&mut vm, &[block]).unwrap();
    let again = sequence_iterator(&mut vm, &[fresh]).unwrap();
    assert_ne!(again, iterator);
}

#[test]
fn suspended_sentinel_has_stable_identity_across_gc() {
    let mut vm = vm();
    let first = vm
        .invoke_static(
            "Lkotlin/coroutines/intrinsics/IntrinsicsKt;",
            "getCOROUTINE_SUSPENDED",
            "()Ljava/lang/Object;",
            vec![],
        )
        .unwrap();
    vm.gc(&[]);
    let second = vm
        .invoke_static(
            "Lkotlin/coroutines/intrinsics/IntrinsicsKt;",
            "getCOROUTINE_SUSPENDED",
            "()Ljava/lang/Object;",
            vec![],
        )
        .unwrap();
    assert_eq!(first, second);
    assert!(vm.arena.is_allocated(first.as_obj()));
}

#[test]
fn line_sequence_handles_all_newline_styles_and_trailing_empty_line() {
    let mut vm = vm();
    for (input, expected) in [("a\r\nb\rc\n", vec!["a", "b", "c", ""]), ("", vec![""])] {
        let input = vm.alloc_string(input);
        let sequence = vm
            .invoke_static(
                "Lkotlin/text/StringsKt;",
                "lineSequence",
                "(Ljava/lang/CharSequence;)Lkotlin/sequences/Sequence;",
                vec![input],
            )
            .unwrap();
        let values = coll_elems(&mut vm, sequence).unwrap();
        assert_eq!(
            values
                .into_iter()
                .map(|v| jstr(&mut vm, v).unwrap())
                .collect::<Vec<_>>(),
            expected
        );
    }
}

#[test]
fn restricted_generator_is_a_continuation_and_function_base() {
    let mut vm = vm();
    let source = vm
        .ensure_class_by_desc("Lkotlin/coroutines/jvm/internal/RestrictedSuspendLambda;")
        .unwrap();
    for descriptor in [
        "Lkotlin/coroutines/Continuation;",
        "Lkotlin/jvm/internal/FunctionBase;",
    ] {
        let target = vm.ensure_class_by_desc(descriptor).unwrap();
        assert!(vm.is_assignable(source, target).unwrap());
    }
}

#[test]
fn none_checks_lazily_and_respects_constrained_sequences() {
    let mut vm = vm();
    for empty in [true, false] {
        let values = if empty { vec![] } else { vec![JValue::Int(7)] };
        let list = list_alloc(&mut vm, values).unwrap();
        let iterator = list_iterator(&mut vm, &[list]).unwrap();
        let sequence = wrap(&mut vm, iterator);
        let none = |vm: &mut Vm| {
            vm.invoke_static(
                "Lkotlin/sequences/SequencesKt;",
                "none",
                "(Lkotlin/sequences/Sequence;)Z",
                vec![sequence],
            )
        };
        assert_eq!(none(&mut vm).unwrap(), JValue::Int(i32::from(empty)));
        assert!(none(&mut vm).is_err());
        if !empty {
            assert_eq!(iter_next(&mut vm, &[iterator]).unwrap(), JValue::Int(7));
        }
    }
}

#[test]
fn yield_all_retains_delegate_across_gc_and_resumes_once() {
    let mut vm = vm();
    vm.register_native(ne!(
        "Ltest/Generator;",
        "invoke",
        "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
        true,
        |vm, args| {
            let empty = list_alloc(vm, vec![])?;
            let unit = sequence_yield_all(vm, &[args[1], empty, args[0]])?;
            assert_eq!(
                vm.class_desc_str(vm.arena.objects[unit.as_obj() as usize].class),
                "kotlin.Unit"
            );
            let tail = vm.alloc_string("tail");
            let list = list_alloc(vm, vec![JValue::Null, tail])?;
            inv_virt(
                vm,
                args[1],
                "yieldAll",
                "(Ljava/lang/Iterable;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;",
                &[list, args[0]],
            )
        }
    ))
    .unwrap();
    vm.register_native(ne!(
        "Ltest/Generator;",
        "invokeSuspend",
        "(Ljava/lang/Object;)Ljava/lang/Object;",
        true,
        |_vm, _args| Ok(JValue::Null)
    ))
    .unwrap();
    let block = alloc(&mut vm, "Ltest/Generator;", Native::Opaque).unwrap();
    let sequence = sequence_builder(&mut vm, &[block]).unwrap();
    let iterator = sequence_iterator(&mut vm, &[sequence]).unwrap();
    assert_eq!(generator_next(&mut vm, &[iterator]).unwrap(), JValue::Null);
    vm.gc(&[iterator.as_obj()]);
    for _ in 0..2 {
        assert_eq!(
            generator_has_next(&mut vm, &[iterator]).unwrap(),
            JValue::Int(1)
        );
    }
    let tail = generator_next(&mut vm, &[iterator]).unwrap();
    assert_eq!(jstr(&mut vm, tail).unwrap(), "tail");
    assert_eq!(
        generator_has_next(&mut vm, &[iterator]).unwrap(),
        JValue::Int(0)
    );
}

#[test]
fn adjacent_pairs_include_appended_null_and_preserve_original() {
    let mut vm = vm();
    let a = vm.alloc_string("first");
    let b = vm.alloc_string("last");
    let sequence = SequenceOutput::finish(&mut vm, vec![a, b]).unwrap();
    let owner = "Lkotlin/sequences/SequencesKt;";
    let appended = vm
        .invoke_static(
            owner,
            "plus",
            "(Lkotlin/sequences/Sequence;Ljava/lang/Object;)Lkotlin/sequences/Sequence;",
            vec![sequence, JValue::Null],
        )
        .unwrap();
    let result = vm
        .invoke_static(
            owner,
            "zipWithNext",
            "(Lkotlin/sequences/Sequence;)Lkotlin/sequences/Sequence;",
            vec![appended],
        )
        .unwrap();
    assert_eq!(coll_elems(&mut vm, sequence).unwrap(), [a, b]);
    let pairs = coll_elems(&mut vm, result).unwrap();
    assert_eq!(pairs.len(), 2);
    for (pair, expected) in pairs.into_iter().zip([(a, b), (b, JValue::Null)]) {
        let Some(Native::Pair(left, right)) = payload(&vm, pair) else {
            panic!("expected a pair")
        };
        assert_eq!((*left, *right), expected);
    }
}
