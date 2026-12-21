use dexvm::vm::{value::JValue, Vm};

#[test]
fn host_json_survives_reclamation_of_the_returned_guest_graph() {
    use dexvm::vm::object::Native;
    let mut runtime = super::Runtime::prepare(
        include_bytes!("../../../Tests/Fixtures/runtime-fixture.dex"),
        &[],
    )
    .unwrap();
    let vm = runtime.context.vm();
    let text = vm.alloc_string("Épisode 🎬");
    let class = vm.ensure_class_by_desc("Ljava/util/ArrayList;").unwrap();
    let result = JValue::Obj(
        vm.arena
            .alloc(class, vec![], Some(Native::List(vec![text, text]))),
    );
    let temporary = vm.alloc_owned_string("temporary parser buffer".repeat(4096));
    let response = runtime.guest().take_guest_json(result).unwrap();
    assert_eq!(response, serde_json::json!(["Épisode 🎬", "Épisode 🎬"]));
    for value in [text, result, temporary] {
        assert!(runtime.context.vm().arena.get(value.as_obj()).is_none());
    }
    let value = runtime.context.vm().alloc_string("next operation");
    assert_eq!(
        runtime.guest().take_guest_json(value).unwrap(),
        "next operation"
    );
}
fn call(vm: &mut Vm, object: JValue, name: &str, signature: &str, args: Vec<JValue>) -> JValue {
    vm.invoke_virtual_args(object, name, signature, args)
        .unwrap()
}

