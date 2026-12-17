//! Unit tests for the okhttp3 host shims (Request/Response/Headers/HttpUrl).

use super::*;
use crate::context::Context;
use crate::vm::native::test_support::{bool_of, int_of, s, s_of};

/// Build a Request via the standard builder chain.
fn request_of(vm: &mut Vm, url: &str, method: &str) -> JValue {
    let b = request_builder_init(vm, &[]).unwrap();
    let u = s(vm, url);
    let b = request_builder_url(vm, &[b, u]).unwrap();
    let m = s(vm, method);
    let b = request_builder_method(vm, &[b, m, JValue::Null]).unwrap();
    request_builder_build(vm, &[b]).unwrap()
}

#[test]
fn request_builder_chain() {
    with_vm(|vm| {
        let req = request_of(vm, "https://api.example.com/media/5", "POST");
        assert_eq!(s_of!(vm, request_method(vm, &[req])), "POST");
        let url = request_url(vm, &[req]).unwrap();
        assert_eq!(
            s_of!(vm, http_url_to_string(vm, &[url])),
            "https://api.example.com/media/5"
        );
    });
}

#[test]
fn request_method_normalized_to_uppercase() {
    with_vm(|vm| {
        let req = request_of(vm, "https://api.example.com/x", "get");
        assert_eq!(s_of!(vm, request_method(vm, &[req])), "GET");
    });
}

#[test]
fn request_headers_roundtrip() {
    with_vm(|vm| {
        let b = request_builder_init(vm, &[]).unwrap();
        let u = s(vm, "https://api.example.com/x");
        let b = request_builder_url(vm, &[b, u]).unwrap();

        let k = s(vm, "X-Key");
        let v = s(vm, "abc");
        let b = request_builder_header(vm, &[b, k, v]).unwrap();
        // header() replaces an existing value; addHeader() appends.
        let k = s(vm, "X-Key");
        let v = s(vm, "def");
        let b = request_builder_header(vm, &[b, k, v]).unwrap();
        let k = s(vm, "X-Multi");
        let v = s(vm, "one");
        let b = request_builder_add_header(vm, &[b, k, v]).unwrap();
        let k = s(vm, "X-Multi");
        let v = s(vm, "two");
        let b = request_builder_add_header(vm, &[b, k, v]).unwrap();

        let req = request_builder_build(vm, &[b]).unwrap();
        let k = s(vm, "x-key");
        assert_eq!(s_of!(vm, request_header(vm, &[req, k])), "def");
        let k = s(vm, "x-multi");
        assert_eq!(s_of!(vm, request_header(vm, &[req, k])), "two");
        let k = s(vm, "Missing");
        assert!(request_header(vm, &[req, k]).unwrap().is_null());
    });
}

#[test]
fn cache_control_builder_preserves_no_cache() {
    with_vm(|vm| {
        let builder = cache_control_builder_init(vm, &[]).unwrap();
        let builder = cache_control_builder_no_cache(vm, &[builder]).unwrap();
        let control = cache_control_builder_build(vm, &[builder]).unwrap();
        assert!(bool_of(cache_control_no_cache(vm, &[control]).unwrap()));
    });
}

#[test]
fn request_new_builder_copies() {
    with_vm(|vm| {
        let req = request_of(vm, "https://api.example.com/a", "GET");
        let nb = request_new_builder(vm, &[req]).unwrap();
        let built = request_builder_build(vm, &[nb]).unwrap();
        assert_eq!(s_of!(vm, request_method(vm, &[built])), "GET");
        let url = request_url(vm, &[built]).unwrap();
        assert_eq!(
            s_of!(vm, http_url_to_string(vm, &[url])),
            "https://api.example.com/a"
        );
    });
}

#[test]
fn headers_builder_and_lookup() {
    with_vm(|vm| {
        let hb = headers_builder_init(vm, &[]).unwrap();
        let k = s(vm, "Content-Type");
        let v = s(vm, "application/json");
        let hb = headers_builder_add(vm, &[hb, k, v]).unwrap();
        let k = s(vm, "User-Agent");
        let v = s(vm, "dexvm/1");
        let hb = headers_builder_add(vm, &[hb, k, v]).unwrap();
        let hs = headers_builder_build(vm, &[hb]).unwrap();

        assert_eq!(int_of(headers_size(vm, &[hs]).unwrap()), 2);
        let k = s(vm, "content-type");
        assert_eq!(s_of!(vm, headers_get(vm, &[hs, k])), "application/json");
        let k = s(vm, "nope");
        assert!(headers_get(vm, &[hs, k]).unwrap().is_null());

        let tostr = headers_to_string(vm, &[hs]).unwrap();
        let st = match payload(vm, tostr) {
            Some(Native::Str(st)) => st,
            _ => panic!("expected string"),
        };
        assert!(st.contains("Content-Type: application/json"));
        assert!(st.contains("User-Agent: dexvm/1"));
    });
}

#[test]
fn headers_values_preserve_matching_entries_in_order() {
    with_vm(|vm| {
        let builder = headers_builder_init(vm, &[]).unwrap();
        for (name, value) in [
            ("Set-Cookie", "first=one"),
            ("Content-Type", "text/html"),
            ("set-cookie", "second=two"),
        ] {
            let name = s(vm, name);
            let value = s(vm, value);
            headers_builder_add(vm, &[builder, name, value]).unwrap();
        }
        let headers = headers_builder_build(vm, &[builder]).unwrap();
        let name = s(vm, "SET-COOKIE");
        let values = inv_virt(
            vm,
            headers,
            "values",
            "(Ljava/lang/String;)Ljava/util/List;",
            &[name],
        )
        .unwrap();
        let values = coll_elems(vm, values).unwrap();
        let values: Vec<_> = values
            .into_iter()
            .map(|value| jstr(vm, value).unwrap())
            .collect();
        assert_eq!(values, ["first=one", "second=two"]);
        let missing = s(vm, "Missing");
        let values = headers_values(vm, &[headers, missing]).unwrap();
        assert!(coll_elems(vm, values).unwrap().is_empty());
    });
}

