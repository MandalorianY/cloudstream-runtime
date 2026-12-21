//! Inflate compiled Android preference XML into the same bounded tree as code-built screens.
use super::*;
use dexvm::manifest::{LayoutElement, ResEntry, ResourceTable};

fn attr<'a>(node: &'a LayoutElement, table: &'a ResourceTable, key: &str) -> Option<&'a ResEntry> {
    match node.attributes.get(key)? {
        ResEntry::Ref(id) => table.resolve(*id),
        value => Some(value),
    }
}
fn label<'a>(node: &'a LayoutElement, table: &'a ResourceTable, key: &str) -> Option<&'a str> {
    match attr(node, table, key)? {
        ResEntry::Str(s) => Some(s),
        _ => None,
    }
}
fn boolean(node: &LayoutElement, table: &ResourceTable, key: &str) -> Option<bool> {
    match attr(node, table, key) {
        Some(ResEntry::Int(n)) => Some(*n != 0),
        Some(ResEntry::Str(s)) => s.parse().ok(),
        _ => None,
    }
}
fn flag(node: &LayoutElement, table: &ResourceTable, key: &str, fallback: bool) -> bool {
    boolean(node, table, key).unwrap_or(fallback)
}
fn tag(node: &LayoutElement) -> &str {
    node.name.rsplit('.').next().unwrap_or_default()
}
fn select<'a>(
    node: &'a LayoutElement,
    table: &ResourceTable,
    key: &str,
) -> Option<&'a LayoutElement> {
    if tag(node) == "PreferenceScreen" && label(node, table, "key") == Some(key) {
        return Some(node);
    }
    node.children
        .iter()
        .find_map(|child| select(child, table, key))
}
fn list_attributes(
    vm: &mut Vm,
    item: JValue,
    node: &LayoutElement,
    table: &ResourceTable,
) -> Result<bool, NatErr> {
    let values = |key| match node.attributes.get(key)? {
        ResEntry::Ref(id) => table.text_array(*id),
        _ => None,
    };
    let (Some(entries), Some(codes)) = (values("entries"), values("entryValues")) else {
        return Ok(false);
    };
    if entries.is_empty()
        || entries.len() != codes.len()
        || entries.iter().chain(&codes).map(|s| s.len()).sum::<usize>() > 256 * 1024
    {
        return Ok(false);
    }
    for (field, values) in [("entries", entries), ("entryValues", codes)] {
        let values = values
            .into_iter()
            .map(|value| vm.alloc_string(value))
            .collect();
        let value = vm
            .alloc_native(
                "[Ljava/lang/CharSequence;",
                Native::Array(dexvm::vm::object::ArrayData::Obj(values)),
            )
            .map_err(NatErr::Fatal)?;
        set(vm, item, field, value);
    }
    if let Some(default) = label(node, table, "defaultValue") {
        string(vm, item, "default", default);
    }
    set(vm, item, "listSummary", get(vm, item, "hint"));
    Ok(true)
}
fn populate(vm: &mut Vm, parent: JValue, node: &LayoutElement, table: &ResourceTable) -> R {
    for child in &node.children {
        if !flag(child, table, "isPreferenceVisible", true) {
            continue;
        }
        let class = match tag(child) {
            "PreferenceCategory" | "PreferenceScreen" => Some(CATEGORY),
            "SwitchPreferenceCompat" | "SwitchPreference" | "CheckBoxPreference" => Some(SWITCH),
            "ListPreference" => Some(list_preference::CLASS),
            "Preference" => Some(ITEM),
            _ => None,
        };
        let item = new(vm, class.unwrap_or(ITEM))?;
        let context = get(vm, parent, "context");
        initialize(vm, &[item, context])?;
        for (attr, field) in [("title", "text"), ("summary", "hint")] {
            if let Some(value) = label(child, table, attr) {
                string(vm, item, field, value);
            }
        }
        let Some(class) = class else {
            add_unavailable(vm, parent, item)?;
            continue;
        };
        if class == list_preference::CLASS && !list_attributes(vm, item, child, table)? {
            add_unavailable(vm, parent, item)?;
            continue;
        }
        if let Some(key) = label(child, table, "key") {
            string(vm, item, "key", key);
        }
        let enabled = flag(child, table, "enabled", true) && flag(child, table, "selectable", true);
        let persistent = flag(child, table, "persistent", true);
        set(vm, item, "enabled", JValue::Int(enabled.into()));
        set(vm, item, "persistent", JValue::Int(persistent.into()));
        if class == SWITCH {
            if let Some(default) = boolean(child, table, "defaultValue") {
                set(vm, item, "default", JValue::Int(default.into()));
            }
        }
        add_preference(vm, &[parent, item])?;
        if class == CATEGORY {
            populate(vm, item, child, table)?;
        }
    }
    Ok(JValue::Null)
}

fn add_unavailable(vm: &mut Vm, parent: JValue, item: JValue) -> R {
    if text(vm, get(vm, item, "text")).is_empty() {
        string(vm, item, "text", "Unavailable setting");
    }
    string(
        vm,
        item,
        "error",
        "This setting is unavailable on this device.",
    );
    set(vm, item, "enabled", JValue::Int(0));
    add(vm, parent, item)
}

