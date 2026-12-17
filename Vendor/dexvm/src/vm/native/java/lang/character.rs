//! java.lang.Character host shims.

use crate::vm::native::*;

fn char_code_point_at(vm: &mut Vm, args: &[JValue]) -> R {
    let text = charseq_of(vm, args[0])?;
    let i = args[1].as_int();
    let mut units = text.encode_utf16();
    let Some(high) = units.nth(i as usize) else {
        return Err(ioobe(vm, i));
    };
    if (0xd800..=0xdbff).contains(&high) {
        if let Some(low @ 0xdc00..=0xdfff) = units.next() {
            return Ok(JValue::Int(
                0x10000 + ((i32::from(high) - 0xd800) << 10) + i32::from(low) - 0xdc00,
            ));
        }
    }
    Ok(JValue::Int(i32::from(high)))
}

fn char_get_type(vm: &mut Vm, args: &[JValue]) -> R {
    use unicode_general_category::{get_general_category, GeneralCategory::*};
    let code = int_of(vm, args[0]) as u32;
    if (0xd800..=0xdfff).contains(&code) {
        return Ok(JValue::Int(19));
    }
    let Some(value) = char::from_u32(code) else {
        return Ok(JValue::Int(0));
    };
    // Java's public category numbers differ from the Unicode crate's enum order.
    let category = match get_general_category(value) {
        UppercaseLetter => 1,
        LowercaseLetter => 2,
        TitlecaseLetter => 3,
        ModifierLetter => 4,
        OtherLetter => 5,
        NonspacingMark => 6,
        EnclosingMark => 7,
        SpacingMark => 8,
        DecimalNumber => 9,
        LetterNumber => 10,
        OtherNumber => 11,
        SpaceSeparator => 12,
        LineSeparator => 13,
        ParagraphSeparator => 14,
        Control => 15,
        Format => 16,
        PrivateUse => 18,
        Surrogate => 19,
        DashPunctuation => 20,
        OpenPunctuation => 21,
        ClosePunctuation => 22,
        ConnectorPunctuation => 23,
        OtherPunctuation => 24,
        MathSymbol => 25,
        CurrencySymbol => 26,
        ModifierSymbol => 27,
        OtherSymbol => 28,
        InitialPunctuation => 29,
        FinalPunctuation => 30,
        _ => 0,
    };
    Ok(JValue::Int(category))
}

fn char_to_chars(vm: &mut Vm, args: &[JValue]) -> R {
    let code_point = args[0].as_int() as u32;
    let units = if let Ok(unit) = u16::try_from(code_point) {
        vec![unit]
    } else if let Some(value) = char::from_u32(code_point) {
        value.encode_utf16(&mut [0; 2]).to_vec()
    } else {
        return Err(iae(vm, "invalid Unicode code point"));
    };
    alloc_arr(vm, "C", units.len(), || ArrayData::Char(units))
}

pub(crate) fn char_to_upper(vm: &mut Vm, args: &[JValue]) -> R {
    let c = int_of(vm, args[0]) as u32;
    Ok(JValue::Int(i32::from(
        char::from_u32(c)
            .and_then(|c| c.to_uppercase().next())
            .map(|c| c as u32)
            .unwrap_or(c) as u16,
    )))
}

pub(crate) fn char_to_lower(vm: &mut Vm, args: &[JValue]) -> R {
    let c = int_of(vm, args[0]) as u32;
    Ok(JValue::Int(i32::from(
        char::from_u32(c)
            .and_then(|c| c.to_lowercase().next())
            .map(|c| c as u32)
            .unwrap_or(c) as u16,
    )))
}

pub(crate) fn char_get_numeric_value(vm: &mut Vm, args: &[JValue]) -> R {
    let c = int_of(vm, args[0]) as u32;
    let v = char::from_u32(c)
        .map(|c| c.to_digit(10).map(|d| d as i32).unwrap_or(-1))
        .unwrap_or(-1);
    Ok(JValue::Int(v))
}

fn for_digit(vm: &mut Vm, args: &[JValue]) -> R {
    let digit = int_of(vm, args[0]);
    let radix = int_of(vm, args[1]);
    let value = if (2..=36).contains(&radix) && (0..radix).contains(&digit) {
        if digit < 10 {
            '0' as i32 + digit
        } else {
            'a' as i32 + digit - 10
        }
    } else {
        0
    };
    Ok(JValue::Int(value))
}

pub(crate) fn char_digit(vm: &mut Vm, args: &[JValue]) -> R {
    let c = int_of(vm, args[0]) as u32;
    let radix = int_of(vm, args[1]);
    if !(2..=36).contains(&radix) {
        return Ok(JValue::Int(-1));
    }
    let v = char::from_u32(c)
        .and_then(|c| c.to_digit(radix as u32))
        .map(|d| d as i32)
        .unwrap_or(-1);
    Ok(JValue::Int(v))
}

