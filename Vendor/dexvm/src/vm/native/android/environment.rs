//! Per-context themes and package-local intent metadata. No host package lookup.
use super::widget_state::{read, store};
use super::*;

const CONTEXT: &str = "Landroid/content/Context;";
const THEME: &str = "Landroid/content/res/Resources$Theme;";
const INTENT: &str = "Landroid/content/Intent;";
const COMPONENT: &str = "Landroid/content/ComponentName;";
const DRAWABLE: &str = "Landroid/graphics/drawable/Drawable;";

fn new_theme(vm: &mut Vm, a: &[JValue]) -> R {
    let theme = alloc(vm, THEME, Native::Opaque)?;
    store(vm, &[theme, a[0]], "resources")?;
    Ok(theme)
}

fn theme(vm: &mut Vm, a: &[JValue]) -> R {
    let current = read(vm, a, "theme")?;
    if !current.is_null_ref() {
        return Ok(current);
    }
    let resources = resources_system(vm, a)?;
    let value = new_theme(vm, &[resources])?;
    store(vm, &[a[0], value], "theme")?;
    Ok(value)
}

fn apply_style(vm: &mut Vm, a: &[JValue]) -> R {
    store(vm, a, "styleId")?;
    store(vm, &[a[0], a[2]], "force")
}

fn component_parts(vm: &mut Vm, a: &[JValue]) -> R {
    if a[1].is_null_ref() || a[2].is_null_ref() {
        return Err(npe(vm));
    }
    store(vm, a, "packageName")?;
    store(vm, &[a[0], a[2]], "className")
}

pub(super) fn component_init(vm: &mut Vm, a: &[JValue]) -> R {
    if a[1].is_null_ref() {
        return Err(npe(vm));
    }
    let name = context_get_package_name(vm, a)?;
    component_parts(vm, &[a[0], name, a[2]])
}

fn main_intent(vm: &mut Vm, component: JValue, flags: i32) -> R {
    if component.is_null_ref() {
        return Err(npe(vm));
    }
    let intent = alloc(
        vm,
        INTENT,
        Native::Intent {
            action: Some("android.intent.action.MAIN".into()),
            data: None,
            flags,
            extras: Vec::new(),
        },
    )?;
    intent_set_component(vm, &[intent, component])
}

fn launch_intent(vm: &mut Vm, a: &[JValue]) -> R {
    let package = context_get_package_name(vm, a)?;
    if jstr(vm, a[1])? != jstr(vm, package)? {
        return Ok(JValue::Null);
    }
    let component = alloc(vm, COMPONENT, Native::Opaque)?;
    let activity = vm.alloc_string("android.app.Activity");
    component_parts(vm, &[component, package, activity])?;
    main_intent(vm, component, 0x10000000)
}

// Configuration currently carries one guest Locale. Keep a snapshot, not a
// live reference to its mutable locale field, and never guess a host language.
fn locales(vm: &mut Vm, a: &[JValue]) -> R {
    let locale = read(vm, a, "locale")?;
    let values = if locale.is_null_ref() {
        vec![]
    } else {
        vec![locale]
    };
    alloc(vm, "Landroid/os/LocaleList;", Native::List(values))
}

