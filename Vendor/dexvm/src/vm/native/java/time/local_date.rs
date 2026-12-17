//! java.time.LocalDate host shims. Dates are dd/MM/yyyy, carrying days
//! since epoch.

use super::super::civil::{civil_from_days, days_from_civil, epoch_day_from_march, DAY_MS};
use crate::vm::native::*;

/// LocalDate.parse(str, dtf) -> LocalDate carrying days-since-epoch.
pub(crate) fn localdate_parse(vm: &mut Vm, args: &[JValue]) -> R {
    let text = jstr(vm, args[0])?;
    let days = parse_ddmmyyyy(&text)
        .map_err(|_| NatErr::Throw(vm.err_iae(format!("unparseable date: {text}"))))?;
    alloc(vm, "Ljava/time/LocalDate;", Native::LocalDay(days))
}

pub(crate) fn localdate_at_start_of_day(vm: &mut Vm, args: &[JValue]) -> R {
    let days = require_payload!(vm, args[0] => Native::LocalDay(d) => *d);
    let offset = match payload(vm, args[1]) {
        Some(Native::IntBox(seconds)) => i64::from(*seconds),
        Some(Native::TimeZone(name)) if matches!(name.as_str(), "UTC" | "GMT" | "Z") => 0,
        _ => return Err(iae(vm, "named zone rules unavailable")),
    };
    let millis = days
        .checked_mul(DAY_MS)
        .and_then(|v| v.checked_sub(offset * 1000))
        .ok_or_else(|| iae(vm, "instant overflow"))?;
    alloc(vm, "Ljava/time/ZonedDateTime;", Native::EpochMillis(millis))
}

pub(crate) fn localdate_of(vm: &mut Vm, args: &[JValue]) -> R {
    let y = int_of(vm, args[0]);
    let m = int_of(vm, args[1]);
    let d = int_of(vm, args[2]);
    checked_date(vm, y, m, d)
}

fn checked_date(vm: &mut Vm, y: i32, m: i32, d: i32) -> R {
    if (-999_999_999..=999_999_999).contains(&y) && (1..=12).contains(&m) && (1..=31).contains(&d) {
        let days = days_from_civil(y, m, d);
        if civil_from_days(days) == (y, m, d) {
            return alloc(vm, "Ljava/time/LocalDate;", Native::LocalDay(days));
        }
    }
    Err(guest_exception(
        vm,
        "Ljava/time/DateTimeException;",
        "invalid date",
    ))
}

fn of_epoch_day(vm: &mut Vm, args: &[JValue]) -> R {
    let days = long_of(vm, args[0]);
    if !(days_from_civil(-999_999_999, 1, 1)..=days_from_civil(999_999_999, 12, 31)).contains(&days)
    {
        return Err(guest_exception(
            vm,
            "Ljava/time/DateTimeException;",
            "epoch day out of range",
        ));
    }
    alloc(vm, "Ljava/time/LocalDate;", Native::LocalDay(days))
}

fn shift_months<const SUBTRACT: bool>(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::LocalDay(days));
    let (year, month, day) = civil_from_days(*days);
    let delta = i128::from(long_of(vm, args[1]));
    if delta == 0 {
        return Ok(args[0]);
    }
    let index =
        i128::from(year) * 12 + i128::from(month - 1) + if SUBTRACT { -delta } else { delta };
    let year = index.div_euclid(12);
    if !(-999_999_999..=999_999_999).contains(&year) {
        return Err(guest_exception(
            vm,
            "Ljava/time/DateTimeException;",
            "year out of range",
        ));
    }
    let year = year as i32;
    let month = index.rem_euclid(12) as i32 + 1;
    let start = days_from_civil(year, month, 1);
    let next = days_from_civil(year + i32::from(month == 12), month % 12 + 1, 1);
    checked_date(vm, year, month, day.min((next - start) as i32))
}

pub(crate) fn localdate_parse_iso(vm: &mut Vm, args: &[JValue]) -> R {
    let text = charseq_of(vm, args[0])?;
    let parts: Vec<&str> = text.trim().split('-').collect();
    let (Some(y), Some(m), Some(d)) = (
        parts.first().and_then(|p| p.parse::<i32>().ok()),
        parts.get(1).and_then(|p| p.parse::<i32>().ok()),
        parts.get(2).and_then(|p| p.parse::<i32>().ok()),
    ) else {
        return Err(NatErr::Throw(
            vm.err_iae(format!("unparseable date: {text}")),
        ));
    };
    checked_date(vm, y, m, d)
}

