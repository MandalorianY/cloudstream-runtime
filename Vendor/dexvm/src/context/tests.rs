use super::*;
use crate::vm::error::JvmError;
use crate::vm::object::Native;
use crate::vm::value::JValue;
use crate::vm::NatErr;

fn fixture() -> Vec<u8> {
    include_bytes!("../../../../Tests/Fixtures/runtime-fixture.dex").to_vec()
}

#[test]
fn resource_table_recovers_after_pressure_and_is_private_to_its_vm() {
    use std::{cell::Cell, rc::Rc};
    let bytes = include_bytes!("../../../../Tests/Fixtures/custom-settings.cs3");
    let program = PreparedProgram::load(bytes, &[]).unwrap();
    let denied = Rc::new(Cell::new(true));
    let check = denied.clone();
    let mut first = Context::from_prepared(&program, SandboxOptions::default()).unwrap();
    first.vm().execution.memory_pressure = Some(Rc::new(move |_| check.get()));
    assert!(first.vm().resource_table().is_err());
    denied.set(false);
    let table = first.vm().resource_table().unwrap().unwrap();
    assert!(table
        .identifiers
        .contains_key(&("layout".into(), "settings".into())));

    let mut second = Context::from_prepared(&program, SandboxOptions::default()).unwrap();
    second.vm().execution.memory_pressure = Some(Rc::new(|_| true));
    assert!(second.vm().resource_table().is_err());
}

#[test]
fn multidex_cross_dex_calls() {
    // classes.dex: m2.Base (superclass) + m2.Main; classes2.dex:
    // m2.Helper which extends Base. Exercises cross-dex class loading,
    // static/instance calls, static fields and superclass resolution.
    let data = include_bytes!("../../../../Tests/Fixtures/runtime-multidex.apk").to_vec();
    let mut ctx = Context::new_with(&data, SandboxOptions::allow_all()).unwrap();
    let v = ctx.call("Lm2/Main;", "run", &[]).unwrap();
    assert_eq!(v, JValue::Int(36));
    // the primary dex view is still the first file
    assert!(ctx.dex().strings.iter().any(|s| s == "Lm2/Base;"));
    // Helper must resolve from the secondary dex and inherit Base
    let v = ctx
        .call("Lm2/Helper;", "add", &[JValue::Int(5), JValue::Int(6)])
        .unwrap();
    assert_eq!(v, JValue::Int(11));
    let v = ctx.call("Lm2/Helper;", "VERSION", &[]).unwrap_err();
    assert!(matches!(v, JvmError::Resolution(_)));
}

#[test]
fn additional_apk_acts_as_boot_classpath() {
    fn must_not_override_bytecode(_vm: &mut Vm, _args: &[JValue]) -> Result<JValue, NatErr> {
        Ok(JValue::Int(999))
    }
    fn fill_missing_method(_vm: &mut Vm, _args: &[JValue]) -> Result<JValue, NatErr> {
        Ok(JValue::Int(123))
    }
    static NATIVE_FALLBACKS: &[NativeEntry] = &[
        NativeEntry {
            class: "Lm2/Helper;",
            name: "add",
            sig: "(II)I",
            instance: false,
            f: must_not_override_bytecode,
        },
        NativeEntry {
            class: "Lm2/Helper;",
            name: "hostFallback",
            sig: "()I",
            instance: false,
            f: fill_missing_method,
        },
    ];

    let app = crate::test_fixture();
    let library = include_bytes!("../../../../Tests/Fixtures/runtime-multidex.apk").to_vec();
    let mut ctx =
        Context::new_with_libraries(&app, &[library.as_slice()], SandboxOptions::allow_all())
            .unwrap();
    ctx.register_natives(&[NATIVE_FALLBACKS]).unwrap();

    let value = ctx
        .call("Lm2/Helper;", "add", &[JValue::Int(8), JValue::Int(9)])
        .unwrap();
    assert_eq!(value, JValue::Int(17));
    assert_eq!(
        ctx.call("Lm2/Helper;", "hostFallback", &[]).unwrap(),
        JValue::Int(123)
    );
    let vm = ctx.vm();
    let helper = vm.ensure_class_by_desc("Lm2/Helper;").unwrap();
    let method = vm.classes[helper as usize]
        .methods
        .iter()
        .find(|method| vm.str_of(method.name) == "add")
        .unwrap();
    assert!(method.native_key.is_none());
    assert!(method.code.is_some());
    // The application's primary DEX remains the public primary view.
    assert!(ctx
        .dex()
        .strings
        .iter()
        .any(|s| s == "Lapp/cloudstream/RuntimeFixture;"));
}

