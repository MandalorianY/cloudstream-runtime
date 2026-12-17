//! java.time.format.DateTimeFormatterBuilder host shim: accumulates a
//! pattern string (same `Native::DateFormatter` payload as
//! `DateTimeFormatter`/`SimpleDateFormat`) and hands it off via
//! `toFormatter`.

use crate::vm::native::*;

fn builder_init(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::DateFormatter { pattern, zone });
    pattern.clear();
    zone.clear();
    Ok(JValue::Null)
}

fn builder_append_pattern(vm: &mut Vm, args: &[JValue]) -> R {
    let extra = jstr(vm, args[1]).unwrap_or_default();
    require_payload!(mut vm, args[0] => Native::DateFormatter { pattern, .. });
    pattern.push_str(&extra);
    Ok(args[0])
}

/// `parseDefaulting` only matters for fields the input text omits; this
/// simplified formatter doesn't track defaults, so it's a no-op that just
/// returns `this` for chaining.
fn builder_parse_defaulting(_vm: &mut Vm, args: &[JValue]) -> R {
    Ok(args[0])
}

fn builder_to_formatter(vm: &mut Vm, args: &[JValue]) -> R {
    let pattern =
        require_payload!(vm, args[0] => Native::DateFormatter { pattern, .. } => pattern.clone());
    alloc(
        vm,
        "Ljava/time/format/DateTimeFormatter;",
        Native::DateFormatter {
            pattern,
            zone: String::new(),
        },
    )
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/time/format/DateTimeFormatterBuilder;"]
        instance "<init>" "()V" => builder_init;
        instance "appendPattern" "(Ljava/lang/String;)Ljava/time/format/DateTimeFormatterBuilder;" => builder_append_pattern;
        instance "parseDefaulting" "(Ljava/time/temporal/TemporalField;J)Ljava/time/format/DateTimeFormatterBuilder;" => builder_parse_defaulting;
        instance "toFormatter" "(Ljava/util/Locale;)Ljava/time/format/DateTimeFormatter;" => builder_to_formatter;
};
