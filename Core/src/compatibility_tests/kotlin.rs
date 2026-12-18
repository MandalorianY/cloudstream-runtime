use super::*;

#[test]
fn range_iterators_are_lazy_independent_and_stop_at_integer_boundaries() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    for (first, last, expected) in [
        (2, 4, vec![2, 3, 4]),
        (3, 2, vec![]),
        (i32::MAX, i32::MAX, vec![i32::MAX]),
    ] {
        let range = instance(&mut vm, "Lkotlin/ranges/IntRange;");
        call(
            &mut vm,
            range,
            "<init>",
            "(II)V",
            vec![JValue::Int(first), JValue::Int(last)],
        );
        let left = call(&mut vm, range, "iterator", "()Ljava/util/Iterator;", vec![]);
        let right = call(
            &mut vm,
            range,
            "iterator",
            "()Lkotlin/collections/IntIterator;",
            vec![],
        );
        assert_ne!(left, right);
        let mut actual = vec![];
        while call(&mut vm, left, "hasNext", "()Z", vec![]) == JValue::Int(1) {
            actual.push(call(&mut vm, left, "nextInt", "()I", vec![]).as_int());
        }
        assert_eq!(actual, expected);
        assert!(vm
            .invoke_virtual_args(left, "nextInt", "()I", vec![])
            .is_err());
        if let Some(first) = expected.first() {
            let boxed = call(&mut vm, right, "next", "()Ljava/lang/Object;", vec![]);
            assert_eq!(
                call(&mut vm, boxed, "intValue", "()I", vec![]).as_int(),
                *first
            );
        }
    }
    let descending = vm
        .invoke_static(
            "Lkotlin/ranges/RangesKt;",
            "downTo",
            "(II)Lkotlin/ranges/IntProgression;",
            vec![JValue::Int(i32::MIN + 1), JValue::Int(i32::MIN)],
        )
        .unwrap();
    let iterator = call(
        &mut vm,
        descending,
        "iterator",
        "()Ljava/util/Iterator;",
        vec![],
    );
    assert_eq!(
        call(&mut vm, iterator, "nextInt", "()I", vec![]),
        JValue::Int(i32::MIN + 1)
    );
    assert_eq!(
        call(&mut vm, iterator, "nextInt", "()I", vec![]),
        JValue::Int(i32::MIN)
    );
    assert_eq!(
        call(&mut vm, iterator, "hasNext", "()Z", vec![]),
        JValue::Int(0)
    );
}

#[test]
fn kotlin_coroutine_boxing_returns_objects() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let character = vm
        .invoke_static(
            "Lkotlin/coroutines/jvm/internal/Boxing;",
            "boxChar",
            "(C)Ljava/lang/Character;",
            vec![JValue::Int(105)],
        )
        .unwrap();
    assert_eq!(
        call(&mut vm, character, "charValue", "()C", vec![]),
        JValue::Int(105)
    );
    let float = vm
        .invoke_static(
            "Lkotlin/coroutines/jvm/internal/Boxing;",
            "boxFloat",
            "(F)Ljava/lang/Float;",
            vec![JValue::Float(1.25)],
        )
        .unwrap();
    assert_eq!(
        call(&mut vm, float, "floatValue", "()F", vec![]),
        JValue::Float(1.25)
    );
}