fn locale_at(vm: &mut Vm, a: &[JValue]) -> R {
    require_payload!(vm, a[0] => Native::List(values));
    Ok(values
        .get(a[1].as_int() as usize)
        .copied()
        .unwrap_or(JValue::Null))
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Landroid/media/AudioManager;"] instance "adjustStreamVolume" "(III)V" => rooted_native!(context::step_player_volume);
    ["Landroid/media/AudioManager;"] instance "isMusicActive" "()Z" => rooted_native!(context::music_active);
    ["Landroid/os/Process;"]
        static "is64Bit" "()Z" => |_, _| Ok(JValue::Int(i32::from(usize::BITS == 64)));
    ["Landroid/content/res/Configuration;"]
        instance "getLocales" "()Landroid/os/LocaleList;" => locales;
    ["Landroid/os/LocaleList;"]
        instance "size" "()I" => LIST_SIZE;
        instance "isEmpty" "()Z" => LIST_IS_EMPTY;
        instance "get" "(I)Ljava/util/Locale;" => locale_at;
    [CONTEXT]
        instance "getTheme" "()Landroid/content/res/Resources$Theme;" => theme;
        instance "setTheme" "(I)V" => |vm, a| {
            let value = theme(vm, a)?;
            apply_style(vm, &[value, a[1], JValue::Int(1)])
        };
    ["Landroid/content/res/Resources;"] instance "newTheme" "()Landroid/content/res/Resources$Theme;" => new_theme;
    [THEME]
        instance "getResources" "()Landroid/content/res/Resources;" => |vm, a| read(vm, a, "resources");
        instance "applyStyle" "(IZ)V" => apply_style;
    [COMPONENT]
        instance "<init>" "(Ljava/lang/String;Ljava/lang/String;)V" => component_parts;
        instance "getPackageName" "()Ljava/lang/String;" => |vm, a| read(vm, a, "packageName");
        instance "getClassName" "()Ljava/lang/String;" => |vm, a| read(vm, a, "className");
    ["Landroid/content/pm/PackageManager;"]
        instance "getLaunchIntentForPackage" "(Ljava/lang/String;)Landroid/content/Intent;" => launch_intent;
    [INTENT]
        static "createChooser" "(Landroid/content/Intent;Ljava/lang/CharSequence;)Landroid/content/Intent;" => intent::chooser;
        instance "getPackage" "()Ljava/lang/String;" => |vm, a| read(vm, a, "packageName");
        instance "setPackage" "(Ljava/lang/String;)Landroid/content/Intent;" => |vm, a| {
            store(vm, a, "packageName")?;
            Ok(a[0])
        };
        instance "getComponent" "()Landroid/content/ComponentName;" => |vm, a| read(vm, a, "component");
        static "makeRestartActivityTask" "(Landroid/content/ComponentName;)Landroid/content/Intent;" => |vm, a| main_intent(vm, a[0], 0x10008000);
    [DRAWABLE]
        instance "<init>" "()V" => |vm, a| store(
            vm,
            &[a[0], JValue::Int(0)],
            "level"
        );
        instance "getLevel" "()I" => |vm, a| read(
            vm, a, "level"
        );
        instance "setLevel" "(I)Z" => |vm, a| {
            if read(vm, a, "level")? == a[1] {
                return Ok(JValue::Int(0));
            }
            store(vm, a, "level")?;
            inv_virt(vm, a[0], "onLevelChange", "(I)Z", &[a[1]])
        };
        instance "onLevelChange" "(I)Z" => |_, _| Ok(
            JValue::Int(0)
        );
};

#[test]
fn chooser_retains_target_metadata_without_launching_an_activity() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let class = vm.ensure_class_by_desc(INTENT).unwrap();
    let target = JValue::Obj(vm.alloc_instance(class).unwrap());
    vm.invoke_virtual(target, "<init>", "()V").unwrap();
    let package = vm.alloc_string("example.guest");
    let set = "(Ljava/lang/String;)Landroid/content/Intent;";
    assert_eq!(
        vm.invoke_virtual_args(target, "setPackage", set, vec![package])
            .unwrap(),
        target
    );
    let title = vm.alloc_string("Open");
    let chooser = vm
        .invoke_static(
            INTENT,
            "createChooser",
            "(Landroid/content/Intent;Ljava/lang/CharSequence;)Landroid/content/Intent;",
            vec![target, title],
        )
        .unwrap();
    vm.gc(&[chooser.as_obj()]);
    let Some(Native::Intent { action, extras, .. }) = payload(&vm, chooser) else {
        panic!()
    };
    assert_eq!(action.as_deref(), Some("android.intent.action.CHOOSER"));
    assert!(extras.contains(&("android.intent.extra.INTENT".into(), target)));
    assert!(extras.contains(&("android.intent.extra.TITLE".into(), title)));
    let read = |vm: &mut Vm| {
        vm.invoke_virtual(target, "getPackage", "()Ljava/lang/String;")
            .unwrap()
    };
    assert_eq!(read(&mut vm), package);
    assert_eq!(peek_str(&vm, package), Some("example.guest"));
    vm.invoke_virtual_args(target, "setPackage", set, vec![JValue::Null])
        .unwrap();
    assert!(read(&mut vm).is_null_ref());
    assert!(context_wrapper_start_activity(&mut vm, &[JValue::Null, chooser]).is_err());
}

