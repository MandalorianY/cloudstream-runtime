//! ListPreference controls share the settings tree backing and its existing option dialog.
use super::*;

pub(super) const CLASS: &str = "Landroidx/preference/ListPreference;";
const PROVIDER: &str = "Landroidx/preference/Preference$SummaryProvider;";
const SIMPLE: &str = "Landroidx/preference/ListPreference$SimpleSummaryProvider;";

fn index_of(vm: &Vm, item: JValue, value: JValue) -> Option<usize> {
    if value.is_null_ref() {
        return None;
    }
    let code = text(vm, value);
    list(vm, get(vm, item, "entryValues"))
        .iter()
        .rposition(|v| !v.is_null_ref() && text(vm, *v) == code)
}

fn entry(vm: &Vm, item: JValue) -> JValue {
    index_of(vm, item, get(vm, item, "listValue"))
        .and_then(|i| list(vm, get(vm, item, "entries")).get(i).copied())
        .unwrap_or(JValue::Null)
}

fn key(vm: &Vm, item: JValue) -> Option<JValue> {
    let key = get(vm, item, "key");
    (get(vm, item, "listAttached") == JValue::Int(1)
        && get(vm, item, "persistent") != JValue::Int(0)
        && !text(vm, key).is_empty())
    .then_some(key)
}

fn summary(vm: &mut Vm, item: JValue) -> R {
    let provider = get(vm, item, "summaryProvider");
    if provider.is_null_ref() {
        return Ok(get(vm, item, "listSummary"));
    }
    invoke(
        vm,
        provider,
        "provideSummary",
        "(Landroidx/preference/Preference;)Ljava/lang/CharSequence;",
        vec![item],
    )
}

fn refresh(vm: &mut Vm, item: JValue) -> R {
    if get(vm, item, "listAttached") == JValue::Int(1) {
        let hint = summary(vm, item)?;
        set(vm, item, "hint", hint);
    }
    Ok(JValue::Null)
}

fn set_value(vm: &mut Vm, a: &[JValue]) -> R {
    let [item, value] = [a[0], a[1]];
    if let Some(key) = key(vm, item) {
        let store = storage(vm)?;
        let editor = invoke(
            vm,
            store,
            "edit",
            "()Landroid/content/SharedPreferences$Editor;",
            vec![],
        )?;
        if value.is_null_ref() {
            invoke(
                vm,
                editor,
                "remove",
                "(Ljava/lang/String;)Landroid/content/SharedPreferences$Editor;",
                vec![key],
            )?;
        } else {
            invoke(
                vm,
                editor,
                "putString",
                "(Ljava/lang/String;Ljava/lang/String;)Landroid/content/SharedPreferences$Editor;",
                vec![key, value],
            )?;
        }
        invoke(vm, editor, "apply", "()V", vec![])?;
    }
    set(vm, item, "listValue", value);
    refresh(vm, item)
}

pub(super) fn attach(vm: &mut Vm, item: JValue) -> R {
    string(vm, item, "kind", "button");
    set(vm, item, "listAttached", JValue::Int(1));
    if let Some(key) = key(vm, item) {
        let store = storage(vm)?;
        let saved = invoke(
            vm,
            store,
            "getString",
            "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
            vec![key, JValue::Null],
        )?;
        if !saved.is_null_ref() {
            set(vm, item, "listValue", saved);
            return refresh(vm, item);
        }
    }
    let fallback = get(vm, item, "default");
    if fallback.is_null_ref() {
        refresh(vm, item)
    } else {
        set_value(vm, &[item, fallback])
    }
}

fn show(vm: &mut Vm, item: JValue) -> R {
    let entries = get(vm, item, "entries");
    let values = get(vm, item, "entryValues");
    let value_list = list(vm, values);
    if value_list.is_empty() || list(vm, entries).len() != value_list.len() {
        return Err(failure(
            vm,
            "list preference requires paired entries and values",
        ));
    }
    let dialog = new(vm, "Landroid/app/Dialog;")?;
    let title = get(vm, item, "text");
    set(vm, dialog, "text", title);
    set(vm, dialog, "listPreference", item);
    set(vm, dialog, "entryValues", values);
    let selected = index_of(vm, item, get(vm, item, "listValue")).map_or(-1, |i| i as i32);
    dialogs::choice_rows(vm, dialog, entries, JValue::Null, Some(selected))?;
    screen(vm, dialog)
}

