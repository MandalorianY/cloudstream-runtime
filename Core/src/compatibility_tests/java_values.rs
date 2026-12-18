use super::*;

#[test]
fn character_categories_support_accents_surrogates_and_supplementary_codepoints() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    for (value, expected) in [
        ('A' as i32, 1),
        ('é' as i32, 2),
        (0x301, 6),
        (0x903, 8),
        (0x1f600, 28),
        (0xd800, 19),
        (-1, 0),
        (0x110000, 0),
    ] {
        assert_eq!(
            vm.invoke_static(
                "Ljava/lang/Character;",
                "getType",
                "(I)I",
                vec![JValue::Int(value)]
            )
            .unwrap(),
            JValue::Int(expected)
        );
        if (0..=65535).contains(&value) {
            assert_eq!(
                vm.invoke_static(
                    "Ljava/lang/Character;",
                    "getType",
                    "(C)I",
                    vec![JValue::Int(value)]
                )
                .unwrap(),
                JValue::Int(expected)
            );
        }
    }
}

#[test]
fn nullable_string_concatenation_matches_java_for_both_dex_null_forms() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    for value in [JValue::Null, JValue::Int(0)] {
        let builder = instance(&mut vm, "Ljava/lang/StringBuilder;");
        call(&mut vm, builder, "<init>", "()V", vec![]);
        for signature in [
            "(Ljava/lang/String;)Ljava/lang/StringBuilder;",
            "(Ljava/lang/CharSequence;)Ljava/lang/StringBuilder;",
            "(Ljava/lang/Object;)Ljava/lang/StringBuilder;",
        ] {
            assert_eq!(
                call(&mut vm, builder, "append", signature, vec![value]),
                builder
            );
        }
        let result = call(&mut vm, builder, "toString", "()Ljava/lang/String;", vec![]);
        assert_eq!(vm.str_of_jvalue(result).as_deref(), Some("nullnullnull"));
    }
}

#[test]
fn string_builder_appendable_bridge_preserves_filtered_text() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let builder = instance(&mut vm, "Ljava/lang/StringBuilder;");
    call(&mut vm, builder, "<init>", "()V", vec![]);
    let appendable = vm.ensure_class_by_desc("Ljava/lang/Appendable;").unwrap();
    assert!(vm
        .is_assignable(
            vm.arena.objects[builder.as_obj() as usize].class,
            appendable
        )
        .unwrap());
    for ch in "Lien principal".chars() {
        assert_eq!(
            call(
                &mut vm,
                builder,
                "append",
                "(C)Ljava/lang/Appendable;",
                vec![JValue::Int(ch as i32)]
            ),
            builder
        );
    }
    let result = call(&mut vm, builder, "toString", "()Ljava/lang/String;", vec![]);
    assert!(
        matches!(vm.arena.objects[result.as_obj() as usize].native.as_ref(), Some(Native::Str(value)) if value == "Lien principal")
    );
}

#[test]
fn floating_arithmetic_reinterprets_dex_constant_bits() {
    let dex = dexvm::dex::DexFile::parse(include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../Tests/Fixtures/runtime-fixture.dex"
    )))
    .unwrap();
    let mut vm = Vm::new(vec![dex], Box::new(std::io::sink())).unwrap();
    for value in [1.25, -1.25, 0.0, f64::INFINITY, f64::NAN] {
        let actual = vm
            .invoke_static(
                "Lapp/cloudstream/RuntimeFixture;",
                "doubleArithmetic",
                "(D)D",
                vec![JValue::Double(value)],
            )
            .unwrap();
        let expected = (value % 1.0 + 2.5) * 4.0 - value / 2.0;
        assert!(
            matches!(actual, JValue::Double(actual) if actual == expected || actual.is_nan() && expected.is_nan())
        );
        let value = value as f32;
        let actual = vm
            .invoke_static(
                "Lapp/cloudstream/RuntimeFixture;",
                "floatArithmetic",
                "(F)F",
                vec![JValue::Float(value)],
            )
            .unwrap();
        let expected = (value % 1.0 + 2.5) * 4.0 - value / 2.0;
        assert!(
            matches!(actual, JValue::Float(actual) if actual == expected || actual.is_nan() && expected.is_nan())
        );
    }
    for (name, signature, arguments, expected) in [
        (
            "doubleTwoAddress",
            "(DD)D",
            vec![JValue::Double(1.25), JValue::Double(1.0)],
            JValue::Double(0.25),
        ),
        (
            "floatTwoAddress",
            "(FF)F",
            vec![JValue::Float(1.25), JValue::Float(1.0)],
            JValue::Float(0.25),
        ),
        (
            "constantDoubleNegation",
            "(Z)D",
            vec![JValue::Int(1)],
            JValue::Double(-1.25),
        ),
        (
            "constantFloatNegation",
            "(Z)F",
            vec![JValue::Int(1)],
            JValue::Float(-1.25),
        ),
        (
            "constantDoubleConversion",
            "(Z)I",
            vec![JValue::Int(1)],
            JValue::Int(1),
        ),
        (
            "constantFloatConversion",
            "(Z)J",
            vec![JValue::Int(1)],
            JValue::Long(1),
        ),
    ] {
        assert_eq!(
            vm.invoke_static(
                "Lapp/cloudstream/RuntimeFixture;",
                name,
                signature,
                arguments
            )
            .unwrap(),
            expected,
            "{name}"
        );
    }
}

