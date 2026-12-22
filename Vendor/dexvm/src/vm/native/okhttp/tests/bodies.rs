use super::*;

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
            Ok(crate::vm::native::http::HttpResp::ok("ok"))
        }));
        host_execute(vm, request, JValue::Null).unwrap();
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

#[test]
fn compatibility_response_subclass_reads_its_live_source_once() {
    use JValue::{Int, Long, Null};
    with_vm(|vm| {
        let subclass = "Lfixture/GuestBody;";
        let base = vm.ensure_class_by_desc("Lokhttp3/ResponseBody;").unwrap();
        let child = vm.define_host_class(subclass).unwrap();
        vm.classes[child as usize].superclass = Some(base);
        vm.classes[child as usize].instance_fields =
            vm.classes[base as usize].instance_fields.clone();
        vm.register_platform_method(
            subclass,
            "source",
            "()Lokio/BufferedSource;",
            true,
            |vm, a| {
                require_payload!(vm,a[0]=>Native::List(state));
                Ok(state[0])
            },
        )
        .unwrap();
        vm.register_platform_method(
            subclass,
            "contentType",
            "()Lokhttp3/MediaType;",
            true,
            |vm, _| {
                alloc(
                    vm,
                    "Lokhttp3/MediaType;",
                    Native::Str("text/plain; charset=ISO-8859-1".to_owned()),
                )
            },
        )
        .unwrap();
        vm.register_platform_method(subclass, "contentLength", "()J", true, |vm, a| {
            require_payload!(vm,a[0]=>Native::List(state));
            Ok(state[1])
        })
        .unwrap();
        let make = |vm: &mut Vm, size| {
            let source = alloc(
                vm,
                "Lokio/Buffer;",
                Native::OkioBuf {
                    bytes: vec![0, 0xe9, 0x21].into(),
                    pos: 1,
                },
            )
            .unwrap();
            let body = alloc(vm, subclass, Native::List(vec![source, Long(size)])).unwrap();
            inv_virt(vm, body, "<init>", "()V", &[]).unwrap();
            body
        };
        let request = request_of(vm, "https://example.test/", "GET");
        let body = make(vm, 2);
        let builder = opaque_object(vm, "Lokhttp3/Response$Builder;").unwrap();
        response_builder_init(vm, &[builder]).unwrap();
        inv_virt(
            vm,
            builder,
            "request",
            "(Lokhttp3/Request;)Lokhttp3/Response$Builder;",
            &[request],
        )
        .unwrap();
        response_builder_code(vm, &[builder, Int(200)]).unwrap();
        inv_virt(
            vm,
            builder,
            "body",
            "(Lokhttp3/ResponseBody;)Lokhttp3/Response$Builder;",
            &[body],
        )
        .unwrap();
        let response = response_builder_build(vm, &[builder]).unwrap();
        let next = response_new_builder(vm, &[response]).unwrap();
        let copy = response_builder_build(vm, &[next]).unwrap();
        vm.gc(&[copy.as_obj()]);
        assert_eq!(response_body(vm, &[copy]).unwrap(), body);
        let preview = response_peek_body(vm, &[copy, Long(1)]).unwrap();
        assert_eq!(resp_body_bytes(vm, preview).unwrap().as_slice(), &[0xe9]);
        let text = inv_virt(vm, body, "string", "()Ljava/lang/String;", &[]).unwrap();
        assert_eq!(jstr(vm, text).unwrap(), "é!");
        assert!(inv_virt(vm, body, "bytes", "()[B", &[]).is_err());
        assert_eq!(inv_virt(vm, copy, "close", "()V", &[]).unwrap(), Null);
        let unknown = make(vm, -1);
        let result = inv_virt(vm, unknown, "bytes", "()[B", &[]).unwrap();
        assert_eq!(bytes_of(vm, result).unwrap(), [0xe9, 0x21]);
        let streamed = make(vm, 2);
        let stream = inv_virt(vm, streamed, "byteStream", "()Ljava/io/InputStream;", &[]).unwrap();
        assert_eq!(bais_read(vm, &[stream]).unwrap(), Int(0xe9));
        inv_virt(vm, streamed, "close", "()V", &[]).unwrap();
        assert!(inv_virt(vm, streamed, "byteStream", "()Ljava/io/InputStream;", &[]).is_err());
        let mismatch = make(vm, 3);
        assert!(matches!(
            inv_virt(vm, mismatch, "bytes", "()[B", &[]),
            Err(NatErr::Throw(_))
        ));
    });
}
