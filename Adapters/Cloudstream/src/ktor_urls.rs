//! Ktor URL values used by the official SDK's extractor-link metadata.
//! Parsing has no network side effects; all HTTP still uses the host transport.
use dexvm::vm::{object::Native, value::JValue, NatErr, NativeEntry, Vm};

fn text(vm: &mut Vm, value: JValue) -> Result<String, NatErr> {
    let JValue::Obj(id) = value else {
        return Err(NatErr::Throw(vm.err_npe()));
    };
    match &vm.arena.objects[id as usize].native {
        Some(Native::URI(value) | Native::Str(value)) => Ok(value.clone()),
        _ => Err(NatErr::Throw(vm.err_iae("expected URL text"))),
    }
}
fn object(vm: &mut Vm, class: &str, value: Native) -> Result<JValue, NatErr> {
    let cid = vm.ensure_class_by_desc(class).map_err(NatErr::Fatal)?;
    Ok(JValue::Obj(vm.arena.alloc(cid, vec![], Some(value))))
}
fn string(vm: &mut Vm, value: &str) -> JValue {
    vm.alloc_string(value)
}
fn parse(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let url = text(vm, args[0])?;
    let valid = url.split_once("://").is_some_and(|(scheme, rest)| {
        !scheme.is_empty()
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
            && !rest.split(['/', '?', '#']).next().unwrap_or("").is_empty()
    });
    if !valid || url.chars().any(char::is_control) {
        return Err(NatErr::Throw(vm.err_iae("unsupported or invalid URL")));
    }
    object(vm, "Lio/ktor/http/Url;", Native::URI(url))
}
fn encoded_path(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    uri_string_property(vm, args[0], "getRawPath")
}
fn encoded_query(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let query = uri_string_property(vm, args[0], "getRawQuery")?;
    Ok(if query.is_null_ref() {
        string(vm, "")
    } else {
        query
    })
}
fn host(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    uri_string_property(vm, args[0], "getHost")
}
fn uri_string_property(vm: &mut Vm, url: JValue, method: &str) -> Result<JValue, NatErr> {
    let value = text(vm, url)?;
    let uri = object(vm, "Ljava/net/URI;", Native::URI(value))?;
    vm.invoke_virtual_args(uri, method, "()Ljava/lang/String;", vec![])
        .map_err(|error| match error {
            dexvm::vm::error::JvmError::Uncaught(id) => NatErr::Throw(id),
            other => NatErr::Fatal(other),
        })
}
fn url_string(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let value = text(vm, args[0])?;
    Ok(string(vm, &value))
}
fn protocol(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let value = text(vm, args[0])?;
    object(
        vm,
        "Lio/ktor/http/URLProtocol;",
        Native::Str(value.split(':').next().unwrap_or("http").to_lowercase()),
    )
}
fn default_port(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    Ok(JValue::Int(match text(vm, args[0])?.as_str() {
        "http" | "ws" => 80,
        "https" | "wss" => 443,
        "socks" => 1080,
        _ => 0,
    }))
}

fn port(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let value = text(vm, args[0])?;
    let uri = object(vm, "Ljava/net/URI;", Native::URI(value))?;
    let specified = vm
        .invoke_virtual_args(uri, "getPort", "()I", vec![])
        .map_err(|error| match error {
            dexvm::vm::error::JvmError::Uncaught(id) => NatErr::Throw(id),
            other => NatErr::Fatal(other),
        })?
        .as_int();
    match specified {
        -1 | 0 => {
            let scheme = protocol(vm, args)?;
            default_port(vm, &[scheme])
        }
        1..=65535 => Ok(JValue::Int(specified)),
        _ => Err(NatErr::Throw(vm.err_iae("invalid URL port"))),
    }
}

fn hash(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let value = text(vm, args[0])?;
    Ok(JValue::Int(
        value.encode_utf16().fold(0i32, |hash, unit| {
            hash.wrapping_mul(31).wrapping_add(i32::from(unit))
        }),
    ))
}

fn encode_parameter(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let input = text(vm, args[0])?;
    let space_to_plus = args[1].as_int() != 0;
    let mut encoded = String::with_capacity(input.len());
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    for byte in input.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            encoded.push(char::from(byte));
        } else if space_to_plus && byte == b' ' {
            encoded.push('+');
        } else {
            encoded.push('%');
            encoded.push(char::from(HEX[(byte >> 4) as usize]));
            encoded.push(char::from(HEX[(byte & 15) as usize]));
        }
    }
    Ok(string(vm, &encoded))
}

fn encode_parameter_default(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let space_to_plus = if args[2].as_int() & 1 != 0 {
        JValue::Int(0)
    } else {
        args[1]
    };
    encode_parameter(vm, &[args[0], space_to_plus])
}

fn decode_part_default(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    decode_url(vm, &args[..4], args[4].as_int(), false)
}

fn decode_query(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    decode_query_with_mask(vm, args, 0)
}

fn decode_query_default(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    decode_query_with_mask(vm, args, args[5].as_int())
}

fn decode_query_with_mask(vm: &mut Vm, args: &[JValue], mask: i32) -> Result<JValue, NatErr> {
    let plus_is_space = mask & 4 == 0 && args[3].as_int() != 0;
    let common_mask = (mask & 3) | ((mask & 8) >> 1);
    decode_url(
        vm,
        &[args[0], args[1], args[2], args[4]],
        common_mask,
        plus_is_space,
    )
}

