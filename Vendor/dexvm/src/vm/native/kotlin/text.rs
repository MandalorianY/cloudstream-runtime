//! Kotlin stdlib host shims.
#![allow(dead_code)]

use crate::vm::native::*;

#[cfg(test)]
use super::intrinsics::throw_uninitialized as intrinsics_throw_uninitialized;
#[cfg(test)]
use super::{collections::*, ranges::*, sequences::*, support::*, time::*, tuples::*};

mod regex;
pub(crate) use regex::lazy_regex_companion;
use regex::{
    match_group_get_value, match_groups_get, match_groups_iterator, match_groups_size,
    match_result_destructured_get_match, match_result_destructured_to_list,
    match_result_get_destructured, match_result_get_group_values, match_result_get_groups,
    match_result_get_range, match_result_get_value, regex_companion_escape,
    regex_contains_match_in, regex_find, regex_find_all, regex_find_all_default,
    regex_find_default, regex_init, regex_init_option, regex_match_entire, regex_matches,
    regex_replace, regex_replace_case_insensitive, regex_replace_first, regex_replace_function,
    regex_split, regex_split_default, regex_to_string,
};

mod search;
use search::{
    CONTAINS, CONTAINS_DEFAULT, ENDS_WITH, STARTS_WITH, STARTS_WITH_DEFAULT, Substring,
    find_ignore_case, stringskt_case_insensitive_order, stringskt_contains_char_default,
    stringskt_ends_with_char_default, stringskt_ends_with_default, stringskt_equals,
    stringskt_find_any_of_default, stringskt_index_of, stringskt_index_of_any_default,
    stringskt_index_of_char_default, stringskt_index_of_string_default, stringskt_last_index_of,
    stringskt_last_index_of_char_default, stringskt_split_chars_default,
    stringskt_split_strings_default, stringskt_starts_with_char_default,
    stringskt_starts_with_offset_default, substring_after_default,
};

mod numbers;
#[cfg(feature = "kotlin")]
pub(crate) use numbers::lazy_hex_format_companion;
use numbers::{
    charskt_check_radix, charskt_digit_to_int, digit_to_char, digit_to_int_or_null,
    hex_bytes_builder_set_byte_prefix, hex_bytes_builder_set_byte_separator,
    hex_extensions_to_hex_string_default, hex_format_builder_get_bytes,
    hex_format_builder_set_uppercase, hex_format_bytes, hex_format_companion_get_default,
    hex_state_of, parse_or_null, stringskt_long_radix, stringskt_to_int_radix_or_null,
    unsigned_string, ustrings_to_string_radix, ustrings_to_uint,
};

mod characters;
use characters::{
    chars_from_array, indexed_value_get_index, indexed_value_get_value, stringskt_char_list,
    stringskt_chunked, stringskt_first, stringskt_last, stringskt_random, stringskt_slice,
    stringskt_with_index, stringskt_zip,
};

mod transforms;
use transforms::{
    charskt_titlecase, line_sequence, strings_append_array, stringskt_capitalize,
    stringskt_concat_to_string_range, stringskt_decode_to_string, stringskt_lines,
    stringskt_pad_end, stringskt_pad_start, stringskt_remove_range, stringskt_remove_range_indices,
    stringskt_remove_surrounding, stringskt_repeat, stringskt_replace_after_last_default,
    stringskt_replace_before_default, stringskt_replace_char_default, stringskt_replace_default,
    stringskt_replace_first_default, stringskt_replace_ignore_case, stringskt_replace_range,
    stringskt_trim, stringskt_trim_end, stringskt_trim_end_chars, stringskt_trim_indent,
    stringskt_trim_margin_default, stringskt_trim_start, tail_start,
};

