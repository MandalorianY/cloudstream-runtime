use super::*;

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