#[test]
fn locale_lists_are_immutable_snapshots_and_out_of_bounds_is_null() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let config = application::configuration(&mut vm, &[]).unwrap();
    let expected = vm.instance_field(config.as_obj(), "locale").unwrap();
    let list = |vm: &mut Vm| {
        vm.invoke_virtual(config, "getLocales", "()Landroid/os/LocaleList;")
            .unwrap()
    };
    let first = list(&mut vm);
    vm.instance_field_set(config.as_obj(), "locale", JValue::Null);
    let second = list(&mut vm);
    vm.gc(&[first.as_obj(), second.as_obj()]);
    assert_eq!(
        vm.invoke_virtual(first, "isEmpty", "()Z").unwrap(),
        JValue::Int(0)
    );
    assert_eq!(
        vm.invoke_virtual(second, "isEmpty", "()Z").unwrap(),
        JValue::Int(1)
    );
    for (index, value) in [(-1, JValue::Null), (0, expected), (1, JValue::Null)] {
        assert_eq!(
            vm.invoke_virtual_args(
                first,
                "get",
                "(I)Ljava/util/Locale;",
                vec![JValue::Int(index)]
            )
            .unwrap(),
            value
        );
    }
    assert!(payload(&vm, expected).is_some());
}

#[test]
fn portable_directory_names_and_process_bitness() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    for (name, value) in [
        ("DIRECTORY_DOCUMENTS", "Documents"),
        ("DIRECTORY_PICTURES", "Pictures"),
    ] {
        let field = crate::vm::FieldRef {
            class_desc: vm.intern("Landroid/os/Environment;"),
            name: vm.intern(name),
            ty: vm.intern("Ljava/lang/String;"),
        };
        let string = vm.static_field_get(field).unwrap();
        assert_eq!(peek_str(&vm, string), Some(value));
    }
    let bits = vm
        .invoke_static("Landroid/os/Process;", "is64Bit", "()Z", vec![])
        .unwrap();
    assert_eq!(bits, JValue::Int(i32::from(usize::BITS == 64)));
}

#[test]
fn launch_metadata_is_local_and_never_opens_host_apps_by_default() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let app = application_context(&mut vm, &[]).unwrap();
    let manager = context_package_manager(&mut vm, &[app]).unwrap();
    let package = context_get_package_name(&mut vm, &[app]).unwrap();
    let foreign = vm.alloc_string("another.package");
    assert!(launch_intent(&mut vm, &[manager, foreign])
        .unwrap()
        .is_null_ref());
    let launch = launch_intent(&mut vm, &[manager, package]).unwrap();
    let component = read(&mut vm, &[launch], "component").unwrap();
    let restart = vm
        .invoke_static(
            INTENT,
            "makeRestartActivityTask",
            "(Landroid/content/ComponentName;)Landroid/content/Intent;",
            vec![component],
        )
        .unwrap();
    assert_eq!(read(&mut vm, &[restart], "component").unwrap(), component);
    assert_eq!(
        vm.invoke_virtual_args(restart, "getFlags", "()I", vec![])
            .unwrap(),
        JValue::Int(0x10008000)
    );
    assert!(context_wrapper_start_activity(&mut vm, &[app, restart]).is_err());
    vm.activity_launcher = Some(|vm, intent| {
        matches!(
            payload(vm, intent),
            Some(Native::Intent {
                flags: 0x10008000,
                ..
            })
        )
    });
    context_wrapper_start_activity(&mut vm, &[app, restart]).unwrap();
}

#[test]
fn theme_is_owned_by_its_context() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let first = application_context(&mut vm, &[]).unwrap();
    let other = alloc(&mut vm, "Landroid/app/Activity;", Native::Opaque).unwrap();
    let value = theme(&mut vm, &[first]).unwrap();
    assert_eq!(theme(&mut vm, &[first]).unwrap(), value);
    assert_ne!(theme(&mut vm, &[other]).unwrap(), value);
    assert!(!read(&mut vm, &[value], "resources").unwrap().is_null_ref());
}