#[test]
fn set_cookie_exposes_session_value_expiry_and_scope() {
    with_vm(|vm| {
        let companion = crate::vm::FieldRef {
            class_desc: vm.intern("Lokhttp3/Cookie;"),
            name: vm.intern("Companion"),
            ty: vm.intern("Lokhttp3/Cookie$Companion;"),
        };
        let companion = vm.static_field_get(companion).unwrap();
        let raw_url = s(vm, "https://example.com/film/inception");
        let url = okhttp_http_url_parse(vm, &[JValue::Null, raw_url]).unwrap();
        let raw_cookie = s(vm, "PHPSESSID=abc=def; Path=/; Secure; HttpOnly");
        let cookie = inv_virt(
            vm,
            companion,
            "parse",
            "(Lokhttp3/HttpUrl;Ljava/lang/String;)Lokhttp3/Cookie;",
            &[url, raw_cookie],
        )
        .unwrap();
        assert_eq!(s_of!(vm, cookie_name(vm, &[cookie])), "PHPSESSID");
        assert_eq!(s_of!(vm, cookie_value(vm, &[cookie])), "abc=def");
        assert!(matches!(
            cookie_expires_at(vm, &[cookie]).unwrap(),
            JValue::Long(cookie::MAX_DATE)
        ));

        for (target, matches) in [
            ("https://example.com/engine/ajax", true),
            ("http://example.com/engine/ajax", false),
            ("https://different.example/engine/ajax", false),
        ] {
            let string = s(vm, target);
            let target = okhttp_http_url_parse(vm, &[JValue::Null, string]).unwrap();
            assert_eq!(
                bool_of(cookie_matches(vm, &[cookie, target]).unwrap()),
                matches
            );
        }
        let expired = s(vm, "PHPSESSID=old; Expires=Thu, 01 Jan 1970 00:00:00 GMT");
        let expired = cookie_parse_static(vm, &[url, expired]).unwrap();
        assert!(matches!(
            cookie_expires_at(vm, &[expired]).unwrap(),
            JValue::Long(0)
        ));
        let expired = s(
            vm,
            "PHPSESSID=old; Max-Age=0; Expires=Sun, 01 Jan 2090 00:00:00 GMT",
        );
        let expired = cookie_parse_static(vm, &[url, expired]).unwrap();
        assert!(matches!(
            cookie_expires_at(vm, &[expired]).unwrap(),
            JValue::Long(i64::MIN)
        ));
    });
}

#[test]
fn headers_set_and_new_builder_replace_case_insensitively() {
    with_vm(|vm| {
        let builder = headers_builder_init(vm, &[]).unwrap();
        let name = s(vm, "X-Test");
        let first = s(vm, "one");
        headers_builder_add(vm, &[builder, name, first]).unwrap();
        let name = s(vm, "x-test");
        let second = s(vm, "two");
        headers_builder_set(vm, &[builder, name, second]).unwrap();
        let headers = headers_builder_build(vm, &[builder]).unwrap();
        assert_eq!(int_of(headers_size(vm, &[headers]).unwrap()), 1);
        let copied = headers_new_builder(vm, &[headers]).unwrap();
        let copied_headers = headers_builder_build(vm, &[copied]).unwrap();
        let name = s(vm, "X-TEST");
        assert_eq!(s_of!(vm, headers_get(vm, &[copied_headers, name])), "two");
    });
}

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
fn okhttp_builder_direct_constructor_preserves_defaults_and_accepts_settings() {
    let dex = crate::test_fixture();
    let mut ctx = Context::new(&dex).unwrap();
    let builder_class = "Lokhttp3/OkHttpClient$Builder;";
    ctx.call(builder_class, "<init>", &[]).unwrap();
    let builder = JValue::Obj(ctx.last_instance().unwrap());
    let vm = ctx.vm();
    assert!(matches!(
        payload(vm, builder),
        Some(Native::OkHttpBuilder(OkHttpConfig {
            follow_redirects: true,
            ..
        }))
    ));
    vm.invoke_virtual_args(
        builder,
        "followRedirects",
        "(Z)Lokhttp3/OkHttpClient$Builder;",
        vec![JValue::Int(0)],
    )
    .unwrap();
    let client = vm
        .invoke_virtual_args(builder, "build", "()Lokhttp3/OkHttpClient;", vec![])
        .unwrap();
    assert!(matches!(
        payload(vm, client),
        Some(Native::OkHttpClient(OkHttpConfig {
            follow_redirects: false,
            ..
        }))
    ));
}

#[test]
fn okhttp_builder_interceptor_lists() {
    with_vm(|vm| {
        let b = okhttp_client_new_builder(vm, &[]).unwrap();
        let one = s(vm, "interceptor-1");
        let b = okhttp_builder_add_interceptor(vm, &[b, one]).unwrap();
        let two = s(vm, "interceptor-2");
        let b = okhttp_builder_add_interceptor(vm, &[b, two]).unwrap();
        let net = s(vm, "net-1");
        let b = okhttp_builder_add_network_interceptor(vm, &[b, net]).unwrap();

        let inter = okhttp_builder_interceptors(vm, &[b]).unwrap();
        let items: Vec<JValue> = match payload(vm, inter) {
            Some(Native::List(items)) => items.clone(),
            _ => panic!("expected List payload"),
        };
        // The builder retains only the explicitly added interceptors.
        assert_eq!(items.len(), 2);
        let strs: Vec<String> = items.iter().map(|v| jstr(vm, *v).unwrap()).collect();
        assert_eq!(strs, ["interceptor-1", "interceptor-2"]);

        let netlist = okhttp_builder_network_interceptors(vm, &[b]).unwrap();
        let items: Vec<JValue> = match payload(vm, netlist) {
            Some(Native::List(items)) => items.clone(),
            _ => panic!("expected List payload"),
        };
        let strs: Vec<String> = items.into_iter().map(|v| jstr(vm, v).unwrap()).collect();
        assert_eq!(strs, ["net-1"]);

        let _client = okhttp_builder_build(vm, &[b]).unwrap();
    });
}

