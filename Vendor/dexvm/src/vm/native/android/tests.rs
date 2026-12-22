//! Smoke tests for the android / androidx framework host shims.

use super::*;
use crate::context::Context;
use crate::permission::{FilesystemPermission, Permission};

fn with_denied_vm<T>(f: impl FnOnce(&mut Vm) -> T) -> T {
    let data = crate::test_fixture();
    let mut ctx = Context::new(&data).unwrap();
    f(ctx.vm())
}

#[test]
fn context_exposes_default_ui_mode() {
    with_denied_vm(|vm| {
        let context = opaque_inst(vm, "Landroid/app/Application;");
        let key = vm.alloc_string("uimode");
        let manager = vm
            .invoke_virtual_args(
                context,
                "getSystemService",
                "(Ljava/lang/String;)Ljava/lang/Object;",
                vec![key],
            )
            .unwrap();
        let result = vm
            .invoke_virtual_args(manager, "getCurrentModeType", "()I", vec![])
            .unwrap();
        assert_eq!(result, JValue::Int(1));
        vm.device.television = true;
        assert_eq!(
            vm.invoke_virtual_args(manager, "getCurrentModeType", "()I", vec![])
                .unwrap(),
            JValue::Int(4)
        );
    });
}

#[test]
fn activity_unwraps_to_a_stable_base_context() {
    with_denied_vm(|vm| {
        let class = vm.ensure_class_by_desc("Landroid/app/Activity;").unwrap();
        let activity = JValue::Obj(vm.alloc_instance(class).unwrap());
        let signature = "()Landroid/content/Context;";
        let base = vm
            .invoke_virtual_args(activity, "getBaseContext", signature, vec![])
            .unwrap();
        assert_eq!(
            vm.class_desc_str(vm.object_class(base).unwrap()),
            "android.content.Context"
        );
        assert_eq!(
            vm.invoke_virtual_args(activity, "getBaseContext", signature, vec![])
                .unwrap(),
            base
        );
    });
}

#[test]
fn package_queries_are_limited_to_the_guest() {
    with_denied_vm(|vm| {
        let context = opaque_inst(vm, "Landroid/app/Application;");
        let manager = vm
            .invoke_virtual_args(
                context,
                "getPackageManager",
                "()Landroid/content/pm/PackageManager;",
                vec![],
            )
            .unwrap();
        let package = vm
            .invoke_virtual_args(context, "getPackageName", "()Ljava/lang/String;", vec![])
            .unwrap();
        let signature = "(Ljava/lang/String;I)Landroid/content/pm/PackageInfo;";
        let info = vm
            .invoke_virtual_args(
                manager,
                "getPackageInfo",
                signature,
                vec![package, JValue::Int(0)],
            )
            .unwrap();
        let name = vm
            .instance_field_id(info.as_obj(), "packageName")
            .unwrap()
            .1;
        assert_eq!(vm.str_of_jvalue(name), vm.str_of_jvalue(package));
        let foreign = vm.alloc_string("example.other.package");
        let result = vm.invoke_virtual_args(
            manager,
            "getPackageInfo",
            signature,
            vec![foreign, JValue::Int(0)],
        );
        let Err(JvmError::Uncaught(error)) = result else {
            panic!("expected package lookup to fail")
        };
        assert_eq!(
            vm.class_desc_str(vm.arena.objects[error as usize].class),
            "android.content.pm.PackageManager$NameNotFoundException"
        );
    });
}

#[test]
fn memory_info_reports_the_guest_budget_through_android_context() {
    with_denied_vm(|vm| {
        let context = opaque_inst(vm, "Landroid/app/Application;");
        let key = vm.alloc_string("activity");
        let manager = vm
            .invoke_virtual_args(
                context,
                "getSystemService",
                "(Ljava/lang/String;)Ljava/lang/Object;",
                vec![key],
            )
            .unwrap();
        let class = vm
            .ensure_class_by_desc("Landroid/app/ActivityManager$MemoryInfo;")
            .unwrap();
        let info = vm.alloc_instance(class).unwrap();
        vm.arena.limits.bytes = 8 * 1024 * 1024;
        let remaining = vm.arena.remaining_charged_bytes();
        vm.invoke_virtual_args(
            manager,
            "getMemoryInfo",
            "(Landroid/app/ActivityManager$MemoryInfo;)V",
            vec![JValue::Obj(info)],
        )
        .unwrap();
        assert_eq!(
            vm.instance_field_id(info, "totalMem").unwrap().1,
            JValue::Long(8 * 1024 * 1024)
        );
        assert_eq!(
            vm.instance_field_id(info, "availMem").unwrap().1,
            JValue::Long(remaining as i64)
        );
        assert_eq!(
            vm.instance_field_id(info, "lowMemory").unwrap().1,
            JValue::Int(0)
        );
    });
}

