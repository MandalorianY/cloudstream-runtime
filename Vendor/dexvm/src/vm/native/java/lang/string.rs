//! java.lang.String host shims.

use crate::vm::native::*;

mod encoding;
#[cfg(feature = "android")]
pub(crate) use encoding::decode_owned_octets;
pub(crate) use encoding::{
    decode_bytes, string_get_bytes, string_get_chars, string_init, string_init_bytes,
    string_init_bytes_range, string_init_chars, string_init_chars_range, string_init_copy,
    string_to_char_array, string_value_of_chars, string_value_of_obj,
};
#[cfg(feature = "okhttp")]
pub(crate) use encoding::{decode_octets, encode_bytes};

mod utf16;
#[cfg(test)]
use utf16::matching_region;
use utf16::{
    case_insensitive_compare, code_points_to_array, string_code_point_at, string_code_points,
    string_region_matches,
};
pub(crate) use utf16::{
    lazy_string_case_insensitive_order, string_char_at, string_compare_to_ignore_case,
    string_equals, string_hash_code, string_index_of_char, string_index_of_str,
    string_last_index_of_char, string_last_index_of_str, string_starts_with, string_substring,
};

mod formatting;
pub(crate) use formatting::{
    str_array, string_format, string_matches, string_replace_chars, string_split,
};

/// Native methods for Ljava/lang/String;
pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/lang/String$CaseInsensitiveComparator;"]
        instance "compare" "(Ljava/lang/Object;Ljava/lang/Object;)I" => case_insensitive_compare;
        instance "compare" "(Ljava/lang/String;Ljava/lang/String;)I" => case_insensitive_compare;
    ["Ljava/lang/String;"]
        instance "<init>" "()V" => string_init;
        instance "<init>" "(Ljava/lang/String;)V" => string_init_copy;
        instance "<init>" "([C)V" => string_init_chars;
        instance "<init>" ["([B)V", "([BLjava/lang/String;)V", "([BLjava/nio/charset/Charset;)V"] => string_init_bytes;
        instance "<init>" "([BIILjava/nio/charset/Charset;)V" => string_init_bytes_range;
        instance "<init>" "([CII)V" => string_init_chars_range;
        instance "length" "()I" => typed!(|s: str| u16len(s) as i32);
        instance "isEmpty" "()Z" => typed!(|s: str| s.is_empty());
        instance "charAt" "(I)C" => string_char_at;
        instance "codePointAt" "(I)I" => string_code_point_at;
        instance "codePoints" "()Ljava/util/stream/IntStream;" => string_code_points;
    ["Ljava/util/stream/IntStream;"] instance "toArray" "()[I" => code_points_to_array;
    ["Ljava/lang/String;"]
        instance "equals" "(Ljava/lang/Object;)Z" => string_equals;
        instance "equalsIgnoreCase" "(Ljava/lang/String;)Z" => typed!(|s: str, t: str| s.to_lowercase() == t.to_lowercase());
        instance "hashCode" "()I" => string_hash_code;
        instance "toString" "()Ljava/lang/String;" => return_first;
        instance "substring" ["(I)Ljava/lang/String;", "(II)Ljava/lang/String;"] => string_substring;
        instance "subSequence" "(II)Ljava/lang/CharSequence;" => string_substring;
        instance "concat" "(Ljava/lang/String;)Ljava/lang/String;" => typed!(|s: str, t: str| format!("{s}{t}"));
        instance "contains" "(Ljava/lang/CharSequence;)Z" => typed!(|s: str, t: str| s.contains(t));
        instance "regionMatches" "(ILjava/lang/String;II)Z" => string_region_matches;
        instance "startsWith" ["(Ljava/lang/String;)Z", "(Ljava/lang/String;I)Z"] => string_starts_with;
        instance "endsWith" "(Ljava/lang/String;)Z" => typed!(|s: str, t: str| s.ends_with(t));
        instance "indexOf" ["(I)I", "(II)I"] => string_index_of_char;
        instance "indexOf" ["(Ljava/lang/String;)I", "(Ljava/lang/String;I)I"] => string_index_of_str;
        instance "lastIndexOf" ["(I)I", "(II)I"] => string_last_index_of_char;
        instance "lastIndexOf" ["(Ljava/lang/String;)I", "(Ljava/lang/String;I)I"] => string_last_index_of_str;
        instance "toLowerCase" ["()Ljava/lang/String;", "(Ljava/util/Locale;)Ljava/lang/String;"] => typed!(|s: str| s.to_lowercase());
        instance "toUpperCase" ["()Ljava/lang/String;", "(Ljava/util/Locale;)Ljava/lang/String;"] => typed!(|s: str| s.to_uppercase());
        instance "trim" "()Ljava/lang/String;" => typed!(|s: str| s.trim_matches(|c: char| c <= '\u{20}').to_owned());
        instance "getBytes" ["()[B", "(Ljava/lang/String;)[B", "(Ljava/nio/charset/Charset;)[B"] => string_get_bytes;
        instance "toCharArray" "()[C" => string_to_char_array;
        instance "getChars" "(II[CI)V" => string_get_chars;
        instance "split" ["(Ljava/lang/String;)[Ljava/lang/String;", "(Ljava/lang/String;I)[Ljava/lang/String;"] => string_split;
        instance "matches" "(Ljava/lang/String;)Z" => string_matches;
        instance "replace" "(CC)Ljava/lang/String;" => string_replace_chars;
        instance "replace" "(Ljava/lang/CharSequence;Ljava/lang/CharSequence;)Ljava/lang/String;" =>
            typed!(|s: str, from: seq, to: seq| s.replace(from, to));
        instance "compareTo" ["(Ljava/lang/String;)I", "(Ljava/lang/Object;)I"] => typed!(|s: str, t: str| utf16_cmp(s, t));
        instance "compareToIgnoreCase" "(Ljava/lang/String;)I" => string_compare_to_ignore_case;
        instance "intern" "()Ljava/lang/String;" => return_first;
        static "valueOf" "(I)Ljava/lang/String;" => typed!(|x: i32| x.to_string());
        static "valueOf" "(J)Ljava/lang/String;" => typed!(|x: i64| x.to_string());
        static "valueOf" "(Z)Ljava/lang/String;" => typed!(|b: bool| b.to_string());
        static "valueOf" "(C)Ljava/lang/String;" => |vm, args| {
            let c = int_of(vm, args[0]) as u16;
            Ok(new_str(vm, &u16str(&[c])))
        };
        static "valueOf" "(F)Ljava/lang/String;" => typed!(|x: f32| fmt_f32(x));
        static "valueOf" "(D)Ljava/lang/String;" => typed!(|x: f64| fmt_f64(x));
        static "valueOf" "(Ljava/lang/Object;)Ljava/lang/String;" => string_value_of_obj;
        static "valueOf" "([C)Ljava/lang/String;" => string_value_of_chars;
        static "format" "(Ljava/lang/String;[Ljava/lang/Object;)Ljava/lang/String;" => string_format;
        static "format" "(Ljava/util/Locale;Ljava/lang/String;[Ljava/lang/Object;)Ljava/lang/String;" => string_format;
};