fn choose(vm: &mut Vm, item: JValue, option: JValue, dialog: JValue) -> R {
    let values = get(vm, item, "entryValues");
    if values != get(vm, dialog, "entryValues") {
        return Err(failure(vm, "list preference choices changed"));
    }
    let value = *list(vm, values)
        .get(get(vm, option, "which").as_int() as usize)
        .filter(|value| !value.is_null_ref())
        .ok_or_else(|| failure(vm, "invalid list preference choice"))?;
    let value = vm.alloc_string(&text(vm, value));
    let listener = get(vm, item, "changeListener");
    if listener.is_null_ref()
        || invoke(
            vm,
            listener,
            "onPreferenceChange",
            "(Landroidx/preference/Preference;Ljava/lang/Object;)Z",
            vec![item, value],
        )? == JValue::Int(1)
    {
        set_value(vm, &[item, value])?;
    }
    dialogs::dismiss(vm, &[dialog])
}

pub(in crate::custom_settings) fn click(vm: &mut Vm, control: JValue) -> Option<R> {
    let dialog = get(vm, control, "dialog");
    let item = get(vm, dialog, "listPreference");
    if !item.is_null_ref() {
        Some(choose(vm, item, control, dialog))
    } else if get(vm, control, "listAttached") == JValue::Int(1) {
        Some(show(vm, control))
    } else {
        None
    }
}

pub(super) fn install(vm: &mut Vm) -> Result<(), String> {
    let interface = vm.define_host_class(PROVIDER).map_err(|e| e.to_string())?;
    let simple = vm.define_host_class(SIMPLE).map_err(|e| e.to_string())?;
    if !vm.classes[simple as usize].interfaces.contains(&interface) {
        vm.classes[simple as usize].interfaces.push(interface);
    }
    register(
        vm,
        SIMPLE,
        "getInstance",
        "()Landroidx/preference/ListPreference$SimpleSummaryProvider;",
        false,
        |vm, _| {
            let context = activity(vm, &[])?;
            let mut provider = get(vm, context, "listSummarySingleton");
            if provider.is_null_ref() {
                provider = allocate(vm, SIMPLE)?;
                set(vm, context, "listSummarySingleton", provider);
            }
            Ok(provider)
        },
    )?;
    register(
        vm,
        SIMPLE,
        "provideSummary",
        "(Landroidx/preference/Preference;)Ljava/lang/CharSequence;",
        true,
        |vm, a| {
            let label = entry(vm, a[1]);
            Ok(if text(vm, label).is_empty() {
                vm.alloc_string("Not set")
            } else {
                label
            })
        },
    )?;
    register_methods(
        vm,
        CLASS,
        true,
        &[
            ("setEntryValues", "([Ljava/lang/CharSequence;)V", |vm, a| {
                set(vm, a[0], "entryValues", a[1]);
                refresh(vm, a[0])
            }),
            ("getEntryValues", "()[Ljava/lang/CharSequence;", |vm, a| {
                Ok(get(vm, a[0], "entryValues"))
            }),
            ("setEntries", "([Ljava/lang/CharSequence;)V", |vm, a| {
                set(vm, a[0], "entries", a[1]);
                refresh(vm, a[0])
            }),
            ("getEntries", "()[Ljava/lang/CharSequence;", |vm, a| {
                Ok(get(vm, a[0], "entries"))
            }),
            ("getValue", "()Ljava/lang/String;", |vm, a| {
                Ok(get(vm, a[0], "listValue"))
            }),
            ("setValue", "(Ljava/lang/String;)V", set_value),
            ("getEntry", "()Ljava/lang/CharSequence;", |vm, a| {
                Ok(entry(vm, a[0]))
            }),
            ("findIndexOfValue", "(Ljava/lang/String;)I", |vm, a| {
                Ok(JValue::Int(
                    index_of(vm, a[0], a[1]).map_or(-1, |i| i as i32),
                ))
            }),
            ("setPersistent", "(Z)V", |vm, a| {
                set(vm, a[0], "persistent", a[1]);
                Ok(JValue::Null)
            }),
            ("setDefaultValue", "(Ljava/lang/Object;)V", |vm, a| {
                set(vm, a[0], "default", a[1]);
                Ok(JValue::Null)
            }),
            (
                "setOnPreferenceChangeListener",
                "(Landroidx/preference/Preference$OnPreferenceChangeListener;)V",
                |vm, a| {
                    set(vm, a[0], "changeListener", a[1]);
                    Ok(JValue::Null)
                },
            ),
            (
                "setSummaryProvider",
                "(Landroidx/preference/Preference$SummaryProvider;)V",
                |vm, a| {
                    set(vm, a[0], "summaryProvider", a[1]);
                    refresh(vm, a[0])
                },
            ),
            ("setSummary", "(Ljava/lang/CharSequence;)V", |vm, a| {
                if !get(vm, a[0], "summaryProvider").is_null_ref() {
                    return Err(NatErr::Throw(vm.err_ise("summary provider is set")));
                }
                set(vm, a[0], "listSummary", a[1]);
                refresh(vm, a[0])
            }),
            ("getSummary", "()Ljava/lang/CharSequence;", |vm, a| {
                summary(vm, a[0])
            }),
        ],
    )
}