#[test]
fn binary_body_plumbing() {
    with_vm(|vm| {
        // response with raw bytes
        let req = alloc(
            vm,
            "Lokhttp3/Request;",
            Native::Request {
                url: "https://x/img".into(),
                method: "GET".into(),
                headers: Vec::new(),
                body: None,
            },
        )
        .unwrap();
        let resp = alloc(
            vm,
            "Lokhttp3/Response;",
            Native::Response {
                code: 200,
                message: "OK".into(),
                headers: Vec::new(),
                body: Some(
                    vec![
                        0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 1, 2, 3, 4, 5, 6,
                    ]
                    .into(),
                ),
                request: req,
                prior: JValue::Null,
            },
        )
        .unwrap();

        // Response.body() -> ResponseBody with RespBody payload
        let body = response_body(vm, &[resp]).unwrap();
        assert!(matches!(payload(vm, body), Some(Native::RespBody(_))));

        // byteStream -> ByteArrayInputStream; BufferedReader-ish read back
        let stream = response_body_bytes_stream(vm, &[body]).unwrap();
        let first = bais_read(vm, &[stream]).unwrap();
        assert_eq!(first, JValue::Int(0x89));
        let b1 = alloc_arr(vm, "B", 4, || ArrayData::Byte(vec![0; 4])).unwrap();
        // read([BII) into a byte array (fills via payload)
        let arr = {
            let cnt = bais_read_buf(vm, &[stream, b1, JValue::Int(0), JValue::Int(3)]).unwrap();
            let bytes = match payload(vm, b1) {
                Some(Native::Array(ArrayData::Byte(bs))) => {
                    bs.iter().map(|&b| b as u8).collect::<Vec<_>>()
                }
                _ => Vec::new(),
            };
            (cnt, bytes)
        };
        assert_eq!(arr.0, JValue::Int(3));
        assert_eq!(arr.1[..3], *b"PNG");

        // okio: source(InputStream) -> BufferedSource over the REMAINING cursor
        let source = okio_source_input_stream(vm, &[stream]).unwrap();
        assert_eq!(
            okio_request(vm, &[source, JValue::Long(4)]).unwrap(),
            JValue::Int(1)
        );
        assert_eq!(
            okio_request(vm, &[source, JValue::Long(99)]).unwrap(),
            JValue::Int(0)
        );
        let buf = okio_get_buffer(vm, &[source]).unwrap();
        assert_eq!(
            okio_buffer_get(vm, &[buf, JValue::Long(0)]).unwrap(),
            JValue::Int(0x0d)
        );
        assert_eq!(
            okio_buffer_get(vm, &[buf, JValue::Long(2)]).unwrap(),
            JValue::Int(0x1a)
        );
        assert_eq!(
            okio_buffer_get(vm, &[buf, JValue::Long(9)]).unwrap(),
            JValue::Int(0x06)
        );
        assert!(okio_buffer_get(vm, &[buf, JValue::Long(10)]).is_err());
        let rest = okio_read_byte_array(vm, &[source]).unwrap();
        let bytes = bytes_of(vm, rest).unwrap();
        assert_eq!(bytes, vec![0x0d, 0x0a, 0x1a, 0x0a, 1, 2, 3, 4, 5, 6]);
    });
}

mod chain_tests {
    use super::*;
    use crate::vm::native::http::{HttpData, HttpResp};
    use std::rc::Rc;

    static FAKE_TABLE: &[NativeEntry] = &[ne!(
        "Ltest/FakeInterceptor;",
        "intercept",
        "(Lokhttp3/Interceptor$Chain;)Lokhttp3/Response;",
        true,
        fake_intercept
    )];

    fn fake_intercept(vm: &mut Vm, args: &[JValue]) -> R {
        let chain = args[1];
        assert!(matches!(
            payload(vm, chain),
            Some(Native::Chain { pos: 1, .. })
        ));
        let req = chain_request(vm, &[chain])?;
        chain_proceed(vm, &[chain, req])
    }

    #[test]
    fn interceptor_failures_keep_io_identity_and_wrap_guest_exceptions() {
        with_vm(|vm| {
            let io = vm.err_ioe("offline");
            assert!(matches!(interceptor_error(vm, io), NatErr::Throw(id) if id == io));
            let cancel =
                vm.throwable_of("Ljava/util/concurrent/CancellationException;", "cancelled");
            assert!(matches!(interceptor_error(vm, cancel), NatErr::Throw(id) if id == cancel));
            let original = vm.throwable_of("Ljava/lang/IllegalStateException;", "extension");
            let NatErr::Throw(id) = interceptor_error(vm, original) else {
                panic!()
            };
            let class = vm.object_class(JValue::Obj(id)).unwrap();
            assert_eq!(vm.class_desc_str(class), "java.io.IOException");
            assert!(matches!(payload(vm, JValue::Obj(id)),
                Some(Native::Throwable { cause, .. }) if *cause == JValue::Obj(original)));
        });
    }

    #[test]
    fn interceptor_chain_runs_before_host() {
        with_vm(|vm| {
            for entry in FAKE_TABLE {
                vm.register_native(*entry).unwrap();
            }
            vm.http = Some(Rc::new(|request: &HttpData| {
                assert_eq!(request.follow_redirects, Some(false));
                HttpResp::ok_bytes(vec![9, 8, 7])
            }));
            let b = alloc(
                vm,
                "Lokhttp3/OkHttpClient$Builder;",
                Native::OkHttpBuilder(OkHttpConfig::default()),
            )
            .unwrap();
            let fake = alloc(vm, "Ltest/FakeInterceptor;", Native::Opaque).unwrap();
            let b = okhttp_builder_add_interceptor(vm, &[b, fake]).unwrap();
            let b = okhttp_builder_follow_redirects(vm, &[b, JValue::Int(0)]).unwrap();
            let client = okhttp_builder_build(vm, &[b]).unwrap();
            let rb = alloc(
                vm,
                "Lokhttp3/Request$Builder;",
                Native::RequestBuilder {
                    url: String::new(),
                    method: String::new(),
                    headers: Vec::new(),
                    body: None,
                },
            )
            .unwrap();
            let url = s(vm, "https://img.example/a");
            let rb = request_builder_url(vm, &[rb, url]).unwrap();
            let req = request_builder_build(vm, &[rb]).unwrap();
            let call = okhttp_client_new_call(vm, &[client, req]).unwrap();
            let resp = okhttp_call_execute(vm, &[call]).unwrap();
            let bytes = match payload(vm, resp) {
                Some(Native::Response { body: Some(b), .. }) => b.bytes().unwrap().to_vec(),
                _ => panic!("expected byte body"),
            };
            assert_eq!(bytes, vec![9, 8, 7]);
            let rq = response_request(vm, &[resp]).unwrap();
            let u = request_url(vm, &[rq]).unwrap();
            let us = http_url_to_string(vm, &[u]).unwrap();
            let us = jstr(vm, us).unwrap();
            assert_eq!(us, "https://img.example/a");
        });
    }

