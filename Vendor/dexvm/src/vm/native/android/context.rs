//! Guest Context, package metadata, and environment-derived resources.

use super::*;

pub(crate) fn prefs_ctx(vm: &mut Vm, _args: &[JValue]) -> R {
    opaque_object(vm, "Landroid/content/Context;")
}

pub(super) fn context_wrapper_init(vm: &mut Vm, args: &[JValue]) -> R {
    if let JValue::Obj(wrapper) = args[0] {
        vm.instance_field_set(wrapper, "mBase", args[1]);
        Ok(JValue::Null)
    } else {
        Err(npe(vm))
    }
}

pub(super) fn context_wrapper_base(vm: &mut Vm, args: &[JValue]) -> R {
    let JValue::Obj(wrapper) = args[0] else {
        return Err(npe(vm));
    };
    if let Some((_, base)) = vm
        .instance_field_id(wrapper, "mBase")
        .filter(|(_, base)| !base.is_null_ref())
    {
        return Ok(base);
    }
    // Platform-created wrappers have a base Context, not another application wrapper.
    let base = prefs_ctx(vm, &[])?;
    vm.instance_field_set(wrapper, "mBase", base);
    Ok(base)
}

#[test]
fn application_lookup_is_scoped_to_the_current_vm() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let app = vm
        .invoke_static(
            "Landroid/app/ActivityThread;",
            "currentApplication",
            "()Landroid/app/Application;",
            vec![],
        )
        .unwrap();
    assert_eq!(app, application_context(&mut vm, &[]).unwrap());
    assert_eq!(
        vm.invoke_virtual_args(
            app,
            "getApplicationContext",
            "()Landroid/content/Context;",
            vec![]
        )
        .unwrap(),
        app
    );
}
/// A configured package keeps its cache inside its existing storage quota.
pub(crate) fn context_get_cache_dir(vm: &mut Vm, _args: &[JValue]) -> R {
    if let Some(root) = &vm.private_files_root {
        let path = format!("{root}/cache");
        private_files::write(vm, &path, 0, || std::fs::create_dir_all(&path))?
            .map_err(|error| ioe(vm, error.to_string()))?;
        return alloc(vm, "Ljava/io/File;", Native::File { path });
    }
    let path = vm.cache_root_path().to_string();
    alloc(vm, "Ljava/io/File;", Native::File { path })
}

pub(super) fn context_get_files_dir(vm: &mut Vm, _args: &[JValue]) -> R {
    let path = vm
        .private_files_root
        .clone()
        .ok_or_else(|| uoe(vm, "host did not configure package-private files"))?;
    private_files::write(vm, &path, 0, || std::fs::create_dir_all(&path))?
        .map_err(|error| ioe(vm, error.to_string()))?;
    alloc(vm, "Ljava/io/File;", Native::File { path })
}
pub(crate) fn context_get_package_name(vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(new_str(vm, "dexvm.extension"))
}
/// `ContextWrapper.getExternalCacheDir() -> File`: a real per-VM host dir.
pub(super) fn context_wrapper_external_cache_dir(vm: &mut Vm, _args: &[JValue]) -> R {
    let path = std::path::Path::new(vm.cache_root_path())
        .join("external")
        .to_string_lossy()
        .into_owned();
    alloc(vm, "Ljava/io/File;", Native::File { path })
}

pub(super) fn context_wrapper_application_info(vm: &mut Vm, _args: &[JValue]) -> R {
    let class = vm
        .ensure_class_by_desc("Landroid/content/pm/ApplicationInfo;")
        .map_err(nat_fatal)?;
    let info = vm.alloc_instance(class).map_err(nat_fatal)?;
    let package = context_get_package_name(vm, &[])?;
    vm.instance_field_set(info, "packageName", package);
    if let Some(directory) = vm.private_files_root.clone() {
        let directory = new_str(vm, &directory);
        vm.instance_field_set(info, "dataDir", directory);
    }
    Ok(JValue::Obj(info))
}

pub(super) fn context_package_manager(vm: &mut Vm, _args: &[JValue]) -> R {
    opaque_object(vm, "Landroid/content/pm/PackageManager;")
}

pub(super) fn check_own_package(vm: &mut Vm, value: JValue) -> Result<JValue, NatErr> {
    let own = context_get_package_name(vm, &[])?;
    if jstr(vm, value)? != jstr(vm, own)? {
        return Err(guest_exception(
            vm,
            "Landroid/content/pm/PackageManager$NameNotFoundException;",
            "package is outside the guest context",
        ));
    }
    Ok(own)
}

