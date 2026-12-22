
use super::*;
#[test]
fn parameter_encoding_handles_utf8_reserved_characters_and_default_mask() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let input = vm.alloc_string("é +&/=-._~");
    for (mask, expected) in [
        (0, "%C3%A9+%2B%26%2F%3D-._~"),
        (1, "%C3%A9%20%2B%26%2F%3D-._~"),
    ] {
        let entry = TABLE
            .iter()
            .find(|entry| entry.name == "encodeURLParameter$default")
            .unwrap();
        let result = (entry.f)(
            &mut vm,
            &[input, JValue::Int(1), JValue::Int(mask), JValue::Null],
        )
        .unwrap();
        assert_eq!(text(&mut vm, result).unwrap(), expected);
    }
    assert!(matches!(
        encode_parameter(&mut vm, &[JValue::Null, JValue::Int(0)]),
        Err(NatErr::Throw(_))
    ));
}
#[test]
fn query_decoding_preserves_escaped_plus_and_honors_the_default_mask() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let input = vm.alloc_string("x%C3%A9+%2By");
    for (mask, expected) in [(8, "é +"), (12, "é++")] {
        let value = decode_query_default(
            &mut vm,
            &[
                input,
                JValue::Int(1),
                JValue::Int(11),
                JValue::Int(1),
                JValue::Null,
                JValue::Int(mask),
                JValue::Null,
            ],
        )
        .unwrap();
        assert_eq!(text(&mut vm, value).unwrap(), expected);
    }
}

#[test]
fn url_host_excludes_credentials_port_path_and_query() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    for entry in TABLE {
        vm.register_native(*entry).unwrap();
    }
    for (input, expected) in [
        (
            "https://video.example:8443/a?host=other.example",
            "video.example",
        ),
        ("https://user:password@video.example/a", "video.example"),
        ("https://[2001:db8::1]:8443/a", "[2001:db8::1]"),
    ] {
        let input = vm.alloc_string(input);
        let url = parse(&mut vm, &[input]).unwrap();
        let result = vm
            .invoke_virtual_args(url, "getHost", "()Ljava/lang/String;", vec![])
            .unwrap();
        assert_eq!(text(&mut vm, result).unwrap(), expected);
    }
}
#[test]
fn extractor_url_preserves_query_and_encoded_path() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    for entry in TABLE {
        vm.register_native(*entry).unwrap();
    }
    let input = vm.alloc_string("https://video.example/a%20b/master.m3u8?token=opaque#part");
    let url = parse(&mut vm, &[input]).unwrap();
    let path = encoded_path(&mut vm, &[url]).unwrap();
    assert_eq!(text(&mut vm, path).unwrap(), "/a%20b/master.m3u8");
    let rendered = url_string(&mut vm, &[url]).unwrap();
    assert_eq!(
        text(&mut vm, rendered).unwrap(),
        text(&mut vm, input).unwrap()
    );
    assert_eq!(port(&mut vm, &[url]).unwrap(), JValue::Int(443));
    for (input, expected) in [
        ("ws://host/a", 80),
        ("https://u:p@[::1]:9443/", 9443),
        ("wss://host", 443),
    ] {
        let raw = vm.alloc_string(input);
        let parsed = parse(&mut vm, &[raw]).unwrap();
        assert_eq!(
            vm.invoke_virtual_args(parsed, "getPort", "()I", vec![])
                .unwrap(),
            JValue::Int(expected)
        );
    }
    let protocol = protocol(&mut vm, &[url]).unwrap();
    assert_eq!(text(&mut vm, protocol).unwrap(), "https");
    let encoded = vm.alloc_string("%C3%A9+%2B");
    let decoded = decode_part_default(
        &mut vm,
        &[
            encoded,
            JValue::Int(0),
            JValue::Int(0),
            JValue::Null,
            JValue::Int(7),
            JValue::Null,
        ],
    )
    .unwrap();
    assert_eq!(text(&mut vm, decoded).unwrap(), "é++");
    let malformed = vm.alloc_string("%XX");
    assert!(matches!(
        decode_part_default(
            &mut vm,
            &[
                malformed,
                JValue::Int(0),
                JValue::Int(0),
                JValue::Null,
                JValue::Int(7),
                JValue::Null
            ]
        ),
        Err(NatErr::Throw(_))
    ));
    let invalid = vm.alloc_string("https://");
    assert!(matches!(parse(&mut vm, &[invalid]), Err(NatErr::Throw(_))));
}

#[test]
fn query_parameters_preserve_order_duplicates_and_plus_rules() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    for entry in TABLE {
        vm.register_native(*entry).unwrap();
    }
    let input = vm.alloc_string("https://example.test/?q=two+words&b=%2B&Q=more#ignored");
    let url = parse(&mut vm, &[input]).unwrap();
    let params = vm
        .invoke_virtual_args(url, "getParameters", "()Lio/ktor/http/Parameters;", vec![])
        .unwrap();
    let encoded = vm
        .invoke_static(
            "Lio/ktor/http/HttpUrlEncodedKt;",
            "formUrlEncode",
            "(Lio/ktor/http/Parameters;)Ljava/lang/String;",
            vec![params],
        )
        .unwrap();
    assert_eq!(text(&mut vm, encoded).unwrap(), "q=two+words&q=more&b=%2B");
    let key = vm.alloc_string("Q");
    let values = vm
        .invoke_virtual_args(
            params,
            "getAll",
            "(Ljava/lang/String;)Ljava/util/List;",
            vec![key],
        )
        .unwrap();
    assert_eq!(
        vm.invoke_virtual_args(values, "size", "()I", vec![])
            .unwrap(),
        JValue::Int(2)
    );
    let input = vm.alloc_string("a+b c~");
    for (mask, expected) in [(7, "a+b%20c~"), (4, "a%2Bb+c%7E")] {
        let result=vm.invoke_static("Lio/ktor/http/CodecsKt;", "encodeURLQueryComponent$default", "(Ljava/lang/String;ZZLjava/nio/charset/Charset;ILjava/lang/Object;)Ljava/lang/String;", vec![input, JValue::Int(1), JValue::Int(1), JValue::Null, JValue::Int(mask), JValue::Null]).unwrap();
        assert_eq!(text(&mut vm, result).unwrap(), expected);
    }
}
