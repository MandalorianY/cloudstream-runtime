//! java.util.TimeZone host shims.

use super::super::civil::fixed_offset_millis;
use crate::vm::native::*;

fn time_zone_get_offset(vm: &mut Vm, args: &[JValue]) -> R {
    let offset = match payload(vm, args[0]) {
        Some(Native::DefaultTimeZone) => {
            let at = long_of(vm, args[1]);
            vm.timezone_offset.as_ref().map_or(0, |offset| offset(at))
        }
        Some(Native::TimeZone(id)) => fixed_offset_millis(id).unwrap_or_default(),
        _ => return Err(npe(vm)),
    };
    Ok(JValue::Int(offset))
}

fn time_zone_id(vm: &mut Vm, args: &[JValue]) -> R {
    let name = match payload(vm, args[0]) {
        Some(Native::TimeZone(id)) => id.clone(),
        Some(Native::DefaultTimeZone) => {
            // Hosts supply an offset rather than an IANA zone identifier.
            let offset = time_zone_get_offset(vm, &[args[0], JValue::Long(now_millis())])?.as_int();
            if offset == 0 {
                "UTC".to_owned()
            } else {
                let minutes = offset.unsigned_abs() / 60000;
                format!(
                    "GMT{}{:02}:{:02}",
                    if offset < 0 { '-' } else { '+' },
                    minutes / 60,
                    minutes % 60
                )
            }
        }
        _ => return Err(npe(vm)),
    };
    Ok(new_str(vm, &name))
}

/// Native methods for Ljava/util/TimeZone;
pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/util/TimeZone;"]
        static "getTimeZone" "(Ljava/lang/String;)Ljava/util/TimeZone;" => |vm, args| {
            let id = jstr(vm, args[0])?;
            alloc(vm, "Ljava/util/TimeZone;", Native::TimeZone(id))
        };
        static "getDefault" "()Ljava/util/TimeZone;" => |vm, _| alloc(vm, "Ljava/util/TimeZone;", Native::DefaultTimeZone);
        instance "getID" "()Ljava/lang/String;" => time_zone_id;
        instance "getOffset" "(J)I" => time_zone_get_offset;
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_time_zone_uses_host_offset_at_requested_instant() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let zone = vm
            .invoke_static(
                "Ljava/util/TimeZone;",
                "getDefault",
                "()Ljava/util/TimeZone;",
                vec![],
            )
            .unwrap();
        let offset = |vm: &mut Vm, millis| {
            vm.invoke_virtual_args(zone, "getOffset", "(J)I", vec![JValue::Long(millis)])
                .unwrap()
        };
        assert_eq!(offset(&mut vm, 0), JValue::Int(0));
        vm.timezone_offset = Some(std::sync::Arc::new(
            |at| if at == 0 { 0 } else { 3_600_000 },
        ));
        assert_eq!(offset(&mut vm, 0), JValue::Int(0));
        assert_eq!(offset(&mut vm, 1_000), JValue::Int(3_600_000));
    }
}

#[test]
fn time_zone_id_retains_explicit_zone() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let id = vm.alloc_string("GMT+05:30");
    let tz = vm
        .invoke_static(
            "Ljava/util/TimeZone;",
            "getTimeZone",
            "(Ljava/lang/String;)Ljava/util/TimeZone;",
            vec![id],
        )
        .unwrap();
    let got = inv_virt(&mut vm, tz, "getID", "()Ljava/lang/String;", &[]).unwrap();
    assert_eq!(jstr(&mut vm, got).unwrap(), "GMT+05:30");
}