    #[test]
    fn empty_chain_skips_interceptors() {
        with_vm(|vm| {
            vm.http = Some(Rc::new(|_r: &HttpData| HttpResp::ok_bytes(vec![1])));
            let b = alloc(
                vm,
                "Lokhttp3/OkHttpClient$Builder;",
                Native::OkHttpBuilder(OkHttpConfig::default()),
            )
            .unwrap();
            let client = okhttp_builder_build(vm, &[b]).unwrap();
            let rb = alloc(
                vm,
                "Lokhttp3/Request$Builder;",
                Native::RequestBuilder {
                    url: String::new(),
                    method: String::new(),
                    headers: Vec::new(),
                    body: None,
                },
            )
            .unwrap();
            let url = s(vm, "https://x/f");
            let rb = request_builder_url(vm, &[rb, url]).unwrap();
            let req = request_builder_build(vm, &[rb]).unwrap();
            let call = okhttp_client_new_call(vm, &[client, req]).unwrap();
            let resp = okhttp_call_execute(vm, &[call]).unwrap();
            assert!(matches!(
                payload(vm, resp),
                Some(Native::Response { code: 200, body: Some(b), .. })
                    if b.bytes().is_some_and(|bytes| bytes.as_slice() == [1])
            ));
        });
    }
}

#[test]
fn redirect_policy_survives_client_copy_and_does_not_mutate_original() {
    use crate::vm::native::http::{HttpData, HttpResp};
    use std::{cell::RefCell, rc::Rc};
    with_vm(|vm| {
        let observed = Rc::new(RefCell::new(Vec::new()));
        let captured = Rc::clone(&observed);
        vm.http = Some(Rc::new(move |request: &HttpData| {
            captured.borrow_mut().push(request.follow_redirects);
            HttpResp::ok("ok")
        }));
        let builder = okhttp_client_new_builder(vm, &[]).unwrap();
        let builder = okhttp_builder_follow_redirects(vm, &[builder, JValue::Int(0)]).unwrap();
        let original = okhttp_builder_build(vm, &[builder]).unwrap();
        let copy = okhttp_client_new_builder(vm, &[original]).unwrap();
        let unchanged = okhttp_builder_build(vm, &[copy]).unwrap();
        let copy = okhttp_builder_follow_redirects(vm, &[copy, JValue::Int(1)]).unwrap();
        let enabled = okhttp_builder_build(vm, &[copy]).unwrap();
        let request = request_of(vm, "https://example.com/player", "GET");
        for client in [original, unchanged, enabled, original] {
            let call = okhttp_client_new_call(vm, &[client, request]).unwrap();
            okhttp_call_execute(vm, &[call]).unwrap();
        }
        assert_eq!(
            *observed.borrow(),
            [Some(false), Some(false), Some(true), Some(false)]
        );
    });
}

#[test]
fn a_redirect_exposes_the_final_request_without_reintroducing_stripped_headers() {
    use crate::vm::native::http::{HttpResp, RedirectRequest};
    with_vm(|vm| {
        let destination = "https://cdn.example/media/playlist";
        vm.http = Some(std::rc::Rc::new(move |_| {
            let mut reply = HttpResp::ok("private-trace-fixture-body");
            reply.message = "private-trace-fixture-reason".into();
            reply
                .headers
                .push(("Set-Cookie".into(), "private-trace-fixture-cookie".into()));
            reply.redirect = Some(RedirectRequest {
                url: destination.into(),
                method: "GET".into(),
                header_names: vec!["accept".into()],
            });
            reply
        }));
        let request = request_of(
            vm,
            "https://video.example/start?private-trace-fixture-query",
            "POST",
        );
        let Some(Native::Request { headers, .. }) = payload_mut(vm, request) else {
            panic!("request");
        };
        headers.extend([
            ("Authorization".into(), "private-trace-fixture-auth".into()),
            ("Accept".into(), "text/plain".into()),
        ]);
        let response = host_execute(vm, request, true, JValue::Null).unwrap();
        let Some(Native::Response {
            request: final_request,
            ..
        }) = payload(vm, response)
        else {
            panic!("response");
        };
        let final_request = *final_request;
        let (url, method, headers, body) = request_parts(vm, final_request).unwrap();
        assert_eq!(url, destination);
        assert_eq!(method, "GET");
        assert_eq!(headers, [("Accept".into(), "text/plain".into())]);
        assert!(body.is_none());
        assert_eq!(request_parts(vm, request).unwrap().2.len(), 2);
    });
}

#[test]
fn http_trace_emits_counts_without_dumping_private_content() {
    // The subprocess isolates the opt-in environment from parallel tests and
    // exercises the real logging path with an in-memory HTTP response.
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "a_redirect_exposes_the_final_request_without_reintroducing_stripped_headers",
            "--nocapture",
        ])
        .env("DEXVM_TRACE", "1")
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed;"));
    let trace = String::from_utf8_lossy(&output.stderr);
    assert!(!trace.contains("private-trace-fixture"));
    assert!(!trace.contains("video.example"));
    assert!(!trace.contains("Authorization"));
    assert!(trace.contains("DEXVM_TRACE http request: headers=2"));
    assert!(trace.contains("DEXVM_TRACE http response: status=200 headers=1"));
}

