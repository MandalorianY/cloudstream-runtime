//! java.util.TimeZone host shims.

use crate::vm::native::*;

fn time_zone_get_offset(vm: &mut Vm, args: &[JValue]) -> R {
    let offset = match payload(vm, args[0]) {
        Some(Native::DefaultTimeZone) => {
            let at = long_of(vm, args[1]);
            vm.timezone_offset.as_ref().map_or(0, |offset| offset(at))
        },
        Some(Native::TimeZone(id)) => fixed_offset_millis(id).unwrap_or_default(),
        _ => return Err(npe(vm)),
    };
    Ok(JValue::Int(offset))
}

fn fixed_offset_millis(id: &str) -> Option<i32> {
    let signed = id.strip_prefix("GMT").or_else(|| id.strip_prefix("UTC"))?;
    let magnitude = signed.strip_prefix(['+', '-'])?;
    let (hour, minute) = magnitude.split_once(':').unwrap_or((magnitude, "0"));
    let hour: i32 = hour.parse().ok()?;
    let minute: i32 = minute.parse().ok()?;
    if !(0..24).contains(&hour) || !(0..60).contains(&minute) {
        return None;
    }
    let sign = if signed.starts_with('-') { -1 } else { 1 };
    Some(sign * (hour * 3_600_000 + minute * 60_000))
}

/// Native methods for Ljava/util/TimeZone;
pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/util/TimeZone;"]
        static "getTimeZone" "(Ljava/lang/String;)Ljava/util/TimeZone;" => |vm, args| {
            let id = jstr(vm, args[0])?;
            alloc(vm, "Ljava/util/TimeZone;", Native::TimeZone(id))
        };
        static "getDefault" "()Ljava/util/TimeZone;" => |vm, _| alloc(vm, "Ljava/util/TimeZone;", Native::DefaultTimeZone);
        instance "getOffset" "(J)I" => time_zone_get_offset;
};