#[test]
fn bundled_gson_round_trips_json_through_its_upstream_adapter() {
    let mut runtime = super::Runtime::prepare(
        include_bytes!("../../../Tests/Fixtures/runtime-fixture.dex"),
        super::bundled_sdk::BUNDLED_SDK,
    )
    .unwrap();
    let vm = runtime.context.vm();
    let class = vm.ensure_class_by_desc("Lcom/google/gson/Gson;").unwrap();
    let gson = JValue::Obj(vm.alloc_instance(class).unwrap());
    call(vm, gson, "<init>", "()V", vec![]);
    let class = vm
        .ensure_class_by_desc("Lapp/cloudstream/RuntimeFixture$MediaMetadata;")
        .unwrap();
    let target = vm.class_obj(class).unwrap();
    let input = vm.alloc_string(r#"{"name":"Épisode","year":2026}"#);
    let result = call(
        vm,
        gson,
        "fromJson",
        "(Ljava/lang/String;Ljava/lang/Class;)Ljava/lang/Object;",
        vec![input, target],
    );
    let output = call(
        vm,
        gson,
        "toJson",
        "(Ljava/lang/Object;)Ljava/lang/String;",
        vec![result],
    );
    let serialized = runtime.guest().take_guest_json(output).unwrap();
    let round_trip: serde_json::Value = serde_json::from_str(serialized.as_str().unwrap()).unwrap();
    assert_eq!(
        round_trip,
        serde_json::json!({"name": "Épisode", "year": 2026})
    );
}

#[test]
fn jackson_binds_json_property_on_a_backing_field_getter() {
    let mut runtime = super::Runtime::prepare(
        include_bytes!("../../../Tests/Fixtures/runtime-fixture.dex"),
        super::bundled_sdk::BUNDLED_SDK,
    )
    .unwrap();
    let vm = runtime.context.vm();
    let class = vm
        .ensure_class_by_desc("Lcom/fasterxml/jackson/databind/ObjectMapper;")
        .unwrap();
    let mapper = JValue::Obj(vm.alloc_instance(class).unwrap());
    call(vm, mapper, "<init>", "()V", vec![]);
    let class = vm
        .ensure_class_by_desc("Lapp/cloudstream/RuntimeFixture$AnnotatedMetadata;")
        .unwrap();
    let target = vm.class_obj(class).unwrap();
    let input = vm.alloc_string(r#"{"original_title":"Inception"}"#);
    let result = call(
        vm,
        mapper,
        "readValue",
        "(Ljava/lang/String;Ljava/lang/Class;)Ljava/lang/Object;",
        vec![input, target],
    );
    let title = call(
        vm,
        result,
        "getOriginalTitle",
        "()Ljava/lang/String;",
        vec![],
    );
    let class = vm
        .ensure_class_by_desc("Lapp/cloudstream/RuntimeFixture$MetadataEnvelope;")
        .unwrap();
    let target = vm.class_obj(class).unwrap();
    let invalid = vm.alloc_string(r#"{"metadata":[]}"#);
    let failure = vm
        .invoke_virtual_args(
            mapper,
            "readValue",
            "(Ljava/lang/String;Ljava/lang/Class;)Ljava/lang/Object;",
            vec![invalid, target],
        )
        .unwrap_err();
    let dexvm::vm::error::JvmError::Uncaught(exception) = failure else {
        panic!("expected a catchable Java exception: {failure:?}");
    };
    let exception_class = vm.object_class(JValue::Obj(exception)).unwrap();
    assert_eq!(
        vm.class_desc_str(exception_class),
        "com.fasterxml.jackson.databind.exc.MismatchedInputException",
    );
    assert_eq!(runtime.guest().take_guest_json(title).unwrap(), "Inception");
}

#[test]
fn jackson_preserves_the_concrete_type_of_a_list_subclass() {
    let mut runtime = super::Runtime::prepare(
        include_bytes!("../../../Tests/Fixtures/runtime-fixture.dex"),
        super::bundled_sdk::BUNDLED_SDK,
    )
    .unwrap();
    let vm = runtime.context.vm();
    let class = vm
        .ensure_class_by_desc("Lcom/fasterxml/jackson/databind/ObjectMapper;")
        .unwrap();
    let mapper = JValue::Obj(vm.alloc_instance(class).unwrap());
    call(vm, mapper, "<init>", "()V", vec![]);
    let target_class = vm
        .ensure_class_by_desc("Lapp/cloudstream/RuntimeFixture$Titles;")
        .unwrap();
    let target = vm.class_obj(target_class).unwrap();
    let input = vm.alloc_string(r#"["one",2]"#);
    let result = call(
        vm,
        mapper,
        "readValue",
        "(Ljava/lang/String;Ljava/lang/Class;)Ljava/lang/Object;",
        vec![input, target],
    );
    assert_eq!(vm.object_class(result), Some(target_class));
    assert_eq!(
        runtime.guest().take_guest_json(result).unwrap(),
        serde_json::json!(["one", "2"])
    );
}

#[test]
fn json_default_is_a_rooted_singleton_with_json_methods() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let field = dexvm::vm::FieldRef {
        class_desc: vm.intern("Lkotlinx/serialization/json/Json;"),
        name: vm.intern("Default"),
        ty: vm.intern("Lkotlinx/serialization/json/Json$Default;"),
    };
    let default = vm.static_field_get(field).unwrap();
    assert!(!default.is_null());
    let json_class = vm
        .ensure_class_by_desc("Lkotlinx/serialization/json/Json;")
        .unwrap();
    assert!(vm
        .is_assignable(
            vm.arena.objects[default.as_obj() as usize].class,
            json_class
        )
        .unwrap());
    vm.gc(&[]);
    assert_eq!(default, vm.static_field_get(field).unwrap());
    let input = vm.alloc_string(r#"{"items":["first","second"]}"#);
    let element = call(
        &mut vm,
        default,
        "parseToJsonElement",
        "(Ljava/lang/String;)Lkotlinx/serialization/json/JsonElement;",
        vec![input],
    );
    let key = vm.alloc_string("items");
    let array = call(
        &mut vm,
        element,
        "get",
        "(Ljava/lang/Object;)Ljava/lang/Object;",
        vec![key],
    );
    assert_eq!(call(&mut vm, array, "size", "()I", vec![]), JValue::Int(2));
}

#[test]
fn jackson_float_to_integer_respects_mapper_configuration() {
    let libraries: Vec<&[u8]> = vec![
        include_bytes!("../../../Resources/Cloudstream/cloudstream.dex"),
        include_bytes!("../../../Resources/Cloudstream/jackson.dex"),
        include_bytes!("../../../Resources/Cloudstream/kotlin-support.dex"),
        include_bytes!("../../../Resources/Cloudstream/nicehttp.dex"),
        include_bytes!("../../../Resources/Cloudstream/datetime.dex"),
        include_bytes!("../../../Resources/Cloudstream/cryptography.dex"),
    ];
    let mut runtime = super::Runtime::prepare(
        include_bytes!("../../../Tests/Fixtures/runtime-fixture.dex"),
        &libraries,
    )
    .unwrap();
    let vm = runtime.context.vm();
    let cid = vm
        .ensure_class_by_desc("Lcom/fasterxml/jackson/databind/ObjectMapper;")
        .unwrap();
    let mapper = JValue::Obj(vm.alloc_instance(cid).unwrap());
    call(vm, mapper, "<init>", "()V", vec![]);
    let cid = vm.ensure_class_by_desc("Ljava/lang/Integer;").unwrap();
    let target = vm.class_obj(cid).unwrap();
    let input = vm.alloc_string("-23.75");
    let signature = "(Ljava/lang/String;Ljava/lang/Class;)Ljava/lang/Object;";
    let result = call(vm, mapper, "readValue", signature, vec![input, target]);
    assert_eq!(
        call(vm, result, "intValue", "()I", vec![]),
        JValue::Int(-23)
    );
    let descriptor = vm.intern("Lcom/fasterxml/jackson/databind/DeserializationFeature;");
    let name = vm.intern("ACCEPT_FLOAT_AS_INT");
    let feature = vm
        .static_field_get(dexvm::vm::FieldRef {
            class_desc: descriptor,
            name,
            ty: descriptor,
        })
        .unwrap();
    call(vm, mapper, "configure", "(Lcom/fasterxml/jackson/databind/DeserializationFeature;Z)Lcom/fasterxml/jackson/databind/ObjectMapper;", vec![feature, JValue::Int(0)]);
    assert!(vm
        .invoke_virtual_args(mapper, "readValue", signature, vec![input, target])
        .is_err());
}

#[test]
fn jackson_tree_targets_support_path_iteration_and_defaults() {
    let mut runtime = super::Runtime::prepare(
        include_bytes!("../../../Tests/Fixtures/runtime-fixture.dex"),
        super::bundled_sdk::BUNDLED_SDK,
    )
    .unwrap();
    let vm = runtime.context.vm();
    let class = vm
        .ensure_class_by_desc("Lcom/fasterxml/jackson/databind/ObjectMapper;")
        .unwrap();
    let mapper = JValue::Obj(vm.alloc_instance(class).unwrap());
    call(vm, mapper, "<init>", "()V", vec![]);
    let class = vm
        .ensure_class_by_desc("Lcom/fasterxml/jackson/databind/JsonNode;")
        .unwrap();
    let target = vm.class_obj(class).unwrap();
    let input = vm.alloc_string(r#"{"shows":[{"id":42}],"other":null}"#);
    let node = call(
        vm,
        mapper,
        "readValue",
        "(Ljava/lang/String;Ljava/lang/Class;)Ljava/lang/Object;",
        vec![input, target],
    );
    let path = "(Ljava/lang/String;)Lcom/fasterxml/jackson/databind/JsonNode;";
    let key = vm.alloc_string("shows");
    let shows = call(vm, node, "path", path, vec![key]);
    assert!(call(vm, shows, "isArray", "()Z", vec![]).truthy());
    let iter = call(vm, shows, "iterator", "()Ljava/util/Iterator;", vec![]);
    let entry = call(vm, iter, "next", "()Ljava/lang/Object;", vec![]);
    let key = vm.alloc_string("id");
    let id = call(vm, entry, "path", path, vec![key]);
    assert_eq!(
        call(vm, id, "asInt", "(I)I", vec![JValue::Int(-1)]),
        JValue::Int(42)
    );
    let missing = call(vm, node, "path", path, vec![key]);
    assert_eq!(
        call(vm, missing, "asInt", "(I)I", vec![JValue::Int(-1)]),
        JValue::Int(-1)
    );
}

#[test]
fn jackson_scalar_mismatch_keeps_the_field_path_and_can_be_caught() {
    let mut runtime = super::Runtime::prepare(
        include_bytes!("../../../Tests/Fixtures/runtime-fixture.dex"),
        super::bundled_sdk::BUNDLED_SDK,
    )
    .unwrap();
    let vm = runtime.context.vm();
    let mapper_class = vm
        .ensure_class_by_desc("Lcom/fasterxml/jackson/databind/ObjectMapper;")
        .unwrap();
    let mapper = JValue::Obj(vm.alloc_instance(mapper_class).unwrap());
    call(vm, mapper, "<init>", "()V", vec![]);
    let mismatch = vm
        .ensure_class_by_desc("Lcom/fasterxml/jackson/databind/exc/MismatchedInputException;")
        .unwrap();
    for (model, input, fields) in [
        ("MediaMetadata", r#"{"year":"unknown"}"#, &[".year (I)"][..]),
        (
            "MetadataEnvelope",
            r#"{"metadata":{"original_title":[]}}"#,
            &[".metadata (", ".original_title ("][..],
        ),
    ] {
        let model = vm
            .ensure_class_by_desc(&format!("Lapp/cloudstream/RuntimeFixture${model};"))
            .unwrap();
        let target = vm.class_obj(model).unwrap();
        let input = vm.alloc_string(input);
        let tree = call(
            vm,
            mapper,
            "readTree",
            "(Ljava/lang/String;)Lcom/fasterxml/jackson/databind/JsonNode;",
            vec![input],
        );
        for (method, signature, data) in [
            (
                "readValue",
                "(Ljava/lang/String;Ljava/lang/Class;)Ljava/lang/Object;",
                input,
            ),
            (
                "treeToValue",
                "(Lcom/fasterxml/jackson/core/TreeNode;Ljava/lang/Class;)Ljava/lang/Object;",
                tree,
            ),
        ] {
            let failure = vm
                .invoke_virtual_args(mapper, method, signature, vec![data, target])
                .unwrap_err();
            let dexvm::vm::error::JvmError::Uncaught(exception) = failure else {
                panic!("{method} must throw a catchable mapping exception: {failure:?}");
            };
            let class = vm.object_class(JValue::Obj(exception)).unwrap();
            assert!(vm.is_assignable(class, mismatch).unwrap());
            let Some(dexvm::vm::object::Native::Throwable {
                message: Some(message),
                ..
            }) = vm.payload_of(JValue::Obj(exception))
            else {
                panic!("missing error message");
            };
            for field in fields {
                assert!(message.contains(field), "{message}");
            }
        }
    }
}

#[test]
fn jackson_tree_to_value_uses_the_same_guest_mapping_as_string_input() {
    let mut runtime = super::Runtime::prepare(
        include_bytes!("../../../Tests/Fixtures/runtime-fixture.dex"),
        super::bundled_sdk::BUNDLED_SDK,
    )
    .unwrap();
    let vm = runtime.context.vm();
    let mapper_class = vm
        .ensure_class_by_desc("Lcom/fasterxml/jackson/databind/ObjectMapper;")
        .unwrap();
    let mapper = JValue::Obj(vm.alloc_instance(mapper_class).unwrap());
    call(vm, mapper, "<init>", "()V", vec![]);
    let module_class = vm
        .ensure_class_by_desc("Lcom/fasterxml/jackson/module/kotlin/KotlinModule;")
        .unwrap();
    let module = JValue::Obj(vm.alloc_instance(module_class).unwrap());
    call(vm, module, "<init>", "()V", vec![]);
    call(
        vm,
        mapper,
        "registerModule",
        "(Lcom/fasterxml/jackson/databind/Module;)Lcom/fasterxml/jackson/databind/ObjectMapper;",
        vec![module],
    );

    let model = vm
        .ensure_class_by_desc("Lapp/cloudstream/RuntimeFixture$AnnotatedMetadata;")
        .unwrap();
    let target = vm.class_obj(model).unwrap();
    let node_class = vm
        .ensure_class_by_desc("Lcom/fasterxml/jackson/databind/JsonNode;")
        .unwrap();
    let node_target = vm.class_obj(node_class).unwrap();
    let json = vm.alloc_string(r#"{"original_title":"Épisode"}"#);
    let node = call(
        vm,
        mapper,
        "readTree",
        "(Ljava/lang/String;)Lcom/fasterxml/jackson/databind/JsonNode;",
        vec![json],
    );
    let signature = "(Lcom/fasterxml/jackson/core/TreeNode;Ljava/lang/Class;)Ljava/lang/Object;";
    assert_eq!(
        call(
            vm,
            mapper,
            "treeToValue",
            signature,
            vec![node, node_target]
        ),
        node
    );
    assert!(call(
        vm,
        mapper,
        "treeToValue",
        signature,
        vec![JValue::Null, target]
    )
    .is_null_ref());
    let bound = call(vm, mapper, "treeToValue", signature, vec![node, target]);
    let title = call(
        vm,
        bound,
        "getOriginalTitle",
        "()Ljava/lang/String;",
        vec![],
    );
    let null_json = vm.alloc_string("null");
    let null_node = call(
        vm,
        mapper,
        "readTree",
        "(Ljava/lang/String;)Lcom/fasterxml/jackson/databind/JsonNode;",
        vec![null_json],
    );
    assert!(call(
        vm,
        mapper,
        "treeToValue",
        signature,
        vec![null_node, target]
    )
    .is_null_ref());
    let json = vm.alloc_string(r#"["one","two"]"#);
    let list_tree = call(
        vm,
        mapper,
        "readTree",
        "(Ljava/lang/String;)Lcom/fasterxml/jackson/databind/JsonNode;",
        vec![json],
    );
    let list_class = vm
        .ensure_class_by_desc("Lapp/cloudstream/RuntimeFixture$Titles;")
        .unwrap();
    let list_target = vm.class_obj(list_class).unwrap();
    let list = call(
        vm,
        mapper,
        "treeToValue",
        signature,
        vec![list_tree, list_target],
    );
    assert_eq!(vm.object_class(list), Some(list_class));
    assert_eq!(call(vm, list, "size", "()I", vec![]), JValue::Int(2));
    let pojo_class = vm
        .ensure_class_by_desc("Lcom/fasterxml/jackson/databind/node/POJONode;")
        .unwrap();
    let pojo = JValue::Obj(vm.alloc_instance(pojo_class).unwrap());
    call(vm, pojo, "<init>", "(Ljava/lang/Object;)V", vec![bound]);
    assert_eq!(
        call(vm, mapper, "treeToValue", signature, vec![pojo, target]),
        bound
    );
    assert_eq!(runtime.guest().take_guest_json(title).unwrap(), "Épisode");
}
