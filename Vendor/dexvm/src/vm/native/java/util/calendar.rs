//! java.util.Calendar bridge using deterministic UTC civil-date arithmetic.

use crate::vm::native::*;

use super::super::civil::{components, DAY_MS};
#[cfg(test)]
use super::super::civil::civil_from_days;

// Calendar accepts unnormalized fields; widen before doing year arithmetic.
fn days_from_civil(year: i32, month: i32, day: i32) -> i64 {
    let year = i64::from(year) - i64::from(month <= 2);
    let era = year.div_euclid(400);
    let within = year.rem_euclid(400);
    let shifted = i64::from(month) + if month > 2 { -3 } else { 9 };
    era * 146097 + within * 365 + within / 4 - within / 100
        + (153 * shifted + 2) / 5
        + i64::from(day)
        - 1
        - 719468
}

fn compose(
    year: i32,
    month0: i32,
    day: i32,
    hour: i32,
    minute: i32,
    second: i32,
    milli: i32,
) -> i64 {
    let year = year.saturating_add(month0.div_euclid(12));
    let days = days_from_civil(year, month0.rem_euclid(12) + 1, day);
    (i128::from(days) * i128::from(DAY_MS)
        + i128::from(hour) * 3600000
        + i128::from(minute) * 60000
        + i128::from(second) * 1000
        + i128::from(milli)) as i64
}

// Calendar.set defers validation until a read, so a sequence of field
// changes can repair an intermediate invalid date even in strict mode.
fn fields(vm: &mut Vm, value: JValue) -> Result<[i32; 7], NatErr> {
    match payload(vm, value) {
        Some(Native::Calendar {
            pending: Some(values),
            ..
        }) => Ok(**values),
        Some(Native::Calendar { millis, .. }) => {
            let (y, m, d, h, min, s, ms) = components(*millis);
            Ok([y, m - 1, d, h, min, s, ms])
        }
        _ => Err(npe(vm)),
    }
}

fn stage(vm: &mut Vm, value: JValue, values: [i32; 7]) -> R {
    require_payload!(mut vm, value => Native::Calendar { pending, .. });
    *pending = Some(Box::new(values));
    Ok(JValue::Null)
}

fn calendar_millis(vm: &mut Vm, value: JValue) -> Result<i64, NatErr> {
    require_payload!(vm, value => Native::Calendar { millis, lenient, pending, .. });
    let Some(values) = pending else {
        return Ok(*millis);
    };
    let [year, month, day, hour, minute, second, ms] = **values;
    let result = compose(year, month, day, hour, minute, second, ms);
    if !*lenient
        && (year < 1
            || components(result) != (year, month.saturating_add(1), day, hour, minute, second, ms))
    {
        return Err(iae(vm, "invalid calendar fields"));
    }
    set_calendar_millis(vm, value, result)?;
    Ok(result)
}

fn set_calendar_millis(vm: &mut Vm, value: JValue, millis: i64) -> R {
    require_payload!(mut vm, value => Native::Calendar { millis: dst, pending, .. });
    *pending = None;
    *dst = millis;
    Ok(JValue::Null)
}

fn set_lenient(vm: &mut Vm, a: &[JValue]) -> R {
    require_payload!(mut vm, a[0] => Native::Calendar { lenient, .. });
    *lenient = a[1].as_int() != 0;
    Ok(JValue::Null)
}

fn calendar_clear(vm: &mut Vm, args: &[JValue]) -> R {
    // All unset fields resolve to 1970-01-01 at midnight in this UTC calendar.
    set_calendar_millis(vm, args[0], 0)
}

fn calendar_get_instance(vm: &mut Vm, _args: &[JValue]) -> R {
    alloc(
        vm,
        "Ljava/util/Calendar;",
        Native::Calendar {
            millis: now_millis(),
            lenient: true,
            first_day: 1,
            min_days: 1,
            pending: None,
        },
    )
}

