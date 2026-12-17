//! java.time.format.DateTimeFormatter host shims: DateTimeFormatter.ofPattern
//! + Locale.ROOT.

use crate::vm::native::*;

pub(crate) fn dtf_of_pattern(vm: &mut Vm, args: &[JValue]) -> R {
    let pattern = jstr(vm, args[0])?;
    formatter(vm, pattern)
}

fn formatter(vm: &mut Vm, pattern: String) -> R {
    alloc(
        vm,
        "Ljava/time/format/DateTimeFormatter;",
        Native::DateFormatter {
            pattern,
            zone: String::new(),
        },
    )
}

/// `withLocale` doesn't affect this simplified (ASCII, fixed-pattern)
/// formatter — returns `this` for chaining.
pub(crate) fn dtf_with_locale(_vm: &mut Vm, args: &[JValue]) -> R {
    Ok(args[0])
}

pub(crate) fn dtf_format(vm: &mut Vm, args: &[JValue]) -> R {
    let pattern =
        require_payload!(vm, args[0] => Native::DateFormatter { pattern, .. } => pattern.clone());
    let millis = match payload(vm, args[1]) {
        Some(Native::EpochMillis(m)) => *m,
        Some(Native::LocalDay(d)) => i64::from(*d) * super::super::civil::DAY_MS,
        Some(Native::Date(m)) => *m,
        _ => return Err(npe(vm)),
    };
    let offset = match payload(vm, args[0]) {
        Some(Native::DateFormatter { zone, .. }) => zone.parse::<i32>().unwrap_or(0),
        _ => 0,
    };
    let millis = millis
        .checked_add(i64::from(offset) * 1000)
        .ok_or_else(|| iae(vm, "instant overflow"))?;
    let out = super::super::civil::format_pattern(&pattern, millis, |year, width| {
        format!("{:0width$}", year, width = width.max(4))
    });
    Ok(new_str(vm, &out))
}

/// Native methods for Ljava/time/format/DateTimeFormatter;
pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/time/format/DateTimeFormatter;"]
        instance "withZone" "(Ljava/time/ZoneId;)Ljava/time/format/DateTimeFormatter;" => |vm,a| {
            let Some(Native::DateFormatter {pattern,..}) = payload(vm,a[0]) else {return Err(npe(vm))};
            let pattern = pattern.clone();
            let zone = match payload(vm,a[1]) {
                Some(Native::IntBox(secs)) => secs.to_string(),
                Some(Native::TimeZone(id)) if matches!(id.as_str(),"Z"|"UTC"|"GMT"|"UT"|"Etc/UTC") => "0".into(),
                _ if a[1].is_null_ref() => String::new(),
                _ => return Err(iae(vm,"named time zone unavailable")),
            };
            alloc(vm,"Ljava/time/format/DateTimeFormatter;", Native::DateFormatter {pattern,zone})
        };
        static "ofPattern" "(Ljava/lang/String;)Ljava/time/format/DateTimeFormatter;" => dtf_of_pattern;
        static "ofLocalizedTime" "(Ljava/time/format/FormatStyle;)Ljava/time/format/DateTimeFormatter;" => |vm, _| formatter(vm, "HH:mm".into());
        static "ofLocalizedDateTime" "(Ljava/time/format/FormatStyle;)Ljava/time/format/DateTimeFormatter;" =>
            |vm, _args| formatter(vm, "yyyy-MM-dd HH:mm".into());
        static "ofPattern" "(Ljava/lang/String;Ljava/util/Locale;)Ljava/time/format/DateTimeFormatter;" => dtf_of_pattern;
        instance "toString" "()Ljava/lang/String;" => |vm, args| {
            let pattern = require_payload!(vm, args[0] => Native::DateFormatter { pattern, .. } => pattern.clone());
            Ok(new_str(vm, &pattern))
        };
        instance "withLocale" "(Ljava/util/Locale;)Ljava/time/format/DateTimeFormatter;" => dtf_with_locale;
        static "ofLocalizedDate" "(Ljava/time/format/FormatStyle;)Ljava/time/format/DateTimeFormatter;" =>
            |vm, _args| formatter(vm, "yyyy-MM-dd".into());
        instance "format" "(Ljava/time/temporal/TemporalAccessor;)Ljava/lang/String;" => dtf_format;
};