pub(crate) fn localdate_minus_days(vm: &mut Vm, args: &[JValue]) -> R {
    let days = require_payload!(vm, args[0] => Native::LocalDay(d) => *d);
    let amount = long_of(vm, args[1]);
    let new_days = days
        .checked_sub(amount)
        .ok_or_else(|| iae(vm, "date overflow"))?;
    of_epoch_day(vm, &[JValue::Long(new_days)])
}

pub(crate) fn localdate_at_start_of_day_noarg(vm: &mut Vm, args: &[JValue]) -> R {
    let days = require_payload!(vm, args[0] => Native::LocalDay(d) => *d);
    let millis = i64::from(days) * DAY_MS;
    alloc(vm, "Ljava/time/LocalDateTime;", Native::EpochMillis(millis))
}

/// days since 1970-01-01 for a dd/MM/yyyy string.
fn parse_ddmmyyyy(s: &str) -> Result<i64, ()> {
    let parts: Vec<&str> = s.trim().split('/').collect();
    if parts.len() != 3 {
        return Err(());
    }
    let (d, m, y): (u32, u32, i64) = (
        parts[0].parse().map_err(|_| ())?,
        parts[1].parse().map_err(|_| ())?,
        parts[2].parse().map_err(|_| ())?,
    );
    if !(1..=31).contains(&d) || !(1..=12).contains(&m) {
        return Err(());
    }
    let (y0, m0) = if m < 3 { (y - 1, m + 9) } else { (y, m - 3) };
    Ok(epoch_day_from_march(y0, i64::from(m0), i64::from(d)))
}

#[test]
fn day_first_parser_preserves_rollover_and_signed_years() {
    for (input, epoch_day) in [
        ("29/02/2023", 19_417),
        ("01/01/-0001", -719_893),
        ("01/01/-999999999", -365_243_219_162),
        ("31/12/+999999999", 365_241_780_471),
    ] {
        assert_eq!(parse_ddmmyyyy(input), Ok(epoch_day), "{input}");
    }
    assert_eq!(parse_ddmmyyyy("31/13/2020"), Err(()));
}

pub(crate) fn lazy_localdate_min(vm: &mut Vm) -> JValue {
    alloc(
        vm,
        "Ljava/time/LocalDate;",
        Native::LocalDay(days_from_civil(-999999999, 1, 1)),
    )
    .unwrap_or(JValue::Null)
}
pub(crate) fn lazy_localdate_max(vm: &mut Vm) -> JValue {
    alloc(
        vm,
        "Ljava/time/LocalDate;",
        Native::LocalDay(days_from_civil(999999999, 12, 31)),
    )
    .unwrap_or(JValue::Null)
}
/// Native methods for Ljava/time/LocalDate;
fn localdate_month(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::LocalDay(d));
    Ok(JValue::Int(civil_from_days(*d).1))
}
fn epoch_day(vm: &mut Vm, a: &[JValue]) -> R {
    require_payload!(vm, a[0] => Native::LocalDay(days));
    Ok(JValue::Long(*days))
}

fn shift_years<const SUBTRACT: bool>(vm: &mut Vm, a: &[JValue]) -> R {
    require_payload!(vm, a[0] => Native::LocalDay(days));
    let (year, month, day) = civil_from_days(*days);
    let offset = long_of(vm, a[1]);
    if offset == 0 {
        return Ok(a[0]);
    }
    let next = if SUBTRACT {
        i64::from(year).checked_sub(offset)
    } else {
        i64::from(year).checked_add(offset)
    };
    let Some(year) = next.filter(|y| (-999_999_999..=999_999_999).contains(y)) else {
        return Err(guest_exception(
            vm,
            "Ljava/time/DateTimeException;",
            "year out of range",
        ));
    };
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let day = if month == 2 && day == 29 && !leap {
        28
    } else {
        day
    };
    let days = days_from_civil(year as i32, month, day);
    alloc(vm, "Ljava/time/LocalDate;", Native::LocalDay(days))
}