fn gregorian_calendar_init(vm: &mut Vm, args: &[JValue]) -> R {
    let JValue::Obj(id) = args[0] else {
        return Err(npe(vm));
    };
    vm.arena.objects[id as usize].native = Some(Native::Calendar {
        millis: now_millis(),
        lenient: true,
        first_day: 1,
        min_days: 1,
        pending: None,
    });
    Ok(JValue::Null)
}

// Calendar uses Sunday=1 ... Saturday=7. A partial first week belongs to
// this period only if it includes at least min_days days of the period.
fn first_week(start: i64, first_day: i32, min_days: i32) -> i64 {
    let offset = (start + 5 - i64::from(first_day)).rem_euclid(7);
    start - offset
        + if 7 - offset < i64::from(min_days) {
            7
        } else {
            0
        }
}

fn week_field<const FIRST: bool>(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::Calendar { first_day, min_days, .. });
    let slot = if FIRST { first_day } else { min_days };
    if let Some(value) = args.get(1) {
        *slot = value.as_int();
        Ok(JValue::Null)
    } else {
        Ok(JValue::Int(*slot))
    }
}

fn calendar_get(vm: &mut Vm, args: &[JValue]) -> R {
    let millis = calendar_millis(vm, args[0])?;
    let field = int_of(vm, args[1]);
    let (year, month, day, hour, minute, second, milli) = components(millis);
    let days = millis.div_euclid(DAY_MS);
    let value = match field {
        1 => year,
        2 => month - 1,
        3 | 4 => {
            require_payload!(vm, args[0] => Native::Calendar { first_day, min_days, .. });
            let start = |y, m| first_week(days_from_civil(y, m, 1), *first_day, *min_days);
            let base = if field == 4 {
                start(year, month)
            } else if days < start(year, 1) {
                start(year - 1, 1)
            } else if days >= start(year + 1, 1) {
                start(year + 1, 1)
            } else {
                start(year, 1)
            };
            (days - base).div_euclid(7) as i32 + 1
        }
        5 => day,
        6 => (days - days_from_civil(year, 1, 1) + 1) as i32,
        7 => (days + 4).rem_euclid(7) as i32 + 1,
        9 => i32::from(hour >= 12),
        10 => hour % 12,
        11 => hour,
        12 => minute,
        13 => second,
        14 => milli,
        15 | 16 => 0,
        _ => 0,
    };
    Ok(JValue::Int(value))
}

fn calendar_set(vm: &mut Vm, args: &[JValue]) -> R {
    let mut values = fields(vm, args[0])?;
    let v = int_of(vm, args[2]);
    match int_of(vm, args[1]) {
        1 => values[0] = v,
        2 => values[1] = v,
        5 => values[2] = v,
        9 => values[3] = (values[3] % 12).saturating_add(v.saturating_mul(12)),
        10 => values[3] = (values[3] / 12 * 12).saturating_add(v),
        11..=14 => values[(int_of(vm, args[1]) - 8) as usize] = v,
        _ => return Ok(JValue::Null),
    }
    stage(vm, args[0], values)
}

fn calendar_set_fields(vm: &mut Vm, args: &[JValue]) -> R {
    let mut values = fields(vm, args[0])?;
    for (field, arg) in values.iter_mut().zip(&args[1..]) {
        *field = int_of(vm, *arg);
    }
    stage(vm, args[0], values)
}

fn calendar_add(vm: &mut Vm, args: &[JValue]) -> R {
    let millis = calendar_millis(vm, args[0])?;
    let field = int_of(vm, args[1]);
    let amount = int_of(vm, args[2]);
    let (year, month, day, hour, minute, second, milli) = components(millis);
    let updated = match field {
        1 => compose(
            year.saturating_add(amount),
            month - 1,
            day,
            hour,
            minute,
            second,
            milli,
        ),
        2 => compose(
            year,
            (month - 1).saturating_add(amount),
            day,
            hour,
            minute,
            second,
            milli,
        ),
        3 | 4 => millis + i64::from(amount) * 7 * DAY_MS,
        5..=7 => millis + i64::from(amount) * DAY_MS,
        10 | 11 => millis + i64::from(amount) * 3_600_000,
        12 => millis + i64::from(amount) * 60_000,
        13 => millis + i64::from(amount) * 1_000,
        14 => millis + i64::from(amount),
        _ => millis,
    };
    set_calendar_millis(vm, args[0], updated)
}