#[test]
fn shared_preferences_roundtrip() {
    with_vm(|vm| {
        let ctx = opaque_inst(vm, "Landroid/content/Context;");
        let name = vm.alloc_string("prefs");
        let prefs = context_get_shared_prefs(vm, &[ctx, name, JValue::Int(0)]).unwrap();
        assert!(matches!(
            payload(vm, prefs),
            Some(Native::SharedPreferences(name)) if name == "prefs"
        ));

        let key = vm.alloc_string("pref_key");
        let def = JValue::Int(1);
        let got = shared_prefs_get_boolean(vm, &[prefs, key, def]).unwrap();
        assert_eq!(got, JValue::Int(1));

        let editor = shared_prefs_edit(vm, &[prefs]).unwrap();
        editor_put_boolean(vm, &[editor, key, JValue::Int(0)]).unwrap();
        editor_apply(vm, &[editor]).unwrap();
        let Err(NatErr::Throw(error)) = shared_prefs_get_long(vm, &[prefs, key, JValue::Long(42)])
        else {
            panic!("wrong-type reads must throw");
        };
        assert_eq!(
            vm.class_desc_str(vm.arena.objects[error as usize].class),
            "java.lang.ClassCastException"
        );
        let got = shared_prefs_get_boolean(vm, &[prefs, key, def]).unwrap();
        assert_eq!(got, JValue::Int(0));
    });
}

#[test]
fn shared_preferences_track_in_memory_changes_without_listeners() {
    with_denied_vm(|vm| {
        let context = opaque_inst(vm, "Landroid/content/Context;");
        let name = vm.alloc_string("prefs");
        let prefs = context_get_shared_prefs(vm, &[context, name, JValue::Int(0)]).unwrap();
        assert!(vm.shared_preferences_path.is_none());
        assert!(vm.preference_listeners.is_empty());
        let key = vm.alloc_string("count");
        let editor = shared_prefs_edit(vm, &[prefs]).unwrap();

        editor_put_int(vm, &[editor, key, JValue::Int(1)]).unwrap();
        editor_apply(vm, &[editor]).unwrap();
        assert!(std::mem::take(&mut vm.preferences_dirty));
        assert_eq!(
            vm.shared_preferences["prefs"]["count"],
            PreferenceValue::Int(1)
        );

        // Rewriting the same value or reverting to it within one edit is not dirty.
        editor_put_int(vm, &[editor, key, JValue::Int(1)]).unwrap();
        editor_apply(vm, &[editor]).unwrap();
        assert!(!vm.preferences_dirty);
        editor_put_int(vm, &[editor, key, JValue::Int(2)]).unwrap();
        editor_put_int(vm, &[editor, key, JValue::Int(1)]).unwrap();
        assert_eq!(editor_commit(vm, &[editor]).unwrap(), JValue::Int(1));
        assert!(!vm.preferences_dirty);

        let removal = shared_prefs_edit(vm, &[prefs]).unwrap();
        editor_remove(vm, &[removal, key]).unwrap();
        editor_apply(vm, &[removal]).unwrap();
        assert!(std::mem::take(&mut vm.preferences_dirty));
        assert!(!vm.shared_preferences["prefs"].contains_key("count"));
        editor_remove(vm, &[removal, key]).unwrap();
        editor_apply(vm, &[removal]).unwrap();
        assert!(!vm.preferences_dirty);

        let clearing = shared_prefs_edit(vm, &[prefs]).unwrap();
        editor_clear(vm, &[clearing]).unwrap();
        editor_apply(vm, &[clearing]).unwrap();
        assert!(!vm.preferences_dirty);
        editor_put_int(vm, &[editor, key, JValue::Int(1)]).unwrap();
        editor_apply(vm, &[editor]).unwrap();
        assert!(std::mem::take(&mut vm.preferences_dirty));
        editor_clear(vm, &[clearing]).unwrap();
        editor_apply(vm, &[clearing]).unwrap();
        assert!(vm.preferences_dirty);
        assert!(vm.shared_preferences["prefs"].is_empty());
    });
}

