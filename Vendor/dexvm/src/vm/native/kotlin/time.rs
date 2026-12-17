//! Kotlin time value classes and instant helpers.
use crate::vm::native::*;

// Kotlin Duration stores a signed count and a low-bit scale (0 = ns, 1 = ms).
const MAX_MS: i128 = (1_i128 << 62) - 1;
const MAX_NS: i128 = MAX_MS / 1_000_000 * 1_000_000 - 1;
const NEG_INF: i64 = i64::MIN + 3;
pub(crate) fn encode_ns(ns: i128) -> i64 {
    if (-MAX_NS..=MAX_NS).contains(&ns) {
        (ns as i64) << 1
    } else {
        (((ns / 1_000_000).clamp(-MAX_MS, MAX_MS) as i64) << 1) | 1
    }
}
fn nanos(raw: i64) -> i128 {
    i128::from(raw >> 1) * if raw & 1 == 0 { 1 } else { 1_000_000 }
}
fn whole(raw: i64, scale: i128) -> i64 {
    match raw {
        i64::MAX => i64::MAX,
        NEG_INF => i64::MIN,
        _ => (nanos(raw) / scale).clamp(i64::MIN.into(), i64::MAX.into()) as i64,
    }
}
pub(crate) fn timeout_ms(raw: i64) -> i64 {
    if raw <= 0 {
        0
    } else {
        whole(raw, 1_000_000).max(1)
    }
}
fn from_unit(vm: &mut Vm, value: i64, unit: JValue) -> R {
    const FACTORS: [i128; 7] = [
        1,
        1000,
        1_000_000,
        1_000_000_000,
        60_000_000_000,
        3_600_000_000_000,
        86_400_000_000_000,
    ];
    require_payload!(vm, unit => Native::Enum { ordinal, .. });
    let Some(factor) = FACTORS.get(*ordinal as usize) else {
        return Err(iae(vm, "invalid duration unit"));
    };
    Ok(JValue::Long(encode_ns(i128::from(value) * factor)))
}

pub(super) fn duration_get_zero(_vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(JValue::Long(0))
}
pub(super) fn duration_to_duration_int(vm: &mut Vm, args: &[JValue]) -> R {
    from_unit(vm, i64::from(int_of(vm, args[0])), args[1])
}
pub(super) fn duration_to_duration_long(vm: &mut Vm, args: &[JValue]) -> R {
    from_unit(vm, long_of(vm, args[0]), args[1])
}

