//! java.nio.charset.Charset host shims.

use crate::vm::native::*;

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
    let name = jstr(vm, args[0])?;
    alloc(vm, "Ljava/nio/charset/Charset;", Native::Str(name))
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
            let name = jstr(vm, args[0]).unwrap_or_default();
            alloc(vm, "Ljava/nio/charset/CharsetDecoder;", Native::Str(name))
        };
        instance "newEncoder" "()Ljava/nio/charset/CharsetEncoder;" => |vm, args| {
            let name = jstr(vm, args[0]).unwrap_or_default();
            alloc(vm, "Ljava/nio/charset/CharsetEncoder;", Native::Str(name))
        };
    ["Ljava/nio/charset/CharsetDecoder;"] instance "charset" "()Ljava/nio/charset/Charset;" => codec_charset;
    ["Ljava/nio/charset/CharsetEncoder;"] instance "charset" "()Ljava/nio/charset/Charset;" => codec_charset;
};