#[test]
fn shared_preferences_get_all_returns_boxed_snapshot_without_filesystem_access() {
    with_denied_vm(|vm| {
        let context = opaque_inst(vm, "Landroid/content/Context;");
        let name = vm.alloc_string("prefs");
        let prefs = context_get_shared_prefs(vm, &[context, name, JValue::Int(0)]).unwrap();
        let other = vm.alloc_string("other");
        context_get_shared_prefs(vm, &[context, other, JValue::Int(0)]).unwrap();
        vm.shared_preferences
            .get_mut("other")
            .unwrap()
            .insert("private".into(), PreferenceValue::Int(9));
        let values = vm.shared_preferences.get_mut("prefs").unwrap();
        values.insert("bool".into(), PreferenceValue::Bool(true));
        values.insert("text".into(), PreferenceValue::String("hello".into()));
        values.insert("int".into(), PreferenceValue::Int(3));
        values.insert("long".into(), PreferenceValue::Long(i64::MAX));
        values.insert("float".into(), PreferenceValue::Float(1.5));

        let map = vm
            .invoke_virtual_args(prefs, "getAll", "()Ljava/util/Map;", vec![])
            .unwrap();
        vm.shared_preferences.get_mut("prefs").unwrap().clear();
        let Some(Native::Map(entries)) = payload(vm, map) else {
            panic!("expected map")
        };
        assert_eq!(entries.len(), 5);
        for &(key, value) in entries {
            match (payload(vm, key), payload(vm, value)) {
                (Some(Native::Str(key)), Some(Native::BoolBox(true))) if key == "bool" => (),
                (Some(Native::Str(key)), Some(Native::Str(value)))
                    if key == "text" && value == "hello" =>
                {
                    ()
                }
                (Some(Native::Str(key)), Some(Native::IntBox(3))) if key == "int" => (),
                (Some(Native::Str(key)), Some(Native::LongBox(i64::MAX))) if key == "long" => (),
                (Some(Native::Str(key)), Some(Native::FloatBox(value)))
                    if key == "float" && *value == 1.5 =>
                {
                    ()
                }
                _ => panic!("unexpected preference entry"),
            }
        }
        let empty = vm
            .invoke_virtual_args(prefs, "getAll", "()Ljava/util/Map;", vec![])
            .unwrap();
        assert!(matches!(payload(vm, empty), Some(Native::Map(entries)) if entries.is_empty()));
    });
}

