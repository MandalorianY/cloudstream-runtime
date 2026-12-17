//! java.text.SimpleDateFormat host shims.

use super::super::civil::{
    epoch_day_from_march, fixed_offset_millis, pattern_field, read_pattern_number, DAY_MS,
    NUMERIC_DATE_DEFAULTS,
};
use crate::vm::native::*;

pub(crate) fn date_format_set_time_zone(vm: &mut Vm, args: &[JValue]) -> R {
    let zone = match payload(vm, args[1]) {
        Some(Native::TimeZone(z)) => z.clone(),
        _ => "UTC".to_string(),
    };
    require_payload!(mut vm, args[0] => Native::DateFormatter { zone: dst, .. });
    *dst = zone;
    Ok(JValue::Null)
}

pub(crate) fn simple_date_format_init(vm: &mut Vm, args: &[JValue]) -> R {
    let pat = jstr(vm, args[1])?;
    require_payload!(mut vm, args[0] => Native::DateFormatter { pattern, .. });
    *pattern = pat;
    Ok(JValue::Null)
}

/// Minimal `parse(String, ParsePosition)` for `yyyy-MM-dd HH:mm`-style
/// patterns: supports `y M d H m s` (1-4 digits), quoted literals, and
/// literal punctuation. On success the ParsePosition index advances past
/// the parsed text; on failure it is left unchanged and null is returned.
pub(crate) fn simple_date_format_parse(vm: &mut Vm, args: &[JValue]) -> R {
    let text = jstr(vm, args[1])?;
    let (pattern, zone) = match payload(vm, args[0]) {
        Some(Native::DateFormatter { pattern, zone }) => (pattern.clone(), zone.clone()),
        _ => return Err(npe(vm)),
    };
    let start = match args.get(2).and_then(|v| payload(vm, *v)) {
        Some(Native::ParsePosition(i)) => (*i).max(0) as usize,
        _ => 0,
    };
    let bytes = text.as_bytes();
    let mut pos = start;
    let mut fields = NUMERIC_DATE_DEFAULTS;
    let mut ok = true;
    let mut seen_any = false;
    let mut pi = 0;
    while pi < pattern.len() {
        let c = pattern.as_bytes()[pi];
        let mut run = 1;
        while pi + run < pattern.len() && pattern.as_bytes()[pi + run] == c {
            run += 1;
        }
        if c == b'\'' {
            pi += 1;
            while pi < pattern.len() && pattern.as_bytes()[pi] != b'\'' {
                if pos < bytes.len() && bytes[pos] == pattern.as_bytes()[pi] {
                    pos += 1;
                } else {
                    ok = false;
                }
                pi += 1;
            }
            pi += 1;
            continue;
        }
        if !c.is_ascii_alphabetic() {
            if pos < bytes.len() && (bytes[pos] == c || (c == b' ' && bytes[pos] == b' ')) {
                pos += 1;
            } else {
                ok = false;
            }
            pi += run;
            continue;
        }
        if let Some(field) = pattern_field(&mut fields, c) {
            if let Some(value) = read_pattern_number(bytes, &mut pos) {
                *field = value;
                seen_any = true;
            } else {
                ok = false;
            }
        } else {
            // Legacy parser skips an extra run width for unsupported letters.
            pi += run;
        }
        if !ok {
            break;
        }
        pi += run;
    }
    if !ok || !seen_any {
        return Ok(JValue::Null);
    }
    if let Some(Native::ParsePosition(dst)) = args.get(2).and_then(|v| payload_mut(vm, *v)) {
        *dst = pos as i32;
    }
    let [y, mo, d, h, mi, s] = fields.map(i64::from);
    // Keep the formatter's legacy month folding, including out-of-range values.
    let days = epoch_day_from_march(y - i64::from(mo <= 2), (mo + 9) % 12, d);
    let mut ms = days * DAY_MS + h * 3_600_000 + mi * 60_000 + s * 1000;
    ms -= i64::from(fixed_offset_millis(&zone).unwrap_or_default());
    alloc(vm, "Ljava/util/Date;", Native::Date(ms))
}

/// Native methods for Ljava/text/SimpleDateFormat;
pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Landroid/icu/text/SimpleDateFormat;"]
        instance "<init>" "(Ljava/lang/String;Ljava/util/Locale;)V" => simple_date_format_init;
        instance "parse" "(Ljava/lang/String;)Ljava/util/Date;" => simple_date_format_parse;
        instance "format" "(Ljava/util/Date;)Ljava/lang/String;" => super::dateformat::date_format_format_date;
    ["Ljava/text/SimpleDateFormat;"]
        instance "<init>" ["(Ljava/lang/String;Ljava/util/Locale;)V", "(Ljava/lang/String;)V"] => simple_date_format_init;
        instance "parse" "(Ljava/lang/String;Ljava/text/ParsePosition;)Ljava/util/Date;" => simple_date_format_parse;
        instance "parse" "(Ljava/lang/String;)Ljava/util/Date;" => simple_date_format_parse;
        instance "toString" "()Ljava/lang/String;" => |vm, args| {
            let pattern = require_payload!(vm, args[0] => Native::DateFormatter { pattern, .. } => pattern.clone());
            Ok(new_str(vm, &pattern))
        };
};

#[test]
fn legacy_pattern_keeps_existing_out_of_range_month_mapping() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let formatter = alloc(
        &mut vm,
        "Ljava/text/SimpleDateFormat;",
        Native::DateFormatter {
            pattern: "yyyy-MM-dd".into(),
            zone: "GMT".into(),
        },
    )
    .unwrap();
    for (input, expected) in [
        ("1970-01-01", 0),
        ("2024-02-29", 1_709_164_800_000),
        ("2024-00-01", 1_701_388_800_000),
        ("2024-25-01", 1_735_689_600_000),
    ] {
        let text = new_str(&mut vm, input);
        let date = simple_date_format_parse(&mut vm, &[formatter, text]).unwrap();
        assert_eq!(
            vm.invoke_virtual(date, "getTime", "()J").unwrap(),
            JValue::Long(expected),
            "{input}"
        );
    }
}

#[test]
fn legacy_pattern_preserves_parse_position_and_literal_errors() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let formatter = alloc(
        &mut vm,
        "Ljava/text/SimpleDateFormat;",
        Native::DateFormatter {
            pattern: "yyyy/MM/dd 'at' HH:mm:ss".into(),
            zone: "GMT".into(),
        },
    )
    .unwrap();
    for (input, start, end, ms) in [
        ("x1969/12/31 at 23:59:59 tail", 1, 23, Some(-1_000)),
        ("x2024/03/04 a 09:08:07", 1, 1, None),
        ("20240/03/04 at 09:08:07", 0, 0, None),
        ("2024/03/04 at 09:08:07", 99, 99, None),
    ] {
        let text = new_str(&mut vm, input);
        let position = alloc(
            &mut vm,
            "Ljava/text/ParsePosition;",
            Native::ParsePosition(start),
        )
        .unwrap();
        let date = simple_date_format_parse(&mut vm, &[formatter, text, position]).unwrap();
        assert_eq!(
            vm.invoke_virtual(position, "getIndex", "()I").unwrap(),
            JValue::Int(end)
        );
        if let Some(ms) = ms {
            assert_eq!(
                vm.invoke_virtual(date, "getTime", "()J").unwrap(),
                JValue::Long(ms)
            );
        } else {
            assert!(date.is_null(), "{input}");
        }
    }
}