pub(crate) const KOTLIN_TABLE: &[NativeEntry] = binding_table! {
    ["Lkotlin/text/StringsKt;"]
        static "getCASE_INSENSITIVE_ORDER" "(Lkotlin/jvm/internal/StringCompanionObject;)Ljava/util/Comparator;" => stringskt_case_insensitive_order;
        static "lineSequence" "(Ljava/lang/CharSequence;)Lkotlin/sequences/Sequence;" => line_sequence;
    ["Lkotlin/text/Regex;"]
        instance "<init>" "(Ljava/lang/String;)V" => regex_init;
        instance "<init>" "(Ljava/lang/String;Lkotlin/text/RegexOption;)V" => regex_init_option;
        instance "replace" "(Ljava/lang/CharSequence;Ljava/lang/String;)Ljava/lang/String;" => regex_replace;
        instance "replace" "(Ljava/lang/CharSequence;Lkotlin/jvm/functions/Function1;)Ljava/lang/String;" => regex_replace_function;
        instance "matches" "(Ljava/lang/CharSequence;)Z" => regex_matches;
        instance "matchEntire" "(Ljava/lang/CharSequence;)Lkotlin/text/MatchResult;" => regex_match_entire;
        instance "containsMatchIn" "(Ljava/lang/CharSequence;)Z" => regex_contains_match_in;
        static "find$default" "(Lkotlin/text/Regex;Ljava/lang/CharSequence;IILjava/lang/Object;)Lkotlin/text/MatchResult;" => regex_find_default;
        static "findAll$default" "(Lkotlin/text/Regex;Ljava/lang/CharSequence;IILjava/lang/Object;)Lkotlin/sequences/Sequence;" => regex_find_all_default;
        instance "findAll" "(Ljava/lang/CharSequence;I)Lkotlin/sequences/Sequence;" => regex_find_all;
        instance "split" "(Ljava/lang/CharSequence;I)Ljava/util/List;" => regex_split;
        static "split$default" "(Lkotlin/text/Regex;Ljava/lang/CharSequence;IILjava/lang/Object;)Ljava/util/List;" => regex_split_default;
        instance "toString" "()Ljava/lang/String;" => regex_to_string;
    ["Lkotlin/text/StringsKt;"]
        static "append" "(Ljava/lang/StringBuilder;[Ljava/lang/String;)Ljava/lang/StringBuilder;" => strings_append_array;
        static "startsWith$default" "(Ljava/lang/String;Ljava/lang/String;ZILjava/lang/Object;)Z" => STARTS_WITH_DEFAULT;
        static "startsWith$default" "(Ljava/lang/String;Ljava/lang/String;IZILjava/lang/Object;)Z" => stringskt_starts_with_offset_default;
        static "getLastIndex" "(Ljava/lang/CharSequence;)I" => typed!(|s: seq| u16len(s) as i32 - 1);
        static "isBlank" "(Ljava/lang/CharSequence;)Z" => typed!(|s: seq| s.trim().is_empty());
        static "toIntOrNull" "(Ljava/lang/String;)Ljava/lang/Integer;" => |vm, a| parse_or_null::<i32>(vm, a[0], peek_charseq);
        static "toFloatOrNull" "(Ljava/lang/String;)Ljava/lang/Float;" => |vm, a| parse_or_null::<f32>(vm, a[0], peek_str);
        static "toIntOrNull" "(Ljava/lang/String;I)Ljava/lang/Integer;" => stringskt_to_int_radix_or_null;
        static "toLongOrNull" "(Ljava/lang/String;I)Ljava/lang/Long;" => stringskt_long_radix;
    ["Lkotlin/text/CharsKt;"] static "digitToChar" "(I)C" => digit_to_char;
    ["Lkotlin/text/StringsKt;"]
        static "getIndices" "(Ljava/lang/CharSequence;)Lkotlin/ranges/IntRange;" => |vm, args| {
            let count = charseq_of(vm, args[0])?.encode_utf16().count();
            alloc(vm, "Lkotlin/ranges/IntRange;", Native::IntRange(0, count as i32 - 1))
        };
        static "toList" "(Ljava/lang/CharSequence;)Ljava/util/List;" => stringskt_char_list;
        static "toMutableList" "(Ljava/lang/CharSequence;)Ljava/util/List;" => stringskt_char_list;
        static "toLongOrNull" "(Ljava/lang/String;)Ljava/lang/Long;" => |vm, a| parse_or_null::<i64>(vm, a[0], peek_str);
        static "trim" "(Ljava/lang/String;[C)Ljava/lang/String;" => |vm, args| {
            let value = jstr(vm, args[0])?;
            let chars = chars_from_array(vm, args[1])?;
            Ok(new_str(vm, value.trim_matches(|ch| chars.contains(&ch))))
        };
        static "trimEnd" "(Ljava/lang/String;[C)Ljava/lang/String;" => stringskt_trim_end_chars;
        static "removeSurrounding" "(Ljava/lang/String;Ljava/lang/CharSequence;)Ljava/lang/String;" => stringskt_remove_surrounding;
        static "removeSurrounding" "(Ljava/lang/String;Ljava/lang/CharSequence;Ljava/lang/CharSequence;)Ljava/lang/String;" => stringskt_remove_surrounding;
        static "contains" "(Ljava/lang/CharSequence;Ljava/lang/CharSequence;Z)Z" => CONTAINS;
        static "startsWith" "(Ljava/lang/CharSequence;Ljava/lang/CharSequence;Z)Z" => STARTS_WITH;
        static "startsWith$default" "(Ljava/lang/CharSequence;Ljava/lang/CharSequence;ZILjava/lang/Object;)Z" => STARTS_WITH_DEFAULT;
        static "startsWith" "(Ljava/lang/String;Ljava/lang/String;Z)Z" => STARTS_WITH;
        static "startsWith" "(Ljava/lang/String;Ljava/lang/String;IZ)Z" => crate::vm::native::java::string_starts_with;
        static "endsWith" "(Ljava/lang/String;Ljava/lang/String;Z)Z" => ENDS_WITH;
        static "endsWith$default" "(Ljava/lang/CharSequence;Ljava/lang/CharSequence;ZILjava/lang/Object;)Z" => stringskt_ends_with_default;
        static "endsWith$default" "(Ljava/lang/String;Ljava/lang/String;ZILjava/lang/Object;)Z" => stringskt_ends_with_default;
        static "removePrefix" "(Ljava/lang/String;Ljava/lang/CharSequence;)Ljava/lang/String;" =>
            typed!(|s: str, prefix: seq| s.strip_prefix(prefix).unwrap_or(s).to_owned());
        static "removeSuffix" "(Ljava/lang/String;Ljava/lang/CharSequence;)Ljava/lang/String;" =>
            typed!(|s: str, suffix: seq| s.strip_suffix(suffix).unwrap_or(s).to_owned());
        static "substringBefore$default" "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;ILjava/lang/Object;)Ljava/lang/String;" => |vm, args| Substring::Before.string(vm, args);
        static "split$default" "(Ljava/lang/CharSequence;[Ljava/lang/String;ZIILjava/lang/Object;)Ljava/util/List;" => stringskt_split_strings_default;
        static "split$default" "(Ljava/lang/CharSequence;[CZIILjava/lang/Object;)Ljava/util/List;" => stringskt_split_chars_default;
        static "substringBeforeLast$default" "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;ILjava/lang/Object;)Ljava/lang/String;" => |vm, args| Substring::BeforeLast.string(vm, args);
        static "substringBeforeLast$default" "(Ljava/lang/String;CLjava/lang/String;ILjava/lang/Object;)Ljava/lang/String;" => |vm, args| Substring::BeforeLast.character(vm, args);
        static "substringAfterLast$default" "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;ILjava/lang/Object;)Ljava/lang/String;" => |vm, args| Substring::AfterLast.string(vm, args);
        static "substringAfterLast$default" "(Ljava/lang/String;CLjava/lang/String;ILjava/lang/Object;)Ljava/lang/String;" => |vm, args| Substring::AfterLast.character(vm, args);
        static "lastIndexOf" "(Ljava/lang/CharSequence;Ljava/lang/String;IZ)I" => stringskt_last_index_of;
        static "lastIndexOf$default" "(Ljava/lang/CharSequence;Ljava/lang/String;IZILjava/lang/Object;)I" => stringskt_last_index_of;
        static "trimMargin$default" "(Ljava/lang/String;Ljava/lang/String;ILjava/lang/Object;)Ljava/lang/String;" => stringskt_trim_margin_default;
        static "indexOfAny$default" "(Ljava/lang/CharSequence;[CIZILjava/lang/Object;)I" => stringskt_index_of_any_default;
    ["Lkotlin/collections/IndexedValue;"] instance "<init>" "(ILjava/lang/Object;)V" => super::tuples::pair_init;
    ["Lkotlin/text/StringsKt;"]
        static "trimIndent" "(Ljava/lang/String;)Ljava/lang/String;" => stringskt_trim_indent;
        static "substringBefore$default" "(Ljava/lang/String;CLjava/lang/String;ILjava/lang/Object;)Ljava/lang/String;" => |vm, args| Substring::Before.character(vm, args);
        static "equals" "(Ljava/lang/String;Ljava/lang/String;Z)Z" => stringskt_equals;
        static "indexOf$default" "(Ljava/lang/CharSequence;CIZILjava/lang/Object;)I" => stringskt_index_of_char_default;
        static "indexOf$default" "(Ljava/lang/CharSequence;Ljava/lang/String;IZILjava/lang/Object;)I" => stringskt_index_of_string_default;
    ["Lkotlin/text/CharsKt;"]
        static "isWhitespace" "(C)Z" => |_vm, args| {
            let value = char::from_u32(args[0].as_int() as u32).unwrap_or('\u{fffd}');
            Ok(JValue::Int(i32::from(value.is_whitespace())))
        };
        static "checkRadix" "(I)I" => charskt_check_radix;
        static "titlecase" "(CLjava/util/Locale;)Ljava/lang/String;" => charskt_titlecase;
    ["Lkotlin/text/MatchResult;"]
        instance "getValue" "()Ljava/lang/String;" => match_result_get_value;
        instance "getGroupValues" "()Ljava/util/List;" => match_result_get_group_values;
    ["Lkotlin/text/MatcherMatchResult;"]
        instance "getDestructured" "()Lkotlin/text/MatchResult$Destructured;" => match_result_get_destructured;
    ["Lkotlin/text/MatchResult$Destructured;"] instance "toList" "()Ljava/util/List;" => match_result_destructured_to_list;
    ["Lkotlin/text/MatchResult;"] instance "getGroups" "()Lkotlin/text/MatchGroupCollection;" => match_result_get_groups;
    ["Lkotlin/text/MatcherMatchResult$groups$1;"]
        instance "get" "(I)Lkotlin/text/MatchGroup;" => match_groups_get;
        instance "getSize" "()I" => match_groups_size;
        instance "size" "()I" => match_groups_size;
        instance "iterator" "()Ljava/util/Iterator;" => match_groups_iterator;
    ["Lkotlin/text/MatchGroup;"]
        instance "getRange" "()Lkotlin/ranges/IntRange;" => match_result_get_range;
        instance "getValue" "()Ljava/lang/String;" => match_group_get_value;
    ["Lkotlin/text/MatcherMatchResult;"]
        instance "getValue" "()Ljava/lang/String;" => match_result_get_value;
        instance "getRange" "()Lkotlin/ranges/IntRange;" => match_result_get_range;
    ["Lkotlin/text/MatchResult;"] instance "getRange" "()Lkotlin/ranges/IntRange;" => match_result_get_range;
    ["Lkotlin/text/StringsKt;"]
        static "contains$default" "(Ljava/lang/CharSequence;Ljava/lang/CharSequence;ZILjava/lang/Object;)Z" => CONTAINS_DEFAULT;
        static "contains$default" "(Ljava/lang/CharSequence;CZILjava/lang/Object;)Z" => stringskt_contains_char_default;
        static "substringAfter" "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;" => |vm, args| Substring::After.string(vm, args);
        static "substringAfter$default" "(Ljava/lang/String;CLjava/lang/String;ILjava/lang/Object;)Ljava/lang/String;" => |vm, args| Substring::After.character(vm, args);
        static "take" "(Ljava/lang/String;I)Ljava/lang/String;" =>
            typed!(|s: str, n: i32| s.chars().take(n.max(0) as usize).collect::<String>());
        static "padStart" "(Ljava/lang/String;IC)Ljava/lang/String;" => stringskt_pad_start;
        static "dropLast" "(Ljava/lang/String;I)Ljava/lang/String;" => typed!(|s: str, n: i32| s[..tail_start(s, n)].to_owned());
        static "replaceFirst$default" "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;ZILjava/lang/Object;)Ljava/lang/String;" => stringskt_replace_first_default;
        static "replace$default" "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;ZILjava/lang/Object;)Ljava/lang/String;" => stringskt_replace_default;
        static "replace$default" "(Ljava/lang/String;CCZILjava/lang/Object;)Ljava/lang/String;" => stringskt_replace_char_default;
        static "trimStart" "(Ljava/lang/String;[C)Ljava/lang/String;" => stringskt_trim_start;
        static "trimStart" "(Ljava/lang/CharSequence;)Ljava/lang/CharSequence;" => typed!(|s: seq| s.trim_start().to_owned());
    ["Lkotlin/text/Regex;"] instance "replaceFirst" "(Ljava/lang/CharSequence;Ljava/lang/String;)Ljava/lang/String;" => regex_replace_first;
    ["Lkotlin/text/StringsKt;"]
        static "encodeToByteArray" "(Ljava/lang/String;)[B" => |vm, args| {
            let s = jstr(vm, args[0])?;
            let bytes = s.into_bytes();
            byte_array(vm, bytes)
        };
        static "substringAfter$default" "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;ILjava/lang/Object;)Ljava/lang/String;" => substring_after_default;
        static "trim" "(Ljava/lang/CharSequence;)Ljava/lang/CharSequence;" => stringskt_trim;
        static "substringBeforeLast" "(Ljava/lang/String;CLjava/lang/String;)Ljava/lang/String;" => |vm, args| Substring::BeforeLast.character(vm, args);
        static "substringAfterLast" "(Ljava/lang/String;CLjava/lang/String;)Ljava/lang/String;" => |vm, args| Substring::AfterLast.character(vm, args);
        static "substringAfterLast" "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;" => |vm, args| Substring::AfterLast.string(vm, args);
        static "substringBefore" "(Ljava/lang/String;CLjava/lang/String;)Ljava/lang/String;" => |vm, args| Substring::Before.character(vm, args);
        static "substringBefore" "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;" => |vm, args| Substring::Before.string(vm, args);
        static "substringAfter" "(Ljava/lang/String;CLjava/lang/String;)Ljava/lang/String;" => |vm, args| Substring::After.character(vm, args);
        static "startsWith$default" "(Ljava/lang/CharSequence;CZILjava/lang/Object;)Z" => stringskt_starts_with_char_default;
        static "endsWith$default" "(Ljava/lang/CharSequence;CZILjava/lang/Object;)Z" => stringskt_ends_with_char_default;
        static "toDoubleOrNull" "(Ljava/lang/String;)Ljava/lang/Double;" => |vm, a| parse_or_null::<f64>(vm, a[0], peek_str);
        static "takeLast" "(Ljava/lang/String;I)Ljava/lang/String;" => typed!(|s: str, n: i32| s[tail_start(s, n)..].to_owned());
        static "repeat" "(Ljava/lang/CharSequence;I)Ljava/lang/String;" => stringskt_repeat;
        static "reversed" "(Ljava/lang/CharSequence;)Ljava/lang/CharSequence;" => typed!(|s: seq| s.chars().rev().collect::<String>());
        static "append" "(Ljava/lang/StringBuilder;[Ljava/lang/Object;)Ljava/lang/StringBuilder;" => strings_append_array;
        static "lastIndexOf$default" "(Ljava/lang/CharSequence;CIZILjava/lang/Object;)I" => stringskt_last_index_of_char_default;
        static "lines" "(Ljava/lang/CharSequence;)Ljava/util/List;" => stringskt_lines;
        static "chunked" "(Ljava/lang/CharSequence;I)Ljava/util/List;" => stringskt_chunked;
        static "first" "(Ljava/lang/CharSequence;)C" => stringskt_first;
        static "last" "(Ljava/lang/CharSequence;)C" => stringskt_last;
        static "zip" "(Ljava/lang/CharSequence;Ljava/lang/CharSequence;)Ljava/util/List;" => stringskt_zip;
        static "firstOrNull" "(Ljava/lang/CharSequence;)Ljava/lang/Character;" =>
            typed!(|s: seq| s.chars().next().map(|ch| Boxed(ch as u16)));
        static "getOrNull" "(Ljava/lang/CharSequence;I)Ljava/lang/Character;" =>
            typed!(|s: seq, i: i32| s.chars().nth(i.max(0) as usize).map(|ch| Boxed(ch as u16)));
        static "trimEnd" "(Ljava/lang/CharSequence;)Ljava/lang/CharSequence;" => stringskt_trim_end;
        static "capitalize" "(Ljava/lang/String;)Ljava/lang/String;" => stringskt_capitalize;
        static "capitalize" "(Ljava/lang/String;Ljava/util/Locale;)Ljava/lang/String;" => stringskt_capitalize;
        static "clear" "(Ljava/lang/StringBuilder;)Ljava/lang/StringBuilder;" => |vm, args| {
            require_payload!(mut vm, args[0] => Native::StringBuilder(dst));
            dst.clear();
            Ok(args[0])
        };
        static "drop" "(Ljava/lang/String;I)Ljava/lang/String;" =>
            typed!(|s: str, n: i32| s.chars().skip(n.max(0) as usize).collect::<String>());
        static "padEnd" "(Ljava/lang/String;IC)Ljava/lang/String;" => stringskt_pad_end;
        static "prependIndent" "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;" =>
            typed!(|s: str, indent: str| format!("{indent}{}", s.replace('\n', &format!("\n{indent}"))));
        static "replace" "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Z)Ljava/lang/String;" => stringskt_replace_ignore_case;
        static "replaceRange" "(Ljava/lang/CharSequence;Lkotlin/ranges/IntRange;Ljava/lang/CharSequence;)Ljava/lang/CharSequence;" => stringskt_replace_range;
        static "removeRange" "(Ljava/lang/CharSequence;Lkotlin/ranges/IntRange;)Ljava/lang/CharSequence;" => stringskt_remove_range;
        static "removeRange" "(Ljava/lang/CharSequence;II)Ljava/lang/CharSequence;" => stringskt_remove_range_indices;
        static "indexOf" "(Ljava/lang/CharSequence;Ljava/lang/String;IZ)I" => stringskt_index_of;
        static "withIndex" "(Ljava/lang/CharSequence;)Ljava/lang/Iterable;" => stringskt_with_index;
        static "slice" "(Ljava/lang/String;Lkotlin/ranges/IntRange;)Ljava/lang/String;" => stringskt_slice;
        static "findAnyOf$default" "(Ljava/lang/CharSequence;Ljava/util/Collection;IZILjava/lang/Object;)Lkotlin/Pair;" => stringskt_find_any_of_default;
        static "equals$default" "(Ljava/lang/String;Ljava/lang/String;ZILjava/lang/Object;)Z" => |vm, args| {
            let ignore = args[2].as_int() != 0 && args[3].as_int() & 2 == 0;
            stringskt_equals(vm, &[args[0], args[1], JValue::Int(i32::from(ignore))])
        };
        static "decodeToString" "([B)Ljava/lang/String;" => stringskt_decode_to_string;
        static "decodeToString$default" "([BIIZILjava/lang/Object;)Ljava/lang/String;" => stringskt_decode_to_string;
        static "replaceBefore$default" "(Ljava/lang/String;CLjava/lang/String;Ljava/lang/String;ILjava/lang/Object;)Ljava/lang/String;" => stringskt_replace_before_default;
        static "replaceAfterLast$default" "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;ILjava/lang/Object;)Ljava/lang/String;" => stringskt_replace_after_last_default;
        static "concatToString" "([C)Ljava/lang/String;" => |vm, args| {
            let chars = chars_from_array(vm, args[0])?;
            Ok(new_str(vm, &chars.iter().collect::<String>()))
        };
        static "concatToString" "([CII)Ljava/lang/String;" => stringskt_concat_to_string_range;
    ["Lkotlin/text/CharsKt;"]
        static "titlecase" "(C)Ljava/lang/String;" => charskt_titlecase;
        static "uppercase" "(CLjava/util/Locale;)Ljava/lang/String;" => |vm, args| {
            let value = char::from_u32(args[0].as_int() as u32).unwrap_or('\u{fffd}');
            Ok(new_str(vm, &value.to_uppercase().collect::<String>()))
        };
        static "digitToIntOrNull" ["(C)Ljava/lang/Integer;", "(CI)Ljava/lang/Integer;"] => digit_to_int_or_null;
        static "digitToInt" "(C)I" => charskt_digit_to_int;
    ["Lkotlin/text/HexExtensionsKt;"]
        static "toHexString$default" "([BLkotlin/text/HexFormat;ILjava/lang/Object;)Ljava/lang/String;" => hex_extensions_to_hex_string_default;
        static "toHexString" "([BLkotlin/text/HexFormat;)Ljava/lang/String;" => hex_extensions_to_hex_string_default;
        static "toHexString" "(BLkotlin/text/HexFormat;)Ljava/lang/String;" => |vm, args| {
            let byte = int_of(vm, args[0]) as u8;
            let state = hex_state_of(vm, args[1])?;
            Ok(new_str(vm, &hex_format_bytes(&[byte], &state)))
        };
    ["Lkotlin/text/HexFormat$Builder;"]
        instance "getBytes" "()Lkotlin/text/HexFormat$BytesHexFormat$Builder;" => hex_format_builder_get_bytes;
        instance "build" "()Lkotlin/text/HexFormat;" => |vm, args| {
            let state = hex_state_of(vm, args[0])?;
            alloc(vm, "Lkotlin/text/HexFormat;", Native::HexFormat(state))
        };
        instance "setUpperCase" "(Z)V" => hex_format_builder_set_uppercase;
    ["Lkotlin/text/HexFormat$BytesHexFormat$Builder;"]
        instance "setBytePrefix" "(Ljava/lang/String;)V" => hex_bytes_builder_set_byte_prefix;
        instance "setByteSeparator" "(Ljava/lang/String;)V" => hex_bytes_builder_set_byte_separator;
    ["Lkotlin/text/HexFormat$Companion;"] instance "getDefault" "()Lkotlin/text/HexFormat;" => hex_format_companion_get_default;
    ["Lkotlin/text/Regex;"]
        instance "find" "(Ljava/lang/CharSequence;I)Lkotlin/text/MatchResult;" => regex_find;
        instance "getPattern" "()Ljava/lang/String;" => regex_to_string;
        instance "<init>" "(Ljava/lang/String;Ljava/util/Set;)V" => regex_init;
    ["Lkotlin/text/Regex$Companion;"] instance "escape" "(Ljava/lang/String;)Ljava/lang/String;" => regex_companion_escape;
    ["Lkotlin/text/MatchResult$Destructured;"] instance "getMatch" "()Lkotlin/text/MatchResult;" => match_result_destructured_get_match;
    ["Lkotlin/collections/IndexedValue;"]
        instance "getIndex" "()I" => indexed_value_get_index;
        instance "getValue" "()Ljava/lang/Object;" => indexed_value_get_value;
        instance "component1" "()I" => indexed_value_get_index;
        instance "component2" "()Ljava/lang/Object;" => indexed_value_get_value;
    ["Lkotlin/text/UStringsKt;"]
        static "toString-V7xB4Y4" "(II)Ljava/lang/String;" => |vm,a| unsigned_string(vm, a[0].as_int() as u32 as u64, a[1]);
        static "toString-JSWoG40" "(JI)Ljava/lang/String;" => ustrings_to_string_radix;
    ["Lkotlin/text/StringsKt;"]
        static "replaceFirst" "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Z)Ljava/lang/String;" => stringskt_replace_first_default;
        static "substringBeforeLast" "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;" => |vm, args| Substring::BeforeLast.string(vm, args);
        static "toBooleanStrictOrNull" "(Ljava/lang/String;)Ljava/lang/Boolean;" => |vm,a| {
            match jstr(vm,a[0])?.as_str() {
                "true" => box_value::<bool>(vm, true),
                "false" => box_value::<bool>(vm, false),
                _ => Ok(JValue::Null),
            }
        };
        static "replaceBefore$default" "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;ILjava/lang/Object;)Ljava/lang/String;" => |vm,a| {
            let text = jstr(vm,a[0])?;
            let delim = jstr(vm,a[1])?;
            let Some(i) = text.find(&delim) else { return Ok(if a[4].as_int() & 4 != 0 { a[0] } else { a[3] }) };
            let replacement = jstr(vm,a[2])?;
            Ok(new_str(vm,&format!("{replacement}{}", &text[i..])))
        };
    ["Lkotlin/text/UStringsKt;"]
        static "toUInt" "(Ljava/lang/String;)I" => ustrings_to_uint;
        static "toString-LxnNnR4" "(BI)Ljava/lang/String;" => ustrings_to_string_radix;
    ["Lkotlin/text/StringsKt;"] static "random" "(Ljava/lang/CharSequence;Lkotlin/random/Random;)C" => stringskt_random;
};

#[cfg(test)]
#[path = "tests.rs"]
mod tests;

/// Legacy `StringsKt.capitalize(String, Locale)` — first char uppercased,
/// the rest lowercased; the locale is ignored.
#[test]
fn capitalize_preserves_the_rest_of_the_string() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let input = vm.alloc_string("myAPI");
    let output = vm
        .invoke_static(
            "Lkotlin/text/StringsKt;",
            "capitalize",
            "(Ljava/lang/String;)Ljava/lang/String;",
            vec![input],
        )
        .unwrap();
    assert_eq!(peek_str(&vm, output), Some("MyAPI"));
}
