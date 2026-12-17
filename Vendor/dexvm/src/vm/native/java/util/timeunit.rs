//! java.util.concurrent.TimeUnit: saturating conversions and real enum identities.
use crate::vm::native::*;
const SCALES: [i128; 7] = [
    1,
    1000,
    1000000,
    1000000000,
    60000000000,
    3600000000000,
    86400000000000,
];
lazy_enum! {
    "Ljava/util/concurrent/TimeUnit;", "TimeUnit allocation",
    lazy_timeunit_nanoseconds => "NANOSECONDS" = 0;
    lazy_timeunit_microseconds => "MICROSECONDS" = 1;
    lazy_timeunit_milliseconds => "MILLISECONDS" = 2;
    lazy_timeunit_seconds => "SECONDS" = 3;
    lazy_timeunit_minutes => "MINUTES" = 4;
    lazy_timeunit_hours => "HOURS" = 5;
    lazy_timeunit_days => "DAYS" = 6;
}

fn scale(vm: &mut Vm, value: JValue) -> Result<i128, NatErr> {
    match payload(vm, value) {
        Some(Native::Enum { ordinal, .. }) => SCALES
            .get(*ordinal as usize)
            .copied()
            .ok_or_else(|| iae(vm, "invalid time unit")),
        _ => Err(npe(vm)),
    }
}
fn convert_value(vm: &mut Vm, unit: JValue, value: i64, target: i128) -> R {
    let source = scale(vm, unit)?;
    let result = ((value as i128) * source / target).clamp(i64::MIN as i128, i64::MAX as i128);
    Ok(JValue::Long(result as i64))
}
pub(super) fn to_nanos(vm: &mut Vm, args: &[JValue]) -> R {
    convert_value(vm, args[0], args[1].as_long(), 1)
}
fn convert(vm: &mut Vm, args: &[JValue]) -> R {
    let target = scale(vm, args[0])?;
    convert_value(vm, args[2], args[1].as_long(), target)
}
pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/util/concurrent/TimeUnit;"]
        instance "toNanos" "(J)J" => to_nanos;
        instance "toMicros" "(J)J" => |vm, args| convert_value(vm, args[0], args[1].as_long(), 1000);
        instance "toMillis" "(J)J" => |vm, args| convert_value(vm, args[0], args[1].as_long(), 1000000);
        instance "toSeconds" "(J)J" => |vm, args| convert_value(vm, args[0], args[1].as_long(), 1000000000);
        instance "toMinutes" "(J)J" => |vm, args| convert_value(vm, args[0], args[1].as_long(), 60000000000);
        instance "toHours" "(J)J" => |vm, args| convert_value(vm, args[0], args[1].as_long(), 3600000000000);
        instance "toDays" "(J)J" => |vm, args| convert_value(vm, args[0], args[1].as_long(), 86400000000000);
        instance "convert" "(JLjava/util/concurrent/TimeUnit;)J" => convert;
};
