//! Programmatic AndroidX preference screens. Only loaded by packages that use these fragments.
use super::*;
mod list_preference;
mod xml;
pub(super) use list_preference::click;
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

fn persistent_key(vm: &Vm, item: JValue) -> Option<JValue> {
    let key = get(vm, item, "key");
    (get(vm, item, "persistent") != JValue::Int(0) && !text(vm, key).is_empty()).then_some(key)
}

fn persist_switch(vm: &mut Vm, store: JValue, key: JValue, value: JValue) -> R {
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
    invoke(vm, editor, "apply", "()V", vec![])
}

fn add_preference(vm: &mut Vm, a: &[JValue]) -> R {
    let item = a[1];
    let desc =
        vm.str_of(vm.classes[vm.arena.objects[item.as_obj() as usize].class as usize].descriptor);
    if desc == SWITCH {
        let default = get(vm, item, "default");
        let fallback = JValue::Int(i32::from(default == JValue::Int(1)));
        let checked = if let Some(key) = persistent_key(vm, item) {
            let store = storage(vm)?;
            if matches!(default, JValue::Int(_))
                && invoke(vm, store, "contains", "(Ljava/lang/String;)Z", vec![key])?
                    == JValue::Int(0)
            {
                persist_switch(vm, store, key, fallback)?;
                fallback
            } else {
                invoke(
                    vm,
                    store,
                    "getBoolean",
                    "(Ljava/lang/String;Z)Z",
                    vec![key, fallback],
                )?
            }
        } else {
            fallback
        };
        string(vm, item, "kind", "toggle");
        set(vm, item, "preferenceToggle", JValue::Int(1));
        set(vm, item, "checked", checked);
    } else if desc == list_preference::CLASS {
        list_preference::attach(vm, item)?;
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
    if let Some(key) = persistent_key(vm, item) {
        let store = storage(vm)?;
        persist_switch(vm, store, key, value)?;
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
    register_methods(vm, FRAGMENT, true, &[
        ("setPreferencesFromResource", "(ILjava/lang/String;)V", xml::inflate),
        ("addPreferencesFromResource", "(I)V", xml::inflate),
        ("<init>", "()V", |vm, a| {
            let manager = allocate(vm, MANAGER)?;
            set(vm, a[0], "manager", manager);
            Ok(JValue::Null)
        }),
        (
            "getPreferenceManager",
            "()Landroidx/preference/PreferenceManager;",
            |vm, a| Ok(get(vm, a[0], "manager")),
        ),
        (
            "getPreferenceScreen",
            "()Landroidx/preference/PreferenceScreen;",
            |vm, a| Ok(get(vm, a[0], "screen")),
        ),
        ("setPreferenceScreen", "(Landroidx/preference/PreferenceScreen;)V", |vm, a| {
            set(vm, a[0], "screen", a[1]);
            Ok(JValue::Null)
        }),
        (
            "onCreateView",
            "(Landroid/view/LayoutInflater;Landroid/view/ViewGroup;Landroid/os/Bundle;)Landroid/view/View;",
            |vm,a|{
                invoke(vm,a[0],"onCreatePreferences","(Landroid/os/Bundle;Ljava/lang/String;)V",vec![a[3],JValue::Null])?;
                let screen=get(vm,a[0],"screen");
                if screen.is_null_ref(){return Err(failure(vm,"missing preference screen"));}
                let view=new(vm,"Landroid/widget/LinearLayout;")?;
                add(vm,view,screen)?;
                Ok(view)
            },
        ),
    ])?;
    register_methods(vm, MANAGER, true, &[
        ("setPreferenceDataStore", "(Landroidx/preference/PreferenceDataStore;)V", |vm, a| {
            if !a[1].is_null_ref() {
                return Err(NatErr::Throw(
                    vm.err_uoe("custom preference data stores are unavailable"),
                ));
            }
            // Null restores the default SharedPreferences binding used by storage().
            // This host never installs a custom store, so the existing binding is unchanged.
            Ok(JValue::Null)
        }),
        (
            "createPreferenceScreen",
            "(Landroid/content/Context;)Landroidx/preference/PreferenceScreen;",
            |vm, a| {
                let screen = new(vm, SCREEN)?;
                set(vm, screen, "context", a[1]);
                string(vm, screen, "kind", "group");
                Ok(screen)
            },
        ),
    ])?;
    for class in [ITEM, CATEGORY, SWITCH, SCREEN, list_preference::CLASS] {
        register_methods(vm, class, true, &[
            ("<init>", "(Landroid/content/Context;)V", initialize),
            ("getContext", "()Landroid/content/Context;", |vm, a| Ok(get(vm, a[0], "context"))),
            ("setTitle", "(Ljava/lang/CharSequence;)V", widgets::set_text),
            ("setKey", "(Ljava/lang/String;)V", |vm, a| {
                set(vm, a[0], "key", a[1]);
                Ok(JValue::Null)
            }),
            ("getKey", "()Ljava/lang/String;", |vm, a| Ok(get(vm, a[0], "key"))),
            ("setSummary", "(Ljava/lang/CharSequence;)V", |vm, a| {
                set(vm, a[0], "hint", a[1]);
                Ok(JValue::Null)
            }),
            ("setEnabled", "(Z)V", |vm, a| {
                set(vm, a[0], "enabled", a[1]);
                Ok(JValue::Null)
            }),
        ])?;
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
    register_methods(vm, SWITCH, true, &[
        (
            "setOnPreferenceChangeListener",
            "(Landroidx/preference/Preference$OnPreferenceChangeListener;)V",
            |vm, a| {
                set(vm, a[0], "changeListener", a[1]);
                Ok(JValue::Null)
            },
        ),
        ("setDefaultValue", "(Ljava/lang/Object;)V", |vm, a| {
            let default = match a[1] {
                JValue::Obj(id) => matches!(
                    vm.arena.objects[id as usize].native,
                    Some(Native::BoolBox(true))
                ),
                _ => a[1] == JValue::Int(1),
            };
            set(vm, a[0], "default", JValue::Int(i32::from(default)));
            Ok(JValue::Null)
        }),
    ])?;
    list_preference::install(vm)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_list(vm: &mut Vm, context: JValue) -> JValue {
        let class = vm.ensure_class_by_desc(list_preference::CLASS).unwrap();
        let item = JValue::Obj(vm.alloc_instance(class).unwrap());
        invoke(
            vm,
            item,
            "<init>",
            "(Landroid/content/Context;)V",
            vec![context],
        )
        .unwrap();
        item
    }

    fn characters(vm: &mut Vm, values: &[&str]) -> JValue {
        let items = values.iter().map(|value| vm.alloc_string(value)).collect();
        vm.alloc_native(
            "[Ljava/lang/CharSequence;",
            Native::Array(dexvm::vm::object::ArrayData::Obj(items)),
        )
        .unwrap()
    }

    #[test]
    fn list_entries_survive_programmatic_preference_construction() {
        let package = include_bytes!("../../../../../Tests/Fixtures/custom-settings.cs3");
        let mut runtime = crate::Runtime::prepare(package, crate::bundled_sdk::BUNDLED_SDK).unwrap();
        let vm = runtime.context.vm();
        super::super::install(vm).unwrap();
        install_controls(vm).unwrap();
        let context = activity(vm, &[]).unwrap();
        let item = make_list(vm, context);
        let values = characters(vm, &["example-code"]);
        invoke(vm, item, "setEntryValues", "([Ljava/lang/CharSequence;)V", vec![values]).unwrap();
        let actual = invoke(vm, item, "getEntryValues", "()[Ljava/lang/CharSequence;", vec![]).unwrap();
        assert_eq!(list(vm, actual), list(vm, values));

        let group = new(vm, SCREEN).unwrap();
        add_preference(vm, &[group, item]).unwrap();
        screen(vm, group).unwrap();
        assert!(click(vm, item).unwrap().is_err(), "values alone are not labels");
        assert_eq!(visible_screen(vm).unwrap(), group);
        assert!(invoke(vm, item, "getValue", "()Ljava/lang/String;", vec![]).unwrap().is_null_ref());
        invoke(vm, item, "setEntryValues", "([Ljava/lang/CharSequence;)V", vec![JValue::Null]).unwrap();
        assert!(click(vm, item).unwrap().is_err(), "empty list is not a successful picker");
        assert_eq!(visible_screen(vm).unwrap(), group);
    }

    #[test]
    fn list_preference_renders_selects_vetoes_and_reopens_from_storage() {
        let package = include_bytes!("../../../../../Tests/Fixtures/custom-settings.cs3");
        let mut runtime = crate::Runtime::prepare(package, crate::bundled_sdk::BUNDLED_SDK).unwrap();
        let vm = runtime.context.vm();
        super::super::install(vm).unwrap();
        install_controls(vm).unwrap();
        let context = activity(vm, &[]).unwrap();
        let group = new(vm, SCREEN).unwrap();
        let labels = characters(vm, &["Pistachio", "Cardamom"]);
        let values = characters(vm, &["P", "C"]);
        let default = vm.alloc_string("P");
        let singleton = vm
            .invoke_static(
                "Landroidx/preference/ListPreference$SimpleSummaryProvider;",
                "getInstance",
                "()Landroidx/preference/ListPreference$SimpleSummaryProvider;",
                vec![],
            )
            .unwrap();
        let open = |vm: &mut Vm| {
            let item = make_list(vm, context);
            string(vm, item, "text", "Flavor");
            string(vm, item, "key", "fixture_flavor");
            for (method, sig, value) in [
                ("setEntries", "([Ljava/lang/CharSequence;)V", labels),
                ("setEntryValues", "([Ljava/lang/CharSequence;)V", values),
                ("setSummaryProvider", "(Landroidx/preference/Preference$SummaryProvider;)V", singleton),
                ("setValue", "(Ljava/lang/String;)V", default),
            ] {
                invoke(vm, item, method, sig, vec![value]).unwrap();
            }
            add_preference(vm, &[group, item]).unwrap();
            item
        };

        let item = open(vm);
        screen(vm, group).unwrap();
        let state = snapshot(vm).unwrap();
        let action = |node: &Value| json!({"id":node["id"], "title":node["title"], "kind":"click"});
        let button = action(&state["children"][0]);
        assert_eq!(state["children"][0]["hint"], "Pistachio");
        act(vm, &button).unwrap();
        let menu = snapshot(vm).unwrap();
        assert!(menu["children"][0]["checked"].as_bool().unwrap());
        assert_eq!(menu["children"][1]["title"], "Cardamom");
        act(vm, &action(&menu["children"][1])).unwrap();
        assert_eq!(visible_screen(vm).unwrap(), group);
        assert_eq!(text(vm, get(vm, item, "hint")), "Cardamom");
        let reopened = open(vm);
        assert_eq!(text(vm, get(vm, reopened, "listValue")), "C");

        vm.define_host_class("Lexample/RejectChoice;").unwrap();
        register(
            vm,
            "Lexample/RejectChoice;",
            "onPreferenceChange",
            "(Landroidx/preference/Preference;Ljava/lang/Object;)Z",
            true,
            |_, _| Ok(JValue::Int(0)),
        ).unwrap();
        let reject = allocate(vm, "Lexample/RejectChoice;").unwrap();
        invoke(
            vm,
            item,
            "setOnPreferenceChangeListener",
            "(Landroidx/preference/Preference$OnPreferenceChangeListener;)V",
            vec![reject],
        ).unwrap();
        act(vm, &button).unwrap();
        let menu = snapshot(vm).unwrap();
        act(vm, &action(&menu["children"][0])).unwrap();
        assert_eq!(visible_screen(vm).unwrap(), group);
        assert_eq!(text(vm, get(vm, item, "listValue")), "C");
        let reopened = open(vm);
        assert_eq!(text(vm, get(vm, reopened, "listValue")), "C");
    }

    #[test]
    fn null_data_store_keeps_persisted_defaults_and_custom_stores_are_rejected() {
        let package = include_bytes!("../../../../../Tests/Fixtures/custom-settings.cs3");
        let mut runtime = crate::Runtime::prepare(package, crate::bundled_sdk::BUNDLED_SDK).unwrap();
        let vm = runtime.context.vm();
        super::super::install(vm).unwrap();
        install_controls(vm).unwrap();
        let context = activity(vm, &[]).unwrap();
        let manager = new(vm, MANAGER).unwrap();
        let open = |vm: &mut Vm, key: &str| {
            let screen = invoke(
                vm,
                manager,
                "createPreferenceScreen",
                "(Landroid/content/Context;)Landroidx/preference/PreferenceScreen;",
                vec![context],
            )
            .unwrap();
            let item = new(vm, SWITCH).unwrap();
            initialize(vm, &[item, context]).unwrap();
            string(vm, item, "key", key);
            set(vm, item, "default", JValue::Int(0));
            add_preference(vm, &[screen, item]).unwrap();
            item
        };

        let item = open(vm, "fixture_enabled");
        change(vm, item, true).unwrap();
        let reset = |vm: &mut Vm, store| {
            invoke(
                vm,
                manager,
                "setPreferenceDataStore",
                "(Landroidx/preference/PreferenceDataStore;)V",
                vec![store],
            )
        };
        for null in [JValue::Null, JValue::Int(0)] {
            reset(vm, null).unwrap();
            let reopened = open(vm, "fixture_enabled");
            assert_eq!(get(vm, reopened, "checked"), JValue::Int(1));
        }

        let class = vm
            .define_host_class("Landroidx/preference/PreferenceDataStore;")
            .unwrap();
        let custom = JValue::Obj(vm.alloc_instance(class).unwrap());
        let Err(NatErr::Throw(exception)) = reset(vm, custom) else {
            panic!("custom store must not be silently ignored");
        };
        let class = vm.arena.objects[exception as usize].class;
        assert_eq!(
            vm.str_of(vm.classes[class as usize].descriptor),
            "Ljava/lang/UnsupportedOperationException;"
        );
        let other = open(vm, "fixture_unrelated");
        assert_eq!(get(vm, other, "checked"), JValue::Int(0));
        let reopened = open(vm, "fixture_enabled");
        change(vm, reopened, false).unwrap();
        reset(vm, JValue::Null).unwrap();
        let reopened = open(vm, "fixture_enabled");
        assert_eq!(get(vm, reopened, "checked"), JValue::Int(0));
    }
}
