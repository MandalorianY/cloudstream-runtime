//! java.time.ZoneId host shim. Zones are treated as fixed offsets
//! (Asia/Ho_Chi_Minh = +7, no DST).

use crate::vm::native::*;

pub(crate) fn lazy_zone_offset_utc(vm: &mut Vm) -> JValue {
    alloc(vm, "Ljava/time/ZoneOffset;", Native::IntBox(0)).unwrap_or(JValue::Null)
}
fn offset_of_seconds(vm: &mut Vm, args: &[JValue]) -> R {
    let seconds = int_of(vm, args[0]);
    if !(-64800..=64800).contains(&seconds) {
        return Err(iae(vm, "zone offset out of range"));
    }
    alloc(vm, "Ljava/time/ZoneOffset;", Native::IntBox(seconds))
}
fn offset_of_hms(vm: &mut Vm, args: &[JValue]) -> R {
    let (h, m, s) = (
        int_of(vm, args[0]),
        int_of(vm, args[1]),
        int_of(vm, args[2]),
    );
    if !(-18..=18).contains(&h)
        || !(-59..=59).contains(&m)
        || !(-59..=59).contains(&s)
        || (h > 0 && (m < 0 || s < 0))
        || (h < 0 && (m > 0 || s > 0))
        || (m > 0 && s < 0)
        || (m < 0 && s > 0)
    {
        return Err(iae(vm, "invalid zone offset"));
    }
    offset_of_seconds(vm, &[JValue::Int(h * 3600 + m * 60 + s)])
}
fn offset_seconds(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::IntBox(v));
    Ok(JValue::Int(*v))
}
fn zone_id(vm: &mut Vm, args: &[JValue]) -> R {
    let name = match payload(vm, args[0]) {
        Some(Native::TimeZone(s)) => s.clone(),
        Some(Native::IntBox(v)) if *v == 0 => "Z".into(),
        Some(Native::IntBox(v)) => format!(
            "{}{:02}:{:02}",
            if *v < 0 { "-" } else { "+" },
            v.abs() / 3600,
            (v.abs() % 3600) / 60
        ),
        _ => return Err(npe(vm)),
    };
    Ok(new_str(vm, &name))
}
fn zone_rules(vm: &mut Vm, args: &[JValue]) -> R {
    let seconds = match payload(vm, args[0]) {
        Some(Native::IntBox(v)) => *v,
        Some(Native::TimeZone(s))
            if matches!(s.as_str(), "UTC" | "UT" | "GMT" | "Etc/UTC" | "Z") =>
        {
            0
        }
        _ => return Err(iae(vm, "named zone rules unavailable")),
    };
    alloc(vm, "Ljava/time/zone/ZoneRules;", Native::IntBox(seconds))
}
fn normalized(vm: &mut Vm, args: &[JValue]) -> R {
    let rule = zone_rules(vm, args)?;
    rule_offset(vm, &[rule])
}
fn rule_offset(vm: &mut Vm, args: &[JValue]) -> R {
    let seconds = offset_seconds(vm, &args[..1])?;
    offset_of_seconds(vm, &[seconds])
}
/// Native methods for Ljava/time/ZoneId;
pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/time/ZoneId;"]
        instance "normalized" "()Ljava/time/ZoneId;" => normalized;
        instance "getRules" "()Ljava/time/zone/ZoneRules;" => zone_rules;
    ["Ljava/time/zone/ZoneRules;"]
        instance "isFixedOffset" "()Z" => return_int::<1>;
        instance "getOffset" "(Ljava/time/Instant;)Ljava/time/ZoneOffset;" => rule_offset;
    ["Ljava/time/ZoneOffset;"]
        static "ofTotalSeconds" "(I)Ljava/time/ZoneOffset;" => offset_of_seconds;
        static "ofHoursMinutesSeconds" "(III)Ljava/time/ZoneOffset;" => offset_of_hms;
        instance "getTotalSeconds" "()I" => offset_seconds;
    ["Ljava/time/ZoneId;"]
        instance "getId" "()Ljava/lang/String;" => zone_id;
        static "of" "(Ljava/lang/String;)Ljava/time/ZoneId;" => |vm, args| {
            let name = jstr(vm, args[0])?;
            alloc(vm, "Ljava/time/ZoneId;", Native::TimeZone(name))
        };
        static "systemDefault" "()Ljava/time/ZoneId;" => |vm, _| alloc(vm, "Ljava/time/ZoneId;", Native::TimeZone("UTC".into()));
};