#[test]
fn form_body_escapes_values_and_overrides_a_conflicting_content_type() {
    with_vm(|vm| {
        let builder = okhttp_form_builder_init(vm, &[]).unwrap();
        let key = s(vm, "q &");
        let value = s(vm, "é+ x=1");
        okhttp_form_builder_add(vm, &[builder, key, value]).unwrap();
        let key = s(vm, "encoded");
        let value = s(vm, "a%2Bb+c&d");
        okhttp_form_builder_add_encoded(vm, &[builder, key, value]).unwrap();
        let form = okhttp_form_builder_build(vm, &[builder]).unwrap();
        let encoded = "q+%26=%C3%A9%2B+x%3D1&encoded=a%2Bb+c%26d";
        assert_eq!(
            request_body_bytes(vm, &Some(form)).as_deref(),
            Some(encoded.as_bytes())
        );
        assert_eq!(
            form_body_content_length(vm, &[form]).unwrap(),
            JValue::Long(encoded.len() as i64)
        );
        assert_eq!(
            s_of!(vm, form_body_name(vm, &[form, JValue::Int(0)])),
            "q &"
        );
        assert_eq!(
            s_of!(vm, form_body_value(vm, &[form, JValue::Int(1)])),
            "a+b c&d"
        );
        let request = alloc(
            vm,
            REQUEST,
            Native::Request {
                url: "https://fixture.example/form".into(),
                method: "POST".into(),
                headers: vec![("content-type".into(), "application/json".into())],
                body: Some(form),
            },
        )
        .unwrap();
        vm.http = Some(std::rc::Rc::new(move |request| {
            assert_eq!(request.body.as_deref(), Some(encoded.as_bytes()));
            let content_types: Vec<_> = request
                .headers
                .iter()
                .filter(|(k, _)| k.eq_ignore_ascii_case("content-type"))
                .collect();
            assert_eq!(content_types.len(), 1);
            assert_eq!(content_types[0].1, "application/x-www-form-urlencoded");
            crate::vm::native::http::HttpResp::ok("ok")
        }));
        host_execute(vm, request, true, JValue::Null).unwrap();
    });
}

#[test]
fn string_request_bodies_choose_charset_without_changing_byte_bodies() {
    with_vm(|vm| {
        for (media, expected_type, expected_bytes) in [
            (
                Some("application/json"),
                Some("application/json; charset=utf-8"),
                vec![0xc3, 0xa9],
            ),
            (
                Some("text/plain; charset=ISO-8859-1"),
                Some("text/plain; charset=ISO-8859-1"),
                vec![0xe9],
            ),
            (None, None, vec![0xc3, 0xa9]),
        ] {
            let content = s(vm, "é");
            let media = media
                .map(|media| alloc(vm, "Lokhttp3/MediaType;", Native::Str(media.into())).unwrap())
                .unwrap_or(JValue::Null);
            for default in [false, true] {
                let body = if default {
                    request_body_companion_create_string_default(
                        vm,
                        &[JValue::Null, content, media, JValue::Int(0)],
                    )
                    .unwrap()
                } else {
                    request_body_create_string(vm, &[JValue::Null, content, media]).unwrap()
                };
                let Some(Native::RequestBody { data, content_type }) = payload(vm, body) else {
                    panic!("body");
                };
                assert_eq!(data, &expected_bytes);
                assert_eq!(content_type.as_deref(), expected_type);
            }
        }
        let media = alloc(
            vm,
            "Lokhttp3/MediaType;",
            Native::Str("application/json".into()),
        )
        .unwrap();
        let bytes = alloc_arr(vm, "B", 1, || ArrayData::Byte(vec![0x41])).unwrap();
        let body = request_body_companion_create_bytes(vm, &[JValue::Null, bytes, media]).unwrap();
        let Some(Native::RequestBody { data, content_type }) = payload(vm, body) else {
            panic!("body");
        };
        assert_eq!(data, &[0x41]);
        assert_eq!(content_type.as_deref(), Some("application/json"));
    });
}

#[test]
fn byte_request_defaults_preserve_payload_and_validate_explicit_slices() {
    with_vm(|vm| {
        let bytes = alloc_arr(vm, "B", 3, || {
            ArrayData::Byte(b"abc".iter().map(|&byte| byte as i8).collect())
        })
        .unwrap();
        let media = alloc(vm, "Lokhttp3/MediaType;", Native::Str("text/plain".into())).unwrap();
        for (mask, offset, count, expected, content_type) in [
            (6, 0, 0, &b"abc"[..], Some("text/plain")),
            (1, 1, 2, &b"bc"[..], None),
            (2, 0, 1, &b"a"[..], Some("text/plain")),
        ] {
            let args = [
                JValue::Null,
                bytes,
                media,
                JValue::Int(offset),
                JValue::Int(count),
                JValue::Int(mask),
                JValue::Null,
            ];
            let body = request_body_companion_create_bytes_default(vm, &args).unwrap();
            let Some(Native::RequestBody {
                data,
                content_type: actual_type,
            }) = payload(vm, body)
            else {
                panic!("missing body");
            };
            assert_eq!(data, expected);
            assert_eq!(actual_type.as_deref(), content_type);
        }
        let invalid = [
            JValue::Null,
            bytes,
            media,
            JValue::Int(1),
            JValue::Int(0),
            JValue::Int(4),
            JValue::Null,
        ];
        assert!(matches!(
            request_body_companion_create_bytes_default(vm, &invalid),
            Err(NatErr::Throw(_))
        ));
    });
}