#[test]
fn deny_by_default() {
    let data = fixture();
    let ctx = Context::new(&data).unwrap();
    assert!(!ctx.has_permission(&Permission::Network(NetworkPermission::Any)));
    assert!(!ctx.has_permission(&Permission::Env));
}

#[test]
fn grant_revoke_has() {
    let data = fixture();
    let mut ctx = Context::new(&data).unwrap();
    ctx.grant(Permission::Network(NetworkPermission::Connect(
        "api.akuma.moe".into(),
    )));
    assert!(
        ctx.has_permission(&Permission::Network(NetworkPermission::Connect(
            "api.akuma.moe:443".into()
        )))
    );
    assert!(
        !ctx.has_permission(&Permission::Network(NetworkPermission::Connect(
            "evil.example:443".into()
        )))
    );
    ctx.revoke(&Permission::Network(NetworkPermission::Connect(
        "api.akuma.moe:443".into(),
    )));
    assert!(
        !ctx.has_permission(&Permission::Network(NetworkPermission::Connect(
            "api.akuma.moe:443".into()
        )))
    );
    ctx.grant(Permission::Network(NetworkPermission::Any));
    assert!(
        ctx.has_permission(&Permission::Network(NetworkPermission::Connect(
            "evil.example:443".into()
        )))
    );
}

#[test]
fn host_api_with_permission_check() {
    // Host API: a fake network call native that refuses to run unless
    // network access to the host is granted.
    fn fetch(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
        vm.check_permission(&Permission::Network(NetworkPermission::Connect(
            "api.akuma.moe".into(),
        )))
        .map_err(NatErr::Fatal)?;
        let s = match &vm.arena.objects[args[1].as_obj() as usize].native {
            Some(crate::vm::object::Native::Str(s)) => s.clone(),
            _ => String::new(),
        };
        Ok(vm.alloc_string(&format!("fake:body:{s}")))
    }
    let entry = NativeEntry {
        class: "Lcom/example/host/Api;",
        name: "fetch",
        sig: "(Ljava/lang/String;)Ljava/lang/String;",
        instance: false,
        f: fetch,
    };
    let data = fixture();
    let mut ctx = Context::new_with(&data, SandboxOptions::allow_all()).unwrap();
    ctx.register_native(entry).unwrap();
    // denv: deny network -> the native must fail
    ctx.revoke(&Permission::Network(NetworkPermission::Any));
    ctx.revoke(&Permission::Network(NetworkPermission::Connect(
        "api.akuma.moe".into(),
    )));
    assert!(ctx
        .vm()
        .check_permission(&Permission::Network(NetworkPermission::Connect(
            "api.akuma.moe".into()
        )))
        .is_err());
    ctx.grant(Permission::Network(NetworkPermission::Connect(
        "api.akuma.moe".into(),
    )));
    assert!(ctx
        .vm()
        .check_permission(&Permission::Network(NetworkPermission::Connect(
            "api.akuma.moe".into()
        )))
        .is_ok());
}

#[test]
fn native_tables_are_callable_only_in_the_registered_context() {
    fn ping(vm: &mut Vm, _args: &[JValue]) -> Result<JValue, NatErr> {
        Ok(vm.alloc_string("pong"))
    }
    static PING: &[NativeEntry] = &[NativeEntry {
        class: "Lcom/example/host/Ping;",
        name: "ping",
        sig: "()Ljava/lang/String;",
        instance: false,
        f: ping,
    }];
    let mut ctx = Context::new(&fixture()).unwrap();
    ctx.register_natives(&[PING]).unwrap();
    let mut other = Context::new(&fixture()).unwrap();
    assert!(other.call("Lcom/example/host/Ping;", "ping", &[]).is_err());
    let JValue::Obj(o) = ctx.call("Lcom/example/host/Ping;", "ping", &[]).unwrap() else {
        panic!("ping returned non-object");
    };
    let s = match &ctx.vm().arena.objects[o as usize].native {
        Some(Native::Str(s)) => s.clone(),
        _ => panic!("not a string"),
    };
    assert_eq!(s, "pong");
}