#[test]
fn shared_preferences_persist_without_guest_filesystem_permission() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    static SEQ: AtomicUsize = AtomicUsize::new(0);
    let data = crate::test_fixture();
    let root = std::env::temp_dir().join(format!(
        "dexvm-prefs-test-{}-{}",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    let path = root.join("preferences.bin");

    {
        let mut ctx = Context::new(&data).unwrap();
        ctx.set_shared_preferences_path(&path);
        let vm = ctx.vm();
        let context = opaque_inst(vm, "Landroid/content/Context;");
        let name = vm.alloc_string("persistent");
        let prefs = context_get_shared_prefs(vm, &[context, name, JValue::Int(0)]).unwrap();
        let key = vm.alloc_string("answer");
        let editor = shared_prefs_edit(vm, &[prefs]).unwrap();
        editor_put_int(vm, &[editor, key, JValue::Int(42)]).unwrap();
        assert_eq!(editor_commit(vm, &[editor]).unwrap(), JValue::Int(1));
        let apply_key = vm.alloc_string("applied");
        let apply_value = vm.alloc_string("saved");
        let editor = shared_prefs_edit(vm, &[prefs]).unwrap();
        editor_put_string(vm, &[editor, apply_key, apply_value]).unwrap();
        editor_apply(vm, &[editor]).unwrap();
        assert!(path.is_file());
        assert!(!ctx.has_permission(&Permission::Filesystem(FilesystemPermission::Any)));
    }

    {
        let mut ctx = Context::new(&data).unwrap();
        ctx.set_shared_preferences_path(&path);
        let vm = ctx.vm();
        let context = opaque_inst(vm, "Landroid/content/Context;");
        let name = vm.alloc_string("persistent");
        let prefs = context_get_shared_prefs(vm, &[context, name, JValue::Int(0)]).unwrap();
        let key = vm.alloc_string("answer");
        assert_eq!(
            shared_prefs_get_int(vm, &[prefs, key, JValue::Int(-1)]).unwrap(),
            JValue::Int(42)
        );
        let apply_key = vm.alloc_string("applied");
        let default = vm.alloc_string("missing");
        let saved = shared_prefs_get_string(vm, &[prefs, apply_key, default]).unwrap();
        assert_eq!(jstr(vm, saved).unwrap(), "saved");
    }

    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn androidx_preferences_stub() {
    use crate::vm::native::androidx::preference::{prefs_obj, prefs_set};
    with_vm(|vm| {
        let pref = alloc(vm, "Landroidx/preference/Preference;", Native::Opaque).unwrap();
        assert!(prefs_obj(vm, &[pref]).unwrap().is_null());
        let key = vm.alloc_string("key");
        assert!(prefs_set(vm, &[pref, key]).unwrap().is_null());
        assert!(matches!(payload(vm, pref), Some(Native::Preference { .. })));
        let ctx = prefs_ctx(vm, &[]).unwrap();
        assert!(matches!(payload(vm, ctx), Some(Native::Opaque)));
    });
}

#[test]
fn file_operations_enforce_scoped_permissions() {
    with_denied_vm(|vm| {
        let path = format!("{}/permission-test", vm.cache_root_path());
        let file = alloc(vm, "Ljava/io/File;", Native::File { path: path.clone() }).unwrap();

        assert!(matches!(file_exists(vm, &[file]), Err(NatErr::Throw(_))));
        assert!(matches!(file_mkdirs(vm, &[file]), Err(NatErr::Throw(_))));

        vm.perms
            .grant(Permission::Filesystem(FilesystemPermission::Path(
                path.clone(),
            )));
        assert_eq!(file_mkdirs(vm, &[file]).unwrap(), JValue::Int(1));
        assert_eq!(file_exists(vm, &[file]).unwrap(), JValue::Int(1));
        std::fs::remove_dir(path).unwrap();
    });
}

#[test]
fn private_files_survive_vm_recreation_and_stay_scoped_and_bounded() {
    let base = std::env::temp_dir().join(format!(
        "dexvm-private-files-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos(),
    ));
    let package = base.join("package");
    let root = package.to_str().unwrap();
    let file = package.join("value");
    let path = file.to_str().unwrap();
    let mut first = crate::Context::new_with(&crate::test_fixture(), Default::default()).unwrap();
    first.set_private_files_directory(root).unwrap();
    context_get_files_dir(first.vm(), &[]).unwrap();
    let cache = context_get_cache_dir(first.vm(), &[]).unwrap();
    assert_eq!(file_exists(first.vm(), &[cache]).unwrap(), JValue::Int(1));
    assert!(package.join("cache").is_dir());
    super::super::private_files::write(first.vm(), path, 3, || std::fs::write(&file, b"one"))
        .unwrap()
        .unwrap();
    let denied = super::super::private_files::write(first.vm(), path, 9 * 1024 * 1024, || {
        std::fs::write(&file, b"overwritten")
    })
    .unwrap();
    assert!(denied.is_err());
    drop(first);

    let mut fresh = crate::Context::new_with(&crate::test_fixture(), Default::default()).unwrap();
    fresh.set_private_files_directory(root).unwrap();
    let guest_file = alloc(
        fresh.vm(),
        "Ljava/io/File;",
        Native::File { path: path.into() },
    )
    .unwrap();
    assert_eq!(
        file_length(fresh.vm(), &[guest_file]).unwrap(),
        JValue::Long(3)
    );
    let timestamp = JValue::Long(1_600_000_000_000);
    assert_eq!(
        inv_virt(
            fresh.vm(),
            guest_file,
            "setLastModified",
            "(J)Z",
            &[timestamp]
        )
        .unwrap(),
        JValue::Int(1)
    );
    assert!(inv_virt(
        fresh.vm(),
        guest_file,
        "setLastModified",
        "(J)Z",
        &[JValue::Long(-1)]
    )
    .is_err());
    assert_eq!(
        file_last_modified(fresh.vm(), &[guest_file]).unwrap(),
        timestamp
    );
    assert_eq!(std::fs::read(&file).unwrap(), b"one");

    let text = new_str(fresh.vm(), "é");
    let write = |vm: &mut Vm| {
        vm.invoke_static(
            "Lkotlin/io/FilesKt;",
            "writeText$default",
            "(Ljava/io/File;Ljava/lang/String;Ljava/nio/charset/Charset;ILjava/lang/Object;)V",
            vec![guest_file, text, JValue::Null, JValue::Int(2), JValue::Null],
        )
    };
    write(fresh.vm()).unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), "é".as_bytes());

    let other = base.join("other");
    fresh
        .set_private_files_directory(other.to_str().unwrap())
        .unwrap();
    assert!(inv_virt(
        fresh.vm(),
        guest_file,
        "setLastModified",
        "(J)Z",
        &[timestamp]
    )
    .is_err());
    assert!(write(fresh.vm()).is_err());
    assert!(matches!(
        file_exists(fresh.vm(), &[guest_file]),
        Err(NatErr::Throw(_))
    ));
    let unscoped = base.join("outside");
    let unscoped = alloc(
        fresh.vm(),
        "Ljava/io/File;",
        Native::File {
            path: unscoped.to_str().unwrap().into(),
        },
    )
    .unwrap();
    assert!(matches!(
        file_create_new_file(fresh.vm(), &[unscoped]),
        Err(NatErr::Throw(_))
    ));
    std::fs::remove_dir_all(base).unwrap();
}

