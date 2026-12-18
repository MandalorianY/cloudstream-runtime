//! Numeric parsing, radix conversion, and hexadecimal formatting.

use super::*;

/// `StringsKt.isBlank(CharSequence)`.
pub(super) fn parse_or_null<T: GuestPrimitive + std::str::FromStr>(
    vm: &mut Vm,
    value: JValue,
    read: fn(&Vm, JValue) -> Option<&str>,
) -> R {
    let Some(text) = read(vm, value) else {
        return Err(npe(vm));
    };
    match text.trim().parse::<T>() {
        Ok(number) => box_value(vm, number),
        Err(_) => Ok(JValue::Null),
    }
}

pub(super) fn stringskt_to_int_radix_or_null(vm: &mut Vm, args: &[JValue]) -> R {
    let value = jstr(vm, args[0])?;
    let radix = int_of(vm, args[1]);
    if !(2..=36).contains(&radix) {
        return Err(iae(vm, format!("radix {radix} was not in 2..36")));
    }
    match i32::from_str_radix(value.trim(), radix as u32) {
        Ok(value) => box_value::<i32>(vm, value),
        Err(_) => Ok(JValue::Null),
    }
}

pub(super) fn digit_to_char(vm: &mut Vm, args: &[JValue]) -> R {
    let digit = int_of(vm, args[0]);
    if !(0..=9).contains(&digit) {
        return Err(iae(vm, "not a decimal digit"));
    }
    Ok(JValue::Int(i32::from(b'0') + digit))
}

pub(super) fn stringskt_long_radix(vm: &mut Vm, args: &[JValue]) -> R {
    let radix = int_of(vm, args[1]);
    if !(2..=36).contains(&radix) {
        return Err(iae(vm, format!("radix {radix} was not in 2..36")));
    }
    match i64::from_str_radix(&jstr(vm, args[0])?, radix as u32) {
        Ok(value) => box_value::<i64>(vm, value),
        Err(_) => Ok(JValue::Null),
    }
}

pub(super) fn charskt_check_radix(vm: &mut Vm, args: &[JValue]) -> R {
    let radix = int_of(vm, args[0]);
    if !(2..=36).contains(&radix) {
        return Err(NatErr::Throw(vm.throwable_of(
            "Ljava/lang/IllegalArgumentException;",
            format!("radix {radix} was not in range 2..36"),
        )));
    }
    Ok(JValue::Int(radix))
}

pub(super) fn digit_to_int_or_null(vm: &mut Vm, args: &[JValue]) -> R {
    let radix = args.get(1).map_or(10, |v| v.as_int());
    if !(2..=36).contains(&radix) {
        return Err(iae(vm, "radix must be in 2..36"));
    }
    match char::from_u32(args[0].as_int() as u32).and_then(|c| c.to_digit(radix as u32)) {
        Some(n) => box_value(vm, n as i32),
        None => Ok(JValue::Null),
    }
}

pub(super) fn charskt_digit_to_int(vm: &mut Vm, args: &[JValue]) -> R {
    let value = char::from_u32(args[0].as_int() as u32).unwrap_or('\u{fffd}');
    match value.to_digit(10) {
        Some(d) => Ok(JValue::Int(d as i32)),
        None => Err(NatErr::Throw(vm.throwable_of(
            "Ljava/lang/IllegalArgumentException;",
            format!("Cannot take digit value of {value}"),
        ))),
    }
}

pub(super) fn hex_state_of(vm: &mut Vm, value: JValue) -> Result<HexFormatState, NatErr> {
    require_payload!(vm, value => Native::HexFormat(s));
    Ok(s.clone())
}

pub(crate) fn lazy_hex_format_companion(vm: &mut Vm) -> JValue {
    opaque_object(vm, "Lkotlin/text/HexFormat$Companion;").unwrap_or(JValue::Null)
}

/// `HexFormat$Companion.getDefault()`.
pub(super) fn hex_format_companion_get_default(vm: &mut Vm, _args: &[JValue]) -> R {
    alloc(
        vm,
        "Lkotlin/text/HexFormat;",
        Native::HexFormat(HexFormatState {
            uppercase: false,
            byte_prefix: String::new(),
            byte_separator: String::new(),
        }),
    )
}