fn java_identifier_start(category: unicode_general_category::GeneralCategory) -> bool {
    use unicode_general_category::GeneralCategory::*;
    matches!(
        category,
        UppercaseLetter
            | LowercaseLetter
            | TitlecaseLetter
            | ModifierLetter
            | OtherLetter
            | LetterNumber
            | CurrencySymbol
            | ConnectorPunctuation
    )
}

fn char_java_identifier_start(vm: &mut Vm, args: &[JValue]) -> R {
    let code = int_of(vm, args[0]) as u32;
    let valid = char::from_u32(code)
        .is_some_and(|c| java_identifier_start(unicode_general_category::get_general_category(c)));
    Ok(JValue::Int(i32::from(valid)))
}

fn char_java_identifier_part(vm: &mut Vm, args: &[JValue]) -> R {
    use unicode_general_category::{get_general_category, GeneralCategory::*};
    let code = int_of(vm, args[0]) as u32;
    let ignorable = matches!(code, 0..=8 | 14..=27 | 127..=159);
    let valid = char::from_u32(code).is_some_and(|c| {
        let category = get_general_category(c);
        java_identifier_start(category)
            || matches!(
                category,
                DecimalNumber | NonspacingMark | SpacingMark | Format
            )
    });
    Ok(JValue::Int(i32::from(ignorable || valid)))
}

fn unicode_identifier_start(code: u32) -> bool {
    use unicode_general_category::{get_general_category, GeneralCategory::*};
    matches!(
        code,
        0x1885 | 0x1886 | 0x2118 | 0x212e | 0x2e2f | 0x309b | 0x309c
    ) || char::from_u32(code).is_some_and(|character| {
        matches!(
            get_general_category(character),
            UppercaseLetter
                | LowercaseLetter
                | TitlecaseLetter
                | ModifierLetter
                | OtherLetter
                | LetterNumber
        )
    })
}

fn char_unicode_identifier_part(vm: &mut Vm, args: &[JValue]) -> R {
    use unicode_general_category::{get_general_category, GeneralCategory::*};
    let code = int_of(vm, args[0]) as u32;
    let valid = unicode_identifier_start(code)
        || matches!(code, 0..=8 | 14..=27 | 127..=159 | 0x00b7 | 0x0387 | 0x1369..=0x1371 | 0x19da)
        || char::from_u32(code).is_some_and(|character| {
            matches!(
                get_general_category(character),
                ConnectorPunctuation | DecimalNumber | NonspacingMark | SpacingMark | Format
            )
        });
    Ok(JValue::Int(i32::from(valid)))
}

/// Native methods for Ljava/lang/Character;
use crate::vm::unicode_scripts as scripts;

fn unicode_script_of(vm: &mut Vm, a: &[JValue]) -> R {
    let point = a[0].as_int();
    if !(0..=0x10ffff).contains(&point) {
        return Err(iae(vm, "invalid Unicode code point"));
    }
    let class = vm.ensure_class_by_desc(scripts::CLASS).map_err(nat_fatal)?;
    Ok(vm.classes[class as usize].statics[scripts::ordinal(point as u32)])
}

