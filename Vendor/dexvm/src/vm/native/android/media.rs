//! Android audio configuration values only. These never play or change device sounds.
use super::*;

pub(super) fn set_usage(vm: &mut Vm, a: &[JValue]) -> R {
    let usage = match a[1].as_int() {
        u @ (0..=14 | 16) => u,
        _ => 0, // USAGE_UNKNOWN
    };
    widget_state::store(vm, &[a[0], JValue::Int(usage)], "usage")?;
    Ok(a[0])
}

pub(super) fn build(vm: &mut Vm, a: &[JValue]) -> R {
    let usage = widget_state::read(vm, a, "usage")?;
    let attributes = opaque_object(vm, "Landroid/media/AudioAttributes;")?;
    widget_state::store(vm, &[attributes, usage], "usage")?;
    Ok(attributes)
}

pub(super) fn default_uri(vm: &mut Vm, a: &[JValue]) -> R {
    let kind = a[0].as_int();
    let setting = if kind & 1 != 0 {
        "ringtone"
    } else if kind & 2 != 0 {
        "notification_sound"
    } else if kind & 4 != 0 {
        "alarm_alert"
    } else {
        return Ok(JValue::Null);
    };
    alloc(
        vm,
        "Landroid/net/Uri;",
        Native::URI(format!("content://settings/system/{setting}")),
    )
}
#[test]
fn audio_values_snapshot_usage_and_select_default_by_mask() {
    with_vm(|vm| {
        let b = opaque_object(vm, "Landroid/media/AudioAttributes$Builder;").unwrap();
        inv_virt(vm, b, "<init>", "()V", &[]).unwrap();
        let sig = "(I)Landroid/media/AudioAttributes$Builder;";
        assert_eq!(
            inv_virt(vm, b, "setUsage", sig, &[JValue::Int(5)]).unwrap(),
            b
        );
        let attrs = vm
            .invoke_virtual(b, "build", "()Landroid/media/AudioAttributes;")
            .unwrap();
        inv_virt(vm, b, "setUsage", sig, &[JValue::Int(4)]).unwrap();
        assert_eq!(
            vm.invoke_virtual(attrs, "getUsage", "()I").unwrap(),
            JValue::Int(5)
        );
        for (mask, setting) in [
            (7, "ringtone"),
            (6, "notification_sound"),
            (4, "alarm_alert"),
        ] {
            let uri = vm
                .invoke_static(
                    "Landroid/media/RingtoneManager;",
                    "getDefaultUri",
                    "(I)Landroid/net/Uri;",
                    vec![JValue::Int(mask)],
                )
                .unwrap();
            assert_eq!(
                uri_string_of(vm, uri).unwrap(),
                format!("content://settings/system/{setting}")
            );
        }
        assert_eq!(default_uri(vm, &[JValue::Int(0)]).unwrap(), JValue::Null);
    })
}
