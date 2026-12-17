//! Keep the civil day and nanosecond-of-day until conversion to a millisecond instant.

use super::super::civil::DAY_MS;
use super::zoned_date_time::parse_pattern_millis;
use crate::vm::native::*;

const TIME: &str = "Ljava/time/LocalTime;";
const DATE_TIME: &str = "Ljava/time/LocalDateTime;";
const SECOND: i64 = 1_000_000_000;

fn invalid(vm: &mut Vm) -> NatErr {
    guest_exception(
        vm,
        "Ljava/time/DateTimeException;",
        "local time out of range",
    )
}

fn time_of(vm: &mut Vm, args: &[JValue]) -> R {
    let component = |i| args.get(i).copied().unwrap_or(JValue::Int(0)).as_int();
    let (h, m, s, n) = (component(0), component(1), component(2), component(3));
    if !(0..24).contains(&h)
        || !(0..60).contains(&m)
        || !(0..60).contains(&s)
        || !(0..1_000_000_000).contains(&n)
    {
        return Err(invalid(vm));
    }
    let nanos = i64::from(h * 3600 + m * 60 + s) * SECOND + i64::from(n);
    alloc(vm, TIME, Native::LocalNanos(nanos))
}

fn from_day_nanos(vm: &mut Vm, args: &[JValue]) -> R {
    let nanos = long_of(vm, args[0]);
    if !(0..86_400 * SECOND).contains(&nanos) {
        return Err(invalid(vm));
    }
    alloc(vm, TIME, Native::LocalNanos(nanos))
}

fn parts(vm: &mut Vm, value: JValue) -> Result<(i64, i64), NatErr> {
    match payload(vm, value) {
        Some(Native::LocalDateAndTime { days, nanos }) => Ok((*days, *nanos)),
        Some(Native::EpochMillis(ms)) => {
            Ok((ms.div_euclid(DAY_MS), ms.rem_euclid(DAY_MS) * 1_000_000))
        }
        Some(Native::LocalNanos(nanos)) => Ok((0, *nanos)),
        _ => Err(npe(vm)),
    }
}

fn combine(vm: &mut Vm, args: &[JValue]) -> R {
    let (Some(Native::LocalDay(days)), Some(Native::LocalNanos(nanos))) =
        (payload(vm, args[0]), payload(vm, args[1]))
    else {
        return Err(npe(vm));
    };
    let value = Native::LocalDateAndTime {
        days: *days,
        nanos: *nanos,
    };
    alloc(vm, DATE_TIME, value)
}

fn split_time(vm: &mut Vm, args: &[JValue]) -> R {
    let (_, nanos) = parts(vm, args[0])?;
    alloc(vm, TIME, Native::LocalNanos(nanos))
}

pub(crate) fn ldt_parse(vm: &mut Vm, args: &[JValue]) -> R {
    let text = charseq_of(vm, args[0])?;
    let millis = parse_pattern_millis(&text, "yyyy-MM-dd'T'HH:mm:ss")
        .ok_or_else(|| NatErr::Throw(vm.err_iae(format!("unparseable date: {text}"))))?;
    alloc(vm, "Ljava/time/LocalDateTime;", Native::EpochMillis(millis))
}

pub(crate) fn ldt_parse_with_formatter(vm: &mut Vm, args: &[JValue]) -> R {
    let text = charseq_of(vm, args[0])?;
    let pattern = match payload(vm, args[1]) {
        Some(Native::DateFormatter { pattern, .. }) => pattern.clone(),
        _ => "yyyy-MM-dd'T'HH:mm:ss".to_string(),
    };
    let millis = parse_pattern_millis(&text, &pattern)
        .ok_or_else(|| NatErr::Throw(vm.err_iae(format!("unparseable date: {text}"))))?;
    alloc(vm, "Ljava/time/LocalDateTime;", Native::EpochMillis(millis))
}

