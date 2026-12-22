use super::*;

#[test]
fn http_url_path_builder_encodes_and_replaces_segments() {
    with_vm(|vm| {
        let raw = s(vm, "https://example.com/base?q=1#frag");
        let url = okhttp_http_url_parse(vm, &[JValue::Null, raw]).unwrap();
        let builder = okhttp_http_url_new_builder(vm, &[url]).unwrap();
        let segment = s(vm, "a/b c");
        okhttp_http_url_builder_add_path_segment(vm, &[builder, segment]).unwrap();
        let replacement = s(vm, "new value");
        okhttp_http_url_builder_set_path_segment(vm, &[builder, JValue::Int(0), replacement])
            .unwrap();
        let built = okhttp_http_url_builder_build(vm, &[builder]).unwrap();
        assert_eq!(
            s_of!(vm, http_url_to_string(vm, &[built])),
            "https://example.com/new%20value/a%2Fb%20c?q=1#frag"
        );
        assert_eq!(
            s_of!(vm, http_url_encoded_path(vm, &[built])),
            "/new%20value/a%2Fb%20c"
        );
        assert_eq!(s_of!(vm, http_url_fragment(vm, &[built])), "frag");
    });
}

#[test]
fn response_builder_mutators_update_response() {
    with_vm(|vm| {
        let request = request_of(vm, "https://example.com", "GET");
        let response = alloc(
            vm,
            RESPONSE,
            Native::Response {
                code: 200,
                message: "OK".into(),
                headers: Vec::new(),
                body: None,
                request,
                prior: JValue::Null,
            },
        )
        .unwrap();
        let response_class = vm.object_class(response).unwrap();
        let closeable = vm.ensure_class_by_desc("Ljava/io/Closeable;").unwrap();
        assert!(vm.is_assignable(response_class, closeable).unwrap());
        let builder = response_new_builder(vm, &[response]).unwrap();
        response_builder_code(vm, &[builder, JValue::Int(201)]).unwrap();
        let message = s(vm, "Created");
        response_builder_message(vm, &[builder, message]).unwrap();
        let name = s(vm, "X-Test");
        let value = s(vm, "yes");
        response_builder_header(vm, &[builder, name, value]).unwrap();
        let built = response_builder_build(vm, &[builder]).unwrap();
        assert_eq!(int_of(response_code(vm, &[built]).unwrap()), 201);
        assert_eq!(s_of!(vm, response_message(vm, &[built])), "Created");
        let name = s(vm, "x-test");
        assert_eq!(s_of!(vm, response_header(vm, &[built, name])), "yes");
    });
}

#[test]
fn response_accessors() {
    with_vm(|vm| {
        let req = request_of(vm, "https://api.example.com/media/5", "GET");
        let resp = alloc(
            vm,
            "Lokhttp3/Response;",
            Native::Response {
                code: 200,
                message: "OK".into(),
                headers: vec![("Content-Type".into(), "text/html".into())],
                body: Some("<html>hi</html>".as_bytes().to_vec().into()),
                request: req,
                prior: JValue::Null,
            },
        )
        .unwrap();

        assert_eq!(int_of(response_code(vm, &[resp]).unwrap()), 200);
        assert!(bool_of(response_is_successful(vm, &[resp]).unwrap()));
        assert_eq!(s_of!(vm, response_message(vm, &[resp])), "OK");

        // header() finds by name (case-insensitive); header(name, default).
        let k = s(vm, "content-type");
        assert_eq!(s_of!(vm, response_header(vm, &[resp, k])), "text/html");
        let k = s(vm, "missing");
        let def = s(vm, "fallback");
        assert_eq!(s_of!(vm, response_header(vm, &[resp, k, def])), "fallback");

        // A peek owns its consumed state even when it shares the byte allocation.
        let peek = response_peek_body(vm, &[resp, JValue::Long(32)]).unwrap();
        assert_eq!(
            s_of!(vm, response_body_string(vm, &[peek])),
            "<html>hi</html>"
        );

        // Builders and body handles share the underlying one-shot response.
        let builder = response_new_builder(vm, &[resp]).unwrap();
        let cloned = response_builder_build(vm, &[builder]).unwrap();
        let cloned_body = response_body(vm, &[cloned]).unwrap();
        let body = response_body(vm, &[resp]).unwrap();
        assert_eq!(
            s_of!(vm, response_body_string(vm, &[body])),
            "<html>hi</html>"
        );
        assert!(response_body_string(vm, &[cloned_body]).is_err());
        assert_eq!(
            response_body_len(vm, &[cloned_body]).unwrap(),
            JValue::Long(15)
        );
        assert_eq!(response_request(vm, &[cloned]).unwrap(), req);

        // request() returns the originating request.
        let back = response_request(vm, &[resp]).unwrap();
        assert_eq!(s_of!(vm, request_method(vm, &[back])), "GET");

        let resp2 = response_close(vm, &[resp]).unwrap();
        assert!(resp2.is_null());
    });
}