#[test]
fn floating_comparisons_reinterpret_dex_constant_bits() {
    let dex = dexvm::dex::DexFile::parse(include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../Tests/Fixtures/runtime-fixture.dex"
    )))
    .unwrap();
    let mut vm = Vm::new(vec![dex], Box::new(std::io::sink())).unwrap();
    for (value, expected) in [
        (384.0, true),
        (0.0, false),
        (-1.0, false),
        (1001.0, false),
        (f64::NAN, false),
        (f64::INFINITY, false),
    ] {
        assert_eq!(
            vm.invoke_static(
                "Lapp/cloudstream/RuntimeFixture;",
                "positiveDouble",
                "(D)Z",
                vec![JValue::Double(value)]
            )
            .unwrap(),
            JValue::Int(i32::from(expected))
        );
        assert_eq!(
            vm.invoke_static(
                "Lapp/cloudstream/RuntimeFixture;",
                "positiveFloat",
                "(F)Z",
                vec![JValue::Float(value as f32)]
            )
            .unwrap(),
            JValue::Int(i32::from(expected))
        );
    }
}

#[test]
fn dynamic_strings_are_reclaimed_unless_reachable() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let retained = vm.alloc_string("retained by a collection");
    let discarded = vm.alloc_string("temporary response body");
    let cid = vm.ensure_class_by_desc("Ljava/util/ArrayList;").unwrap();
    let root = vm
        .arena
        .alloc(cid, vec![], Some(Native::List(vec![retained])));
    assert!(vm.gc(&[root]) > 0);
    assert!(!vm
        .runtime_strings
        .values()
        .flatten()
        .any(|&id| JValue::Obj(id) == discarded));
    assert!(vm
        .runtime_strings
        .values()
        .flatten()
        .any(|&id| JValue::Obj(id) == retained));
    assert_eq!(vm.alloc_string("retained by a collection"), retained);
    assert!(matches!(discarded, JValue::Obj(id) if vm.arena.objects[id as usize].native.is_none()));
    let replacement = vm.alloc_string("temporary response body");
    assert!(
        matches!(replacement, JValue::Obj(id) if matches!(&vm.arena.objects[id as usize].native, Some(Native::Str(text)) if text == "temporary response body"))
    );
    vm.gc(&[]);
    assert!(vm.runtime_strings.is_empty());
}

#[test]
fn string_value_of_object_distinguishes_null_from_numeric_zero() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    for (signature, value, expected) in [
        (
            "(Ljava/lang/Object;)Ljava/lang/String;",
            JValue::Int(0),
            "null",
        ),
        (
            "(Ljava/lang/Object;)Ljava/lang/String;",
            JValue::Null,
            "null",
        ),
        ("(I)Ljava/lang/String;", JValue::Int(0), "0"),
    ] {
        let result = vm
            .invoke_static("Ljava/lang/String;", "valueOf", signature, vec![value])
            .unwrap();
        assert_eq!(vm.str_of_jvalue(result).as_deref(), Some(expected));
    }
}

#[test]
fn sdk_failure_handler_can_check_guest_exception_types() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let argument = vm
        .ensure_class_by_desc("Ljava/lang/IllegalArgumentException;")
        .unwrap();
    for (exception, parent) in [
        (
            "Ljava/lang/NoSuchFieldException;",
            "Ljava/lang/ReflectiveOperationException;",
        ),
        (
            "Ljava/lang/NoSuchFieldError;",
            "Ljava/lang/IncompatibleClassChangeError;",
        ),
        (
            "Lkotlin/reflect/full/NoSuchPropertyException;",
            "Ljava/lang/Exception;",
        ),
        (
            "Ljavax/net/ssl/SSLHandshakeException;",
            "Ljavax/net/ssl/SSLException;",
        ),
    ] {
        let exception = vm.ensure_class_by_desc(exception).unwrap();
        let parent = vm.ensure_class_by_desc(parent).unwrap();
        assert!(vm.is_assignable(exception, parent).unwrap());
        assert!(!vm.is_assignable(argument, exception).unwrap());
    }
}