#[test]
fn collection_overloads_and_reverse_iteration_observe_types() {
    use dexvm::vm::object::ArrayData;
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let cid = vm.ensure_class_by_desc("[Ljava/lang/Object;").unwrap();
    let number = vm.alloc_string("first");
    let array = JValue::Obj(vm.arena.alloc(
        cid,
        vec![],
        Some(Native::Array(ArrayData::Obj(vec![number, JValue::Null]))),
    ));
    assert!(vm
        .invoke_static(
            "Lkotlin/collections/ArraysKt;",
            "requireNoNulls",
            "([Ljava/lang/Object;)[Ljava/lang/Object;",
            vec![array]
        )
        .is_err());
    let list = vm
        .invoke_static(
            "Lkotlin/collections/ArraysKt;",
            "filterNotNull",
            "([Ljava/lang/Object;)Ljava/util/List;",
            vec![array],
        )
        .unwrap();
    assert_eq!(call(&mut vm, list, "size", "()I", vec![]), JValue::Int(1));
    assert!(vm
        .invoke_virtual_args(
            list,
            "listIterator",
            "(I)Ljava/util/ListIterator;",
            vec![JValue::Int(-1)]
        )
        .is_err());
    assert!(vm
        .invoke_virtual_args(
            list,
            "listIterator",
            "(I)Ljava/util/ListIterator;",
            vec![JValue::Int(2)]
        )
        .is_err());
    let zero = call(
        &mut vm,
        list,
        "listIterator",
        "()Ljava/util/ListIterator;",
        vec![],
    );
    assert_eq!(
        call(&mut vm, zero, "hasPrevious", "()Z", vec![]),
        JValue::Int(0)
    );
    let iterator = call(
        &mut vm,
        list,
        "listIterator",
        "(I)Ljava/util/ListIterator;",
        vec![JValue::Int(1)],
    );
    assert_eq!(
        call(&mut vm, iterator, "hasPrevious", "()Z", vec![]),
        JValue::Int(1)
    );
    assert_eq!(
        call(
            &mut vm,
            iterator,
            "previous",
            "()Ljava/lang/Object;",
            vec![]
        ),
        number
    );
    assert_eq!(
        call(&mut vm, iterator, "hasPrevious", "()Z", vec![]),
        JValue::Int(0)
    );
    assert!(vm
        .invoke_virtual_args(iterator, "previous", "()Ljava/lang/Object;", vec![])
        .is_err());
    assert_eq!(
        call(&mut vm, iterator, "next", "()Ljava/lang/Object;", vec![]),
        number
    );
    let cid = vm.ensure_class_by_desc("[C").unwrap();
    let chars = JValue::Obj(vm.arena.alloc(
        cid,
        vec![],
        Some(Native::Array(ArrayData::Char(vec![105]))),
    ));
    let characters = vm
        .invoke_static(
            "Lkotlin/collections/ArraysKt;",
            "toMutableList",
            "([C)Ljava/util/List;",
            vec![chars],
        )
        .unwrap();
    let character = call(
        &mut vm,
        characters,
        "get",
        "(I)Ljava/lang/Object;",
        vec![JValue::Int(0)],
    );
    assert_eq!(
        call(&mut vm, character, "charValue", "()C", vec![]),
        JValue::Int(105)
    );
    let cid = vm.ensure_class_by_desc("Ljava/lang/Double;").unwrap();
    let boxed = JValue::Obj(
        vm.arena
            .alloc(cid, vec![], Some(Native::DoubleBox(f64::NAN))),
    );
    let cid = vm.ensure_class_by_desc("Ljava/util/ArrayList;").unwrap();
    let values = JValue::Obj(vm.arena.alloc(cid, vec![], Some(Native::List(vec![boxed]))));
    let maximum = vm
        .invoke_static(
            "Lkotlin/collections/CollectionsKt;",
            "maxOrNull",
            "(Ljava/lang/Iterable;)Ljava/lang/Double;",
            vec![values],
        )
        .unwrap();
    assert!(
        matches!(maximum, JValue::Obj(id) if matches!(vm.arena.objects[id as usize].native, Some(Native::DoubleBox(value)) if value.is_nan()))
    );
    let cid = vm
        .ensure_class_by_desc("Lkotlin/sequences/Sequence;")
        .unwrap();
    let sequence = JValue::Obj(
        vm.arena
            .alloc(cid, vec![], Some(Native::List(vec![number]))),
    );
    assert_eq!(
        vm.invoke_static(
            "Lkotlin/collections/CollectionsKt;",
            "addAll",
            "(Ljava/util/Collection;Lkotlin/sequences/Sequence;)Z",
            vec![list, sequence]
        )
        .unwrap(),
        JValue::Int(1)
    );
    assert_eq!(call(&mut vm, list, "size", "()I", vec![]), JValue::Int(2));
}