#[test]
fn response_error_code_not_successful() {
    with_vm(|vm| {
        let req = request_of(vm, "https://api.example.com/missing", "GET");
        let resp = alloc(
            vm,
            "Lokhttp3/Response;",
            Native::Response {
                code: 404,
                message: "Not Found".into(),
                headers: Vec::new(),
                body: Some(Vec::new().into()),
                request: req,
                prior: JValue::Null,
            },
        )
        .unwrap();
        assert!(!bool_of(response_is_successful(vm, &[resp]).unwrap()));
    });
}

#[test]
fn http_url_parsing() {
    with_vm(|vm| {
        let req = request_of(
            vm,
            "https://api.example.com:8443/media/5?lang=vi&sort=asc",
            "GET",
        );
        let url = request_url(vm, &[req]).unwrap();
        assert_eq!(s_of!(vm, http_url_scheme(vm, &[url])), "https");
        assert_eq!(s_of!(vm, http_url_host(vm, &[url])), "api.example.com:8443");
        let k = s(vm, "lang");
        assert_eq!(s_of!(vm, http_url_query_parameter(vm, &[url, k])), "vi");
        let k = s(vm, "sort");
        assert_eq!(s_of!(vm, http_url_query_parameter(vm, &[url, k])), "asc");
        let k = s(vm, "nope");
        assert!(http_url_query_parameter(vm, &[url, k]).unwrap().is_null());

        // pathSegments: ["media", "5"] as a List payload.
        let segs = http_url_path_segments(vm, &[url]).unwrap();
        let items: Vec<JValue> = match payload(vm, segs) {
            Some(Native::List(items)) => items.clone(),
            _ => panic!("expected List payload"),
        };
        let strs: Vec<String> = items.into_iter().map(|v| jstr(vm, v).unwrap()).collect();
        assert_eq!(strs, ["media", "5"]);
    });
}

#[test]
fn protocol_constants_and_indexed_url_fields_match_okhttp() {
    with_vm(|vm| {
        let class_desc = vm.intern("Lokhttp3/Protocol;");
        let name = vm.intern("HTTP_1_1");
        let p = vm
            .static_field_get(crate::vm::FieldRef {
                class_desc,
                name,
                ty: class_desc,
            })
            .unwrap();
        assert_eq!(
            s_of!(
                vm,
                vm.invoke_virtual_args(p, "toString", "()Ljava/lang/String;", vec![])
            ),
            "http/1.1"
        );
        let request = request_of(
            vm,
            "https://a+b:p%40ss@example.org/x?a=one+two&a=&empty#?secret",
            "GET",
        );
        let url = request_url(vm, &[request]).unwrap();
        assert_eq!(s_of!(vm, url_userinfo(vm, url, false)), "a+b");
        assert_eq!(s_of!(vm, url_userinfo(vm, url, true)), "p@ss");
        assert_eq!(url_query_at(vm, &[url], false).unwrap(), JValue::Int(3));
        assert_eq!(
            s_of!(vm, url_query_at(vm, &[url, JValue::Int(0)], true)),
            "one two"
        );
        assert_eq!(
            s_of!(vm, url_query_at(vm, &[url, JValue::Int(1)], true)),
            ""
        );
        assert!(url_query_at(vm, &[url, JValue::Int(2)], true)
            .unwrap()
            .is_null());
        assert!(url_query_at(vm, &[url, JValue::Int(3)], true).is_err());
    });
}

