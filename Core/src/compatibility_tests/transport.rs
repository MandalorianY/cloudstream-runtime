use super::*;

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
fn host_callbacks_preserve_wide_arguments_and_following_references() {
    let dex = dexvm::dex::DexFile::parse(include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../Tests/Fixtures/runtime-fixture.dex"
    )))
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
        Ok(HttpResp {
            media_prefix: None,
            redirect: None,
            code: 404,
            message: "Not Found".into(),
            headers: vec![("Content-Type".into(), "application/json".into())],
            body: Some(b"missing".to_vec()),
        })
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