fn unicode_script_values(vm: &mut Vm, _: &[JValue]) -> R {
    let class = vm.ensure_class_by_desc(scripts::CLASS).map_err(nat_fatal)?;
    let values = vm.classes[class as usize].statics.clone();
    alloc_arr(vm, scripts::CLASS, values.len(), || ArrayData::Obj(values))
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    [scripts::CLASS]
        static "of" "(I)Ljava/lang/Character$UnicodeScript;" => unicode_script_of;
        static "values" "()[Ljava/lang/Character$UnicodeScript;" => unicode_script_values;
    ["Ljava/lang/Character;"]
        static "charCount" "(I)I" => |vm, args| {
            Ok(JValue::Int(if int_of(vm, args[0]) >= 0x10000 { 2 } else { 1 }))
        };
        static "isValidCodePoint" "(I)Z" => |vm, args| {
            Ok(JValue::Int(i32::from((0..=0x10ffff).contains(&int_of(vm, args[0])))))
        };
        static "highSurrogate" "(I)C" => |vm, args| {
            Ok(JValue::Int(i32::from(((int_of(vm, args[0]) >> 10) + 0xd7c0) as u16)))
        };
        static "lowSurrogate" "(I)C" => |vm, args| {
            Ok(JValue::Int((int_of(vm, args[0]) & 0x3ff) + 0xdc00))
        };
        static "isUnicodeIdentifierStart" "(I)Z" =>
            |vm, args| Ok(JValue::Int(i32::from(unicode_identifier_start(int_of(vm, args[0]) as u32))));
        static "isUnicodeIdentifierPart" "(I)Z" => char_unicode_identifier_part;
        static "codePointAt" "(Ljava/lang/CharSequence;I)I" => char_code_point_at;
        static "toChars" "(I)[C" => char_to_chars;
        static "isISOControl" ["(C)Z", "(I)Z"] =>
            |vm, args| Ok(JValue::Int(i32::from(matches!(int_of(vm, args[0]), 0..=31 | 127..=159))));
        static "isJavaIdentifierStart" ["(C)Z", "(I)Z"] => char_java_identifier_start;
        static "getType" ["(C)I", "(I)I"] => char_get_type;
        static "isJavaIdentifierPart" ["(C)Z", "(I)Z"] => char_java_identifier_part;
        static "valueOf" "(C)Ljava/lang/Character;" => typed!(|n: i32| Boxed(n as u16));
        instance "charValue" "()C" => |vm, args| Ok(JValue::Int(int_of(vm, args[0])));
        instance "equals" "(Ljava/lang/Object;)Z" => typed!(|a: i32, b: i32| a == b);
        instance "hashCode" "()I" => |vm, args| Ok(JValue::Int(int_of(vm, args[0])));
        instance "toString" "()Ljava/lang/String;" => typed!(|x: i32| u16str(&[x as u16]));
        static "toString" "(C)Ljava/lang/String;" => typed!(|x: i32| u16str(&[x as u16]));
        instance "compareTo" ["(Ljava/lang/Character;)I", "(Ljava/lang/Object;)I"] => typed!(|a: i32, b: i32| a.cmp(&b) as i32);
        static "isDigit" "(C)Z" => typed!(|x: i32| char::from_u32(x as u32).is_some_and(|c| c.is_ascii_digit()));
        static "isLetter" "(C)Z" => typed!(|x: i32| char::from_u32(x as u32).is_some_and(|c| c.is_alphabetic()));
        static "isLetterOrDigit" "(C)Z" => typed!(|x: i32| char::from_u32(x as u32).is_some_and(|c| c.is_alphanumeric()));
        static "isWhitespace" "(C)Z" => typed!(|x: i32| char::from_u32(x as u32).is_some_and(|c| c.is_whitespace()));
        static "isUpperCase" "(C)Z" => typed!(|x: i32| char::from_u32(x as u32).is_some_and(|c| c.is_uppercase()));
        static "isLowerCase" "(C)Z" => typed!(|x: i32| char::from_u32(x as u32).is_some_and(|c| c.is_lowercase()));
        static "toUpperCase" "(C)C" => char_to_upper;
        static "toLowerCase" "(C)C" => char_to_lower;
        static "isHighSurrogate" "(C)Z" => typed!(|x: i32| (0xD800..=0xDBFF).contains(&(x as u16)));
        static "isLowSurrogate" "(C)Z" => typed!(|x: i32| (0xDC00..=0xDFFF).contains(&(x as u16)));
        static "getNumericValue" "(C)I" => char_get_numeric_value;
        static "forDigit" "(II)C" => for_digit;
        static "digit" "(CI)I" => char_digit;
};

#[cfg(test)]
#[test]
fn for_digit_validates_radix_and_uses_lowercase() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    for (digit, radix, expected) in [
        (0, 2, 48),
        (15, 16, 102),
        (35, 36, 122),
        (2, 2, 0),
        (-1, 16, 0),
        (1, 37, 0),
    ] {
        assert_eq!(
            for_digit(&mut vm, &[JValue::Int(digit), JValue::Int(radix)]).unwrap(),
            JValue::Int(expected)
        );
    }
}

#[test]
fn script_lookup_preserves_static_identity_and_all_codepoint_boundaries() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let values = unicode_script_values(&mut vm, &[]).unwrap();
    vm.gc(&[values.as_obj()]);
    for (point, name) in [
        (0, "COMMON"),
        (65, "LATIN"),
        (0x627, "ARABIC"),
        (0x3042, "HIRAGANA"),
        (0x30ab, "KATAKANA"),
        (0x20000, "HAN"),
        (0x10ffff, "UNKNOWN"),
    ] {
        let script = unicode_script_of(&mut vm, &[JValue::Int(point)]).unwrap();
        let class_desc = vm.intern(scripts::CLASS);
        let field = crate::vm::FieldRef {
            class_desc,
            name: vm.intern(name),
            ty: class_desc,
        };
        assert_eq!(script, vm.static_field_get(field).unwrap());
        let index = inv_virt(&mut vm, script, "ordinal", "()I", &[])
            .unwrap()
            .as_int() as usize;
        assert!(
            matches!(payload(&vm,values),Some(Native::Array(ArrayData::Obj(items))) if items[index]==script)
        );
    }
    assert!(unicode_script_of(&mut vm, &[JValue::Int(-1)]).is_err());
    assert!(unicode_script_of(&mut vm, &[JValue::Int(0x110000)]).is_err());
}
