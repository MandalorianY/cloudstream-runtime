//! java.util.Date host shims.

use crate::vm::native::*;

// java.util.Date
// ---------------------------------------------------------------------------

pub(crate) fn date_init(vm: &mut Vm, args: &[JValue]) -> R {
    let t = now_millis();
    require_payload!(mut vm, args[0] => Native::Date(dst));
    *dst = t;
    Ok(JValue::Null)
}

pub(crate) fn date_init_ms(vm: &mut Vm, args: &[JValue]) -> R {
    let t = long_of(vm, args[1]);
    require_payload!(mut vm, args[0] => Native::Date(dst));
    *dst = t;
    Ok(JValue::Null)
}

pub(crate) fn date_set_time(vm: &mut Vm, args: &[JValue]) -> R {
    let t = long_of(vm, args[1]);
    require_payload!(mut vm, args[0] => Native::Date(dst));
    *dst = t;
    Ok(JValue::Null)
}

pub(crate) fn date_millis(vm: &mut Vm, v: JValue) -> Result<i64, NatErr> {
    require_payload!(vm, v => Native::Date(t));
    Ok(*t)
}

pub(crate) fn date_equals(vm: &mut Vm, args: &[JValue]) -> R {
    let a = date_millis(vm, args[0])?;
    match payload(vm, args[1]) {
        Some(Native::Date(b)) => Ok(JValue::Int(i32::from(a == *b))),
        _ => Ok(JValue::Int(0)),
    }
}

fn zone_minutes(name: &str) -> Option<i32> {
    Some(match name {
        "ut" | "utc" | "gmt" => 0,
        "edt" => -240,
        "est" | "cdt" => -300,
        "cst" | "mdt" => -360,
        "mst" | "pdt" => -420,
        "pst" => -480,
        _ => {
            let value = name.strip_prefix("gmt").unwrap_or(name);
            let sign = match value.as_bytes().first()? {
                b'-' => -1,
                b'+' => 1,
                _ => return None,
            };
            let digits = &value[1..];
            if digits.len() != 4 || !digits.bytes().all(|n| n.is_ascii_digit()) {
                return None;
            }
            let hours = digits[..2].parse::<i32>().ok()?;
            let minutes = digits[2..].parse::<i32>().ok()?;
            if hours >= 24 || minutes >= 60 {
                return None;
            }
            sign * (hours * 60 + minutes)
        }
    })
}

// Common legacy Java forms: Internet dates, Date.toString and M/D/Y.
// Explicit offsets override the VM-local offset and unsupported input throws.
fn legacy_millis(vm: &Vm, text: &str) -> Option<i64> {
    if text.len() > 256 || !text.is_ascii() {
        return None;
    }
    let lower = text.to_ascii_lowercase();
    let mut parts = Vec::new();
    let mut offset = None;
    let mut clock = None;
    const MONTHS: [&str; 12] = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ];
    for field in lower.split_ascii_whitespace() {
        let field = field.trim_end_matches(',');
        if matches!(field, "sun" | "mon" | "tue" | "wed" | "thu" | "fri" | "sat")
            && parts.is_empty()
        {
            continue;
        }
        if let Some(value) = zone_minutes(field) {
            if offset.replace(value).is_some() {
                return None;
            }
        } else if field.contains(':') {
            let mut fields = field.split(':');
            let hour = fields.next()?.parse().ok()?;
            let minute = fields.next()?.parse().ok()?;
            let second = fields.next().unwrap_or("0").parse().ok()?;
            if fields.next().is_some() || clock.replace((hour, minute, second)).is_some() {
                return None;
            }
        } else {
            parts.extend(field.split(['/', '-']));
        }
    }
    let [a, b, y] = parts.as_slice() else {
        return None;
    };
    let month_no = |name: &str| MONTHS.iter().position(|&x| x == name).map(|i| i as u8 + 1);
    let (month, day) = if let Some(month) = month_no(b) {
        (month, a.parse().ok()?)
    } else if let Some(month) = month_no(a) {
        (month, b.parse().ok()?)
    } else {
        (a.parse::<u8>().ok()?, b.parse().ok()?)
    };
    let mut year = y.parse::<i32>().ok()?;
    if y.len() == 2 {
        let start = super::super::civil::components(now_millis()).0 - 80;
        year += start.div_euclid(100) * 100;
        if year < start {
            year += 100;
        }
    } else if y.len() != 4 {
        return None;
    }
    let date = ::time::Date::from_calendar_date(year, month.try_into().ok()?, day).ok()?;
    let (h, m, s) = clock.unwrap_or((0, 0, 0));
    let local = date.with_hms(h, m, s).ok()?.assume_utc().unix_timestamp() * 1000;
    let adjustment = offset.map_or_else(
        || vm.timezone_offset.as_ref().map_or(0, |f| f(local)),
        |minutes| minutes * 60_000,
    );
    Some(local - i64::from(adjustment))
}

fn date_parse(vm: &mut Vm, args: &[JValue]) -> R {
    let stamp = peek_str(vm, args[0]).and_then(|text| legacy_millis(vm, text));
    stamp
        .map(JValue::Long)
        .ok_or_else(|| iae(vm, "invalid legacy date"))
}

/// Native methods for Ljava/util/Date;
pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/util/Date;"]
        static "parse" "(Ljava/lang/String;)J" => date_parse;
        instance "<init>" "()V" => date_init;
        instance "<init>" "(J)V" => date_init_ms;
        instance "getTime" "()J" => |vm, args| {
            require_payload!(vm, args[0] => Native::Date(t));
            let t = *t;
            Ok(JValue::Long(t))
        };
        instance "setTime" "(J)V" => date_set_time;
        instance "toString" "()Ljava/lang/String;" => |vm, args| {
            let t = date_millis(vm, args[0])?;
            Ok(new_str(vm, &format!("java.util.Date({t})")))
        };
        instance "after" "(Ljava/util/Date;)Z" => |vm, args| {
            let a = date_millis(vm, args[0])?;
            let b = date_millis(vm, args[1])?;
            Ok(JValue::Int(i32::from(a > b)))
        };
        instance "before" "(Ljava/util/Date;)Z" => |vm, args| {
            let a = date_millis(vm, args[0])?;
            let b = date_millis(vm, args[1])?;
            Ok(JValue::Int(i32::from(a < b)))
        };
        instance "equals" "(Ljava/lang/Object;)Z" => date_equals;
        instance "compareTo" ["(Ljava/util/Date;)I", "(Ljava/lang/Object;)I"] => |vm, args| {
            let a = date_millis(vm, args[0])?;
            let b = date_millis(vm, args[1])?;
            Ok(JValue::Int(a.cmp(&b) as i32))
        };
};

#[test]
fn legacy_date_accepts_http_dates_and_numeric_time_zones() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let mut parse = |s: &str| {
        let value = vm.alloc_string(s);
        vm.invoke_static(
            "Ljava/util/Date;",
            "parse",
            "(Ljava/lang/String;)J",
            vec![value],
        )
    };
    for s in [
        "Thu, 01 Jan 1970 00:00:00 GMT",
        "1 Jan 1970 05:30 +0530",
        "Wed Dec 31 16:00:00 PST 1969",
        "1/1/1970 00:00:00 UTC",
    ] {
        assert_eq!(parse(s).unwrap(), JValue::Long(0));
    }
    assert!(parse("yesterday").is_err());
    assert!(parse("31 Feb 2000 01:00 UTC").is_err());
}