fn iso_date(vm: &mut Vm, a: &[JValue]) -> R {
    require_payload!(vm, a[0] => Native::LocalDay(days));
    let (year, month, day) = civil_from_days(*days);
    let year = match year {
        ..=-1 => format!("-{:04}", year.unsigned_abs()),
        10000.. => format!("+{year}"),
        _ => format!("{year:04}"),
    };
    Ok(new_str(vm, &format!("{year}-{month:02}-{day:02}")))
}

#[test]
fn local_date_year_arithmetic_clamps_leap_day_and_checks_overflow() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let date = localdate_of(
        &mut vm,
        &[JValue::Int(2000), JValue::Int(2), JValue::Int(29)],
    )
    .unwrap();
    let prior = vm
        .invoke_virtual_args(
            date,
            "minusYears",
            "(J)Ljava/time/LocalDate;",
            vec![JValue::Long(100)],
        )
        .unwrap();
    let text = vm
        .invoke_virtual_args(prior, "toString", "()Ljava/lang/String;", vec![])
        .unwrap();
    assert_eq!(jstr(&mut vm, text).unwrap(), "1900-02-28");
    assert_eq!(
        epoch_day(&mut vm, &[prior]).unwrap(),
        JValue::Long(days_from_civil(1900, 2, 28))
    );
    assert!(shift_years::<true>(&mut vm, &[date, JValue::Long(i64::MIN)]).is_err());
    let future = shift_years::<false>(&mut vm, &[date, JValue::Long(4)]).unwrap();
    assert_eq!(
        epoch_day(&mut vm, &[future]).unwrap(),
        JValue::Long(days_from_civil(2004, 2, 29))
    );
}

#[test]
fn epoch_day_and_month_boundaries() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    for (year, month, day, delta, expected) in [
        (2024, 1, 31, 1, (2024, 2, 29)),
        (1900, 3, 31, -1, (1900, 2, 28)),
        (0, 1, 30, -1, (-1, 12, 30)),
        (999_999_999, 10, 31, 2, (999_999_999, 12, 31)),
    ] {
        let date =
            of_epoch_day(&mut vm, &[JValue::Long(days_from_civil(year, month, day))]).unwrap();
        let shifted = vm
            .invoke_virtual_args(
                date,
                "plusMonths",
                "(J)Ljava/time/LocalDate;",
                vec![JValue::Long(delta)],
            )
            .unwrap();
        assert_eq!(
            civil_from_days(epoch_day(&mut vm, &[shifted]).unwrap().as_long()),
            expected
        );
        assert!(shift_months::<true>(&mut vm, &[date, JValue::Long(i64::MIN)]).is_err());
    }
    assert!(of_epoch_day(&mut vm, &[JValue::Long(i64::MAX)]).is_err());
    assert!(checked_date(&mut vm, 2025, 2, 29).is_err());
}

const MONTH: &str = "Ljava/time/Month;";
const WEEKDAY: &str = "Ljava/time/DayOfWeek;";

fn constants(vm: &mut Vm, desc: &str) -> Result<Vec<JValue>, NatErr> {
    let class = vm.ensure_class_by_desc(desc).map_err(nat_fatal)?;
    vm.ensure_class_initialized(class).map_err(nat_fatal)?;
    Ok(vm.classes[class as usize].statics.clone())
}

fn calendar_constant(vm: &mut Vm, desc: &str, value: i32) -> R {
    // ISO numbers are one-based; enum ordinals are zero-based. Reuse the
    // canonical static objects so identity checks and enum switch maps work.
    let values = constants(vm, desc)?;
    if value < 1 || value as usize > values.len() {
        return Err(guest_exception(
            vm,
            "Ljava/time/DateTimeException;",
            "invalid calendar value",
        ));
    }
    Ok(values[value as usize - 1])
}

fn calendar_values(vm: &mut Vm, desc: &str) -> R {
    let items = constants(vm, desc)?;
    object_array(vm, desc, items)
}

fn calendar_number(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Enum { ordinal, .. });
    Ok(JValue::Int(*ordinal + 1))
}

fn weekday(vm: &mut Vm, args: &[JValue]) -> R {
    let days = epoch_day(vm, args)?.as_long();
    calendar_constant(vm, WEEKDAY, ((days.rem_euclid(7) + 3) % 7) as i32 + 1)
}