/// `HexFormat$Builder.getBytes()` — hands out the byte sub-format builder
/// with a back-reference to the outer builder, so its setters mutate the
/// shared state.
pub(super) fn hex_format_builder_get_bytes(vm: &mut Vm, args: &[JValue]) -> R {
    alloc(
        vm,
        "Lkotlin/text/HexFormat$BytesHexFormat$Builder;",
        Native::HexFormatBytesBuilder(args[0]),
    )
}

pub(super) fn hex_bytes_builder_set_byte_prefix(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::HexFormatBytesBuilder(parent));
    let parent = *parent;
    let prefix = jstr(vm, args[1])?;
    require_payload!(mut vm, parent => Native::HexFormat(state));
    state.byte_prefix = prefix;
    Ok(JValue::Null)
}

pub(super) fn hex_bytes_builder_set_byte_separator(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::HexFormatBytesBuilder(parent));
    let parent = *parent;
    let separator = jstr(vm, args[1])?;
    require_payload!(mut vm, parent => Native::HexFormat(state));
    state.byte_separator = separator;
    Ok(JValue::Null)
}

pub(super) fn hex_format_builder_set_uppercase(vm: &mut Vm, args: &[JValue]) -> R {
    let upper = int_of(vm, args[1]) != 0;
    require_payload!(mut vm, args[0] => Native::HexFormat(state));
    state.uppercase = upper;
    Ok(JValue::Null)
}

fn hex_format_byte(byte: u8, state: &HexFormatState) -> String {
    let digits = format!("{byte:02X}");
    if state.uppercase {
        digits
    } else {
        digits.to_lowercase()
    }
}

/// Byte sequence → prefix + hex, joined by the byte separator.
pub(super) fn hex_format_bytes(bytes: &[u8], state: &HexFormatState) -> String {
    let mut out = String::new();
    let mut first = true;
    for byte in bytes {
        if !first {
            out.push_str(&state.byte_separator);
        }
        first = false;
        out.push_str(&state.byte_prefix);
        out.push_str(&hex_format_byte(*byte, state));
    }
    out
}

/// `HexExtensionsKt.toHexString$default(ByteArray, HexFormat, int, Object)`.
pub(super) fn hex_extensions_to_hex_string_default(vm: &mut Vm, args: &[JValue]) -> R {
    let bytes = match payload(vm, args[0]) {
        Some(Native::Array(ArrayData::Byte(bytes))) => {
            bytes.iter().map(|b| *b as u8).collect::<Vec<u8>>()
        }
        _ => return Err(npe(vm)),
    };
    let state = hex_state_of(vm, args[1])?;
    Ok(new_str(vm, &hex_format_bytes(&bytes, &state)))
}

/// `UStringsKt.toUInt(String)` — decimal parse into raw unsigned bits.
pub(super) fn ustrings_to_uint(vm: &mut Vm, args: &[JValue]) -> R {
    let value = jstr(vm, args[0])?;
    match value.trim().parse::<u32>() {
        Ok(n) => Ok(JValue::Int(n as i32)),
        Err(_) => Err(NatErr::Throw(vm.throwable_of(
            "Ljava/lang/NumberFormatException;",
            format!("{value} is not a valid unsigned integer"),
        ))),
    }
}

fn radix_fmt(mut value: u64, radix: u64) -> String {
    if radix == 16 {
        return format!("{value:x}");
    }
    if radix == 8 {
        return format!("{value:o}");
    }
    if radix == 2 {
        return format!("{value:b}");
    }
    if radix == 10 {
        return value.to_string();
    }
    const DIGITS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let mut out = Vec::new();
    loop {
        out.push(DIGITS[(value % radix) as usize]);
        value /= radix;
        if value == 0 {
            break;
        }
    }
    out.reverse();
    String::from_utf8(out).unwrap_or_default()
}

/// `UStringsKt.toString-LxnNnR4(byte, int)` — UByte.toString(radix).
pub(super) fn ustrings_to_string_radix(vm: &mut Vm, args: &[JValue]) -> R {
    let value = match args[0] {
        JValue::Long(bits) => bits as u64,
        _ => int_of(vm, args[0]) as u8 as u64,
    };
    unsigned_string(vm, value, args[1])
}

pub(super) fn unsigned_string(vm: &mut Vm, value: u64, base: JValue) -> R {
    let radix = int_of(vm, base);
    if !(2..=36).contains(&radix) {
        return Err(iae(vm, format!("radix {radix} was not in 2..36")));
    }
    Ok(new_str(vm, &radix_fmt(value, radix as u64)))
}
