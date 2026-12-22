//! java.nio.charset.Charset host shims.

use crate::vm::native::*;
use crate::vm::object::CodingAction;

pub(crate) fn lazy_charset(vm: &mut Vm, name: &str) -> JValue {
    let Ok(class) = vm.ensure_class_by_desc("Ljava/nio/charset/Charset;") else {
        return JValue::Null;
    };
    JValue::Obj(
        vm.arena
            .alloc(class, Vec::new(), Some(Native::Str(name.to_string()))),
    )
}

pub fn lazy_charset_utf8(vm: &mut Vm) -> JValue {
    lazy_charset(vm, "UTF-8")
}
pub fn lazy_charset_iso(vm: &mut Vm) -> JValue {
    lazy_charset(vm, "ISO-8859-1")
}
pub fn lazy_charset_ascii(vm: &mut Vm) -> JValue {
    lazy_charset(vm, "US-ASCII")
}

// java.nio.charset.Charset
// ---------------------------------------------------------------------------

pub(crate) fn normalize_charset(name: &str) -> Option<String> {
    let up = name.trim().to_uppercase();
    let n = match up.as_str() {
        "UTF-8" | "UTF8" | "UTF_8" => "UTF-8",
        "US-ASCII" | "ASCII" | "US_ASCII" | "646" => "US-ASCII",
        "UTF-16" | "UTF16" | "UTF_16" => "UTF-16",
        "UTF-16LE" | "UTF16LE" | "UTF_16LE" => "UTF-16LE",
        "UTF-16BE" | "UTF16BE" | "UTF_16BE" => "UTF-16BE",
        "UTF-32" | "UTF32" | "UTF_32" => "UTF-32",
        "WINDOWS-1252" | "WINDOWS1252" | "CP1252" => "WINDOWS-1252",
        "ISO-8859-1" | "ISO8859-1" | "ISO_8859-1" | "ISO8859_1" | "LATIN1" | "L1" | "8859-1"
        | "CP819" => "ISO-8859-1",
        _ => {
            if up.contains("8859") || up.starts_with("LATIN") {
                "ISO-8859-1"
            } else {
                return None;
            }
        }
    };
    Some(n.to_string())
}

pub(crate) fn charset_for_name(vm: &mut Vm, args: &[JValue]) -> R {
    let name = jstr(vm, args[0])?;
    match normalize_charset(&name) {
        Some(n) => alloc(vm, "Ljava/nio/charset/Charset;", Native::Str(n)),
        None => Err(iae(vm, format!("Unsupported charset: {name}"))),
    }
}

pub(crate) fn charset_name(vm: &mut Vm, args: &[JValue]) -> R {
    let name = jstr(vm, args[0])?;
    Ok(new_str(vm, &name))
}

pub(crate) fn codec_charset(vm: &mut Vm, args: &[JValue]) -> R {
    let name = match payload(vm, args[0]) {
        Some(Native::CharsetDecoder { name, .. }) => name.clone(),
        _ => jstr(vm, args[0])?,
    };
    alloc(vm, "Ljava/nio/charset/Charset;", Native::Str(name))
}

fn coding_action(vm: &mut Vm, action: CodingAction) -> JValue {
    let Ok(class) = vm.ensure_class_by_desc("Ljava/nio/charset/CodingErrorAction;") else {
        return JValue::Null;
    };
    JValue::Obj(
        vm.arena
            .alloc(class, Vec::new(), Some(Native::CodingAction(action))),
    )
}

pub(crate) fn lazy_report(vm: &mut Vm) -> JValue {
    coding_action(vm, CodingAction::Report)
}
pub(crate) fn lazy_replace(vm: &mut Vm) -> JValue {
    coding_action(vm, CodingAction::Replace)
}
pub(crate) fn lazy_ignore(vm: &mut Vm) -> JValue {
    coding_action(vm, CodingAction::Ignore)
}

fn set_action<const MALFORMED: bool>(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(&Native::CodingAction(action)) = payload(vm, args[1]) else {
        return Err(iae(vm, "invalid coding action"));
    };
    require_payload!(mut vm, args[0] => Native::CharsetDecoder { malformed, unmappable, .. });
    if MALFORMED {
        *malformed = action;
    } else {
        *unmappable = action;
    }
    Ok(args[0])
}

// UTF-8, ASCII and Latin-1 have no valid but unmappable byte sequences.
// Report malformed input at the start of the first invalid sequence.
fn decode(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::CharsetDecoder { name, malformed, .. });
    require_payload!(vm, args[1] => Native::ByteBuffer { data, pos, limit, .. });
    let bytes = &data[*pos..*limit];
    let capacity = bytes.len().saturating_mul(3);
    vm.execution.check_allocation(capacity).map_err(nat_fatal)?;
    let mut output = String::with_capacity(bytes.len());
    let mut consumed = 0;
    let mut accept = |valid: &str, invalid: usize| {
        output.push_str(valid);
        consumed += valid.len();
        if invalid > 0 {
            match malformed {
                CodingAction::Report => return false,
                CodingAction::Replace => output.push(char::REPLACEMENT_CHARACTER),
                CodingAction::Ignore => {}
            }
            consumed += invalid;
        }
        true
    };
    match name.as_str() {
        "UTF-8" => {
            for chunk in bytes.utf8_chunks() {
                if !accept(chunk.valid(), chunk.invalid().len()) {
                    break;
                }
            }
        }
        "US-ASCII" => {
            for &byte in bytes {
                if byte.is_ascii() {
                    if !accept(char::from(byte).encode_utf8(&mut [0; 4]), 0) {
                        break;
                    }
                } else if !accept("", 1) {
                    break;
                }
            }
        }
        "ISO-8859-1" => {
            output.extend(bytes.iter().copied().map(char::from));
            consumed = bytes.len();
        }
        _ => return Err(uoe(vm, "unsupported decoder charset")),
    }
    require_payload!(mut vm, args[1] => Native::ByteBuffer { pos, limit, .. });
    *pos += consumed;
    if *pos < *limit {
        return Err(guest_exception(
            vm,
            "Ljava/nio/charset/MalformedInputException;",
            "malformed byte sequence",
        ));
    }
    alloc(vm, "Ljava/nio/CharBuffer;", Native::Str(output))
}

