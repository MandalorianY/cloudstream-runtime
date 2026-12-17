//! java.text.DateFormat host shims.

use super::super::civil::{fixed_offset_millis, format_pattern};
use crate::vm::native::*;

/// `DateFormat.format(Date)` for `y M d H m s`-style patterns (mirrors
/// `SimpleDateFormat.parse`'s pattern-letter subset, in reverse).
pub(crate) fn date_format_format_date(vm: &mut Vm, args: &[JValue]) -> R {
    let (pattern, zone) = match payload(vm, args[0]) {
        Some(Native::DateFormatter { pattern, zone }) => (pattern.clone(), zone.clone()),
        _ => return Err(npe(vm)),
    };
    let millis = match payload(vm, args[1]) {
        Some(Native::Date(m)) => *m,
        Some(Native::EpochMillis(m)) => *m,
        _ => return Err(npe(vm)),
    } + i64::from(fixed_offset_millis(&zone).unwrap_or_default());
    let out = format_pattern(&pattern, millis, |year, width| {
        if width == 2 {
            format!("{:02}", year.rem_euclid(100))
        } else {
            format!("{year:0width$}")
        }
    });
    Ok(new_str(vm, &out))
}

// DateFormat shares the date_format_* impls with SimpleDateFormat (see simpledateformat.rs).

/// Native methods for Ljava/text/DateFormat;
pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/text/DateFormat;"]
        instance "setTimeZone" "(Ljava/util/TimeZone;)V" => date_format_set_time_zone;
        instance "parse" "(Ljava/lang/String;)Ljava/util/Date;" => simple_date_format_parse;
    ["Ljava/text/Format;"]
        instance "format" "(Ljava/lang/Object;)Ljava/lang/String;" => |vm, args| {
            let value = jstr(vm, args[1]).unwrap_or_default();
            Ok(new_str(vm, &value))
        };
    ["Ljava/text/DateFormat;"]
        instance "format" "(Ljava/util/Date;)Ljava/lang/String;" => date_format_format_date;
        instance "setLenient" "(Z)V" => return_void;
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_zone_agrees_across_get_offset_parse_and_format() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let formatter = alloc(
            &mut vm,
            "Ljava/text/SimpleDateFormat;",
            Native::DateFormatter {
                pattern: "yyyy-MM-dd HH:mm:ss".into(),
                zone: String::new(),
            },
        )
        .unwrap();
        let epoch = alloc(&mut vm, "Ljava/util/Date;", Native::Date(0)).unwrap();
        let local_epoch = new_str(&mut vm, "1970-01-01 00:00:00");
        for (id, offset, expected_format) in [
            ("GMT-05:30", -19_800_000, "1969-12-31 18:30:00"),
            ("GMT+02:00", 7_200_000, "1970-01-01 02:00:00"),
            ("GMT+2", 7_200_000, "1970-01-01 02:00:00"),
            ("GMT+0010", 600_000, "1970-01-01 00:10:00"),
            ("GMT-00:00:30", -30_000, "1969-12-31 23:59:30"),
            ("GMT+02:bad", 0, "1970-01-01 00:00:00"),
            ("GMT+02:60", 0, "1970-01-01 00:00:00"),
            ("GMT+24:00", 0, "1970-01-01 00:00:00"),
            ("GMT++2:00", 0, "1970-01-01 00:00:00"),
            ("+02:00", 0, "1970-01-01 00:00:00"),
            ("GMT−05:30", 0, "1970-01-01 00:00:00"),
            // The Runtime also accepts signed UTC, an alias not recognized by Java.
            ("UTC+02:00", 7_200_000, "1970-01-01 02:00:00"),
            ("UTC-05:30", -19_800_000, "1969-12-31 18:30:00"),
        ] {
            let id_value = new_str(&mut vm, id);
            let zone = vm
                .invoke_static(
                    "Ljava/util/TimeZone;",
                    "getTimeZone",
                    "(Ljava/lang/String;)Ljava/util/TimeZone;",
                    vec![id_value],
                )
                .unwrap();
            let get_offset = vm
                .invoke_virtual_args(zone, "getOffset", "(J)I", vec![JValue::Long(0)])
                .unwrap();
            assert_eq!(get_offset, JValue::Int(offset), "{id}");
            vm.invoke_virtual_args(
                formatter,
                "setTimeZone",
                "(Ljava/util/TimeZone;)V",
                vec![zone],
            )
            .unwrap();
            let parsed = vm
                .invoke_virtual_args(
                    formatter,
                    "parse",
                    "(Ljava/lang/String;)Ljava/util/Date;",
                    vec![local_epoch],
                )
                .unwrap();
            let parsed_ms = vm.invoke_virtual(parsed, "getTime", "()J").unwrap();
            assert_eq!(parsed_ms, JValue::Long(-i64::from(offset)), "{id}");
            let formatted = vm
                .invoke_virtual_args(
                    formatter,
                    "format",
                    "(Ljava/util/Date;)Ljava/lang/String;",
                    vec![epoch],
                )
                .unwrap();
            assert_eq!(jstr(&mut vm, formatted).unwrap(), expected_format, "{id}");
        }
    }

    #[test]
    fn date_format_uses_two_digit_years_for_asn1_utc_time() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let date = alloc(&mut vm, "Ljava/util/Date;", Native::Date(1_781_747_045_000)).unwrap();
        for (pattern, expected) in [
            ("yyMMddHHmmss'Z'", "260618014405Z"),
            ("yyyy-MM-dd", "2026-06-18"),
        ] {
            let formatter = alloc(
                &mut vm,
                "Ljava/text/SimpleDateFormat;",
                Native::DateFormatter {
                    pattern: pattern.into(),
                    zone: "UTC".into(),
                },
            )
            .unwrap();
            let formatted = date_format_format_date(&mut vm, &[formatter, date]).unwrap();
            assert_eq!(jstr(&mut vm, formatted).unwrap(), expected);
        }
    }
}
