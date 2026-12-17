//! The headless application owns guest registrations and package-scoped services.
use super::*;

pub(super) fn register_activity_callback(vm: &mut Vm, args: &[JValue]) -> R {
    if args[1].is_null_ref() {
        return Ok(JValue::Null);
    }
    require_payload!(mut vm, args[0] => native);
    if matches!(native, Native::Opaque) {
        *native = Native::ActivityCallbacks(Vec::new());
    }
    let Native::ActivityCallbacks(callbacks) = native else {
        return Err(iae(vm, "application callbacks require an application"));
    };
    if callbacks.len() >= 256 {
        return Err(iae(vm, "activity callback limit"));
    }
    // Registration alone does not create an Android activity in a headless invocation.
    callbacks.push(args[1]);
    Ok(JValue::Null)
}

pub(super) fn unregister_activity_callback(vm: &mut Vm, args: &[JValue]) -> R {
    if let Some(Native::ActivityCallbacks(callbacks)) = payload_mut(vm, args[0]) {
        if let Some(index) = callbacks.iter().position(|&callback| callback == args[1]) {
            callbacks.remove(index);
        }
    }
    Ok(JValue::Null)
}

pub(super) fn content_resolver(vm: &mut Vm, _args: &[JValue]) -> R {
    opaque_object(vm, "Landroid/content/ContentResolver;")
}

pub(super) fn secure_setting(vm: &mut Vm, args: &[JValue]) -> R {
    if args[0].is_null_ref() {
        return Err(npe(vm));
    }
    if jstr(vm, args[1])? != "android_id" {
        return Ok(JValue::Null);
    }
    let Some(root) = vm.private_files_root.as_deref() else {
        return Ok(JValue::Null);
    };
    let mut id = crate::vm::execution::package_fingerprint(root.as_bytes());
    id.truncate(16);
    Ok(vm.alloc_owned_string(id))
}

pub(super) fn external_storage_state(vm: &mut Vm, _args: &[JValue]) -> R {
    let state = if vm.private_files_root.is_some() {
        "mounted"
    } else {
        "removed"
    };
    Ok(vm.alloc_string(state))
}

pub(super) fn package_context(vm: &mut Vm, args: &[JValue]) -> R {
    check_own_package(vm, args[1])?;
    application_context(vm, &[])
}

pub(super) fn features(vm: &mut Vm, _: &[JValue]) -> R {
    const FEATURE: &str = "Landroid/content/pm/FeatureInfo;";
    let class = vm.ensure_class_by_desc(FEATURE).map_err(nat_fatal)?;
    let mut list = Vec::new();
    for feature in [
        "android.software.leanback",
        "android.hardware.type.television",
        "android.hardware.touchscreen",
    ] {
        let name = vm.alloc_string(feature);
        if package_has_system_feature(vm, &[JValue::Null, name])?.as_int() != 0 {
            let info = vm.alloc_instance(class).map_err(nat_fatal)?;
            vm.instance_field_set(info, "name", name);
            list.push(JValue::Obj(info));
        }
    }
    object_array(vm, FEATURE, list)
}

pub(super) fn configuration(vm: &mut Vm, _: &[JValue]) -> R {
    let (width, height, rtl) = if vm.environment.is_some() {
        let data = crate::vm::browser::request(vm, serde_json::json!({"op":"displayMetrics"}))?;
        (
            data["widthPixels"].as_i64().unwrap_or_default(),
            data["heightPixels"].as_i64().unwrap_or_default(),
            data["rtl"].as_bool().unwrap_or(false),
        )
    } else {
        (0, 0, false)
    };
    let orientation = if width <= 0 || height <= 0 {
        0
    } else if width > height {
        2
    } else {
        1
    };
    let class = vm
        .ensure_class_by_desc("Landroid/content/res/Configuration;")
        .map_err(nat_fatal)?;
    let id = vm.alloc_instance(class).map_err(nat_fatal)?;
    let locale = locale_get_default(vm, &[])?;
    vm.instance_field_set(id, "locale", locale);
    vm.instance_field_set(id, "uiMode", JValue::Int(ui_mode_type(vm)));
    vm.instance_field_set(id, "orientation", JValue::Int(orientation));
    vm.instance_field_set(id, "screenLayout", JValue::Int(if rtl { 128 } else { 64 }));
    Ok(JValue::Obj(id))
}

pub(super) fn direction(vm: &mut Vm, a: &[JValue]) -> R {
    let flags = vm
        .instance_field(a[0].as_obj(), "screenLayout")
        .unwrap_or(JValue::Int(0));
    Ok(JValue::Int(i32::from(flags.as_int() & 192 == 128)))
}

#[test]
fn activity_resolves_only_its_own_application() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let activity = alloc(&mut vm, "Landroid/app/Activity;", Native::Opaque).unwrap();
    let app = inv_virt(
        &mut vm,
        activity,
        "getApplication",
        "()Landroid/app/Application;",
        &[],
    )
    .unwrap();
    let name = context_get_package_name(&mut vm, &[]).unwrap();
    assert_eq!(
        package_context(&mut vm, &[app, name, JValue::Int(0)]).unwrap(),
        app
    );
    let other = vm.alloc_string("outside.package");
    assert!(package_context(&mut vm, &[app, other, JValue::Int(0)]).is_err());
}