fn decode_url(
    vm: &mut Vm,
    args: &[JValue],
    mask: i32,
    plus_is_space: bool,
) -> Result<JValue, NatErr> {
    let value = text(vm, args[0])?;
    let units = value.encode_utf16().collect::<Vec<_>>();
    let start = if mask & 1 != 0 { 0 } else { args[1].as_int() };
    let end = if mask & 2 != 0 {
        units.len() as i32
    } else {
        args[2].as_int()
    };
    if start < 0 || end < start || end as usize > units.len() {
        return Err(NatErr::Throw(vm.err_iae("invalid decode range")));
    }
    if mask & 4 == 0 {
        let name = vm
            .invoke_virtual_args(args[3], "name", "()Ljava/lang/String;", vec![])
            .map_err(NatErr::Fatal)?;
        if !text(vm, name)?.eq_ignore_ascii_case("UTF-8") {
            return Err(NatErr::Throw(vm.err_uoe("URL decoding requires UTF-8")));
        }
    }
    let input = String::from_utf16_lossy(&units[start as usize..end as usize]);
    let bytes = input.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let hex = bytes
                .get(index + 1..index + 3)
                .and_then(|v| std::str::from_utf8(v).ok())
                .and_then(|v| u8::from_str_radix(v, 16).ok());
            let Some(byte) = hex else {
                return Err(NatErr::Throw(vm.err_iae("invalid percent escape")));
            };
            decoded.push(byte);
            index += 3;
        } else {
            let byte = bytes[index];
            decoded.push(if plus_is_space && byte == b'+' {
                b' '
            } else {
                byte
            });
            index += 1;
        }
    }
    Ok(string(vm, &String::from_utf8_lossy(&decoded)))
}

pub const TABLE: &[NativeEntry] = &[
    NativeEntry {
        class: "Lio/ktor/http/Url;",
        name: "getPort",
        sig: "()I",
        instance: true,
        f: port,
    },
    NativeEntry {
        class: "Lio/ktor/http/URLProtocol;",
        name: "getDefaultPort",
        sig: "()I",
        instance: true,
        f: default_port,
    },
    NativeEntry {
        class: "Lio/ktor/http/CodecsKt;",
        name: "encodeURLParameter",
        sig: "(Ljava/lang/String;Z)Ljava/lang/String;",
        instance: false,
        f: encode_parameter,
    },
    NativeEntry {
        class: "Lio/ktor/http/CodecsKt;",
        name: "encodeURLParameter$default",
        sig: "(Ljava/lang/String;ZILjava/lang/Object;)Ljava/lang/String;",
        instance: false,
        f: encode_parameter_default,
    },
    NativeEntry {
        class: "Lio/ktor/http/Url;",
        name: "getHost",
        sig: "()Ljava/lang/String;",
        instance: true,
        f: host,
    },
    NativeEntry {
        class: "Lio/ktor/http/CodecsKt;",
        name: "decodeURLPart$default",
        sig:
            "(Ljava/lang/String;IILjava/nio/charset/Charset;ILjava/lang/Object;)Ljava/lang/String;",
        instance: false,
        f: decode_part_default,
    },
    NativeEntry {
        class: "Lio/ktor/http/CodecsKt;",
        name: "decodeURLQueryComponent",
        sig: "(Ljava/lang/String;IIZLjava/nio/charset/Charset;)Ljava/lang/String;",
        instance: false,
        f: decode_query,
    },
    NativeEntry {
        class: "Lio/ktor/http/CodecsKt;",
        name: "decodeURLQueryComponent$default",
        sig:
            "(Ljava/lang/String;IIZLjava/nio/charset/Charset;ILjava/lang/Object;)Ljava/lang/String;",
        instance: false,
        f: decode_query_default,
    },
    NativeEntry {
        class: "Lio/ktor/http/URLUtilsKt;",
        name: "Url",
        sig: "(Ljava/lang/String;)Lio/ktor/http/Url;",
        instance: false,
        f: parse,
    },
    NativeEntry {
        class: "Lio/ktor/http/Url;",
        name: "getEncodedPath",
        sig: "()Ljava/lang/String;",
        instance: true,
        f: encoded_path,
    },
    NativeEntry {
        class: "Lio/ktor/http/Url;",
        name: "getEncodedQuery",
        sig: "()Ljava/lang/String;",
        instance: true,
        f: encoded_query,
    },
    NativeEntry {
        class: "Lio/ktor/http/Url;",
        name: "toString",
        sig: "()Ljava/lang/String;",
        instance: true,
        f: url_string,
    },
    NativeEntry {
        class: "Lio/ktor/http/Url;",
        name: "getProtocol",
        sig: "()Lio/ktor/http/URLProtocol;",
        instance: true,
        f: protocol,
    },
    NativeEntry {
        class: "Lio/ktor/http/URLProtocol;",
        name: "getName",
        sig: "()Ljava/lang/String;",
        instance: true,
        f: url_string,
    },
    NativeEntry {
        class: "Lio/ktor/http/Url;",
        name: "hashCode",
        sig: "()I",
        instance: true,
        f: hash,
    },
];

#[cfg(test)]
mod tests {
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
}