pub(crate) fn ldt_at_zone(vm: &mut Vm, args: &[JValue]) -> R {
    let (days, nanos) = parts(vm, args[0])?;
    let offset = match payload(vm, args[1]) {
        Some(Native::IntBox(seconds)) => *seconds,
        Some(Native::TimeZone(name)) if matches!(name.as_str(), "UTC" | "GMT" | "Z") => 0,
        _ if args[1].is_null_ref() => return Err(npe(vm)),
        _ => return Err(iae(vm, "named zone rules unavailable")),
    };
    let millis = i128::from(days) * i128::from(DAY_MS) + i128::from(nanos / 1_000_000)
        - i128::from(offset) * 1000;
    let millis = i64::try_from(millis).map_err(|_| invalid(vm))?;
    alloc(vm, "Ljava/time/ZonedDateTime;", Native::EpochMillis(millis))
}

#[test]
fn local_time_round_trip_preserves_nanos_before_epoch() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let date = alloc(&mut vm, "Ljava/time/LocalDate;", Native::LocalDay(-1)).unwrap();
    let time = time_of(&mut vm, &[23, 59, 59, 999_999_999].map(JValue::Int)).unwrap();
    let joined = combine(&mut vm, &[date, time]).unwrap();
    let round_trip = split_time(&mut vm, &[joined]).unwrap();
    assert_eq!(parts(&mut vm, round_trip).unwrap().1, 86_400 * SECOND - 1);
    assert_eq!(
        vm.invoke_virtual_args(round_trip, "toSecondOfDay", "()I", vec![])
            .unwrap(),
        JValue::Int(86_399)
    );
    let zone = alloc(&mut vm, "Ljava/time/ZoneOffset;", Native::IntBox(3600)).unwrap();
    let instant = ldt_at_zone(&mut vm, &[joined, zone]).unwrap();
    assert!(matches!(
        payload(&vm, instant),
        Some(Native::EpochMillis(-3_600_001))
    ));
    assert!(time_of(&mut vm, &[JValue::Int(24), JValue::Int(0)]).is_err());
    assert!(from_day_nanos(&mut vm, &[JValue::Long(-1)]).is_err());
}

/// Native methods for Ljava/time/LocalDateTime;
pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    [TIME]
        static "of" ["(II)Ljava/time/LocalTime;", "(III)Ljava/time/LocalTime;", "(IIII)Ljava/time/LocalTime;"] => time_of;
        static "ofNanoOfDay" "(J)Ljava/time/LocalTime;" => from_day_nanos;
        instance "toNanoOfDay" "()J" => |vm,a| Ok(JValue::Long(parts(vm,a[0])?.1));
        instance "toSecondOfDay" "()I" => |vm,a| Ok(JValue::Int((parts(vm,a[0])?.1 / SECOND) as i32));
        instance "getHour" "()I" => |vm,a| Ok(JValue::Int((parts(vm,a[0])?.1 / SECOND / 3600) as i32));
        instance "getMinute" "()I" => |vm,a| Ok(JValue::Int((parts(vm,a[0])?.1 / SECOND / 60 % 60) as i32));
        instance "getSecond" "()I" => |vm,a| Ok(JValue::Int((parts(vm,a[0])?.1 / SECOND % 60) as i32));
        instance "getNano" "()I" => |vm,a| Ok(JValue::Int((parts(vm,a[0])?.1 % SECOND) as i32));
    [DATE_TIME]
        static "of" "(Ljava/time/LocalDate;Ljava/time/LocalTime;)Ljava/time/LocalDateTime;" => combine;
        instance "toLocalDate" "()Ljava/time/LocalDate;" => |vm, args| {
            let (days, _) = parts(vm, args[0])?;
            alloc(vm, "Ljava/time/LocalDate;", Native::LocalDay(days))
        };
        instance "toLocalTime" "()Ljava/time/LocalTime;" => split_time;
    ["Ljava/time/LocalDateTime;"]
        static "parse" "(Ljava/lang/CharSequence;)Ljava/time/LocalDateTime;" => ldt_parse;
        static "parse" "(Ljava/lang/CharSequence;Ljava/time/format/DateTimeFormatter;)Ljava/time/LocalDateTime;" => ldt_parse_with_formatter;
        instance "atZone" "(Ljava/time/ZoneId;)Ljava/time/ZonedDateTime;" => ldt_at_zone;
};
