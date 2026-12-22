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
    // Fresh new-instance objects acquire their class payload on the first write.
    require_payload!(mut vm, args[0] => native);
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

// All setters replace the pair. Only setDataAndType supplies both members.
pub(super) fn intent_data_type(vm: &mut Vm, intent: JValue, uri: JValue, mime: JValue) -> R {
    let value = if uri.is_null_ref() {
        None
    } else {
        Some(uri_string_of(vm, uri)?)
    };
    require_payload!(vm, intent => Native::Intent { .. });
    let mime = if mime.is_null_ref() {
        JValue::Null
    } else {
        mime
    };
    widget_state::store(vm, &[intent, mime], "mimeType")?;
    require_payload!(mut vm, intent => Native::Intent { data, .. });
    *data = value;
    Ok(intent)
}

/// Construct the guest envelope only; the simple launcher cannot present a chooser.
pub(super) fn chooser(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Intent { .. });
    let mut extras = vec![("android.intent.extra.INTENT".into(), args[0])];
    if !args[1].is_null_ref() {
        extras.push(("android.intent.extra.TITLE".into(), args[1]));
    }
    alloc(
        vm,
        "Landroid/content/Intent;",
        Native::Intent {
            action: Some("android.intent.action.CHOOSER".into()),
            flags: 0,
            data: None,
            extras,
        },
    )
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

// The simple host hook has no contract for package targeting, MIME routing
// or displaying a chooser. Never turn those into an unrestricted URL launch.
fn simple_launch(vm: &Vm, intent: JValue) -> bool {
    let Some(Native::Intent { action, .. }) = payload(vm, intent) else {
        return false;
    };
    action.as_deref() != Some("android.intent.action.CHOOSER")
        && ["packageName", "mimeType"].iter().all(|field| {
            vm.instance_field(intent.as_obj(), field)
                .is_some_and(|v| v.is_null_ref())
        })
}

pub(crate) fn context_wrapper_start_activity(vm: &mut Vm, args: &[JValue]) -> R {
    if args[1].is_null_ref() {
        return Err(npe(vm));
    }
    if vm
        .activity_launcher
        .is_some_and(|launch| simple_launch(vm, args[1]) && launch(vm, args[1]))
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

#[test]
fn intent_data_and_mime_replace_each_other_unless_set_together() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let class = vm.ensure_class_by_desc("Landroid/content/Intent;").unwrap();
    let target = JValue::Obj(vm.alloc_instance(class).unwrap());
    vm.invoke_virtual(target, "<init>", "()V").unwrap();
    let mime = vm.alloc_string("Text/Plain; charset=UTF-8");
    let uri = alloc(
        &mut vm,
        "Landroid/net/Uri;",
        Native::URI("content://fixture/item".into()),
    )
    .unwrap();
    let set = |vm: &mut Vm, method, params: &str, values| {
        let sig = format!("({params})Landroid/content/Intent;");
        assert_eq!(
            vm.invoke_virtual_args(target, method, &sig, values)
                .unwrap(),
            target
        );
    };
    let check = |vm: &mut Vm, data: bool, ty| {
        let value = vm
            .invoke_virtual(target, "getData", "()Landroid/net/Uri;")
            .unwrap();
        assert_eq!(!value.is_null_ref(), data);
        if data {
            assert_eq!(uri_string_of(vm, value).unwrap(), "content://fixture/item");
        }
        assert_eq!(
            vm.invoke_virtual(target, "getType", "()Ljava/lang/String;")
                .unwrap(),
            ty
        );
    };
    let both = "Landroid/net/Uri;Ljava/lang/String;";
    set(&mut vm, "setDataAndType", both, vec![uri, mime]);
    check(&mut vm, true, mime);
    set(&mut vm, "setData", "Landroid/net/Uri;", vec![uri]);
    check(&mut vm, true, JValue::Null);
    set(&mut vm, "setType", "Ljava/lang/String;", vec![mime]);
    check(&mut vm, false, mime);
    set(
        &mut vm,
        "setDataAndType",
        both,
        vec![JValue::Null, JValue::Null],
    );
    check(&mut vm, false, JValue::Null);
    set(&mut vm, "setDataAndType", both, vec![uri, mime]);
    vm.gc(&[target.as_obj()]);
    check(&mut vm, true, mime);
    assert_eq!(peek_str(&vm, mime), Some("Text/Plain; charset=UTF-8"));
}

#[test]
fn simple_launch_hook_cannot_fall_back_for_targeted_intents() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let class = vm.ensure_class_by_desc("Landroid/content/Intent;").unwrap();
    let target = JValue::Obj(vm.alloc_instance(class).unwrap());
    vm.invoke_virtual(target, "<init>", "()V").unwrap();
    vm.activity_launcher = Some(|_, _| panic!("unsupported target reached launcher"));
    let sig = "(Ljava/lang/String;)Landroid/content/Intent;";
    for (method, text) in [("setPackage", "fixture.app"), ("setType", "text/plain")] {
        let value = vm.alloc_string(text);
        vm.invoke_virtual_args(target, method, sig, vec![value])
            .unwrap();
        assert!(context_wrapper_start_activity(&mut vm, &[JValue::Null, target]).is_err());
        vm.invoke_virtual_args(target, method, sig, vec![JValue::Null])
            .unwrap();
    }
    let chooser = chooser(&mut vm, &[target, JValue::Null]).unwrap();
    assert!(context_wrapper_start_activity(&mut vm, &[JValue::Null, chooser]).is_err());
    vm.activity_launcher = Some(|_, _| true);
    context_wrapper_start_activity(&mut vm, &[JValue::Null, target]).unwrap();
}