fn month(vm: &mut Vm, args: &[JValue]) -> R {
    let number = localdate_month(vm, args)?.as_int();
    calendar_constant(vm, MONTH, number)
}

#[test]
fn date_enums_are_canonical_and_use_iso_numbers() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    for (days, number, name) in [(-4, 7, "SUNDAY"), (0, 4, "THURSDAY"), (4, 1, "MONDAY")] {
        let date = of_epoch_day(&mut vm, &[JValue::Long(days)]).unwrap();
        let value = weekday(&mut vm, &[date]).unwrap();
        assert_eq!(value, calendar_constant(&mut vm, WEEKDAY, number).unwrap());
        let label = vm
            .invoke_virtual_args(value, "name", "()Ljava/lang/String;", vec![])
            .unwrap();
        assert_eq!(jstr(&mut vm, label).unwrap(), name);
        assert_eq!(
            calendar_number(&mut vm, &[value]).unwrap(),
            JValue::Int(number)
        );
        let m = month(&mut vm, &[date]).unwrap();
        assert_eq!(
            m,
            calendar_constant(&mut vm, MONTH, if days < 0 { 12 } else { 1 }).unwrap()
        );
    }
    assert!(calendar_constant(&mut vm, WEEKDAY, 0).is_err());
    assert!(calendar_constant(&mut vm, MONTH, 13).is_err());
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/time/LocalDate;"]
        instance "getDayOfWeek" "()Ljava/time/DayOfWeek;" => weekday;
        instance "getMonth" "()Ljava/time/Month;" => month;
    [WEEKDAY] static "of" "(I)Ljava/time/DayOfWeek;" => |vm,a| calendar_constant(vm, WEEKDAY, a[0].as_int());
    [MONTH]
        static "of" "(I)Ljava/time/Month;" => |vm,a| calendar_constant(vm, MONTH, a[0].as_int());
        instance "getValue" "()I" => calendar_number;
    [WEEKDAY] instance "getValue" "()I" => calendar_number;
    [MONTH] static "values" "()[Ljava/time/Month;" => |vm,_| calendar_values(vm, MONTH);
    [WEEKDAY] static "values" "()[Ljava/time/DayOfWeek;" => |vm,_| calendar_values(vm, WEEKDAY);
    ["Ljava/time/LocalDate;"]
        static "ofEpochDay" "(J)Ljava/time/LocalDate;" => of_epoch_day;
        instance "plusMonths" "(J)Ljava/time/LocalDate;" => shift_months::<false>;
        instance "minusMonths" "(J)Ljava/time/LocalDate;" => shift_months::<true>;
        instance "toString" "()Ljava/lang/String;" => iso_date;
        instance "toEpochDay" "()J" => epoch_day;
        instance "minusYears" "(J)Ljava/time/LocalDate;" => shift_years::<true>;
        instance "plusYears" "(J)Ljava/time/LocalDate;" => shift_years::<false>;
        instance "getMonthValue" "()I" => localdate_month;
        instance "getDayOfMonth" "()I" => getter!(LocalDay(d) => JValue::Int(civil_from_days(*d).2));
        static "parse" "(Ljava/lang/CharSequence;Ljava/time/format/DateTimeFormatter;)Ljava/time/LocalDate;" => localdate_parse;
        instance "atStartOfDay" "(Ljava/time/ZoneId;)Ljava/time/ZonedDateTime;" => localdate_at_start_of_day;
        instance "atStartOfDay" "()Ljava/time/LocalDateTime;" => localdate_at_start_of_day_noarg;
        static "now" ["()Ljava/time/LocalDate;", "(Ljava/time/ZoneId;)Ljava/time/LocalDate;"] => |vm, _| {
            let days = now_millis().div_euclid(DAY_MS);
            alloc(vm, "Ljava/time/LocalDate;", Native::LocalDay(days))
        };
        static "of" "(III)Ljava/time/LocalDate;" => localdate_of;
        static "parse" "(Ljava/lang/CharSequence;)Ljava/time/LocalDate;" => localdate_parse_iso;
        instance "minusDays" "(J)Ljava/time/LocalDate;" => localdate_minus_days;
        instance "getYear" "()I" => |vm, args| {
            let days = require_payload!(vm, args[0] => Native::LocalDay(d) => *d);
            Ok(JValue::Int(civil_from_days(i64::from(days)).0))
        };
};
