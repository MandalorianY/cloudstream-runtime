//! Guest activity lifecycle and inert Intent values.

use super::*;

pub(super) fn existing_native(vm: &mut Vm, receiver: JValue) -> Result<&mut Native, NatErr> {
    if payload(vm, receiver).is_none() {
        return Err(npe(vm));
    }
    Ok(payload_mut(vm, receiver).expect("payload checked"))
}

pub(crate) fn intent_init(vm: &mut Vm, args: &[JValue]) -> R {
    let action = args.get(1).copied().filter(|v| !v.is_null_ref());
    let action = action.map(|v| jstr(vm, v)).transpose()?;
    let data = args
        .get(2)
        .filter(|v| !v.is_null_ref())
        .map(|v| uri_string_of(vm, *v))
        .transpose()?;
    let native = existing_native(vm, args[0])?;
    *native = Native::Intent {
        flags: 0,
        action,
        data,
        extras: Vec::new(),
    };
    Ok(JValue::Null)
}

pub(crate) fn intent_put_extra_string(vm: &mut Vm, args: &[JValue]) -> R {
    let key = jstr(vm, args[1])?;
    let value = args[2];
    let native = existing_native(vm, args[0])?;
    let Native::Intent { extras, .. } = native else {
        return Err(npe(vm));
    };
    if let Some(entry) = extras.iter_mut().find(|(k, _)| *k == key) {
        entry.1 = value;
    } else {
        extras.push((key, value));
    }
    Ok(args[0])
}

pub(crate) fn intent_get_data(vm: &mut Vm, args: &[JValue]) -> R {
    let data = match existing_native(vm, args[0])? {
        Native::Intent { data, .. } => data.clone(),
        _ => return Err(npe(vm)),
    };
    match data {
        Some(value) => alloc(vm, "Landroid/net/Uri;", Native::URI(value)),
        None => Ok(JValue::Null),
    }
}

pub(crate) fn intent_set_action(vm: &mut Vm, args: &[JValue]) -> R {
    let action = jstr(vm, args[1])?;
    let native = existing_native(vm, args[0])?;
    let Native::Intent { action: slot, .. } = native else {
        return Err(npe(vm));
    };
    *slot = Some(action);
    Ok(args[0])
}

pub(crate) fn context_wrapper_start_activity(vm: &mut Vm, args: &[JValue]) -> R {
    if args[1].is_null_ref() {
        return Err(npe(vm));
    }
    if vm
        .activity_launcher
        .is_some_and(|launch| launch(vm, args[1]))
    {
        return Ok(JValue::Null);
    }
    Err(guest_exception(
        vm,
        "Landroid/content/ActivityNotFoundException;",
        "no host for this intent",
    ))
}
pub(crate) fn activity_init(vm: &mut Vm, args: &[JValue]) -> R {
    let intent = alloc(
        vm,
        "Landroid/content/Intent;",
        Native::Intent {
            flags: 0,
            action: None,
            data: None,
            extras: Vec::new(),
        },
    )?;
    let JValue::Obj(id) = args[0] else {
        return Err(npe(vm));
    };
    vm.arena.objects[id as usize].native = Some(Native::Activity {
        intent,
        window: JValue::Null,
        content_view: JValue::Null,
        focused_view: JValue::Null,
        requested_orientation: -1,
        fragment_manager: JValue::Null,
        finished: false,
    });
    Ok(JValue::Null)
}

pub(crate) fn activity_finish(vm: &mut Vm, args: &[JValue]) -> R {
    let native = existing_native(vm, args[0])?;
    let Native::Activity { finished, .. } = native else {
        return Err(npe(vm));
    };
    *finished = true;
    Ok(JValue::Null)
}

pub(crate) fn activity_get_intent(vm: &mut Vm, args: &[JValue]) -> R {
    let existing = require_payload!(vm, args[0] => Native::Activity { intent, .. } => *intent);
    let intent = if matches!(existing, JValue::Null) {
        let created = alloc(
            vm,
            "Landroid/content/Intent;",
            Native::Intent {
                flags: 0,
                action: None,
                data: None,
                extras: Vec::new(),
            },
        )?;
        let native = existing_native(vm, args[0])?;
        let Native::Activity { intent, .. } = native else {
            return Err(npe(vm));
        };
        *intent = created;
        created
    } else {
        existing
    };
    Ok(intent)
}
pub(super) fn intent_flags<const ADD: bool>(vm: &mut Vm, args: &[JValue]) -> R {
    match existing_native(vm, args[0])? {
        Native::Intent { flags, .. } => {
            *flags = if ADD {
                *flags | args[1].as_int()
            } else {
                args[1].as_int()
            };
            Ok(args[0])
        }
        _ => Err(npe(vm)),
    }
}

pub(super) fn intent_set_component(vm: &mut Vm, args: &[JValue]) -> R {
    existing_native(vm, args[0])?;
    widget_state::store(vm, args, "component")?;
    Ok(args[0])
}