#[test]
fn indexed_values_support_destructuring_without_boxing_the_index() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let text = vm.alloc_string("ab");
    let values = vm
        .invoke_static(
            "Lkotlin/text/StringsKt;",
            "withIndex",
            "(Ljava/lang/CharSequence;)Ljava/lang/Iterable;",
            vec![text],
        )
        .unwrap();
    for (index, character) in [(0, 'a'), (1, 'b')] {
        let indexed = call(
            &mut vm,
            values,
            "get",
            "(I)Ljava/lang/Object;",
            vec![JValue::Int(index)],
        );
        assert_eq!(
            call(&mut vm, indexed, "component1", "()I", vec![]),
            JValue::Int(index)
        );
        let value = call(
            &mut vm,
            indexed,
            "component2",
            "()Ljava/lang/Object;",
            vec![],
        );
        assert_eq!(
            call(&mut vm, value, "charValue", "()C", vec![]),
            JValue::Int(character as i32)
        );
    }
    let cid = vm.ensure_class_by_desc("Ljava/util/ArrayList;").unwrap();
    let list = JValue::Obj(vm.arena.alloc(
        cid,
        vec![],
        Some(Native::List(vec![text, JValue::Null])),
    ));
    let values = vm
        .invoke_static(
            "Lkotlin/collections/CollectionsKt;",
            "withIndex",
            "(Ljava/lang/Iterable;)Ljava/lang/Iterable;",
            vec![list],
        )
        .unwrap();
    let indexed = call(
        &mut vm,
        values,
        "get",
        "(I)Ljava/lang/Object;",
        vec![JValue::Int(1)],
    );
    assert_eq!(
        call(&mut vm, indexed, "component1", "()I", vec![]),
        JValue::Int(1)
    );
    assert_eq!(
        call(
            &mut vm,
            indexed,
            "component2",
            "()Ljava/lang/Object;",
            vec![]
        ),
        JValue::Null
    );
}

#[test]
fn kotlin_join_formats_boxed_characters_numbers_and_null() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let a = vm
        .invoke_static(
            "Ljava/lang/Character;",
            "valueOf",
            "(C)Ljava/lang/Character;",
            vec![JValue::Int(65)],
        )
        .unwrap();
    let b = vm
        .invoke_static(
            "Ljava/lang/Character;",
            "valueOf",
            "(C)Ljava/lang/Character;",
            vec![JValue::Int(66)],
        )
        .unwrap();
    let n = vm
        .invoke_static(
            "Ljava/lang/Integer;",
            "valueOf",
            "(I)Ljava/lang/Integer;",
            vec![JValue::Int(7)],
        )
        .unwrap();
    let cid = vm.ensure_class_by_desc("Ljava/util/ArrayList;").unwrap();
    let list = JValue::Obj(vm.arena.alloc(
        cid,
        vec![],
        Some(Native::List(vec![a, b, n, JValue::Null])),
    ));
    let separator = vm.alloc_string("");
    let result = vm.invoke_static("Lkotlin/collections/CollectionsKt;", "joinToString$default",
        "(Ljava/lang/Iterable;Ljava/lang/CharSequence;Ljava/lang/CharSequence;Ljava/lang/CharSequence;ILjava/lang/CharSequence;Lkotlin/jvm/functions/Function1;ILjava/lang/Object;)Ljava/lang/String;",
        vec![list, separator, JValue::Null, JValue::Null, JValue::Int(0), JValue::Null, JValue::Null, JValue::Int(62), JValue::Null]).unwrap();
    assert!(
        matches!(result, JValue::Obj(id) if matches!(&vm.arena.objects[id as usize].native, Some(Native::Str(text)) if text == "AB7null"))
    );
}

#[test]
fn kotlin_regex_escape_uses_the_argument_and_matches_metacharacters_literally() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let cid = vm
        .ensure_class_by_desc("Lkotlin/text/Regex$Companion;")
        .unwrap();
    let companion = JValue::Obj(vm.alloc_instance(cid).unwrap());
    let input = vm.alloc_string("@$^^~@%?*~!!#&");
    let escaped = call(
        &mut vm,
        companion,
        "escape",
        "(Ljava/lang/String;)Ljava/lang/String;",
        vec![input],
    );
    let cid = vm.ensure_class_by_desc("Lkotlin/text/Regex;").unwrap();
    let regex = JValue::Obj(vm.alloc_instance(cid).unwrap());
    call(
        &mut vm,
        regex,
        "<init>",
        "(Ljava/lang/String;)V",
        vec![escaped],
    );
    assert_eq!(
        call(
            &mut vm,
            regex,
            "matches",
            "(Ljava/lang/CharSequence;)Z",
            vec![input]
        ),
        JValue::Int(1)
    );
    let other = vm.alloc_string("ordinary text");
    assert_eq!(
        call(
            &mut vm,
            regex,
            "matches",
            "(Ljava/lang/CharSequence;)Z",
            vec![other]
        ),
        JValue::Int(0)
    );
}

