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
fn flag(node: &LayoutElement, table: &ResourceTable, key: &str, fallback: bool) -> bool {
    match attr(node, table, key) {
        Some(ResEntry::Int(n)) => *n != 0,
        Some(ResEntry::Str(s)) => s.parse().unwrap_or(fallback),
        _ => fallback,
    }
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
fn populate(vm: &mut Vm, parent: JValue, node: &LayoutElement, table: &ResourceTable) -> R {
    for child in &node.children {
        if !flag(child, table, "isPreferenceVisible", true) {
            continue;
        }
        let class = match tag(child) {
            "PreferenceCategory" | "PreferenceScreen" => CATEGORY,
            "SwitchPreferenceCompat" | "SwitchPreference" | "CheckBoxPreference" => SWITCH,
            "Preference" => ITEM,
            _ => return Err(failure(vm, "unsupported XML preference type")),
        };
        let item = new(vm, class)?;
        let context = get(vm, parent, "context");
        initialize(vm, &[item, context])?;
        for (attr, field) in [("key", "key"), ("title", "text"), ("summary", "hint")] {
            if let Some(value) = label(child, table, attr) {
                string(vm, item, field, value);
            }
        }
        let enabled = flag(child, table, "enabled", true) && flag(child, table, "selectable", true);
        set(vm, item, "enabled", JValue::Int(enabled.into()));
        if class == SWITCH {
            if label(child, table, "key").is_none_or(str::is_empty) {
                return Err(failure(vm, "missing XML preference key"));
            }
            set(
                vm,
                item,
                "default",
                JValue::Int(flag(child, table, "defaultValue", false).into()),
            );
        }
        add_preference(vm, &[parent, item])?;
        if class == CATEGORY {
            populate(vm, item, child, table)?;
        }
    }
    Ok(JValue::Null)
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
        let mut runtime = crate::Runtime::prepare(package, crate::operations::BUNDLED_SDK).unwrap();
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
        change(vm, item, false).unwrap();
        let item = open(vm);
        assert_eq!(get(vm, item, "checked"), JValue::Int(0));
    }
}