pub(super) fn inflate(vm: &mut Vm, args: &[JValue]) -> R {
    let table =
        crate::assets::resource_table(vm).ok_or_else(|| failure(vm, "missing resource table"))?;
    let root = table
        .path(args[1].as_int() as u32)
        .filter(|p| p.starts_with("res/") && !p.contains(".."))
        .and_then(|path| vm.read_resource(&path).ok().flatten())
        .and_then(|bytes| dexvm::manifest::parse_layout(&bytes).ok())
        .filter(|node| tag(node) == "PreferenceScreen")
        .ok_or_else(|| failure(vm, "invalid XML preference screen"))?;
    let node = match args.get(2).filter(|key| !key.is_null_ref()) {
        Some(key) => select(&root, &table, &text(vm, *key))
            .ok_or_else(|| failure(vm, "missing preference root"))?,
        None => &root,
    };
    let previous = get(vm, args[0], "screen");
    let screen = if args.len() == 2 && !previous.is_null_ref() {
        previous
    } else {
        let screen = new(vm, SCREEN)?;
        let context = activity(vm, &[])?;
        initialize(vm, &[screen, context])?;
        screen
    };
    populate(vm, screen, node, &table)?;
    set(vm, args[0], "screen", screen);
    Ok(JValue::Null)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn switch_default_and_reopen_use_existing_storage() {
        let package = include_bytes!("../../../../../../Tests/Fixtures/custom-settings.cs3");
        let mut runtime = crate::Runtime::prepare(package, crate::bundled_sdk::BUNDLED_SDK).unwrap();
        let vm = runtime.context.vm();
        super::super::super::install(vm).unwrap();
        install_controls(vm).unwrap();
        let root = LayoutElement {
            name: "PreferenceScreen".into(),
            attributes: Default::default(),
            children: vec![LayoutElement {
                name: "androidx.preference.SwitchPreferenceCompat".into(),
                attributes: [
                    ("key".into(), ResEntry::Str("toggle".into())),
                    ("defaultValue".into(), ResEntry::Int(-1)),
                ]
                .into(),
                children: vec![],
            }],
        };
        let open = |vm: &mut Vm| {
            let screen = new(vm, SCREEN).unwrap();
            populate(vm, screen, &root, &ResourceTable::default()).unwrap();
            list(vm, get(vm, screen, "children"))[0]
        };
        let item = open(vm);
        assert_eq!(get(vm, item, "checked"), JValue::Int(1));
        let store = storage(vm).unwrap();
        let key = vm.alloc_string("toggle");
        assert_eq!(
            invoke(
                vm,
                store,
                "getBoolean",
                "(Ljava/lang/String;Z)Z",
                vec![key, JValue::Int(0)]
            )
            .unwrap(),
            JValue::Int(1),
            "the guest observes the default before anyone toggles the setting"
        );
        change(vm, item, false).unwrap();
        let item = open(vm);
        assert_eq!(get(vm, item, "checked"), JValue::Int(0));
    }

    #[test]
    fn compiled_list_and_switches_work_next_to_unsupported_rows() {
        let package = include_bytes!("../../../../../../Tests/Fixtures/custom-settings.cs3");
        let mut runtime = crate::Runtime::prepare(package, crate::bundled_sdk::BUNDLED_SDK).unwrap();
        let vm = runtime.context.vm();
        super::super::super::install(vm).unwrap();
        install_controls(vm).unwrap();
        let table = crate::assets::resource_table(vm).unwrap();
        let xml_id = table.identifiers[&("xml".into(), "preference_settings".into())];
        let open = |vm: &mut Vm| {
            let fragment = new(vm, FRAGMENT).unwrap();
            invoke(
                vm,
                fragment,
                "setPreferencesFromResource",
                "(ILjava/lang/String;)V",
                vec![JValue::Int(xml_id as i32), JValue::Null],
            )
            .unwrap();
            let root = get(vm, fragment, "screen");
            screen(vm, root).unwrap();
            snapshot(vm).unwrap()
        };
        let state = open(vm);
        let rows = state["children"].as_array().unwrap();
        assert_eq!(rows.len(), 6);
        assert_eq!(rows[0]["checked"], true);
        assert_eq!(rows[1]["title"], "Quality");
        assert_eq!(rows[1]["enabled"], true);
        for row in &rows[2..4] {
            assert_eq!(row["enabled"], false);
            assert!(!row["error"].as_str().unwrap().is_empty());
        }
        let act_on = |node: &Value, kind: &str, checked: bool| json!({"id": node["id"], "title": node["title"], "kind": kind, "checked": checked});
        assert!(act(vm, &act_on(&rows[2], "click", false)).is_err());

        let prefs = storage(vm).unwrap();
        let transient = vm.alloc_string("transient");
        let implicit = vm.alloc_string("implicit");
        // Opening and then changing an explicitly nonpersistent toggle never writes its key.
        assert_eq!(rows[4]["checked"], true);
        act(vm, &act_on(&rows[4], "toggle", false)).unwrap();
        for key in [transient, implicit] {
            assert_eq!(
                invoke(vm, prefs, "contains", "(Ljava/lang/String;)Z", vec![key]).unwrap(),
                JValue::Int(0)
            );
        }

        act(vm, &act_on(&rows[1], "click", false)).unwrap();
        let menu = snapshot(vm).unwrap();
        assert_eq!(menu["children"][0]["title"], "Automatic");
        assert_eq!(menu["children"][0]["checked"], true);
        assert_eq!(menu["children"][1]["title"], "High");
        act(vm, &act_on(&menu["children"][1], "click", false)).unwrap();
        let key = vm.alloc_string("quality");
        let saved = invoke(
            vm,
            prefs,
            "getString",
            "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
            vec![key, JValue::Null],
        )
        .unwrap();
        assert_eq!(text(vm, saved), "high");

        let reopened = open(vm);
        assert_eq!(reopened["children"][4]["checked"], true);
        act(vm, &act_on(&reopened["children"][1], "click", false)).unwrap();
        assert_eq!(snapshot(vm).unwrap()["children"][1]["checked"], true);
    }
}