fn calendar_get_display_name(vm: &mut Vm, args: &[JValue]) -> R {
    let field = int_of(vm, args[1]);
    let field_value = calendar_get(vm, &[args[0], args[1]])?;
    let value = int_of(vm, field_value);
    let name = match field {
        2 => [
            "January",
            "February",
            "March",
            "April",
            "May",
            "June",
            "July",
            "August",
            "September",
            "October",
            "November",
            "December",
        ]
        .get(value as usize)
        .copied(),
        7 => [
            "",
            "Sunday",
            "Monday",
            "Tuesday",
            "Wednesday",
            "Thursday",
            "Friday",
            "Saturday",
        ]
        .get(value as usize)
        .copied(),
        _ => None,
    };
    Ok(name.map_or(JValue::Null, |name| new_str(vm, name)))
}

#[test]
fn legacy_date_year_is_relative_to_1900() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    for (millis, expected) in [(0, 70), (-1, 69), (946684800000, 100)] {
        let date = alloc(&mut vm, "Ljava/util/Date;", Native::Date(millis)).unwrap();
        assert_eq!(vm.invoke_virtual_args(date, "getYear", "()I", vec![]).unwrap(), JValue::Int(expected));
    }
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/util/Date;"]
        instance "getYear" "()I" => |vm,a| {
            let millis = super::date::date_millis(vm, a[0])?;
            Ok(JValue::Int(components(millis).0 - 1900))
        };
    ["Ljava/util/Calendar;"]
        instance "getFirstDayOfWeek" "()I" => week_field::<true>;
        instance "setFirstDayOfWeek" "(I)V" => week_field::<true>;
        instance "getMinimalDaysInFirstWeek" "()I" => week_field::<false>;
        instance "setMinimalDaysInFirstWeek" "(I)V" => week_field::<false>;
        instance "setLenient" "(Z)V" => set_lenient;
        instance "isLenient" "()Z" => |vm, a| {
            require_payload!(vm, a[0] => Native::Calendar { lenient, .. });
            Ok(JValue::Int(i32::from(*lenient)))
        };
        instance "set" ["(III)V", "(IIIII)V"] => calendar_set_fields;
        instance "clear" "()V" => calendar_clear;
        static "getInstance" "()Ljava/util/Calendar;" => calendar_get_instance;
        static "getInstance" "(Ljava/util/TimeZone;)Ljava/util/Calendar;" => calendar_get_instance;
        static "getInstance" "(Ljava/util/Locale;)Ljava/util/Calendar;" => calendar_get_instance;
        static "getInstance" "(Ljava/util/TimeZone;Ljava/util/Locale;)Ljava/util/Calendar;" => calendar_get_instance;
        instance "getTimeInMillis" "()J" => |vm, args| Ok(JValue::Long(calendar_millis(vm, args[0])?));
        instance "setTimeInMillis" "(J)V" => |vm, args| set_calendar_millis(vm, args[0], long_of(vm, args[1]));
        instance "getTime" "()Ljava/util/Date;" => |vm, args| {
            let millis = calendar_millis(vm, args[0])?;
            alloc(vm, "Ljava/util/Date;", Native::Date(millis))
        };
        instance "setTime" "(Ljava/util/Date;)V" => |vm, args| {
            require_payload!(vm, args[1] => Native::Date(millis));
            let millis = *millis;
            set_calendar_millis(vm, args[0], millis)
        };
        instance "get" "(I)I" => calendar_get;
        instance "set" "(II)V" => calendar_set;
        instance "set" "(IIIIII)V" => calendar_set_fields;
        instance "add" "(II)V" => calendar_add;
        instance "getDisplayName" "(IILjava/util/Locale;)Ljava/lang/String;" => calendar_get_display_name;
    ["Ljava/util/GregorianCalendar;"]
        instance "<init>" ["()V", "(Ljava/util/TimeZone;)V", "(Ljava/util/TimeZone;Ljava/util/Locale;)V"] => gregorian_calendar_init;
        instance "add" "(II)V" => calendar_add;
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clear_drops_previous_time_before_setting_date() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let cal = calendar_get_instance(&mut vm, &[]).unwrap();
        calendar_clear(&mut vm, &[cal]).unwrap();
        assert_eq!(calendar_millis(&mut vm, cal).unwrap(), 0);
        calendar_set_fields(
            &mut vm,
            &[cal, JValue::Int(2024), JValue::Int(1), JValue::Int(29)],
        )
        .unwrap();
        assert_eq!(
            calendar_millis(&mut vm, cal).unwrap(),
            days_from_civil(2024, 2, 29) * DAY_MS
        );
    }

    #[test]
    fn civil_roundtrip_handles_leap_days_and_pre_epoch_dates() {
        for date in [(1970, 1, 1), (2024, 2, 29), (1969, 12, 31), (2000, 1, 1)] {
            assert_eq!(
                civil_from_days(days_from_civil(date.0, date.1, date.2)),
                date
            );
        }
    }
}