/// Native methods for Ljava/nio/charset/Charset;
pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/nio/charset/Charset;"]
        static "forName" "(Ljava/lang/String;)Ljava/nio/charset/Charset;" => charset_for_name;
        instance "name" "()Ljava/lang/String;" => charset_name;
        instance "toString" "()Ljava/lang/String;" => charset_name;
        instance "displayName" ["()Ljava/lang/String;", "(Ljava/util/Locale;)Ljava/lang/String;"] => charset_name;
        instance "canEncode" "()Z" => return_int::<1>;
        static "defaultCharset" "()Ljava/nio/charset/Charset;" => |vm, _| Ok(lazy_charset_utf8(vm));
        static "isSupported" "(Ljava/lang/String;)Z" => |vm, args| {
            let name = jstr(vm, args[0])?;
            Ok(JValue::Int(i32::from(normalize_charset(&name).is_some())))
        };
        instance "newDecoder" "()Ljava/nio/charset/CharsetDecoder;" => |vm, args| {
            let name = jstr(vm, args[0])?;
            alloc(vm, "Ljava/nio/charset/CharsetDecoder;", Native::CharsetDecoder {
                name, malformed: CodingAction::Report, unmappable: CodingAction::Report,
            })
        };
        instance "newEncoder" "()Ljava/nio/charset/CharsetEncoder;" => |vm, args| {
            let name = jstr(vm, args[0]).unwrap_or_default();
            alloc(vm, "Ljava/nio/charset/CharsetEncoder;", Native::Str(name))
        };
    ["Ljava/nio/CharBuffer;"] instance "toString" "()Ljava/lang/String;" => charset_name;
    ["Ljava/nio/charset/CharsetDecoder;"]
        instance "onMalformedInput" "(Ljava/nio/charset/CodingErrorAction;)Ljava/nio/charset/CharsetDecoder;" => set_action::<true>;
        instance "onUnmappableCharacter" "(Ljava/nio/charset/CodingErrorAction;)Ljava/nio/charset/CharsetDecoder;" => set_action::<false>;
        instance "decode" "(Ljava/nio/ByteBuffer;)Ljava/nio/CharBuffer;" => decode;
        instance "charset" "()Ljava/nio/charset/Charset;" => codec_charset;
    ["Ljava/nio/charset/CharsetEncoder;"] instance "charset" "()Ljava/nio/charset/Charset;" => codec_charset;
};

#[test]
fn utf8_decode_reports_invalid_bytes_and_preserves_input_cursor_for_retry() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let charset = lazy_charset_utf8(&mut vm);
    let decoder = inv_virt(
        &mut vm,
        charset,
        "newDecoder",
        "()Ljava/nio/charset/CharsetDecoder;",
        &[],
    )
    .unwrap();
    let data = byte_array(&mut vm, vec![65, 0xff, 66]).unwrap();
    let buf = vm
        .invoke_static(
            "Ljava/nio/ByteBuffer;",
            "wrap",
            "([B)Ljava/nio/ByteBuffer;",
            vec![data],
        )
        .unwrap();
    let decode = |vm: &mut Vm| {
        inv_virt(
            vm,
            decoder,
            "decode",
            "(Ljava/nio/ByteBuffer;)Ljava/nio/CharBuffer;",
            &[buf],
        )
    };
    assert!(matches!(decode(&mut vm), Err(NatErr::Throw(_))));
    assert!(matches!(
        payload(&vm, buf),
        Some(Native::ByteBuffer { pos: 1, .. })
    ));
    let class_desc = vm.intern("Ljava/nio/charset/CodingErrorAction;");
    let field = crate::vm::FieldRef {
        class_desc,
        name: vm.intern("REPLACE"),
        ty: class_desc,
    };
    let action = vm.static_field_get(field).unwrap();
    inv_virt(
        &mut vm,
        decoder,
        "onMalformedInput",
        "(Ljava/nio/charset/CodingErrorAction;)Ljava/nio/charset/CharsetDecoder;",
        &[action],
    )
    .unwrap();
    let decoded = decode(&mut vm).unwrap();
    let value = inv_virt(&mut vm, decoded, "toString", "()Ljava/lang/String;", &[]).unwrap();
    assert_eq!(jstr(&mut vm, value).unwrap(), "�B");
    assert!(matches!(
        payload(&vm, buf),
        Some(Native::ByteBuffer { pos: 3, .. })
    ));
}
