//! Programmatic AndroidX preference screens. Only loaded by packages that use these fragments.
use super::*;
mod xml;
const FRAGMENT: &str = "Landroidx/preference/PreferenceFragmentCompat;";
const MANAGER: &str = "Landroidx/preference/PreferenceManager;";
const SCREEN: &str = "Landroidx/preference/PreferenceScreen;";
const CATEGORY: &str = "Landroidx/preference/PreferenceCategory;";
const SWITCH: &str = "Landroidx/preference/SwitchPreferenceCompat;";
const ITEM: &str = "Landroidx/preference/Preference;";

fn storage(vm: &mut Vm) -> R {
    let context = activity(vm, &[])?;
    vm.invoke_static(
        MANAGER,
        "getDefaultSharedPreferences",
        "(Landroid/content/Context;)Landroid/content/SharedPreferences;",
        vec![context],
    )
    .map_err(NatErr::Fatal)
}

fn initialize(vm: &mut Vm, a: &[JValue]) -> R {
    retain(vm, a[0])?;
    set(vm, a[0], "context", a[1]);
    string(vm, a[0], "kind", "group");
    Ok(JValue::Null)
}

fn add_preference(vm: &mut Vm, a: &[JValue]) -> R {
    let item = a[1];
    let desc =
        vm.str_of(vm.classes[vm.arena.objects[item.as_obj() as usize].class as usize].descriptor);
    if desc == SWITCH {
        let key = get(vm, item, "key");
        let default = get(vm, item, "default");
        let checked = if key.is_null_ref() {
            default
        } else {
            let store = storage(vm)?;
            invoke(
                vm,
                store,
                "getBoolean",
                "(Ljava/lang/String;Z)Z",
                vec![key, default],
            )?
        };
        string(vm, item, "kind", "toggle");
        set(vm, item, "preferenceToggle", JValue::Int(1));
        set(vm, item, "checked", checked);
    } else if desc != CATEGORY && desc != ITEM {
        return Err(failure(vm, "unsupported preference control"));
    }
    add(vm, a[0], item)?;
    Ok(JValue::Int(1))
}

pub(super) fn change(vm: &mut Vm, item: JValue, checked: bool) -> R {
    let value = JValue::Int(i32::from(checked));
    if get(vm, item, "checked") == value {
        return Ok(JValue::Null);
    }
    let listener = get(vm, item, "changeListener");
    if !listener.is_null_ref() {
        let boxed = allocate(vm, "Ljava/lang/Boolean;")?;
        vm.arena.objects[boxed.as_obj() as usize].native = Some(Native::BoolBox(checked));
        let accepted = invoke(
            vm,
            listener,
            "onPreferenceChange",
            "(Landroidx/preference/Preference;Ljava/lang/Object;)Z",
            vec![item, boxed],
        )?;
        if accepted != JValue::Int(1) {
            return Ok(JValue::Null);
        }
    }
    let key = get(vm, item, "key");
    if !key.is_null_ref() {
        let store = storage(vm)?;
        let editor = invoke(
            vm,
            store,
            "edit",
            "()Landroid/content/SharedPreferences$Editor;",
            vec![],
        )?;
        invoke(
            vm,
            editor,
            "putBoolean",
            "(Ljava/lang/String;Z)Landroid/content/SharedPreferences$Editor;",
            vec![key, value],
        )?;
        invoke(vm, editor, "apply", "()V", vec![])?;
    }
    set(vm, item, "checked", value);
    Ok(JValue::Null)
}

pub(super) fn install(vm: &mut Vm) -> Result<(), String> {
    if !vm
        .application_dexes()
        .any(|dex| (0..dex.types.len()).any(|i| dex.type_descriptor(i as u32) == FRAGMENT))
    {
        return Ok(());
    }
    install_controls(vm)
}

