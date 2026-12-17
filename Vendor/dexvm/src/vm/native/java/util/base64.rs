//! java.util.Base64 / Base64.Decoder / Base64.Encoder host shims. Each
//! Decoder/Encoder instance is a `Native::Str` tag ("STD", "URL",
//! "STD_NOPAD", "URL_NOPAD") selecting which `base64` engine to use.

use crate::vm::native::*;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD};
use base64::Engine as _;

fn engine_for(tag: &str) -> &'static base64::engine::GeneralPurpose {
    match tag {
        "URL" => &URL_SAFE,
        "URL_NOPAD" => &URL_SAFE_NO_PAD,
        "STD_NOPAD" => &STANDARD_NO_PAD,
        _ => &STANDARD,
    }
}

fn get_decoder(vm: &mut Vm, _args: &[JValue]) -> R {
    alloc(vm, "Ljava/util/Base64$Decoder;", Native::Str("STD".into()))
}
fn decoder_decode(vm: &mut Vm, args: &[JValue]) -> R {
    let tag = jstr(vm, args[0])?;
    let s = jstr(vm, args[1])?;
    let source = if tag == "MIME" {
        s.bytes()
            .filter(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='))
            .collect::<Vec<_>>()
    } else {
        s.into_bytes()
    };
    let bytes = if source.contains(&b'=') {
        engine_for(&tag).decode(&source)
    } else if tag == "URL" {
        URL_SAFE_NO_PAD.decode(&source)
    } else {
        STANDARD_NO_PAD.decode(&source)
    }
    .map_err(|_| iae(vm, "Base64 decode failed"))?;
    byte_array(vm, bytes)
}

fn encoder_without_padding(vm: &mut Vm, args: &[JValue]) -> R {
    let tag = jstr(vm, args[0])?;
    let no_pad = match tag.as_str() {
        "URL" | "URL_NOPAD" => "URL_NOPAD",
        _ => "STD_NOPAD",
    };
    alloc(
        vm,
        "Ljava/util/Base64$Encoder;",
        Native::Str(no_pad.to_string()),
    )
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/util/Base64;"]
        static "getMimeDecoder" "()Ljava/util/Base64$Decoder;" => |vm, _| alloc(vm, "Ljava/util/Base64$Decoder;", Native::Str("MIME".into()));
        static "getDecoder" "()Ljava/util/Base64$Decoder;" => get_decoder;
        static "getEncoder" "()Ljava/util/Base64$Encoder;" => |vm, _| alloc(vm, "Ljava/util/Base64$Encoder;", Native::Str("STD".into()));
        static "getUrlDecoder" "()Ljava/util/Base64$Decoder;" => |vm, _| alloc(vm, "Ljava/util/Base64$Decoder;", Native::Str("URL".into()));
        static "getUrlEncoder" "()Ljava/util/Base64$Encoder;" => |vm, _| alloc(vm, "Ljava/util/Base64$Encoder;", Native::Str("URL".into()));
    ["Ljava/util/Base64$Decoder;"] instance "decode" "(Ljava/lang/String;)[B" => decoder_decode;
    ["Ljava/util/Base64$Encoder;"]
        instance "encodeToString" "([B)Ljava/lang/String;" => |vm, args| {
            let tag = jstr(vm, args[0])?;
            let bytes = bytes_of(vm, args[1]).ok_or_else(|| npe(vm))?;
            Ok(new_str(vm, &engine_for(&tag).encode(bytes)))
        };
        instance "withoutPadding" "()Ljava/util/Base64$Encoder;" => encoder_without_padding;
};

#[test]
fn mime_decoder_accepts_wrapped_input_but_checks_padding() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let mime = vm
        .invoke_static(
            "Ljava/util/Base64;",
            "getMimeDecoder",
            "()Ljava/util/Base64$Decoder;",
            vec![],
        )
        .unwrap();
    let plain = get_decoder(&mut vm, &[]).unwrap();
    let data = vm.alloc_string("SGV\r\nsbG8");
    assert!(decoder_decode(&mut vm, &[plain, data]).is_err());
    let decoded = decoder_decode(&mut vm, &[mime, data]).unwrap();
    assert_eq!(bytes_of(&vm, decoded).unwrap(), b"Hello");
    let bad = vm.alloc_string("a=bc");
    assert!(decoder_decode(&mut vm, &[mime, bad]).is_err());
}