pub(super) fn kotlin_instant_to_epoch_millis(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::EpochMillis(m));
    Ok(JValue::Long(*m))
}
pub(super) fn kotlin_instant_now(vm: &mut Vm, _args: &[JValue]) -> R {
    let millis = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|_| iae(vm, "clock before epoch"))?
        .as_millis() as i64;
    alloc(vm, "Lkotlin/time/Instant;", Native::EpochMillis(millis))
}
pub(super) fn kotlin_instant_minus(vm: &mut Vm, args: &[JValue]) -> R {
    let base = require_payload!(vm, args[0] => Native::EpochMillis(m) => *m);
    alloc(
        vm,
        "Lkotlin/time/Instant;",
        Native::EpochMillis(base.saturating_sub(whole(long_of(vm, args[1]), 1_000_000))),
    )
}
pub(super) fn kotlin_instant_parse_or_null(vm: &mut Vm, args: &[JValue]) -> R {
    let text = jstr(vm, args[1]).unwrap_or_default();
    let Some((date, time)) = text.split_once('T') else {
        return Ok(JValue::Null);
    };
    let mut d = date.split('-');
    let (Ok(y), Ok(m), Ok(day)) = (
        d.next().unwrap_or("").parse::<i64>(),
        d.next().unwrap_or("").parse::<i64>(),
        d.next().unwrap_or("").parse::<i64>(),
    ) else {
        return Ok(JValue::Null);
    };
    let time = time.strip_suffix('Z').unwrap_or(time);
    let (clock, frac) = time.split_once('.').unwrap_or((time, ""));
    let mut c = clock.split(':');
    let (Ok(h), Ok(min), Ok(sec)) = (
        c.next().unwrap_or("").parse::<i64>(),
        c.next().unwrap_or("").parse::<i64>(),
        c.next().unwrap_or("").parse::<i64>(),
    ) else {
        return Ok(JValue::Null);
    };
    if !(1..=12).contains(&m) || !(1..=31).contains(&day) || h > 23 || min > 59 || sec > 60 {
        return Ok(JValue::Null);
    }
    // Howard Hinnant's civil-date conversion, using Euclidean division so
    // dates before the Unix epoch are handled correctly as well.
    let adjusted_year = y - i64::from(m <= 2);
    let era = adjusted_year.div_euclid(400);
    let year_of_era = adjusted_year - era * 400;
    let shifted_month = m + if m > 2 { -3 } else { 9 };
    let day_of_year = (153 * shifted_month + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = era * 146_097 + day_of_era - 719_468;
    let fraction_millis = frac
        .bytes()
        .take(3)
        .try_fold((0_i64, 0_u8), |(value, digits), byte| {
            byte.is_ascii_digit()
                .then_some((value * 10 + i64::from(byte - b'0'), digits + 1))
        })
        .map(|(value, digits)| value * 10_i64.pow(u32::from(3 - digits)))
        .unwrap_or(0);
    let millis = (days * 86_400 + h * 3600 + min * 60 + sec) * 1000 + fraction_millis;
    alloc(vm, "Lkotlin/time/Instant;", Native::EpochMillis(millis))
}

fn duration_minus(vm: &mut Vm, args: &[JValue]) -> R {
    let (a, b) = (long_of(vm, args[0]), long_of(vm, args[1]));
    if matches!(a, i64::MAX | NEG_INF) {
        if a == b {
            return Err(iae(vm, "undefined infinite duration difference"));
        }
        return Ok(JValue::Long(a));
    }
    Ok(JValue::Long(match b {
        i64::MAX => NEG_INF,
        NEG_INF => i64::MAX,
        _ => encode_ns(nanos(a) - nanos(b)),
    }))
}
fn duration_is_finite(vm: &mut Vm, args: &[JValue]) -> R {
    // Kotlin encodes infinities as the two extreme millisecond values with the low bit set.
    const POSITIVE_INFINITY: i64 = i64::MAX;
    const NEGATIVE_INFINITY: i64 = i64::MIN + 3;
    Ok(JValue::Int(i32::from(!matches!(
        long_of(vm, args[0]),
        POSITIVE_INFINITY | NEGATIVE_INFINITY
    ))))
}
fn duration_box(vm: &mut Vm, args: &[JValue]) -> R {
    alloc(
        vm,
        "Lkotlin/time/Duration;",
        Native::Duration(long_of(vm, args[0])),
    )
}
/// Formats the millisecond raw value the way `Duration.toString()` renders
/// multi-unit durations (e.g. "1h 5m 30s", "250ms", "1.5s").
fn format_duration_millis(millis: i64) -> String {
    if millis == 0 {
        return "0s".to_string();
    }
    let neg = millis < 0;
    let mut ms = millis.unsigned_abs();
    let body = if ms < 1000 {
        format!("{ms}ms")
    } else {
        let days = ms / 86_400_000;
        ms %= 86_400_000;
        let hours = ms / 3_600_000;
        ms %= 3_600_000;
        let minutes = ms / 60_000;
        ms %= 60_000;
        let seconds = ms / 1000;
        let sub_ms = ms % 1000;
        let mut parts = Vec::new();
        if days > 0 {
            parts.push(format!("{days}d"));
        }
        if hours > 0 {
            parts.push(format!("{hours}h"));
        }
        if minutes > 0 {
            parts.push(format!("{minutes}m"));
        }
        if seconds > 0 || sub_ms > 0 || parts.is_empty() {
            if sub_ms > 0 {
                let frac = format!("{sub_ms:03}");
                let frac = frac.trim_end_matches('0');
                parts.push(if frac.is_empty() {
                    format!("{seconds}s")
                } else {
                    format!("{seconds}.{frac}s")
                });
            } else {
                parts.push(format!("{seconds}s"));
            }
        }
        parts.join(" ")
    };
    if neg {
        format!("-{body}")
    } else {
        body
    }
}
fn duration_to_string_impl(vm: &mut Vm, args: &[JValue]) -> R {
    let raw = long_of(vm, args[0]);
    if matches!(raw, i64::MAX | NEG_INF) {
        return Ok(new_str(vm, if raw < 0 { "-Infinity" } else { "Infinity" }));
    }
    let millis = whole(raw, 1_000_000);
    if millis == 0 && raw != 0 {
        let ns = nanos(raw);
        let text = if ns.abs() < 1000 {
            format!("{ns}ns")
        } else {
            format!("{}us", ns as f64 / 1000.0)
        };
        return Ok(new_str(vm, &text));
    }
    Ok(new_str(vm, &format_duration_millis(millis)))
}
fn duration_compare_to(vm: &mut Vm, args: &[JValue]) -> R {
    let a = require_payload!(vm, args[0] => Native::Duration(raw) => *raw);
    let b = match payload(vm, args[1]) {
        Some(Native::Duration(raw)) => *raw,
        _ => long_of(vm, args[1]),
    };
    Ok(JValue::Int(nanos(a).cmp(&nanos(b)) as i32))
}

fn kotlin_instant_parse(vm: &mut Vm, args: &[JValue]) -> R {
    let v = kotlin_instant_parse_or_null(vm, args)?;
    if v.is_null_ref() {
        Err(iae(vm, "invalid ISO instant"))
    } else {
        Ok(v)
    }
}
fn instant_from_seconds(vm: &mut Vm, args: &[JValue]) -> R {
    let millis = long_of(vm, args[1])
        .checked_mul(1000)
        .and_then(|v| v.checked_add(long_of(vm, args[2]).div_euclid(1000000)))
        .ok_or_else(|| iae(vm, "instant overflow"))?;
    alloc(vm, "Lkotlin/time/Instant;", Native::EpochMillis(millis))
}
fn instant_from_seconds_default(vm: &mut Vm, args: &[JValue]) -> R {
    let mut values = args[..3].to_vec();
    if int_of(vm, args[3]) & 2 != 0 {
        values[2] = JValue::Long(0);
    }
    instant_from_seconds(vm, &values)
}
fn instant_from_seconds_int(vm: &mut Vm, args: &[JValue]) -> R {
    instant_from_seconds(
        vm,
        &[
            args[0],
            args[1],
            JValue::Long(i64::from(int_of(vm, args[2]))),
        ],
    )
}
#[test]
fn epoch_seconds_floor_before_the_epoch() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let value = alloc(&mut vm, "Lkotlin/time/Instant;", Native::EpochMillis(-1)).unwrap();
    assert_eq!(
        vm.invoke_virtual_args(value, "getEpochSeconds", "()J", vec![])
            .unwrap(),
        JValue::Long(-1)
    );
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Lkotlin/time/Instant;"]
        instance "getEpochSeconds" "()J" => |vm, args| {
            let millis = kotlin_instant_to_epoch_millis(vm, args)?.as_long();
            Ok(JValue::Long(millis.div_euclid(1000)))
        };
    ["Lkotlin/time/jdk8/InstantConversionsJDK8Kt;"]
        static "toKotlinInstant" "(Ljava/time/Instant;)Lkotlin/time/Instant;" => |vm, args| {
            let millis = require_payload!(vm, args[0] => Native::EpochMillis(v) => *v);
            alloc(vm, "Lkotlin/time/Instant;", Native::EpochMillis(millis))
        };
        static "toJavaInstant" "(Lkotlin/time/Instant;)Ljava/time/Instant;" => |vm, args| {
            let millis = require_payload!(vm, args[0] => Native::EpochMillis(v) => *v);
            alloc(vm, "Ljava/time/Instant;", Native::EpochMillis(millis))
        };
    ["Lkotlin/time/Instant$Companion;"]
        instance "fromEpochSeconds" "(JJ)Lkotlin/time/Instant;" => instant_from_seconds;
        instance "fromEpochSeconds" "(JI)Lkotlin/time/Instant;" => instant_from_seconds_int;
        static "fromEpochSeconds$default" "(Lkotlin/time/Instant$Companion;JJILjava/lang/Object;)Lkotlin/time/Instant;" => instant_from_seconds_default;
    ["Lkotlin/time/Duration$Companion;"] instance "getZERO-UwyO8pc" "()J" => duration_get_zero;
    ["Lkotlin/time/DurationKt;"]
        static "toDuration" "(ILkotlin/time/DurationUnit;)J" => duration_to_duration_int;
        static "toDuration" "(JLkotlin/time/DurationUnit;)J" => duration_to_duration_long;
    ["Lkotlin/time/Instant;"]
        instance "toEpochMilliseconds" "()J" => kotlin_instant_to_epoch_millis;
        instance "minus-LRDsOJo" "(J)Lkotlin/time/Instant;" => kotlin_instant_minus;
    ["Lkotlin/time/Clock$System;"] instance "now" "()Lkotlin/time/Instant;" => kotlin_instant_now;
    ["Lkotlin/time/Instant$Companion;"]
        instance "parseOrNull" "(Ljava/lang/CharSequence;)Lkotlin/time/Instant;" => kotlin_instant_parse_or_null;
        instance "parse" "(Ljava/lang/CharSequence;)Lkotlin/time/Instant;" => kotlin_instant_parse;
    ["Lkotlin/time/Duration;"]
        static "minus-LRDsOJo" "(JJ)J" => duration_minus;
        static "compareTo-LRDsOJo" "(JJ)I" => typed!(|a: i64, b: i64| nanos(a).cmp(&nanos(b)) as i32);
        static "equals-impl0" "(JJ)Z" => typed!(|a: i64, b: i64| a == b);
        static "isPositive-impl" "(J)Z" => typed!(|raw: i64| raw > 0);
        static "isFinite-impl" "(J)Z" => duration_is_finite;
        static "box-impl" "(J)Lkotlin/time/Duration;" => duration_box;
        instance "unbox-impl" "()J" => getter!(Duration(raw) => JValue::Long(*raw));
        static "getInWholeNanoseconds-impl" "(J)J" => typed!(|raw: i64| whole(raw, 1));
        static "getInWholeMilliseconds-impl" "(J)J" => typed!(|raw: i64| whole(raw, 1_000_000));
        instance "compareTo" "(Ljava/lang/Object;)I" => duration_compare_to;
        static "toString-impl" "(J)Ljava/lang/String;" => duration_to_string_impl;
};

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn duration_precision_and_bounds() {
        for (ns, ms) in [(1, 1), (100_000_000, 100), (1_000_000_000, 1000), (-1, 0)] {
            assert_eq!(timeout_ms(encode_ns(ns)), ms);
        }
        assert_eq!(encode_ns(MAX_NS) & 1, 0);
        assert_eq!(encode_ns(MAX_NS + 1) & 1, 1);
        assert_eq!(whole(encode_ns(MAX_NS + 1), 1), (MAX_NS + 1) as i64);
        assert_eq!(timeout_ms(encode_ns(i128::MAX)), i64::MAX);
        assert_eq!(whole(encode_ns(i128::MIN), 1), i64::MIN);
    }
}