pub(super) fn install_controls(vm: &mut Vm) -> Result<(), String> {
    for (class, parent) in [
        (FRAGMENT, "Landroidx/fragment/app/Fragment;"),
        (CATEGORY, ITEM),
    ] {
        let id = vm.define_host_class(class).map_err(|e| e.to_string())?;
        let base = vm.ensure_class_by_desc(parent).map_err(|e| e.to_string())?;
        vm.classes[id as usize].superclass = Some(base);
    }
    vm.define_host_class("Landroidx/preference/Preference$OnPreferenceClickListener;")
        .map_err(|e| e.to_string())?;
    register(vm, FRAGMENT, "setPreferencesFromResource", "(ILjava/lang/String;)V", true, xml::inflate)?;
    register(vm, FRAGMENT, "addPreferencesFromResource", "(I)V", true, xml::inflate)?;
    register(vm, FRAGMENT, "<init>", "()V", true, |vm, a| {
        let manager = allocate(vm, MANAGER)?;
        set(vm, a[0], "manager", manager);
        Ok(JValue::Null)
    })?;
    register(
        vm,
        FRAGMENT,
        "getPreferenceManager",
        "()Landroidx/preference/PreferenceManager;",
        true,
        |vm, a| Ok(get(vm, a[0], "manager")),
    )?;
    register(
        vm,
        FRAGMENT,
        "getPreferenceScreen",
        "()Landroidx/preference/PreferenceScreen;",
        true,
        |vm, a| Ok(get(vm, a[0], "screen")),
    )?;
    register(
        vm,
        FRAGMENT,
        "setPreferenceScreen",
        "(Landroidx/preference/PreferenceScreen;)V",
        true,
        |vm, a| {
            set(vm, a[0], "screen", a[1]);
            Ok(JValue::Null)
        },
    )?;
    register(vm,FRAGMENT,"onCreateView","(Landroid/view/LayoutInflater;Landroid/view/ViewGroup;Landroid/os/Bundle;)Landroid/view/View;",true,|vm,a|{
        invoke(vm,a[0],"onCreatePreferences","(Landroid/os/Bundle;Ljava/lang/String;)V",vec![a[3],JValue::Null])?;
        let screen=get(vm,a[0],"screen");
        if screen.is_null_ref(){return Err(failure(vm,"missing preference screen"));}
        let view=new(vm,"Landroid/widget/LinearLayout;")?;
        add(vm,view,screen)?;
        Ok(view)
    })?;
    register(
        vm,
        MANAGER,
        "createPreferenceScreen",
        "(Landroid/content/Context;)Landroidx/preference/PreferenceScreen;",
        true,
        |vm, a| {
            let screen = new(vm, SCREEN)?;
            set(vm, screen, "context", a[1]);
            string(vm, screen, "kind", "group");
            Ok(screen)
        },
    )?;
    for class in [ITEM, CATEGORY, SWITCH, SCREEN] {
        register(
            vm,
            class,
            "<init>",
            "(Landroid/content/Context;)V",
            true,
            initialize,
        )?;
        register(
            vm,
            class,
            "getContext",
            "()Landroid/content/Context;",
            true,
            |vm, a| Ok(get(vm, a[0], "context")),
        )?;
        register(
            vm,
            class,
            "setTitle",
            "(Ljava/lang/CharSequence;)V",
            true,
            widgets::set_text,
        )?;
        register(
            vm,
            class,
            "setKey",
            "(Ljava/lang/String;)V",
            true,
            |vm, a| {
                set(vm, a[0], "key", a[1]);
                Ok(JValue::Null)
            },
        )?;
        register(
            vm,
            class,
            "getKey",
            "()Ljava/lang/String;",
            true,
            |vm, a| Ok(get(vm, a[0], "key")),
        )?;
        register(
            vm,
            class,
            "setSummary",
            "(Ljava/lang/CharSequence;)V",
            true,
            |vm, a| {
                set(vm, a[0], "hint", a[1]);
                Ok(JValue::Null)
            },
        )?;
        register(vm, class, "setEnabled", "(Z)V", true, |vm, a| {
            set(vm, a[0], "enabled", a[1]);
            Ok(JValue::Null)
        })?;
    }
    for class in [SCREEN, CATEGORY] {
        register(
            vm,
            class,
            "addPreference",
            "(Landroidx/preference/Preference;)Z",
            true,
            add_preference,
        )?;
    }
    register(vm, ITEM, "setIcon", "(I)V", true, |vm, a| {
        set(vm, a[0], "icon", a[1]);
        Ok(JValue::Null)
    })?;
    register(
        vm,
        ITEM,
        "setOnPreferenceClickListener",
        "(Landroidx/preference/Preference$OnPreferenceClickListener;)V",
        true,
        |vm, a| {
            set(vm, a[0], "preferenceClick", a[1]);
            string(vm, a[0], "kind", "button");
            Ok(JValue::Null)
        },
    )?;
    register(
        vm,
        SWITCH,
        "setOnPreferenceChangeListener",
        "(Landroidx/preference/Preference$OnPreferenceChangeListener;)V",
        true,
        |vm, a| {
            set(vm, a[0], "changeListener", a[1]);
            Ok(JValue::Null)
        },
    )?;
    register(
        vm,
        SWITCH,
        "setDefaultValue",
        "(Ljava/lang/Object;)V",
        true,
        |vm, a| {
            let default = match a[1] {
                JValue::Obj(id) => matches!(
                    vm.arena.objects[id as usize].native,
                    Some(Native::BoolBox(true))
                ),
                _ => a[1] == JValue::Int(1),
            };
            set(vm, a[0], "default", JValue::Int(i32::from(default)));
            Ok(JValue::Null)
        },
    )?;
    Ok(())
}
