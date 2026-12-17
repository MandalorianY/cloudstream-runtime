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

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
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
