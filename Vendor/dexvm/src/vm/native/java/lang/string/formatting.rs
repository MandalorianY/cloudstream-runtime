//! String formatting, pattern helpers, and result arrays.

use super::*;

pub(crate) fn string_split(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    let re_str = jstr(vm, args[1])?;
    let limit = if args.len() > 2 {
        int_of(vm, args[2])
    } else {
        0
    };
    let re = Regex::new(&re_str).map_err(|e| iae(vm, format!("PatternSyntaxException: {e}")))?;
    let parts = split_java(&re, &s, limit);
    str_array(vm, parts)
}

pub(crate) fn str_array(vm: &mut Vm, parts: Vec<String>) -> Result<JValue, NatErr> {
    let class = vm
        .ensure_class_by_desc("[Ljava/lang/String;")
        .map_err(nat_fatal)?;
    let items: Vec<JValue> = parts.iter().map(|p| vm.alloc_string(p)).collect();
    Ok(JValue::Obj(vm.arena.alloc(
        class,
        Vec::new(),
        Some(Native::Array(ArrayData::Obj(items))),
    )))
}

pub(crate) fn string_matches(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    let re_str = jstr(vm, args[1])?;
    let re = Regex::new(&re_str).map_err(|e| iae(vm, format!("PatternSyntaxException: {e}")))?;
    Ok(JValue::Int(i32::from(re.is_match(&s).unwrap_or(false))))
}

pub(crate) fn string_replace_chars(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    let a = char::from_u32(int_of(vm, args[1]) as u32).unwrap_or('\u{0}');
    let b = char::from_u32(int_of(vm, args[2]) as u32).unwrap_or('\u{0}');
    Ok(new_str(vm, &s.replace(&a.to_string(), &b.to_string())))
}

// Java Formatter renders negative integral values using the width of their
// boxed type. Promoting a byte to u32 first would turn ff into ffffffff.
fn unsigned_format_value(vm: &Vm, value: JValue) -> u64 {
    match payload(vm, value) {
        Some(Native::ByteBox(n)) => u64::from(*n as u8),
        Some(Native::ShortBox(n)) => u64::from(*n as u16),
        Some(Native::LongBox(n)) => *n as u64,
        _ => match value {
            JValue::Long(n) => n as u64,
            _ => u64::from(int_of(vm, value) as u32),
        },
    }
}

pub(crate) fn string_format(vm: &mut Vm, args: &[JValue]) -> R {
    let fmt_off = if args.len() >= 3 { 1 } else { 0 };
    let fmt = jstr(vm, args[fmt_off])?;
    let varargs = args.get(fmt_off + 1).copied();
    let items: Vec<JValue> = match varargs {
        Some(JValue::Obj(id)) => match payload(vm, JValue::Obj(id)) {
            Some(Native::Array(ArrayData::Obj(items))) => items.clone(),
            _ => Vec::new(),
        },
        _ => Vec::new(),
    };
    let mut argi = 0usize;
    let mut out = String::new();
    let chars: Vec<char> = fmt.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        let c = chars[i];
        if c != '%' {
            out.push(c);
            i += 1;
            continue;
        }
        i += 1;
        if i >= chars.len() {
            break;
        }
        match chars[i] {
            '%' => {
                out.push('%');
                i += 1;
            }
            'n' => {
                out.push('\n');
                i += 1;
            }
            _ => {
                let mut j = i;
                let mut flags = String::new();
                while j < chars.len() && matches!(chars[j], '-' | '0' | '+' | ' ' | ',' | '(') {
                    flags.push(chars[j]);
                    j += 1;
                }
                let mut width_s = String::new();
                while j < chars.len() && chars[j].is_ascii_digit() {
                    width_s.push(chars[j]);
                    j += 1;
                }
                let mut prec: Option<usize> = None;
                if j < chars.len() && chars[j] == '.' {
                    j += 1;
                    let mut ps = String::new();
                    while j < chars.len() && chars[j].is_ascii_digit() {
                        ps.push(chars[j]);
                        j += 1;
                    }
                    prec = ps.parse().ok();
                }
                if j >= chars.len() {
                    break;
                }
                let conv = chars[j];
                let width: usize = width_s.parse().unwrap_or(0);
                let left = flags.contains('-');
                let zero = flags.contains('0');
                let plus = flags.contains('+');
                let comma = flags.contains(',');
                let arg = items.get(argi).copied().unwrap_or(JValue::Null);
                argi += 1;
                let s = match conv.to_ascii_lowercase() {
                    's' => to_string_of(vm, arg)?,
                    'd' => {
                        let n = long_of(vm, arg);
                        let mut t = if comma {
                            comma_group(n.to_string())
                        } else {
                            n.to_string()
                        };
                        if plus && n >= 0 {
                            t.insert(0, '+');
                        }
                        t
                    }
                    'f' => match prec {
                        Some(p) => format!("{:.p$}", double_of(vm, arg), p = p),
                        None => format!("{:.6}", double_of(vm, arg)),
                    },
                    'x' if conv == 'X' => format!("{:X}", unsigned_format_value(vm, arg)),
                    'x' => format!("{:x}", unsigned_format_value(vm, arg)),
                    'b' => bool_of(vm, arg).to_string(),
                    'c' => char::from_u32(int_of(vm, arg) as u32)
                        .map(String::from)
                        .unwrap_or_default(),
                    'e' => format!("{:e}", double_of(vm, arg)),
                    'o' => format!("{:o}", unsigned_format_value(vm, arg)),
                    _ => "?".to_string(),
                };
                if s.len() < width {
                    let pad = width - s.len();
                    let fill = if zero && !left { '0' } else { ' ' };
                    if left {
                        out.push_str(&s);
                        out.extend(std::iter::repeat_n(fill, pad));
                    } else {
                        out.extend(std::iter::repeat_n(fill, pad));
                        out.push_str(&s);
                    }
                } else {
                    out.push_str(&s);
                }
                i = j + 1;
            }
        }
    }
    Ok(new_str(vm, &out))
}