#[cfg(all(test, feature = "android"))]
#[test]
fn owned_text_preserves_decoding_and_reuses_utf8_storage() {
    let mut vm = Vm::shell(vec![], Box::new(std::io::sink()));
    let bytes = "cache data: café".as_bytes().to_vec();
    let address = bytes.as_ptr();
    let text = decode_owned_octets(&mut vm, bytes, "UTF-8").unwrap();
    assert_eq!(text, "cache data: café");
    assert_eq!(text.as_ptr(), address);
    for (bytes, charset) in [
        (&b"caf\xe9"[..], "ISO-8859-1"),
        (&b"a\xe2\x82Z\xff"[..], "UTF-8"),
    ] {
        assert_eq!(
            decode_owned_octets(&mut vm, bytes.to_vec(), charset).unwrap(),
            encoding::decode_octets(bytes, charset),
        );
    }
}

#[test]
fn string_regions_use_java_offsets_and_do_not_match_two_truncated_ranges() {
    assert!(matching_region("🎞abc", 2, "zabc", 1, 3));
    assert!(matching_region("😀", 0, "😁", 0, 1));
    assert!(!matching_region("😀", 1, "😁", 1, 1));
    assert!(!matching_region("a", 0, "a", 0, 2));
    assert!(!matching_region("A", 0, "a", 0, 1));
    assert!(!matching_region("", -1, "", 0, 0));
    assert!(matching_region("a", 1, "", 0, 0));
    assert!(!matching_region("a", 2, "", 0, 0));
    assert!(!matching_region("a", i32::MAX, "a", 0, i32::MAX));
}

#[test]
fn string_comparison_returns_utf16_deltas() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    for (a, b, expected) in [
        ("a", "z", -25),
        ("x😀", "x", 2),
        ("x", "x😀", -2),
        ("x", "x", 0),
    ] {
        let left = vm.alloc_string(a);
        let right = vm.alloc_string(b);
        let result = vm
            .invoke_virtual_args(left, "compareTo", "(Ljava/lang/Object;)I", vec![right])
            .unwrap();
        assert!(matches!(result, JValue::Int(value) if value == expected));
    }
}