#[test]
fn file_table_marks_create_temp_file_static() {
    let entry = crate::vm::native::java::FILE_TABLE
        .iter()
        .flat_map(|t| t.iter())
        .find(|e| e.class == "Ljava/io/File;" && e.name == "createTempFile")
        .unwrap();
    assert!(!entry.instance);
}

#[test]
fn android_base64_flags_and_static_registration() {
    with_vm(|vm| {
        let input = alloc_arr(vm, "B", 3, || ArrayData::Byte(vec![-5, -1, -17])).unwrap();
        let encoded = base64_encode_to_string(vm, &[input, JValue::Int(8 | 2 | 1)]).unwrap();
        assert_eq!(jstr(vm, encoded).unwrap(), "-__v");

        let text = vm.alloc_string("-__v");
        let decoded = base64_decode(vm, &[text, JValue::Int(8)]).unwrap();
        assert_eq!(bytes_of(vm, decoded).unwrap(), vec![0xfb, 0xff, 0xef]);
    });

    for (class, name) in [
        ("Landroid/util/Base64;", "decode"),
        ("Landroid/util/Base64;", "encodeToString"),
        ("Landroid/os/SystemClock;", "elapsedRealtime"),
    ] {
        let entry = ANDROID_TABLE
            .iter()
            .find(|entry| entry.class == class && entry.name == name)
            .unwrap();
        assert!(!entry.instance, "{class}->{name} must be static");
    }
}