#[test]
fn dispatcher_is_shared_by_client_copies_and_can_be_replaced_on_the_builder() {
    with_vm(|vm| {
        let builder = okhttp_client_new_builder(vm, &[]).unwrap();
        let client = okhttp_builder_build(vm, &[builder]).unwrap();
        let dispatcher = okhttp_client_dispatcher(vm, &[client]).unwrap();
        let signature = "()Ljava/util/concurrent/ExecutorService;";
        let service = vm
            .invoke_virtual_args(dispatcher, "executorService", signature, vec![])
            .unwrap();
        vm.gc(&[client.as_obj()]);
        assert_eq!(
            vm.invoke_virtual_args(dispatcher, "executorService", signature, vec![])
                .unwrap(),
            service
        );
        assert_eq!(
            vm.invoke_virtual_args(service, "isShutdown", "()Z", vec![])
                .unwrap(),
            JValue::Int(0)
        );
        vm.invoke_virtual_args(service, "shutdown", "()V", vec![])
            .unwrap();
        assert_eq!(
            vm.invoke_virtual_args(service, "isTerminated", "()Z", vec![])
                .unwrap(),
            JValue::Int(1)
        );
        assert!(vm
            .invoke_virtual_args(service, "execute", "(Ljava/lang/Runnable;)V", vec![client])
            .is_err());
        assert_eq!(
            dispatcher_max_requests(vm, &[dispatcher]).unwrap(),
            JValue::Int(64)
        );
        dispatcher_set_max_requests(vm, &[dispatcher, JValue::Int(12)]).unwrap();
        let copy_builder = okhttp_client_new_builder(vm, &[client]).unwrap();
        let copy = okhttp_builder_build(vm, &[copy_builder]).unwrap();
        assert_eq!(okhttp_client_dispatcher(vm, &[copy]).unwrap(), dispatcher);
        assert_eq!(
            dispatcher_max_requests(vm, &[dispatcher]).unwrap(),
            JValue::Int(12)
        );
        let replacement = alloc(vm, "Lokhttp3/Dispatcher;", default_dispatcher()).unwrap();
        let other = vm
            .invoke_virtual_args(replacement, "executorService", signature, vec![])
            .unwrap();
        assert_ne!(other, service);
        assert_eq!(
            vm.invoke_virtual_args(other, "isShutdown", "()Z", vec![])
                .unwrap(),
            JValue::Int(0)
        );
        okhttp_builder_dispatcher(vm, &[copy_builder, replacement]).unwrap();
        let replaced = okhttp_builder_build(vm, &[copy_builder]).unwrap();
        assert_eq!(
            okhttp_client_dispatcher(vm, &[replaced]).unwrap(),
            replacement
        );
        assert_eq!(okhttp_client_dispatcher(vm, &[client]).unwrap(), dispatcher);
    });
}

#[test]
fn client_dns_returns_the_default_and_preserves_a_builder_override() {
    with_vm(|vm| {
        let class = vm.ensure_class_by_desc("Lokhttp3/OkHttpClient;").unwrap();
        let client = JValue::Obj(vm.alloc_instance(class).unwrap());
        okhttp_client_init(vm, &[client]).unwrap();
        let default = okhttp_client_dns(vm, &[client]).unwrap();
        assert!(!default.is_null_ref());

        let builder = okhttp_client_new_builder(vm, &[client]).unwrap();
        let copy = okhttp_builder_build(vm, &[builder]).unwrap();
        assert_eq!(okhttp_client_dns(vm, &[copy]).unwrap(), default);

        let custom = alloc(vm, "Lokhttp3/Dns;", Native::Opaque).unwrap();
        okhttp_builder_dns(vm, &[builder, custom]).unwrap();
        let configured = okhttp_builder_build(vm, &[builder]).unwrap();
        assert_eq!(okhttp_client_dns(vm, &[configured]).unwrap(), custom);
        assert_eq!(okhttp_client_dns(vm, &[client]).unwrap(), default);
    });
}