#[test]
fn per_context_natives_do_not_leak() {
    fn local(vm: &mut Vm, _args: &[JValue]) -> Result<JValue, NatErr> {
        Ok(vm.alloc_string("local"))
    }
    static LOCAL: &[NativeEntry] = &[NativeEntry {
        class: "Lcom/example/host/Local;",
        name: "probe",
        sig: "()Ljava/lang/String;",
        instance: false,
        f: local,
    }];
    let mut a = Context::new(&fixture()).unwrap();
    a.register_natives(&[LOCAL]).unwrap();
    let mut b = Context::new(&fixture()).unwrap();
    // a sees the native...
    a.call("Lcom/example/host/Local;", "probe", &[]).unwrap();
    // ...b (no registration) must not see it at all.
    assert!(matches!(
        b.call("Lcom/example/host/Local;", "probe", &[]),
        Err(JvmError::MissingClass(name)) if name == "Lcom/example/host/Local;"
    ));
}

#[test]
fn native_registered_after_class_loaded_patches_dispatch() {
    fn late(vm: &mut Vm, _args: &[JValue]) -> Result<JValue, NatErr> {
        Ok(vm.alloc_string("late"))
    }
    let entry = NativeEntry {
        class: "Lapp/cloudstream/RuntimeFixture;",
        name: "hostProbe",
        sig: "()Ljava/lang/String;",
        instance: false,
        f: late,
    };
    let mut ctx = Context::new(&fixture()).unwrap();
    // Load the fixture class first, then patch its dispatch table.
    ctx.call("Lapp/cloudstream/RuntimeFixture;", "fields", &[])
        .unwrap();
    ctx.register_native(entry).unwrap();
    let JValue::Obj(o) = ctx
        .call("Lapp/cloudstream/RuntimeFixture;", "hostProbe", &[])
        .unwrap()
    else {
        panic!("not an object");
    };
    let s = match &ctx.vm().arena.objects[o as usize].native {
        Some(Native::Str(s)) => s.clone(),
        _ => panic!("not a string"),
    };
    assert_eq!(s, "late");
}

#[test]
fn host_native_fatal_error_propagates() {
    fn boom(_vm: &mut Vm, _args: &[JValue]) -> Result<JValue, NatErr> {
        Err(NatErr::Fatal(JvmError::Fatal("boom".into())))
    }
    let entry = NativeEntry {
        class: "Lcom/example/host/Boom;",
        name: "fail",
        sig: "()V",
        instance: false,
        f: boom,
    };
    let mut ctx = Context::new(&fixture()).unwrap();
    ctx.register_native(entry).unwrap();
    assert!(matches!(
        ctx.call("Lcom/example/host/Boom;", "fail", &[]),
        Err(JvmError::Fatal(m)) if m == "boom"
    ));
}

#[test]
fn bad_archive() {
    let err = match Context::new(b"not a dex or zip at all") {
        Ok(_) => panic!("expected error"),
        Err(e) => e,
    };
    assert!(matches!(
        err,
        ContextError::Dex(_) | ContextError::BadArchive(_)
    ));
    assert!(!err.to_string().is_empty());
}

#[test]
fn seed_preferences_is_memory_only_and_silent() {
    let data = include_bytes!("../../../../Tests/Fixtures/runtime-multidex.apk").to_vec();
    let mut ctx = Context::new(&data).unwrap();
    let mut values = std::collections::HashMap::new();
    values.insert(
        "display_mode".to_string(),
        PreferenceValue::String("vertical".to_string()),
    );
    let notified = std::rc::Rc::new(std::cell::Cell::new(0usize));
    let notified_ref = notified.clone();
    ctx.on_update_settings(move |_, _| {
        notified_ref.set(notified_ref.get() + 1);
    });

    // No persistence path is configured, so seeding must not touch disk
    // and must not notify the host callback.
    ctx.seed_preferences("source_123", &values);
    assert_eq!(
        ctx.get_settings("source_123").get("display_mode"),
        Some(&PreferenceValue::String("vertical".to_string()))
    );
    assert_eq!(notified.get(), 0);
    assert_eq!(ctx.preference_file_names(), vec!["source_123".to_string()]);

    // update_setting still notifies the host callback.
    ctx.update_setting("source_123", "mode", PreferenceValue::Int(7))
        .unwrap();
    assert_eq!(notified.get(), 1);
}