#[test]
fn bundle_arguments_preserve_type_and_are_scoped_to_the_instance() {
    with_vm(|vm| {
        let class = vm.ensure_class_by_desc("Landroid/os/Bundle;").unwrap();
        let first = JValue::Obj(vm.alloc_instance(class).unwrap());
        let second = JValue::Obj(vm.alloc_instance(class).unwrap());
        for bundle in [first, second] {
            vm.invoke_virtual_args(bundle, "<init>", "()V", vec![])
                .unwrap();
        }
        let key = new_str(vm, "episode");
        let equal_key = new_str(vm, "episode");
        vm.invoke_virtual_args(
            first,
            "putInt",
            "(Ljava/lang/String;I)V",
            vec![key, JValue::Int(7)],
        )
        .unwrap();
        let read = |vm: &mut Vm, bundle| {
            vm.invoke_virtual_args(
                bundle,
                "getInt",
                "(Ljava/lang/String;I)I",
                vec![equal_key, JValue::Int(-1)],
            )
            .unwrap()
        };
        assert_eq!(read(vm, first), JValue::Int(7));
        assert_eq!(read(vm, second), JValue::Int(-1));
        vm.invoke_virtual_args(
            first,
            "putBoolean",
            "(Ljava/lang/String;Z)V",
            vec![key, JValue::Int(1)],
        )
        .unwrap();
        assert_eq!(read(vm, first), JValue::Int(-1));
        assert_eq!(
            vm.invoke_virtual_args(first, "getBoolean", "(Ljava/lang/String;)Z", vec![key])
                .unwrap(),
            JValue::Int(1)
        );
        for target in [second, first, first] {
            vm.invoke_virtual_args(target, "remove", "(Ljava/lang/String;)V", vec![equal_key])
                .unwrap();
            assert_eq!(
                vm.invoke_virtual(first, "size", "()I").unwrap(),
                JValue::Int(i32::from(target == second))
            );
        }
    });
}

#[test]
fn android_base64_matches_device_for_both_inputs() {
    with_vm(|vm| {
        for (text, flags, expected) in [
            ("Z#g==!", 0, Some(vec![102])),
            ("Zh==", 0, Some(vec![102])),
            ("ab!c", 0, Some(vec![105, 183])),
            ("Y-W_Jj", 0, Some(vec![97, 98, 99])),
            ("Y-W_Jj", 8, Some(vec![99, 229, 191, 38])),
            ("...", 0, Some(vec![])),
            ("-w==", 8, Some(vec![251])),
            ("-w==", 0, None),
            ("Zg=", 0, None),
            ("Zg===", 0, None),
            ("Zg==YQ==", 0, None),
            ("A", 0, None),
        ] {
            let string = vm.alloc_string(text);
            let bytes = alloc_arr(vm, "B", text.len(), || {
                ArrayData::Byte(text.bytes().map(|b| b as i8).collect())
            })
            .unwrap();
            for result in [
                base64_decode(vm, &[string, JValue::Int(flags)]),
                base64_decode_bytes(vm, &[bytes, JValue::Int(flags)]),
            ] {
                match &expected {
                    Some(want) => assert_eq!(&bytes_of(vm, result.unwrap()).unwrap(), want),
                    None => assert!(matches!(result, Err(NatErr::Throw(_))), "{text}"),
                }
            }
        }
    });
}

#[test]
fn key_authentication_requirement_is_snapshotted_and_enforced() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let builder = opaque_object(
        &mut vm,
        "Landroid/security/keystore/KeyGenParameterSpec$Builder;",
    )
    .unwrap();
    let generator = opaque_object(&mut vm, "Ljava/security/KeyPairGenerator;").unwrap();
    let build = |vm: &mut Vm, flag| {
        assert_eq!(
            inv_virt(
                vm,
                builder,
                "setUserAuthenticationRequired",
                "(Z)Landroid/security/keystore/KeyGenParameterSpec$Builder;",
                &[JValue::Int(flag)]
            )
            .unwrap(),
            builder
        );
        inv_virt(
            vm,
            builder,
            "build",
            "()Landroid/security/keystore/KeyGenParameterSpec;",
            &[],
        )
        .unwrap()
    };
    let required = build(&mut vm, 1);
    let optional = build(&mut vm, 0);
    for (spec, flag) in [(required, 1), (optional, 0)] {
        assert_eq!(
            inv_virt(&mut vm, spec, "isUserAuthenticationRequired", "()Z", &[]).unwrap(),
            JValue::Int(flag)
        );
        assert_eq!(
            inv_virt(
                &mut vm,
                generator,
                "initialize",
                "(Ljava/security/spec/AlgorithmParameterSpec;)V",
                &[spec]
            )
            .is_err(),
            flag != 0
        );
    }
}
