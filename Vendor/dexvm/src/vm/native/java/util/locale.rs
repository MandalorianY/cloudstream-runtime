use crate::vm::native::*;

pub fn lazy_opaque_locale(vm: &mut Vm) -> JValue {
    let Ok(class) = vm.ensure_class_by_desc("Ljava/util/Locale;") else {
        return JValue::Null;
    };
    JValue::Obj(vm.arena.alloc(class, Vec::new(), Some(Native::Opaque)))
}

// Locale constants (e.g. Locale.US) used by `String.lowercase(Locale)` etc.
macro_rules! locale_const {
    ($name:ident, $tag:expr) => {
        pub fn $name(vm: &mut Vm) -> JValue {
            let Ok(class) = vm.ensure_class_by_desc("Ljava/util/Locale;") else {
                return JValue::Null;
            };
            JValue::Obj(
                vm.arena
                    .alloc(class, Vec::new(), Some(Native::Str($tag.into()))),
            )
        }
    };
}
locale_const!(lazy_locale_english, "en");
locale_const!(lazy_locale_us, "en-US");
locale_const!(lazy_locale_uk, "en-GB");
locale_const!(lazy_locale_canada, "en-CA");
locale_const!(lazy_locale_japan, "ja-JP");
locale_const!(lazy_locale_korea, "ko-KR");
locale_const!(lazy_locale_china, "zh-CN");
locale_const!(lazy_locale_france, "fr-FR");
locale_const!(lazy_locale_french, "fr");
locale_const!(lazy_locale_germany, "de-DE");
locale_const!(lazy_locale_italian, "it");
locale_const!(lazy_locale_italy, "it-IT");

// java.util.Locale host shims.

// java.util.Locale
// ---------------------------------------------------------------------------

pub(crate) fn locale_get_default(vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(lazy_locale_us(vm))
}

pub(crate) fn locale_init(vm: &mut Vm, args: &[JValue]) -> R {
    let mut tag = jstr(vm, args[1])?.to_ascii_lowercase();
    if let Some(country) = args.get(2) {
        tag.push('_');
        tag.push_str(&jstr(vm, *country)?.to_ascii_uppercase());
    }
    if let Some(variant) = args.get(3) {
        tag.push('_');
        tag.push_str(&jstr(vm, *variant)?);
    }
    require_payload!(mut vm, args[0] => n);
    match n {
        Native::Str(dst) => *dst = tag,
        _ => *n = Native::Str(tag),
    }
    Ok(JValue::Null)
}

pub(crate) fn locale_tag(vm: &mut Vm, v: JValue) -> String {
    match payload(vm, v) {
        Some(Native::Str(s)) => s.clone(),
        _ => String::new(),
    }
}

pub(crate) fn locale_to_string(vm: &mut Vm, args: &[JValue]) -> R {
    let tag = locale_tag(vm, args[0]);
    Ok(new_str(vm, &tag))
}

pub(crate) fn locale_get_language(vm: &mut Vm, args: &[JValue]) -> R {
    let lang = locale_tag(vm, args[0])
        .split(['_', '-'])
        .next()
        .unwrap_or("")
        .to_string();
    Ok(new_str(vm, &lang))
}

pub(crate) fn locale_get_country(vm: &mut Vm, args: &[JValue]) -> R {
    let tag = locale_tag(vm, args[0]);
    let mut parts = tag.split(['_', '-']);
    let _lang = parts.next();
    Ok(new_str(vm, parts.next().unwrap_or("")))
}

fn language_tag(vm: &mut Vm, args: &[JValue]) -> R {
    let tag = locale_tag(vm, args[0]);
    let mut parts = tag.split(['-', '_']);
    let mut out = match parts.next().unwrap_or_default() {
        "iw" => "he".to_string(),
        "in" => "id".to_string(),
        "ji" => "yi".to_string(),
        lang if (2..=8).contains(&lang.len()) && lang.bytes().all(|c| c.is_ascii_alphabetic()) => {
            lang.to_ascii_lowercase()
        }
        _ => "und".to_string(),
    };
    for part in parts.filter(|x| !x.is_empty()) {
        if part.len() > 8 || !part.bytes().all(|c| c.is_ascii_alphanumeric()) {
            break;
        }
        out.push('-');
        if part.len() == 2 {
            out.push_str(&part.to_ascii_uppercase());
        } else {
            out.push_str(part);
        }
    }
    Ok(new_str(vm, &out))
}

/// Native methods for Ljava/util/Locale;
pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/util/Locale;"]
        instance "<init>" "(Ljava/lang/String;)V" => locale_init;
        instance "<init>" "(Ljava/lang/String;Ljava/lang/String;)V" => locale_init;
        instance "<init>" "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)V" => locale_init;
        static "getDefault" "()Ljava/util/Locale;" => locale_get_default;
        instance "toLanguageTag" "()Ljava/lang/String;" => language_tag;
        instance "toString" "()Ljava/lang/String;" => locale_to_string;
        instance "getLanguage" "()Ljava/lang/String;" => locale_get_language;
        instance "getCountry" "()Ljava/lang/String;" => locale_get_country;
        static "forLanguageTag" "(Ljava/lang/String;)Ljava/util/Locale;" => |vm, args| {
            let tag = jstr(vm, args[0])?;
            alloc(vm, "Ljava/util/Locale;", Native::Str(tag))
        };
        instance "getDisplayLanguage" ["()Ljava/lang/String;", "(Ljava/util/Locale;)Ljava/lang/String;"] => locale_get_language;
        instance "getDisplayName" "(Ljava/util/Locale;)Ljava/lang/String;" => locale_to_string;
};

#[test]
fn language_tag_keeps_region_and_handles_root() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let locale = lazy_opaque_locale(&mut vm);
    let lang = vm.alloc_string("FR");
    let country = vm.alloc_string("ca");
    let root = lazy_opaque_locale(&mut vm);
    inv_virt(
        &mut vm,
        locale,
        "<init>",
        "(Ljava/lang/String;Ljava/lang/String;)V",
        &[lang, country],
    )
    .unwrap();
    for (value, expected) in [(locale, "fr-CA"), (root, "und")] {
        let tag = inv_virt(&mut vm, value, "toLanguageTag", "()Ljava/lang/String;", &[]).unwrap();
        assert_eq!(jstr(&mut vm, tag).unwrap(), expected);
    }
}
