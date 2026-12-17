//! java.time.Instant host shim: Instant.toEpochMilli on the millis payload
//! produced by the LocalDate.atStartOfDay chain.

use crate::vm::native::*;

pub(crate) fn instant_of_epoch_milli(vm: &mut Vm, args: &[JValue]) -> R {
    alloc(
        vm,
        "Ljava/time/Instant;",
        Native::EpochMillis(long_of(vm, args[0])),
    )
}

pub(crate) fn instant_parse(vm: &mut Vm, args: &[JValue]) -> R {
    let text = charseq_of(vm, args[0])?;
    let millis = super::zoned_date_time::parse_pattern_millis(&text, "yyyy-MM-dd'T'HH:mm:ss")
        .ok_or_else(|| NatErr::Throw(vm.err_iae(format!("unparseable instant: {text}"))))?;
    alloc(vm, "Ljava/time/Instant;", Native::EpochMillis(millis))
}

/// Native methods for Ljava/time/Instant;
fn instant_seconds(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::EpochMillis(m));
    Ok(JValue::Long(m.div_euclid(1000)))
}
pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/time/Instant;"]
        static "ofEpochSecond" "(J)Ljava/time/Instant;" => |vm,a| {
            let millis = long_of(vm,a[0]).checked_mul(1000).ok_or_else(|| iae(vm,"instant overflow"))?;
            alloc(vm,"Ljava/time/Instant;",Native::EpochMillis(millis))
        };
        instance "getEpochSecond" "()J" => instant_seconds;
        instance "getNano" "()I" => getter!(EpochMillis(m) => JValue::Int((m.rem_euclid(1000) * 1000000) as i32));
        instance "toEpochMilli" "()J" => getter!(EpochMillis(m) => JValue::Long(*m));
        instance "atZone" "(Ljava/time/ZoneId;)Ljava/time/ZonedDateTime;" => |vm, args| {
            let millis = require_payload!(vm, args[0] => Native::EpochMillis(m) => *m);
            alloc(vm, "Ljava/time/ZonedDateTime;", Native::EpochMillis(millis))
        };
        static "ofEpochMilli" "(J)Ljava/time/Instant;" => instant_of_epoch_milli;
        static "parse" "(Ljava/lang/CharSequence;)Ljava/time/Instant;" => instant_parse;
};