#[test]
fn coroutine_mutex_preserves_owner_and_rejects_wrong_unlock() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let mutex = vm
        .invoke_static(
            "Lkotlinx/coroutines/sync/MutexKt;",
            "Mutex",
            "(Z)Lkotlinx/coroutines/sync/Mutex;",
            vec![JValue::Int(0)],
        )
        .unwrap();
    let owner = vm.alloc_string("owner");
    let other = vm.alloc_string("other");
    assert_eq!(
        call(
            &mut vm,
            mutex,
            "tryLock",
            "(Ljava/lang/Object;)Z",
            vec![owner]
        ),
        JValue::Int(1)
    );
    assert_eq!(
        call(
            &mut vm,
            mutex,
            "tryLock",
            "(Ljava/lang/Object;)Z",
            vec![other]
        ),
        JValue::Int(0)
    );
    assert!(vm
        .invoke_virtual_args(mutex, "unlock", "(Ljava/lang/Object;)V", vec![other])
        .is_err());
    if let JValue::Obj(root) = mutex {
        vm.gc(&[root]);
    }
    assert_eq!(
        call(
            &mut vm,
            mutex,
            "holdsLock",
            "(Ljava/lang/Object;)Z",
            vec![owner]
        ),
        JValue::Int(1)
    );
    call(
        &mut vm,
        mutex,
        "unlock",
        "(Ljava/lang/Object;)V",
        vec![owner],
    );
    assert_eq!(
        call(&mut vm, mutex, "getIsLocked", "()Z", vec![]),
        JValue::Int(0)
    );
}

#[test]
fn monotonic_marks_report_elapsed_time_on_the_vm_clock() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    vm.monotonic_origin = std::time::Instant::now() - std::time::Duration::from_secs(2);
    let class = vm.intern("Lkotlin/time/TimeSource$Monotonic;");
    let name = vm.intern("INSTANCE");
    let clock = vm
        .static_field_get(dexvm::vm::FieldRef {
            class_desc: class,
            name,
            ty: class,
        })
        .unwrap();
    let mark = call(&mut vm, clock, "markNow-z9LOYto", "()J", vec![]);
    assert!(matches!(mark, JValue::Long(value) if value >= 2_000_000_000));
    vm.monotonic_origin -= std::time::Duration::from_secs(3);
    let elapsed = vm
        .invoke_static(
            "Lkotlin/time/TimeSource$Monotonic$ValueTimeMark;",
            "elapsedNow-UwyO8pc",
            "(J)J",
            vec![mark],
        )
        .unwrap();
    let millis = vm
        .invoke_static(
            "Lkotlin/time/Duration;",
            "getInWholeMilliseconds-impl",
            "(J)J",
            vec![elapsed],
        )
        .unwrap();
    assert!(matches!(millis, JValue::Long(value) if (3000..3100).contains(&value)));
}

#[test]
fn safe_continuation_can_be_passed_as_kotlin_continuation() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let safe = vm
        .ensure_class_by_desc("Lkotlin/coroutines/SafeContinuation;")
        .unwrap();
    let interface = vm
        .ensure_class_by_desc("Lkotlin/coroutines/Continuation;")
        .unwrap();
    assert!(vm.is_assignable(safe, interface).unwrap());
}

#[test]
fn kotlin_double_extrema_handle_empty_nan_and_signed_zero() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    for (numbers, min, max) in [
        (vec![], f64::NAN, f64::NAN),
        (vec![-3.5, 6.25, 1.0], -3.5, 6.25),
        (vec![1.0, f64::NAN], f64::NAN, f64::NAN),
        (vec![0.0, -0.0], -0.0, 0.0),
        (vec![-0.0, 0.0], -0.0, 0.0),
        (vec![-0.0, -0.0], -0.0, -0.0),
        (vec![0.0, 0.0], 0.0, 0.0),
    ] {
        let cid = vm.ensure_class_by_desc("Ljava/lang/Double;").unwrap();
        let values = numbers
            .iter()
            .map(|n| JValue::Obj(vm.arena.alloc(cid, vec![], Some(Native::DoubleBox(*n)))))
            .collect();
        let cid = vm.ensure_class_by_desc("Ljava/util/ArrayList;").unwrap();
        let list = JValue::Obj(vm.arena.alloc(cid, vec![], Some(Native::List(values))));
        for (name, expected) in [("minOrThrow", min), ("maxOrThrow", max)] {
            let result = vm.invoke_static(
                "Lkotlin/collections/CollectionsKt;",
                name,
                "(Ljava/lang/Iterable;)D",
                vec![list],
            );
            if numbers.is_empty() {
                assert!(matches!(result, Err(JvmError::Uncaught(_))));
                continue;
            }
            let JValue::Double(value) = result.unwrap() else {
                panic!("expected a double");
            };
            if expected.is_nan() {
                assert!(value.is_nan());
            } else {
                assert_eq!(value.to_bits(), expected.to_bits(), "{name}({numbers:?})");
            }
        }
    }
}