#[test]
fn nullable_url_components_accept_dex_zero_and_explicit_null() {
    with_vm(|vm| {
        for null in [JValue::Int(0), JValue::Null] {
            let raw = s(vm, "https://example.com/episode?old=yes#part");
            let url = okhttp_http_url_parse(vm, &[JValue::Null, raw]).unwrap();
            let builder = okhttp_http_url_new_builder(vm, &[url]).unwrap();
            let path = s(vm, "/video");
            http_url_builder_encoded_path(vm, &[builder, path]).unwrap();
            http_url_builder_query(vm, &[builder, null]).unwrap();
            http_url_builder_encoded_query(vm, &[builder, null]).unwrap();
            assert_eq!(
                s_of!(vm, okhttp_http_url_builder_to_string(vm, &[builder])),
                "https://example.com/video#part"
            );
            let name = s(vm, "quality");
            let value = s(vm, "1080");
            okhttp_http_url_builder_add_query(vm, &[builder, name, value]).unwrap();
            assert_eq!(
                s_of!(vm, okhttp_http_url_builder_to_string(vm, &[builder])),
                "https://example.com/video?quality=1080#part"
            );
            okhttp_http_url_builder_fragment(vm, &[builder, null]).unwrap();
            assert_eq!(
                s_of!(vm, okhttp_http_url_builder_to_string(vm, &[builder])),
                "https://example.com/video?quality=1080"
            );
            assert_eq!(
                s_of!(vm, http_url_to_string(vm, &[url])),
                "https://example.com/episode?old=yes#part"
            );
        }
    });
}

#[test]
fn nullable_query_values_preserve_bare_keys_and_empty_strings() {
    with_vm(|vm| {
        let raw = s(vm, "https://example.com/a?k=1&signed=A%2BB&k=2#part");
        let url = okhttp_http_url_parse(vm, &[JValue::Null, raw]).unwrap();
        let builder = okhttp_http_url_new_builder(vm, &[url]).unwrap();
        let key = s(vm, "k");
        let empty = s(vm, "");
        let flag = s(vm, "flag");
        okhttp_http_url_builder_set_query(vm, &[builder, key, JValue::Int(0)]).unwrap();
        okhttp_http_url_builder_add_query(vm, &[builder, key, empty]).unwrap();
        http_url_builder_set_encoded_query_parameter(vm, &[builder, flag, JValue::Null]).unwrap();
        assert_eq!(
            s_of!(vm, okhttp_http_url_builder_to_string(vm, &[builder])),
            "https://example.com/a?signed=A%2BB&k&k=&flag#part"
        );
        assert!(okhttp_http_url_builder_add_query(vm, &[builder, JValue::Int(0), key]).is_err());
    });
}

#[test]
fn fresh_builders_and_http_dates_use_guest_receivers() {
    with_vm(|vm| {
        let make = |vm: &mut Vm, class: &str| {
            let cid = vm.ensure_class_by_desc(class).unwrap();
            let value = JValue::Obj(vm.alloc_instance(cid).unwrap());
            vm.invoke_virtual_args(value, "<init>", "()V", vec![])
                .unwrap();
            value
        };
        let response = make(vm, "Lokhttp3/Response$Builder;");
        assert!(response_builder_build(vm, &[response]).is_err());
        let request = request_of(vm, "https://example.test/", "GET");
        vm.invoke_virtual_args(
            response,
            "request",
            "(Lokhttp3/Request;)Lokhttp3/Response$Builder;",
            vec![request],
        )
        .unwrap();
        response_builder_code(vm, &[response, JValue::Int(429)]).unwrap();
        let built = response_builder_build(vm, &[response]).unwrap();
        assert_eq!(response_code(vm, &[built]).unwrap(), JValue::Int(429));
        let url = make(vm, "Lokhttp3/HttpUrl$Builder;");
        assert!(okhttp_http_url_builder_build(vm, &[url]).is_err());
        let host = s(vm, "example.test");
        let scheme = s(vm, "https");
        http_url_builder_host(vm, &[url, host]).unwrap();
        http_url_builder_scheme(vm, &[url, scheme]).unwrap();
        let built = okhttp_http_url_builder_build(vm, &[url]).unwrap();
        assert_eq!(
            s_of!(vm, http_url_to_string(vm, &[built])),
            "https://example.test/"
        );
        let headers = alloc(
            vm,
            HEADERS,
            Native::Headers(vec![(
                "Retry-After".into(),
                "Sun, 06 Nov 1994 08:49:37 GMT".into(),
            )]),
        )
        .unwrap();
        let name = s(vm, "retry-after");
        let date = vm
            .invoke_virtual_args(
                headers,
                "getDate",
                "(Ljava/lang/String;)Ljava/util/Date;",
                vec![name],
            )
            .unwrap();
        assert!(matches!(
            payload(vm, date),
            Some(Native::Date(784111777000))
        ));
    })
}
