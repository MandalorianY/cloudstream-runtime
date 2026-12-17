//! java.text.DateFormat host shims.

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
    } + zone_offset_ms(&zone);
    let out = super::super::civil::format_pattern(&pattern, millis, |year, width| {
        if width == 2 {
            format!("{:02}", year.rem_euclid(100))
        } else {
            format!("{year:0width$}")
        }
    });
    Ok(new_str(vm, &out))
}

/// Parse "UTC", "GMT", "GMT+HH:MM" style zone ids into an offset in millis.
fn zone_offset_ms(zone: &str) -> i64 {
    let z = zone.trim();
    if z == "UTC" || z == "GMT" || z == "Z" || z.is_empty() {
        return 0;
    }
    let rest = z.strip_prefix("GMT+").or_else(|| z.strip_prefix("UTC+"));
    let sign: i64 = if z.contains('-') { -1 } else { 1 };
    let Some(r) = rest else { return 0 };
    let parts: Vec<&str> = r.split(':').collect();
    let h: i64 = parts.first().and_then(|p| p.parse().ok()).unwrap_or(0);
    let m: i64 = parts.get(1).and_then(|p| p.parse().ok()).unwrap_or(0);
    sign * (h * 3_600_000 + m * 60_000)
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
