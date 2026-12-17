//! Contract tests for shared Android/Java shims; no network or package fixtures.
use dexvm::permission::{NetworkPermission, Permission};
use dexvm::vm::native::http::{HttpData, HttpResp};
use dexvm::vm::{error::JvmError, object::Native, value::JValue, Vm};
use std::{cell::RefCell, rc::Rc};

fn call(vm: &mut Vm, object: JValue, name: &str, signature: &str, args: Vec<JValue>) -> JValue {
    vm.invoke_virtual_args(object, name, signature, args)
        .unwrap()
}

fn instance(vm: &mut Vm, descriptor: &str) -> JValue {
    let class = vm.ensure_class_by_desc(descriptor).unwrap();
    JValue::Obj(vm.alloc_instance(class).unwrap())
}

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
fn json_quote_uses_the_static_argument_and_escapes_browser_input() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    for source in [Some("line\n\"quoted\"\\é"), None] {
        let value = source
            .map(|text| vm.alloc_string(text))
            .unwrap_or(JValue::Null);
        let result = vm
            .invoke_static(
                "Lorg/json/JSONObject;",
                "quote",
                "(Ljava/lang/String;)Ljava/lang/String;",
                vec![value],
            )
            .unwrap();
        let Some(Native::Str(text)) = vm.arena.objects[result.as_obj() as usize].native.as_ref()
        else {
            panic!("missing quoted string")
        };
        assert_eq!(
            text.parse::<dexvm::vm::browser::Value>().unwrap().as_str(),
            Some(source.unwrap_or_default())
        );
    }
}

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
fn json_null_is_a_rooted_sentinel_and_java_null_removes_object_entries() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let field = dexvm::vm::FieldRef {
        class_desc: vm.intern("Lorg/json/JSONObject;"),
        name: vm.intern("NULL"),
        ty: vm.intern("Ljava/lang/Object;"),
    };
    let sentinel = vm.static_field_get(field).unwrap();
    assert!(!sentinel.is_null_ref());
    assert_eq!(vm.static_field_get(field).unwrap(), sentinel);
    assert_eq!(
        call(
            &mut vm,
            sentinel,
            "equals",
            "(Ljava/lang/Object;)Z",
            vec![JValue::Null]
        ),
        JValue::Int(1)
    );
    let object = instance(&mut vm, "Lorg/json/JSONObject;");
    let source = vm.alloc_string(r#"{"present":null}"#);
    let object = call(
        &mut vm,
        object,
        "<init>",
        "(Ljava/lang/String;)V",
        vec![source],
    );
    let key = vm.alloc_string("present");
    assert_eq!(
        call(
            &mut vm,
            object,
            "opt",
            "(Ljava/lang/String;)Ljava/lang/Object;",
            vec![key]
        ),
        sentinel
    );
    let fallback = vm.alloc_string("default");
    let text = call(
        &mut vm,
        object,
        "optString",
        "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
        vec![key, fallback],
    );
    assert!(
        matches!(vm.arena.objects[text.as_obj() as usize].native.as_ref(), Some(Native::Str(value)) if value == "default")
    );
    call(
        &mut vm,
        object,
        "put",
        "(Ljava/lang/String;Ljava/lang/Object;)Lorg/json/JSONObject;",
        vec![key, JValue::Null],
    );
    assert_eq!(
        call(&mut vm, object, "has", "(Ljava/lang/String;)Z", vec![key]),
        JValue::Int(0)
    );
    call(
        &mut vm,
        object,
        "put",
        "(Ljava/lang/String;Ljava/lang/Object;)Lorg/json/JSONObject;",
        vec![key, sentinel],
    );
    assert_eq!(
        call(&mut vm, object, "has", "(Ljava/lang/String;)Z", vec![key]),
        JValue::Int(1)
    );
    assert_eq!(
        call(
            &mut vm,
            object,
            "isNull",
            "(Ljava/lang/String;)Z",
            vec![key]
        ),
        JValue::Int(1)
    );
    let encoded = call(&mut vm, object, "toString", "()Ljava/lang/String;", vec![]);
    assert!(
        matches!(vm.arena.objects[encoded.as_obj() as usize].native.as_ref(), Some(Native::Str(value)) if value == r#"{"present":null}"#)
    );
    vm.gc(&[]);
    assert!(vm.arena.get(sentinel.as_obj()).is_some());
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
fn uri_query_parameters_decode_values_and_keep_first_duplicate() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    for (address, key, expected) in [
        (
            "https://example.com/?a=first&a=second#ignored",
            "a",
            Some("first"),
        ),
        (
            "https://example.com/?title=Les+Simpson%2B%C3%A9",
            "title",
            Some("Les Simpson+é"),
        ),
        (
            "https://example.com/?a%20b=value&flag",
            "a b",
            Some("value"),
        ),
        ("/relative?flag", "flag", Some("")),
        ("https://example.com/#a=value", "a", None),
        ("https://example.com/?A=value", "a", None),
    ] {
        let expected_address = address.to_owned();
        let address = vm.alloc_string(address);
        let uri = vm
            .invoke_static(
                "Landroid/net/Uri;",
                "parse",
                "(Ljava/lang/String;)Landroid/net/Uri;",
                vec![address],
            )
            .unwrap();
        let round_trip = call(&mut vm, uri, "toString", "()Ljava/lang/String;", vec![]);
        assert!(
            matches!(&vm.arena.objects[round_trip.as_obj() as usize].native,
            Some(Native::Str(value)) if value == &expected_address)
        );
        let key = vm.alloc_string(key);
        let value = call(
            &mut vm,
            uri,
            "getQueryParameter",
            "(Ljava/lang/String;)Ljava/lang/String;",
            vec![key],
        );
        match expected {
            Some(expected) => assert!(
                matches!(vm.arena.objects[value.as_obj() as usize].native.as_ref(), Some(Native::Str(text)) if text == expected)
            ),
            None => assert_eq!(value, JValue::Null),
        }
    }
    let address = vm.alloc_string("mailto:name@example.com?a=value");
    let uri = vm
        .invoke_static(
            "Landroid/net/Uri;",
            "parse",
            "(Ljava/lang/String;)Landroid/net/Uri;",
            vec![address],
        )
        .unwrap();
    let key = vm.alloc_string("a");
    assert!(vm
        .invoke_virtual_args(
            uri,
            "getQueryParameter",
            "(Ljava/lang/String;)Ljava/lang/String;",
            vec![key]
        )
        .is_err());
}

#[test]
fn floating_arithmetic_reinterprets_dex_constant_bits() {
    let dex =
        dexvm::dex::DexFile::parse(include_bytes!("../../Tests/Fixtures/runtime-fixture.dex"))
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
    let dex =
        dexvm::dex::DexFile::parse(include_bytes!("../../Tests/Fixtures/runtime-fixture.dex"))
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
fn host_callbacks_preserve_wide_arguments_and_following_references() {
    let dex =
        dexvm::dex::DexFile::parse(include_bytes!("../../Tests/Fixtures/runtime-fixture.dex"))
            .unwrap();
    let mut vm = Vm::new(vec![dex], Box::new(std::io::sink())).unwrap();
    let frame = vm.alloc_string("https://example.com/frame");
    let result = vm
        .invoke_static(
            "Lapp/cloudstream/RuntimeFixture;",
            "wideCallback",
            "(DDJLjava/lang/String;)Ljava/lang/String;",
            vec![
                JValue::Double(1.25),
                JValue::Double(2.5),
                JValue::Long(1234567890123),
                frame,
            ],
        )
        .unwrap();
    assert_eq!(result, frame);
    let wrong = vm
        .invoke_static(
            "Lapp/cloudstream/RuntimeFixture;",
            "wideCallback",
            "(DDJLjava/lang/String;)Ljava/lang/String;",
            vec![
                JValue::Double(0.0),
                JValue::Double(2.5),
                JValue::Long(1234567890123),
                frame,
            ],
        )
        .unwrap();
    assert_ne!(wrong, frame);
    let receiver = vm
        .alloc_native(
            "Lapp/cloudstream/RuntimeFixture;",
            Native::Str(String::new()),
        )
        .unwrap();
    assert_eq!(
        vm.invoke_virtual_args(
            receiver,
            "instanceWideCallback",
            "(DLjava/lang/String;)Ljava/lang/String;",
            vec![JValue::Double(3.5), frame]
        )
        .unwrap(),
        frame
    );
    assert!(vm
        .invoke_static(
            "Lapp/cloudstream/RuntimeFixture;",
            "wideCallback",
            "(DDJLjava/lang/String;)Ljava/lang/String;",
            vec![frame]
        )
        .is_err());
}

#[test]
fn bundled_browser_glue_uses_host_facade_without_android_initializers() {
    let mut dex =
        dexvm::dex::DexFile::parse(include_bytes!("../../Tests/Fixtures/runtime-fixture.dex"))
            .unwrap();
    let class = dex
        .classes
        .iter()
        .find(|class| dex.type_descriptor(class.class_idx) == "Lapp/cloudstream/RuntimeFixture;")
        .unwrap();
    let type_id = class.class_idx;
    assert!(dex
        .class_data(class)
        .unwrap()
        .is_some_and(|data| !data.direct_methods.is_empty()));
    dex.strings.replace(
        dex.types[type_id as usize] as usize,
        "Landroidx/webkit/WebViewFeature;".into(),
    );
    for by_type in [false, true] {
        let mut vm = Vm::new(vec![dex.clone()], Box::new(std::io::sink())).unwrap();
        let class = if by_type {
            vm.ensure_class_by_type(0, type_id).unwrap()
        } else {
            vm.ensure_class_by_desc("Landroidx/webkit/WebViewFeature;")
                .unwrap()
        };
        assert!(vm.classes[class as usize]
            .methods
            .iter()
            .all(|method| method.native_key.is_some()));
        let feature = vm.alloc_string("DOCUMENT_START_SCRIPT");
        assert_eq!(
            vm.invoke_static(
                "Landroidx/webkit/WebViewFeature;",
                "isFeatureSupported",
                "(Ljava/lang/String;)Z",
                vec![feature]
            )
            .unwrap(),
            JValue::Int(0)
        );
        vm.browser = Some(Rc::new(|_| Ok(r#"{"available":true}"#.parse().unwrap())));
        assert_eq!(
            vm.invoke_static(
                "Landroidx/webkit/WebViewFeature;",
                "isFeatureSupported",
                "(Ljava/lang/String;)Z",
                vec![feature]
            )
            .unwrap(),
            JValue::Int(1)
        );
        let unsupported = vm.alloc_string("SERVICE_WORKER_BASIC_USAGE");
        assert_eq!(
            vm.invoke_static(
                "Landroidx/webkit/WebViewFeature;",
                "isFeatureSupported",
                "(Ljava/lang/String;)Z",
                vec![unsupported]
            )
            .unwrap(),
            JValue::Int(0)
        );
    }
}

#[test]
fn browser_activity_is_stable_and_application_context_survives_gc() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    assert_eq!(dexvm::vm::browser::activity(&mut vm).unwrap(), JValue::Null);
    vm.browser = Some(Rc::new(|_| Ok(r#"{"available":true}"#.parse().unwrap())));
    let activity = dexvm::vm::browser::activity(&mut vm).unwrap();
    let app = call(
        &mut vm,
        activity,
        "getApplicationContext",
        "()Landroid/content/Context;",
        vec![],
    );
    assert_ne!(activity, app);
    let app_class = vm
        .ensure_class_by_desc("Landroid/app/Application;")
        .unwrap();
    assert!(vm
        .is_assignable(vm.arena.objects[app.as_obj() as usize].class, app_class)
        .unwrap());
    vm.gc(&[]);
    assert!(vm.arena.get(app.as_obj()).is_some());
    assert_eq!(dexvm::vm::browser::activity(&mut vm).unwrap(), activity);
    assert_eq!(
        call(&mut vm, activity, "isFinishing", "()Z", vec![]),
        JValue::Int(0)
    );
    call(&mut vm, activity, "finish", "()V", vec![]);
    assert_eq!(
        call(&mut vm, activity, "isFinishing", "()Z", vec![]),
        JValue::Int(1)
    );
}

#[test]
fn browser_dialog_cancel_dismisses_once_and_releases_callback_graph() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let commands = Rc::new(RefCell::new(vec![]));
    let captured = commands.clone();
    vm.browser = Some(Rc::new(move |request| {
        captured.borrow_mut().push(request["command"].clone());
        Ok(
            r#"{"available":true,"session":"fixture","userAgent":"fixture"}"#
                .parse()
                .unwrap(),
        )
    }));
    let activity = dexvm::vm::browser::activity(&mut vm).unwrap();
    let root = instance(&mut vm, "Landroid/widget/LinearLayout;");
    call(
        &mut vm,
        root,
        "<init>",
        "(Landroid/content/Context;)V",
        vec![activity],
    );
    let browser = instance(&mut vm, "Landroid/webkit/WebView;");
    call(
        &mut vm,
        browser,
        "<init>",
        "(Landroid/content/Context;)V",
        vec![activity],
    );
    call(
        &mut vm,
        root,
        "addView",
        "(Landroid/view/View;)V",
        vec![browser],
    );
    assert!(vm
        .invoke_virtual_args(root, "addView", "(Landroid/view/View;)V", vec![root])
        .is_err());
    let dialog = instance(&mut vm, "Landroid/app/Dialog;");
    call(
        &mut vm,
        dialog,
        "<init>",
        "(Landroid/content/Context;)V",
        vec![activity],
    );
    call(
        &mut vm,
        dialog,
        "setContentView",
        "(Landroid/view/View;)V",
        vec![root],
    );
    call(&mut vm, dialog, "show", "()V", vec![]);
    vm.gc(&[]);
    assert!(vm.arena.get(root.as_obj()).is_some());
    assert!(vm.arena.get(dialog.as_obj()).is_some());
    call(&mut vm, dialog, "cancel", "()V", vec![]);
    call(&mut vm, dialog, "cancel", "()V", vec![]);
    assert_eq!(
        commands
            .borrow()
            .iter()
            .filter(|command| command["op"] == "dialog")
            .count(),
        2
    );
    vm.gc(&[]);
    assert!(vm.arena.get(dialog.as_obj()).is_none());
    // An open WebView still owns its containing ViewGroup after the dialog is dismissed.
    assert_eq!(
        call(
            &mut vm,
            browser,
            "getParent",
            "()Landroid/view/ViewParent;",
            vec![]
        ),
        root
    );
    call(&mut vm, browser, "destroy", "()V", vec![]);
    assert!(vm.browser_views.is_empty());
    vm.gc(&[]);
    assert!(vm.arena.get(root.as_obj()).is_none());
}

#[test]
fn dialog_without_browser_does_not_claim_to_render() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let context = instance(&mut vm, "Landroid/content/Context;");
    let dialog = instance(&mut vm, "Landroid/app/Dialog;");
    call(
        &mut vm,
        dialog,
        "<init>",
        "(Landroid/content/Context;)V",
        vec![context],
    );
    let error = vm
        .invoke_virtual_args(dialog, "show", "()V", vec![])
        .unwrap_err();
    assert!(
        matches!(error, JvmError::Uncaught(id) if vm.class_desc_str(vm.arena.objects[id as usize].class) == "java.lang.UnsupportedOperationException")
    );
}

#[test]
fn json_optional_double_coerces_numbers_and_uses_default_for_invalid_values() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let cid = vm.ensure_class_by_desc("Lorg/json/JSONObject;").unwrap();
    let object = JValue::Obj(vm.alloc_instance(cid).unwrap());
    let text = vm.alloc_string(
        r#"{"number":7.25,"integer":3,"string":"9.5","invalid":"text","null":null,"flag":true}"#,
    );
    let object = call(
        &mut vm,
        object,
        "<init>",
        "(Ljava/lang/String;)V",
        vec![text],
    );
    for (key, expected) in [("number", 7.25), ("integer", 3.0), ("string", 9.5)] {
        let key = vm.alloc_string(key);
        assert_eq!(
            call(
                &mut vm,
                object,
                "optDouble",
                "(Ljava/lang/String;)D",
                vec![key]
            ),
            JValue::Double(expected)
        );
    }
    for key in ["invalid", "null", "missing", "flag"] {
        let key = vm.alloc_string(key);
        let result = call(
            &mut vm,
            object,
            "optDouble",
            "(Ljava/lang/String;)D",
            vec![key],
        );
        assert!(matches!(result, JValue::Double(value) if value.is_nan()));
        assert_eq!(
            call(
                &mut vm,
                object,
                "optDouble",
                "(Ljava/lang/String;D)D",
                vec![key, JValue::Double(-1.0)]
            ),
            JValue::Double(-1.0)
        );
    }
}

#[test]
fn json_optional_reads_keep_types_and_box_numbers() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let text = vm.alloc_string(r#"{"number":105,"array":[{},[],105],"flag":"FALSE"}"#);
    let cid = vm.ensure_class_by_desc("Lorg/json/JSONObject;").unwrap();
    let object = JValue::Obj(vm.alloc_instance(cid).unwrap());
    let object = call(
        &mut vm,
        object,
        "<init>",
        "(Ljava/lang/String;)V",
        vec![text],
    );
    let number = vm.alloc_string("number");
    let value = call(
        &mut vm,
        object,
        "opt",
        "(Ljava/lang/String;)Ljava/lang/Object;",
        vec![number],
    );
    assert!(
        matches!(value, JValue::Obj(id) if matches!(vm.arena.objects[id as usize].native, Some(Native::IntBox(105))))
    );
    assert_eq!(
        call(
            &mut vm,
            object,
            "optJSONObject",
            "(Ljava/lang/String;)Lorg/json/JSONObject;",
            vec![number]
        ),
        JValue::Null
    );
    let key = vm.alloc_string("array");
    let array = call(
        &mut vm,
        object,
        "optJSONArray",
        "(Ljava/lang/String;)Lorg/json/JSONArray;",
        vec![key],
    );
    assert_ne!(
        call(
            &mut vm,
            array,
            "optJSONObject",
            "(I)Lorg/json/JSONObject;",
            vec![JValue::Int(0)]
        ),
        JValue::Null
    );
    assert_eq!(
        call(
            &mut vm,
            array,
            "optJSONObject",
            "(I)Lorg/json/JSONObject;",
            vec![JValue::Int(1)]
        ),
        JValue::Null
    );
    assert_ne!(
        call(
            &mut vm,
            array,
            "optJSONArray",
            "(I)Lorg/json/JSONArray;",
            vec![JValue::Int(1)]
        ),
        JValue::Null
    );
    for index in [-1, 99] {
        assert_eq!(
            call(
                &mut vm,
                array,
                "optJSONObject",
                "(I)Lorg/json/JSONObject;",
                vec![JValue::Int(index)]
            ),
            JValue::Null
        );
    }
    let flag = vm.alloc_string("flag");
    assert_eq!(
        call(
            &mut vm,
            object,
            "optBoolean",
            "(Ljava/lang/String;Z)Z",
            vec![flag, JValue::Int(1)]
        ),
        JValue::Int(0)
    );
    let absent = vm.alloc_string("absent");
    assert_eq!(
        call(
            &mut vm,
            object,
            "optBoolean",
            "(Ljava/lang/String;Z)Z",
            vec![absent, JValue::Int(1)]
        ),
        JValue::Int(1)
    );
    let invalid = vm.alloc_string("<html>");
    assert!(matches!(
        vm.invoke_virtual_args(object, "<init>", "(Ljava/lang/String;)V", vec![invalid]),
        Err(JvmError::Uncaught(_))
    ));
}

#[test]
fn url_connection_enforces_permissions_headers_timeouts_and_errors() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let cid = vm.ensure_class_by_desc("Ljava/net/URL;").unwrap();
    let url = JValue::Obj(vm.arena.alloc(
        cid,
        vec![],
        Some(Native::URI("https://api.example/config".into())),
    ));
    let connection = call(
        &mut vm,
        url,
        "openConnection",
        "()Ljava/net/URLConnection;",
        vec![],
    );
    let requests = Rc::new(RefCell::new(Vec::<HttpData>::new()));
    let captured = requests.clone();
    vm.http = Some(Rc::new(move |request| {
        captured.borrow_mut().push(request.clone());
        HttpResp {
            media_prefix: None,
            redirect: None,
            code: 404,
            message: "Not Found".into(),
            headers: vec![("Content-Type".into(), "application/json".into())],
            body: Some(b"missing".to_vec()),
        }
    }));
    assert!(vm
        .invoke_virtual_args(
            connection,
            "getInputStream",
            "()Ljava/io/InputStream;",
            vec![]
        )
        .is_err());
    assert!(requests.borrow().is_empty());
    vm.perms
        .grant(Permission::Network(NetworkPermission::Connect(
            "api.example:443".into(),
        )));
    let key = vm.alloc_string("Accept");
    let value = vm.alloc_string("application/json");
    call(
        &mut vm,
        connection,
        "setRequestProperty",
        "(Ljava/lang/String;Ljava/lang/String;)V",
        vec![key, value],
    );
    call(
        &mut vm,
        connection,
        "setConnectTimeout",
        "(I)V",
        vec![JValue::Int(2500)],
    );
    call(
        &mut vm,
        connection,
        "setReadTimeout",
        "(I)V",
        vec![JValue::Int(5000)],
    );
    call(
        &mut vm,
        connection,
        "setInstanceFollowRedirects",
        "(Z)V",
        vec![JValue::Int(0)],
    );
    call(
        &mut vm,
        connection,
        "setUseCaches",
        "(Z)V",
        vec![JValue::Int(0)],
    );
    assert!(vm
        .invoke_virtual_args(connection, "setReadTimeout", "(I)V", vec![JValue::Int(-1)])
        .is_err());
    assert_eq!(
        call(&mut vm, connection, "getResponseCode", "()I", vec![]),
        JValue::Int(404)
    );
    assert!(vm
        .invoke_virtual_args(
            connection,
            "getInputStream",
            "()Ljava/io/InputStream;",
            vec![]
        )
        .is_err());
    let stream = call(
        &mut vm,
        connection,
        "getErrorStream",
        "()Ljava/io/InputStream;",
        vec![],
    );
    assert_eq!(
        call(&mut vm, stream, "read", "()I", vec![]),
        JValue::Int(b'm' as i32)
    );
    let key = vm.alloc_string("content-type");
    let result = call(
        &mut vm,
        connection,
        "getHeaderField",
        "(Ljava/lang/String;)Ljava/lang/String;",
        vec![key],
    );
    assert!(
        matches!(result, JValue::Obj(id) if matches!(&vm.arena.objects[id as usize].native, Some(Native::Str(s)) if s == "application/json"))
    );
    assert_eq!(requests.borrow().len(), 1);
    let content_type = call(
        &mut vm,
        connection,
        "getContentType",
        "()Ljava/lang/String;",
        vec![],
    );
    assert!(
        matches!(&vm.arena.objects[content_type.as_obj() as usize].native,
        Some(Native::Str(value)) if value == "application/json")
    );
    let fields = call(
        &mut vm,
        connection,
        "getHeaderFields",
        "()Ljava/util/Map;",
        vec![],
    );
    let name = vm.alloc_string("Content-Type");
    let values = call(
        &mut vm,
        fields,
        "get",
        "(Ljava/lang/Object;)Ljava/lang/Object;",
        vec![name],
    );
    assert_eq!(call(&mut vm, values, "size", "()I", vec![]), JValue::Int(1));
    let request = requests.borrow()[0].clone();
    assert_eq!(
        request.headers,
        vec![("Accept".into(), "application/json".into())]
    );
    assert_eq!(request.connect_timeout_ms, Some(2500));
    assert_eq!(request.read_timeout_ms, Some(5000));
    assert_eq!(request.follow_redirects, Some(false));
    assert_eq!(request.use_caches, Some(false));
    assert!(vm
        .invoke_virtual_args(
            connection,
            "setRequestProperty",
            "(Ljava/lang/String;Ljava/lang/String;)V",
            vec![key, value]
        )
        .is_err());
    call(&mut vm, connection, "disconnect", "()V", vec![]);
    call(&mut vm, connection, "getResponseCode", "()I", vec![]);
    assert_eq!(requests.borrow().len(), 2);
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
fn headers_are_iterable_pairs_and_convert_to_a_last_value_map() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let cid = vm.ensure_class_by_desc("Lokhttp3/Headers;").unwrap();
    let iterable = vm.ensure_class_by_desc("Ljava/lang/Iterable;").unwrap();
    assert!(vm.is_assignable(cid, iterable).unwrap());
    let headers = JValue::Obj(vm.arena.alloc(
        cid,
        vec![],
        Some(Native::Headers(vec![
            ("X-Tag".into(), "first: value".into()),
            ("Other".into(), "middle".into()),
            ("X-Tag".into(), "last".into()),
        ])),
    ));
    let iterator = call(
        &mut vm,
        headers,
        "iterator",
        "()Ljava/util/Iterator;",
        vec![],
    );
    for (name, value) in [
        ("X-Tag", "first: value"),
        ("Other", "middle"),
        ("X-Tag", "last"),
    ] {
        assert_eq!(
            call(&mut vm, iterator, "hasNext", "()Z", vec![]),
            JValue::Int(1)
        );
        let pair = call(&mut vm, iterator, "next", "()Ljava/lang/Object;", vec![]);
        let first = call(&mut vm, pair, "component1", "()Ljava/lang/Object;", vec![]);
        let second = call(&mut vm, pair, "component2", "()Ljava/lang/Object;", vec![]);
        assert!(
            matches!(first, JValue::Obj(id) if matches!(&vm.arena.objects[id as usize].native, Some(Native::Str(s)) if s == name))
        );
        assert!(
            matches!(second, JValue::Obj(id) if matches!(&vm.arena.objects[id as usize].native, Some(Native::Str(s)) if s == value))
        );
    }
    assert_eq!(
        call(&mut vm, iterator, "hasNext", "()Z", vec![]),
        JValue::Int(0)
    );
    let map = vm
        .invoke_static(
            "Lkotlin/collections/MapsKt;",
            "toMap",
            "(Ljava/lang/Iterable;)Ljava/util/Map;",
            vec![headers],
        )
        .unwrap();
    assert_eq!(call(&mut vm, map, "size", "()I", vec![]), JValue::Int(2));
    let key = vm.alloc_string("X-Tag");
    let last = call(
        &mut vm,
        map,
        "get",
        "(Ljava/lang/Object;)Ljava/lang/Object;",
        vec![key],
    );
    assert!(
        matches!(last, JValue::Obj(id) if matches!(&vm.arena.objects[id as usize].native, Some(Native::Str(s)) if s == "last"))
    );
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
fn invalid_okhttp_urls_throw_guest_exceptions_and_leave_builder_usable() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let cid = vm
        .ensure_class_by_desc("Lokhttp3/Request$Builder;")
        .unwrap();
    let builder = JValue::Obj(vm.arena.alloc(
        cid,
        vec![],
        Some(Native::RequestBuilder {
            url: String::new(),
            method: "GET".into(),
            headers: vec![],
            body: None,
        }),
    ));
    let missing = vm.invoke_virtual_args(builder, "build", "()Lokhttp3/Request;", vec![]);
    assert!(
        matches!(missing, Err(JvmError::Uncaught(id)) if vm.class_desc_str(vm.arena.objects[id as usize].class) == "java.lang.IllegalStateException")
    );
    let valid = vm.alloc_string("https://video.example/a b");
    call(
        &mut vm,
        builder,
        "url",
        "(Ljava/lang/String;)Lokhttp3/Request$Builder;",
        vec![valid],
    );
    for invalid in [
        "",
        "/relative",
        "ftp://video.example/a",
        "https://",
        "https://user@/a",
    ] {
        let input = vm.alloc_string(invalid);
        let error = vm.invoke_virtual_args(
            builder,
            "url",
            "(Ljava/lang/String;)Lokhttp3/Request$Builder;",
            vec![input],
        );
        assert!(
            matches!(error, Err(JvmError::Uncaught(id)) if vm.class_desc_str(vm.arena.objects[id as usize].class) == "java.lang.IllegalArgumentException")
        );
    }
    let request = call(&mut vm, builder, "build", "()Lokhttp3/Request;", vec![]);
    let url = call(&mut vm, request, "url", "()Lokhttp3/HttpUrl;", vec![]);
    assert!(
        matches!(url, JValue::Obj(id) if matches!(&vm.arena.objects[id as usize].native, Some(Native::HttpUrl(value)) if value == "https://video.example/a%20b"))
    );
    let websocket = vm.alloc_string("WSS://video.example/socket");
    call(
        &mut vm,
        builder,
        "url",
        "(Ljava/lang/String;)Lokhttp3/Request$Builder;",
        vec![websocket],
    );
    let request = call(&mut vm, builder, "build", "()Lokhttp3/Request;", vec![]);
    let url = call(&mut vm, request, "url", "()Lokhttp3/HttpUrl;", vec![]);
    assert!(
        matches!(url, JValue::Obj(id) if matches!(&vm.arena.objects[id as usize].native, Some(Native::HttpUrl(value)) if value == "https://video.example/socket"))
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
fn headless_contexts_do_not_gain_androidx_activity_capabilities() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let context = vm
        .ensure_class_by_desc("Landroid/content/Context;")
        .unwrap();
    let activity = vm.ensure_class_by_desc("Landroid/app/Activity;").unwrap();
    let fragment = vm
        .ensure_class_by_desc("Landroidx/fragment/app/FragmentActivity;")
        .unwrap();
    let compat = vm
        .ensure_class_by_desc("Landroidx/appcompat/app/AppCompatActivity;")
        .unwrap();
    assert!(vm.is_assignable(compat, fragment).unwrap());
    assert!(vm.is_assignable(compat, activity).unwrap());
    assert!(vm.is_assignable(compat, context).unwrap());
    assert!(!vm.is_assignable(context, compat).unwrap());
    assert!(!vm.is_assignable(activity, compat).unwrap());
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
fn kotlin_double_extrema_handle_empty_nan_and_signed_zero() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    for numbers in [
        vec![],
        vec![-3.5, 6.25, 1.0],
        vec![1.0, f64::NAN],
        vec![0.0, -0.0],
        vec![-0.0, 0.0],
    ] {
        let cid = vm.ensure_class_by_desc("Ljava/lang/Double;").unwrap();
        let values = numbers
            .iter()
            .map(|n| JValue::Obj(vm.arena.alloc(cid, vec![], Some(Native::DoubleBox(*n)))))
            .collect();
        let cid = vm.ensure_class_by_desc("Ljava/util/ArrayList;").unwrap();
        let list = JValue::Obj(vm.arena.alloc(cid, vec![], Some(Native::List(values))));
        for (name, expected) in [("minOrThrow", -3.5), ("maxOrThrow", 6.25)] {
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
            if numbers.iter().any(|n| n.is_nan()) {
                assert!(value.is_nan());
            } else if numbers.iter().all(|n| *n == 0.0) {
                assert_eq!(
                    value.to_bits(),
                    if name == "minOrThrow" {
                        (-0.0f64).to_bits()
                    } else {
                        0
                    }
                );
            } else {
                assert_eq!(value, expected);
            }
        }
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