pub(super) fn application_label(vm: &mut Vm, _args: &[JValue]) -> R {
    let name = vm
        .read_resource("manifest.json")
        .map_err(nat_fatal)?
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .and_then(|manifest| manifest["name"].as_str().map(str::to_owned));
    match name {
        Some(name) => Ok(vm.alloc_owned_string(name)),
        None => context_get_package_name(vm, &[]),
    }
}

pub(super) fn package_info(vm: &mut Vm, args: &[JValue]) -> R {
    let package = check_own_package(vm, args[1])?;
    let application = context_wrapper_application_info(vm, &[])?;
    let class = vm
        .ensure_class_by_desc("Landroid/content/pm/PackageInfo;")
        .map_err(nat_fatal)?;
    let info = vm.alloc_instance(class).map_err(nat_fatal)?;
    vm.instance_field_set(info, "packageName", package);
    vm.instance_field_set(info, "applicationInfo", application);
    if let Some(version) = vm
        .read_resource("manifest.json")
        .map_err(nat_fatal)?
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .and_then(|manifest| manifest["version"].as_i64())
        .and_then(|version| i32::try_from(version).ok())
    {
        let name = new_str(vm, &version.to_string());
        vm.instance_field_set(info, "versionCode", JValue::Int(version));
        vm.instance_field_set(info, "versionName", name);
    }
    Ok(JValue::Obj(info))
}

pub(super) fn package_long_version_code(vm: &mut Vm, args: &[JValue]) -> R {
    let JValue::Obj(info) = args[0] else {
        return Err(npe(vm));
    };
    let version = vm
        .instance_field_id(info, "versionCode")
        .map_or(0, |(_, value)| value.as_int());
    Ok(JValue::Long(i64::from(version)))
}

pub(super) fn package_has_system_feature(vm: &mut Vm, args: &[JValue]) -> R {
    let supported = match jstr(vm, args[1])?.as_str() {
        "android.software.leanback" | "android.hardware.type.television" => vm.device.television,
        "android.hardware.touchscreen" => vm.device.touchscreen,
        _ => false,
    };
    Ok(JValue::Int(i32::from(supported)))
}

#[test]
fn audio_activity_reads_fresh_environment_state_and_refuses_missing_state() {
    use std::sync::Arc;
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    vm.browser = Some(std::rc::Rc::new(|_| {
        panic!("browser is not audio authority")
    }));
    let service = vm.alloc_string("audio");
    let lookup = |vm: &mut Vm| context_system_service(vm, &[JValue::Null, service]).unwrap();
    assert!(lookup(&mut vm).is_null_ref());
    vm.environment = Some(Arc::new(|envelope| {
        assert_eq!(envelope["command"], serde_json::json!({"op":"musicActive"}));
        Ok(serde_json::json!({"value":true}))
    }));
    let manager = lookup(&mut vm);
    assert!(!manager.is_null_ref());
    let active = |vm: &mut Vm| vm.invoke_virtual(manager, "isMusicActive", "()Z");
    assert_eq!(active(&mut vm).unwrap(), JValue::Int(1));
    vm.environment = Some(Arc::new(|_| Ok(serde_json::json!({"value":false}))));
    assert_eq!(active(&mut vm).unwrap(), JValue::Int(0));
    vm.environment = Some(Arc::new(|_| Ok(serde_json::json!({"value":0}))));
    assert!(active(&mut vm).is_err());
    vm.environment = Some(Arc::new(|_| Err("no audio source".into())));
    let error = active(&mut vm).unwrap_err();
    vm.record_failure(&error);
    assert_eq!(
        vm.execution.failure.get(),
        Some(crate::vm::execution::Fault::EnvironmentUnavailable)
    );
    vm.environment = None;
    assert!(active(&mut vm).is_err());
}

pub(super) fn step_player_volume(vm: &mut Vm, a: &[JValue]) -> R {
    // STREAM_MUSIC only. FLAG_SHOW_UI is advisory; no system mixer or ringer access.
    let step = a[2].as_int();
    if a[1].as_int() != 3 || !matches!(step, -1 | 1) || !matches!(a[3].as_int(), 0 | 1) {
        return Err(uoe(vm, "only relative music volume steps are supported"));
    }
    let reply =
        crate::vm::browser::request(vm, serde_json::json!({"op":"playerVolumeStep","step":step}))?;
    if reply["accepted"] != true {
        return Err(uoe(vm, "no authorized player"));
    }
    Ok(JValue::Null)
}

pub(super) fn music_active(vm: &mut Vm, _: &[JValue]) -> R {
    let response = crate::vm::browser::request(vm, serde_json::json!({"op":"musicActive"}))?;
    let Some(active) = response["value"].as_bool() else {
        let error = guest_exception(
            vm,
            "Ljava/lang/IllegalStateException;",
            "audio activity unavailable",
        );
        return Err(vm.host_exception(error, crate::vm::execution::Fault::EnvironmentUnavailable));
    };
    Ok(JValue::Int(i32::from(active)))
}