#[test]
fn legacy_media_first_body_preserves_content_type_and_text() {
    with_vm(|vm| {
        let companion = opaque_inst(vm, "Lokhttp3/RequestBody$Companion;");
        let media = s(vm, "application/json");
        let text = s(vm, "é");
        let body = vm
            .invoke_virtual_args(
                companion,
                "create",
                "(Lokhttp3/MediaType;Ljava/lang/String;)Lokhttp3/RequestBody;",
                vec![media, text],
            )
            .unwrap();
        assert!(
            matches!(payload(vm, body), Some(Native::RequestBody { data, content_type })
            if data == "é".as_bytes() && content_type.as_deref() == Some("application/json; charset=utf-8"))
        );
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
fn parsed_headers_preserve_cookie_order_scope_and_defaults() {
    with_vm(|vm| {
        let raw = s(vm, "https://media.example.com/videos/file");
        let url = okhttp_http_url_parse(vm, &[JValue::Null, raw]).unwrap();
        let builder = headers_builder_init(vm, &[]).unwrap();
        for header in [
            "a=1",
            "broken",
            "b=2; Domain=.example.com; Path=/custom",
            "c=3; Domain=other.org",
        ] {
            let name = s(vm, "set-cookie");
            let value = s(vm, header);
            headers_builder_add(vm, &[builder, name, value]).unwrap();
        }
        let headers = headers_builder_build(vm, &[builder]).unwrap();
        let list = vm
            .invoke_static(
                "Lokhttp3/Cookie;",
                "parseAll",
                "(Lokhttp3/HttpUrl;Lokhttp3/Headers;)Ljava/util/List;",
                vec![url, headers],
            )
            .unwrap();
        let items = coll_elems(vm, list).unwrap();
        assert_eq!(items.len(), 2);
        for (item, domain, path) in [
            (items[0], "media.example.com", "/videos"),
            (items[1], "example.com", "/custom"),
        ] {
            assert_eq!(
                s_of!(
                    vm,
                    inv_virt(vm, item, "domain", "()Ljava/lang/String;", &[])
                ),
                domain
            );
            assert_eq!(
                s_of!(vm, inv_virt(vm, item, "path", "()Ljava/lang/String;", &[])),
                path
            );
        }
        for (scheme, port) in [("https", 443), ("http", 80), ("other", -1)] {
            let arg = s(vm, scheme);
            assert_eq!(
                vm.invoke_static(
                    "Lokhttp3/HttpUrl;",
                    "defaultPort",
                    "(Ljava/lang/String;)I",
                    vec![arg]
                )
                .unwrap(),
                JValue::Int(port)
            );
        }
    });
}

#[test]
fn explicit_connection_pool_is_retained_when_cloning_a_client() {
    with_vm(|vm| {
        let builder = alloc(
            vm,
            "Lokhttp3/OkHttpClient$Builder;",
            Native::OkHttpBuilder(OkHttpConfig::default()),
        )
        .unwrap();
        let pool = alloc(vm, "Lokhttp3/ConnectionPool;", Native::Opaque).unwrap();
        assert_eq!(builder_pool(vm, &[builder, pool]).unwrap(), builder);
        let client = okhttp_builder_build(vm, &[builder]).unwrap();
        let copy = okhttp_client_new_builder(vm, &[client]).unwrap();
        let second = okhttp_builder_build(vm, &[copy]).unwrap();
        assert_eq!(client_pool(vm, &[second]).unwrap(), pool);
        assert!(builder_pool(vm, &[builder, JValue::Null]).is_err());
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
fn websocket_guest_callbacks_are_ordered_and_isolated() {
    use serde_json::json;
    use std::sync::{Arc, Mutex};
    with_vm(|vm| {
        let requests = Arc::new(Mutex::new(Vec::new()));
        let log = requests.clone();
        let counters = Mutex::new(std::collections::HashMap::<String, usize>::new());
        vm.websocket = Some(Arc::new(move |envelope| {
            assert_eq!(envelope["capability"], "websocket");
            let c = &envelope["command"];
            log.lock().unwrap().push(c.clone());
            let id = c["id"].as_str().unwrap_or("");
            Ok(match c["op"].as_str().unwrap() {
                "connect" => json!({"kind":"connecting","id":c["url"]}),
                "poll" => {
                    let mut counts = counters.lock().unwrap();
                    let n = counts.entry(id.to_owned()).or_default();
                    *n += 1;
                    match *n {
                        1 => json!({"kind":"open","headers":[["Upgrade","websocket"]]}),
                        2 => json!({"kind":"text","text":id}),
                        _ => json!({"kind":"closed","code":1000,"text":"done"}),
                    }
                }
                "text" | "close" | "cancel" => json!({"kind":"accepted"}),
                _ => panic!(),
            })
        }));
        let subclass = "Lfixture/SocketListener;";
        let base = vm.ensure_class_by_desc(websocket::LISTENER).unwrap();
        let child = vm.define_host_class(subclass).unwrap();
        vm.classes[child as usize].superclass = Some(base);
        vm.register_native(ne!(
            subclass,
            "onMessage",
            "(Lokhttp3/WebSocket;Ljava/lang/String;)V",
            true,
            |vm, a| {
                let text = jstr(vm, a[2])?;
                let req = inv_virt(vm, a[1], "request", "()Lokhttp3/Request;", &[])?;
                assert!(matches!(payload(vm,req), Some(Native::Request{url,..}) if url==&text));
                assert_eq!(
                    inv_virt(vm, a[1], "send", "(Ljava/lang/String;)Z", &[a[2]])?,
                    JValue::Int(1)
                );
                let Some(Native::List(values)) = payload_mut(vm, a[0]) else {
                    panic!()
                };
                values.push(a[2]);
                Ok(JValue::Null)
            }
        ))
        .unwrap();
        let builder = okhttp_client_new_builder(vm, &[]).unwrap();
        let client = okhttp_builder_build(vm, &[builder]).unwrap();
        let mut pairs = Vec::new();
        for path in ["one", "two"] {
            let req = request_of(vm, &format!("wss://public.example/{path}"), "GET");
            let listener = alloc(vm, subclass, Native::List(vec![])).unwrap();
            let socket = vm
                .invoke_virtual_args(
                    client,
                    "newWebSocket",
                    "(Lokhttp3/Request;Lokhttp3/WebSocketListener;)Lokhttp3/WebSocket;",
                    vec![req, listener],
                )
                .unwrap();
            pairs.push((socket, listener));
        }
        vm.gc(&[]);
        for _ in 0..6 {
            let call = vm.deferred.remove(0);
            vm.invoke_virtual_args(call.runnable, "run", "()V", vec![])
                .unwrap();
        }
        assert!(vm.deferred.is_empty());
        for (socket, listener) in pairs {
            assert!(matches!(payload(vm,listener),Some(Native::List(values)) if values.len()==1));
            let value = vm.alloc_string("late");
            assert_eq!(
                vm.invoke_virtual_args(socket, "send", "(Ljava/lang/String;)Z", vec![value])
                    .unwrap(),
                JValue::Int(0)
            );
        }
        assert_eq!(
            requests
                .lock()
                .unwrap()
                .iter()
                .filter(|c| c["op"] == "text")
                .count(),
            2
        );
    })
}

#[test]
fn websocket_cooperative_worker_completes_while_caller_waits() {
    use serde_json::json;
    use std::sync::Arc;
    with_vm(|vm| {
        let callback = Arc::new(|envelope: &serde_json::Value| {
            let cmd = &envelope["command"];
            Ok(match cmd["op"].as_str().unwrap() {
                "connect" => json!({"kind":"connecting","id":"fixture"}),
                "poll" => json!({"kind":"closed","code":1000,"text":"done"}),
                _ => panic!(),
            })
        });
        vm.websocket = Some(callback);
        let result = crate::vm::scheduler::run(
            vm,
            Arc::new(|_| unreachable!()),
            || {},
            |vm| {
                let req = request_of(vm, "wss://public.example/test", "GET");
                let listener = alloc(vm, websocket::LISTENER, Native::Opaque).unwrap();
                let builder = okhttp_client_new_builder(vm, &[]).unwrap();
                let client = okhttp_builder_build(vm, &[builder]).unwrap();
                let socket = vm.invoke_virtual_args(
                    client,
                    "newWebSocket",
                    "(Lokhttp3/Request;Lokhttp3/WebSocketListener;)Lokhttp3/WebSocket;",
                    vec![req, listener],
                )?;
                // Equivalent to a guest register retained across yields.
                vm.with_native_roots(&[socket], |vm, _| {
                    for _ in 0..100 {
                        assert!(matches!(
                            payload(vm, socket),
                            Some(Native::HostWebSocket { .. })
                        ));
                        if matches!(
                            payload(vm, socket),
                            Some(Native::HostWebSocket { finished: true, .. })
                        ) {
                            return Ok(JValue::Int(1));
                        }
                        crate::vm::scheduler::sleep(
                            vm,
                            std::time::Instant::now() + std::time::Duration::from_millis(5),
                        )
                        .unwrap();
                    }
                    Ok(JValue::Int(0))
                })
                .map_err(|e| panic!("{e:?}"))
            },
        )
        .unwrap();
        assert_eq!(result, JValue::Int(1));
    })
}

#[test]
fn proxy_routes_survive_client_copy_and_url_connection() {
    use crate::vm::native::http::{HttpData, HttpResp};
    use std::{cell::RefCell, rc::Rc};
    with_vm(|vm| {
        let captured = Rc::new(RefCell::new(Vec::new()));
        let observations = Rc::clone(&captured);
        vm.http = Some(Rc::new(move |request: &HttpData| {
            assert_eq!(request.url, "https://example.com/player");
            observations.borrow_mut().push(request.proxy.clone());
            HttpResp::ok("ok")
        }));
        let address = alloc(vm, "Ljava/net/InetSocketAddress;", Native::Opaque).unwrap();
        let host = vm.alloc_string("proxy.example");
        let init = "(Ljava/lang/String;I)V";
        assert!(vm
            .invoke_virtual_args(address, "<init>", init, vec![host, JValue::Int(-1)])
            .is_err());
        vm.invoke_virtual_args(address, "<init>", init, vec![host, JValue::Int(8080)])
            .unwrap();
        let inet = alloc(
            vm,
            "Ljava/net/InetAddress;",
            Native::Str("proxy.example".into()),
        )
        .unwrap();
        let other = alloc(vm, "Ljava/net/InetSocketAddress;", Native::Opaque).unwrap();
        vm.invoke_virtual_args(
            other,
            "<init>",
            "(Ljava/net/InetAddress;I)V",
            vec![inet, JValue::Int(8080)],
        )
        .unwrap();
        let value = vm
            .invoke_virtual_args(other, "getHostString", "()Ljava/lang/String;", vec![])
            .unwrap();
        assert_eq!(jstr(vm, value).unwrap(), "proxy.example");
        let types = vm.ensure_class_by_desc("Ljava/net/Proxy$Type;").unwrap();
        let make = |vm: &mut Vm, index: usize| {
            let kind = vm.classes[types as usize].statics[index];
            let proxy = alloc(vm, "Ljava/net/Proxy;", Native::Opaque).unwrap();
            vm.invoke_virtual_args(
                proxy,
                "<init>",
                "(Ljava/net/Proxy$Type;Ljava/net/SocketAddress;)V",
                vec![kind, if index == 2 { other } else { address }],
            )
            .unwrap();
            proxy
        };
        let http = make(vm, 1);
        let socks = make(vm, 2);
        let builder = okhttp_client_new_builder(vm, &[]).unwrap();
        let signature = "(Ljava/net/Proxy;)Lokhttp3/OkHttpClient$Builder;";
        vm.invoke_virtual_args(builder, "proxy", signature, vec![http])
            .unwrap();
        let original = okhttp_builder_build(vm, &[builder]).unwrap();
        let copy = okhttp_client_new_builder(vm, &[original]).unwrap();
        let cloned = okhttp_builder_build(vm, &[copy]).unwrap();
        let direct = proxy::direct(vm);
        vm.invoke_virtual_args(copy, "proxy", signature, vec![direct])
            .unwrap();
        let reset = okhttp_builder_build(vm, &[copy]).unwrap();
        let request = request_of(vm, "https://example.com/player", "GET");
        for client in [original, cloned, reset, original] {
            let call = okhttp_client_new_call(vm, &[client, request]).unwrap();
            okhttp_call_execute(vm, &[call]).unwrap();
        }
        let url = alloc(
            vm,
            "Ljava/net/URL;",
            Native::URI("https://example.com/player".into()),
        )
        .unwrap();
        let connection = vm
            .invoke_virtual_args(
                url,
                "openConnection",
                "(Ljava/net/Proxy;)Ljava/net/URLConnection;",
                vec![socks],
            )
            .unwrap();
        vm.invoke_virtual_args(connection, "getResponseCode", "()I", vec![])
            .unwrap();
        let observed = captured.borrow();
        let kinds: Vec<_> = observed
            .iter()
            .map(|route| route.as_ref().map(|p| p.kind))
            .collect();
        assert_eq!(
            kinds,
            [
                Some("http"),
                Some("http"),
                None,
                Some("http"),
                Some("socks5")
            ]
        );
        assert!(observed
            .iter()
            .flatten()
            .all(|p| p.host == "proxy.example" && p.port == 8080));
    });
}

#[test]
fn interrupted_media_can_only_be_opened_as_a_one_shot_stream() {
    with_vm(|vm| {
        let body = ResponseContent::interrupted(vec![0x47], None);
        let value = alloc(vm, "Lokhttp3/ResponseBody;", Native::RespBody(body)).unwrap();
        assert_eq!(response_body_len(vm, &[value]).unwrap(), JValue::Long(-1));
        let stream = response_body_bytes_stream(vm, &[value]).unwrap();
        assert!(matches!(
            payload(vm, stream),
            Some(Native::InterruptedStream { .. })
        ));
        assert!(response_body_bytes_stream(vm, &[value]).is_err());
        let body = ResponseContent::interrupted(vec![0x47], None);
        let value = alloc(vm, "Lokhttp3/ResponseBody;", Native::RespBody(body)).unwrap();
        assert!(response_body_bytes_arr(vm, &[value]).is_err());
    });
}