#[test]
fn leniency_validates_on_read_and_can_be_repaired() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let cal = alloc(&mut vm, "Ljava/util/GregorianCalendar;", Native::Opaque).unwrap();
    gregorian_calendar_init(&mut vm, &[cal]).unwrap();
    calendar_clear(&mut vm, &[cal]).unwrap();
    inv_virt(&mut vm, cal, "setLenient", "(Z)V", &[JValue::Int(0)]).unwrap();
    calendar_set_fields(
        &mut vm,
        &[cal, JValue::Int(2023), JValue::Int(1), JValue::Int(29)],
    )
    .unwrap();
    assert!(calendar_millis(&mut vm, cal).is_err());
    calendar_set(&mut vm, &[cal, JValue::Int(1), JValue::Int(2024)]).unwrap();
    assert_eq!(calendar_millis(&mut vm, cal).unwrap(), 1709164800000);
    set_lenient(&mut vm, &[cal, JValue::Int(1)]).unwrap();
    calendar_set(&mut vm, &[cal, JValue::Int(5), JValue::Int(30)]).unwrap();
    assert_eq!(calendar_millis(&mut vm, cal).unwrap(), 1709251200000);
}

#[test]
fn week_rules_preserve_dates_and_cross_year_boundaries() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let cal = calendar_get_instance(&mut vm, &[]).unwrap();
    let other = calendar_get_instance(&mut vm, &[]).unwrap();
    for (name, value) in [("FirstDayOfWeek", 2), ("MinimalDaysInFirstWeek", 4)] {
        inv_virt(
            &mut vm,
            cal,
            &format!("set{name}"),
            "(I)V",
            &[JValue::Int(value)],
        )
        .unwrap();
        assert_eq!(
            inv_virt(&mut vm, cal, &format!("get{name}"), "()I", &[]).unwrap(),
            JValue::Int(value)
        );
        assert_eq!(
            inv_virt(&mut vm, other, &format!("get{name}"), "()I", &[]).unwrap(),
            JValue::Int(1)
        );
    }
    calendar_clear(&mut vm, &[cal]).unwrap();
    for (y, m, d, wy, wm) in [
        (2021, 1, 1, 53, 0),
        (2021, 1, 4, 1, 1),
        (2018, 12, 31, 1, 5),
        (1969, 12, 29, 1, 5),
    ] {
        let t = days_from_civil(y, m, d) * DAY_MS;
        set_calendar_millis(&mut vm, cal, t).unwrap();
        for (field, expected) in [(3, wy), (4, wm)] {
            assert_eq!(
                calendar_get(&mut vm, &[cal, JValue::Int(field)]).unwrap(),
                JValue::Int(expected)
            );
        }
        assert_eq!(calendar_millis(&mut vm, cal).unwrap(), t);
    }
}