pub(super) fn context_system_service(vm: &mut Vm, args: &[JValue]) -> R {
    match jstr(vm, args[1])?.as_str() {
        "input_method" => opaque_object(vm, "Landroid/view/inputmethod/InputMethodManager;"),
        "notification" => opaque_object(vm, "Landroid/app/NotificationManager;"),
        "clipboard" => clipboard::service(vm),
        "activity" => opaque_object(vm, "Landroid/app/ActivityManager;"),
        "audio" if vm.environment.is_some() => opaque_object(vm, "Landroid/media/AudioManager;"),
        "connectivity" if vm.environment.is_some() => alloc(
            vm,
            "Landroid/net/ConnectivityManager;",
            Native::Map(Vec::new()),
        ),
        "window" => opaque_object(vm, "Landroid/view/WindowManager;"),
        "uimode" => opaque_object(vm, "Landroid/app/UiModeManager;"),
        _ => Ok(JValue::Null),
    }
}

pub(super) fn ui_mode_type(vm: &Vm) -> i32 {
    const NORMAL: i32 = 1;
    const TELEVISION: i32 = 4;
    if vm.device.television {
        TELEVISION
    } else {
        NORMAL
    }
}

pub(super) fn activity_manager_memory_info(vm: &mut Vm, args: &[JValue]) -> R {
    let JValue::Obj(info) = args[1] else {
        return Err(npe(vm));
    };
    // Report the guest's allocation budget, independent of host system RAM.
    let available = vm.arena.remaining_charged_bytes();
    let low = available == 0 || vm.execution.check_allocation(0).is_err();
    for (field, value) in [
        ("totalMem", JValue::Long(vm.arena.limits.bytes as i64)),
        ("availMem", JValue::Long(available as i64)),
        ("threshold", JValue::Long(0)),
        ("lowMemory", JValue::Int(i32::from(low))),
    ] {
        if !vm.instance_field_set(info, field, value) {
            return Err(iae(vm, "expected ActivityManager.MemoryInfo"));
        }
    }
    Ok(JValue::Null)
}
pub(super) fn resources_system(vm: &mut Vm, _args: &[JValue]) -> R {
    opaque_object(vm, "Landroid/content/res/Resources;")
}

pub(super) fn resources_display_metrics(vm: &mut Vm, _args: &[JValue]) -> R {
    let result = opaque_object(vm, "Landroid/util/DisplayMetrics;")?;
    let id = result.as_obj();
    if vm.environment.is_some() {
        let values = crate::vm::browser::request(vm, serde_json::json!({"op":"displayMetrics"}))?;
        for name in ["widthPixels", "heightPixels", "densityDpi"] {
            vm.instance_field_set(
                id,
                name,
                JValue::Int(
                    values[name]
                        .as_i64()
                        .and_then(|n| i32::try_from(n).ok())
                        .unwrap_or(0),
                ),
            );
        }
        for name in ["density", "scaledDensity", "xdpi", "ydpi"] {
            vm.instance_field_set(
                id,
                name,
                JValue::Float(values[name].as_f64().unwrap_or(0.0) as f32),
            );
        }
    } else {
        vm.instance_field_set(id, "density", JValue::Float(1.0));
        vm.instance_field_set(id, "scaledDensity", JValue::Float(1.0));
    }
    Ok(result)
}

#[test]
fn media_volume_only_forwards_relative_music_steps() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    vm.environment = Some(std::sync::Arc::new(|envelope| {
        assert_eq!(
            envelope["command"],
            serde_json::json!({"op":"playerVolumeStep","step":-1})
        );
        Ok(serde_json::json!({"accepted":true}))
    }));
    let service = vm.alloc_string("audio");
    let manager = context_system_service(&mut vm, &[JValue::Null, service]).unwrap();
    let change = |vm: &mut Vm, stream, step, flags| {
        vm.invoke_virtual_args(
            manager,
            "adjustStreamVolume",
            "(III)V",
            vec![JValue::Int(stream), JValue::Int(step), JValue::Int(flags)],
        )
    };
    change(&mut vm, 3, -1, 1).unwrap();
    assert!(change(&mut vm, 0, -1, 1).is_err());
    assert!(change(&mut vm, 3, 7, 1).is_err());
    assert!(change(&mut vm, 3, -1, 4).is_err());
    vm.environment = Some(std::sync::Arc::new(|_| {
        Ok(serde_json::json!({"accepted":false}))
    }));
    assert!(change(&mut vm, 3, 1, 0).is_err());
}