#[cfg(feature = "android")]
#[test]
fn preference_definitions_expose_kind_entries_and_defaults() {
    let data = crate::test_fixture();
    let mut ctx = Context::new_with(&data, SandboxOptions::allow_all()).unwrap();
    let vm = ctx.vm();
    fn str_obj(vm: &mut Vm, s: &str) -> JValue {
        vm.alloc_string(s)
    }
    fn pref(vm: &mut Vm, desc: &str) -> u32 {
        vm.ensure_class_by_desc(desc).unwrap()
    }

    let list_cls = pref(vm, "Landroidx/preference/ListPreference;");
    let multi_cls = pref(vm, "Landroidx/preference/MultiSelectListPreference;");
    let switch_cls = pref(vm, "Landroidx/preference/SwitchPreferenceCompat;");
    let screen_cls = pref(vm, "Landroidx/preference/PreferenceScreen;");
    let domain_key = str_obj(vm, "domain");
    let domain_title = str_obj(vm, "Chọn tên miền");
    let domain_default = str_obj(vm, "a.net");
    let domain_entries = vec![str_obj(vm, "Domain A"), str_obj(vm, "Domain B")];
    let domain_values = vec![str_obj(vm, "a.net"), str_obj(vm, "b.net")];
    let genres_key = str_obj(vm, "genres");
    let genres_title = str_obj(vm, "Genres");
    let genres_entries = vec![str_obj(vm, "Action"), str_obj(vm, "Drama")];
    let genres_values = vec![str_obj(vm, "action"), str_obj(vm, "drama")];
    let genres_default = str_obj(vm, "action");
    let genres_default2 = str_obj(vm, "drama");
    let blur_key = str_obj(vm, "blur");
    let blur_title = str_obj(vm, "Blur covers");
    let screen_title = str_obj(vm, "Settings");

    let list = vm.arena.alloc(
        list_cls,
        Vec::new(),
        Some(Native::Preference {
            key: Some(domain_key),
            title: Some(domain_title),
            summary: None,
            default_value: domain_default,
            enabled: true,
            visible: true,
            options: Box::new(crate::vm::object::PreferenceOptions {
                entries: domain_entries,
                entry_values: domain_values,
                ..Default::default()
            }),
        }),
    );
    let set = vm.arena.alloc(
        0,
        Vec::new(),
        Some(Native::Set(vec![genres_default, genres_default2])),
    );
    let multi = vm.arena.alloc(
        multi_cls,
        Vec::new(),
        Some(Native::Preference {
            key: Some(genres_key),
            title: Some(genres_title),
            summary: None,
            default_value: JValue::Obj(set),
            enabled: true,
            visible: true,
            options: Box::new(crate::vm::object::PreferenceOptions {
                entries: genres_entries,
                entry_values: genres_values,
                ..Default::default()
            }),
        }),
    );
    let switch = vm.arena.alloc(
        switch_cls,
        Vec::new(),
        Some(Native::Preference {
            key: Some(blur_key),
            title: Some(blur_title),
            summary: None,
            default_value: JValue::Int(1),
            enabled: true,
            visible: true,
            options: Default::default(),
        }),
    );
    vm.arena.alloc(
        screen_cls,
        Vec::new(),
        Some(Native::PreferenceScreen {
            children: vec![JValue::Obj(list), JValue::Obj(multi), JValue::Obj(switch)],
            title: Some(screen_title),
        }),
    );

    let defs = ctx.get_all_setting_definitions();
    assert_eq!(defs.len(), 1, "only the root screen is returned");
    let root = &defs[0];
    assert_eq!(root.kind, None);
    assert_eq!(root.children.len(), 3);
    let by_key: std::collections::HashMap<&str, &crate::context::SettingDefinition> = root
        .children
        .iter()
        .map(|c| (c.key.as_deref().unwrap(), c))
        .collect();

    let domain = by_key["domain"];
    assert_eq!(
        domain.kind.as_deref(),
        Some("androidx.preference.ListPreference")
    );
    assert_eq!(domain.entries, vec!["Domain A", "Domain B"]);
    assert_eq!(domain.entry_values, vec!["a.net", "b.net"]);
    assert_eq!(domain.default_text.as_deref(), Some("a.net"));
    assert!(domain.default_values.is_empty());

    let genres = by_key["genres"];
    assert_eq!(
        genres.kind.as_deref(),
        Some("androidx.preference.MultiSelectListPreference")
    );
    assert_eq!(genres.default_values, vec!["action", "drama"]);
    assert_eq!(genres.default_text, None);

    let blur = by_key["blur"];
    assert_eq!(
        blur.kind.as_deref(),
        Some("androidx.preference.SwitchPreferenceCompat")
    );
    assert_eq!(blur.default_value, JValue::Int(1));
    assert_eq!(blur.default_text, None);
}
