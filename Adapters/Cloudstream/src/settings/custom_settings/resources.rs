use super::*;
const TYPED_ARRAY: &str = "Landroid/content/res/TypedArray;";
fn styled_attributes(vm: &mut Vm, _: &[JValue]) -> R {
    allocate(vm, TYPED_ARRAY)
}
fn fallback_color(_: &mut Vm, args: &[JValue]) -> R {
    // The render target supplies its own theme. Use the guest's default for theme colors.
    Ok(args[2])
}
fn recycle_attributes(_: &mut Vm, _: &[JValue]) -> R {
    Ok(JValue::Null)
}
use crate::assets::resource_table as table;
use dexvm::manifest::{parse_layout, LayoutElement, ResEntry};
fn resource_text(id: u32, lookup: impl FnOnce(u32) -> Option<String>) -> String {
    match id {
        17039370 => "OK".into(),
        17039360 => "Cancel".into(),
        _ => lookup(id).unwrap_or_default(),
    }
}
pub fn resolve_text(vm: &mut Vm, value: JValue) -> JValue {
    if let JValue::Int(id) = value {
        let string = resource_text(id as u32, |id| table(vm).and_then(|t| t.string(id)));
        vm.alloc_owned_string(string)
    } else {
        value
    }
}
fn resources(vm: &mut Vm, _: &[JValue]) -> R {
    let host = activity(vm, &[])?;
    let current = get(vm, host, "resources");
    if !current.is_null_ref() {
        return Ok(current);
    }
    let current = allocate(vm, "Landroid/content/res/Resources;")?;
    set(vm, host, "resources", current);
    Ok(current)
}
fn string_resource(vm: &mut Vm, a: &[JValue]) -> R {
    let resolved = resolve_text(vm, a[1]);
    let mut result = text(vm, resolved);
    if let Some(values) = a.get(2) {
        for (i, value) in list(vm, *values).iter().enumerate() {
            let replacement = if let JValue::Obj(id) = value {
                match &vm.arena.objects[*id as usize].native {
                    Some(Native::IntBox(v)) => v.to_string(),
                    _ => text(vm, *value),
                }
            } else {
                value.as_int().to_string()
            };
            result = result
                .replace(&format!("%{}$d", i + 1), &replacement)
                .replace(&format!("%{}$s", i + 1), &replacement);
        }
    }
    Ok(vm.alloc_string(&result))
}
fn layout(vm: &mut Vm, a: &[JValue]) -> R {
    let value = allocate(vm, "Landroid/content/res/XmlResourceParser;")?;
    set(vm, value, "resourceId", a[1]);
    Ok(value)
}
fn inflater(vm: &mut Vm, a: &[JValue]) -> R {
    let value = allocate(vm, "Landroid/view/LayoutInflater;")?;
    set(vm, value, "context", a[0]);
    Ok(value)
}

fn owner_inflater(vm: &mut Vm, a: &[JValue]) -> R {
    let cached = get(vm, a[0], "inflater");
    if !cached.is_null_ref() { return Ok(cached); }
    let mut context = get(vm, a[0], "attachedContext");
    if context.is_null_ref() { context = get(vm, a[0], "context"); }
    if context.is_null_ref() { context = activity(vm, &[])?; }
    let value = inflater(vm, &[context])?;
    if matches!(vm.arena.objects[a[0].as_obj() as usize].native, Some(Native::Map(_))) {
        set(vm, a[0], "inflater", value);
    }
    Ok(value)
}
// An image-only control can lack text. Prefer the layout's accessibility
// description, then an exact semantic ID. Never infer an action from a substring.
fn action_label(name: &str) -> Option<&'static str> {
    match name {
        "save" | "save_btn" | "btn_save" | "save_button" | "button_save" | "saveButton"
        | "btnSave" => Some("Save"),
        "cancel" | "cancel_btn" | "btn_cancel" | "cancel_button" | "button_cancel" => {
            Some("Cancel")
        }
        "close" | "close_btn" | "btn_close" | "close_button" | "button_close" => Some("Close"),
        _ => None,
    }
}

#[test]
fn action_ids_are_exact() {
    assert_eq!(action_label("btn_save"), Some("Save"));
    assert_eq!(action_label("save_btn"), Some("Save"));
    assert_eq!(action_label("save_and_delete"), None);
    assert_eq!(action_label("unsaved"), None);
}

fn layout_class(name: &str) -> String {
    match name {
        "View" => "Landroid/view/View;".to_owned(),
        "WebView" => "Landroid/webkit/WebView;".to_owned(),
        _ if name.contains('.') => format!("L{};", name.replace('.', "/")),
        _ => format!("Landroid/widget/{};", name),
    }
}

fn element(vm: &mut Vm, node: LayoutElement, resources: &dexvm::manifest::ResourceTable) -> R {
    let class = layout_class(&node.name);
    let value = new(vm, &class)?;
    let kind = if class == "Landroid/webkit/WebView;" {
        let context = activity(vm, &[])?;
        // This is a real brokered page, not a settings-map stand-in. Keep the
        // control metadata separate from WebView state and its cookie scope.
        let metadata = allocate(vm, "Ljava/lang/Object;")?;
        retain(vm, metadata)?;
        invoke(vm, value, "<init>", "(Landroid/content/Context;)V", vec![context])?;
        if let Some(Native::BrowserView(browser)) = &mut vm.arena.objects[value.as_obj() as usize].native {
            browser.settings_metadata = metadata;
        } else {
            return Err(failure(vm, "WebView did not create a browser page"));
        }
        string(vm, value, "text", "Open browser");
        "browser"
    } else if node.name.ends_with("EditText") {
        "text"
    } else if node.name.ends_with("CheckBox") || node.name.ends_with("RadioButton") {
        "toggle"
    } else {
        "group"
    };
    string(vm, value, "kind", kind);
    let mut description = JValue::Null;
    for (key, entry) in node.attributes {
        let v = match entry {
            ResEntry::Str(s) => vm.alloc_string(&s),
            ResEntry::Ref(id) => {
                if key == "id" {
                    JValue::Int(id as i32)
                } else {
                    vm.alloc_owned_string(resource_text(id, |id| resources.string(id)))
                }
            }
            ResEntry::Int(i) => JValue::Int(i as i32),
        };
        match key.as_str() {
            "id" => set(vm, value, "viewId", v),
            "text" => set(vm, value, "text", v),
            "contentDescription" => description = v,
            "enabled" | "hint" | "checked" | "orientation" | "visibility" => {
                set(vm, value, &key, v)
            }
            _ => {}
        }
    }
    if node.name.ends_with("ImageButton") && text(vm, get(vm, value, "text")).is_empty() {
        let id = get(vm, value, "viewId").as_int() as u32;
        if !text(vm, description).is_empty() {
            set(vm, value, "text", description);
        } else if let Some(label) =
            resources
                .identifiers
                .iter()
                .find_map(|((kind, name), resource)| {
                    (kind == "id" && id != 0 && *resource == id)
                        .then(|| action_label(name))
                        .flatten()
                })
        {
            string(vm, value, "text", label);
        }
    }
    for child in node.children {
        let child = element(vm, child, resources)?;
        add(vm, value, child)?;
    }
    Ok(value)
}
#[test]
fn webview_layout_resolves_the_platform_class() {
    assert_eq!(layout_class("WebView"), "Landroid/webkit/WebView;");
    assert_eq!(layout_class("android.webkit.WebView"), "Landroid/webkit/WebView;");
}

fn inflate(vm: &mut Vm, a: &[JValue]) -> R {
    let id = if matches!(a[1], JValue::Int(_)) {
        a[1]
    } else {
        get(vm, a[1], "resourceId")
    }
    .as_int() as u32;
    let resources = table(vm).ok_or_else(|| failure(vm, "missing resources"))?;
    let path = resources
        .path(id)
        .ok_or_else(|| failure(vm, "missing layout"))?;
    let layout = vm
        .read_resource(&path)
        .map_err(NatErr::Fatal)?
        .and_then(|bytes| parse_layout(&bytes).ok())
        .ok_or_else(|| failure(vm, "invalid layout"))?;
    let parent = a[2];
    let attach = !parent.is_null_ref() && a.get(3).is_none_or(|v| v.as_int() != 0);
    if layout.name == "merge" {
        if !attach { return Err(failure(vm, "merge requires an attached root")); }
        for child in layout.children {
            let item = element(vm, child, &resources)?;
            add(vm, parent, item)?;
        }
        return Ok(parent);
    }
    let root = element(vm, layout, &resources)?;
    if attach {
        add(vm, parent, root)?;
        return Ok(parent);
    }
    Ok(root)
}
fn metrics(vm: &mut Vm, a: &[JValue]) -> R {
    let current = get(vm, a[0], "displayMetrics");
    if !current.is_null_ref() {
        return Ok(current);
    }
    let v = allocate(vm, "Landroid/util/DisplayMetrics;")?;
    vm.instance_field_set(v.as_obj(), "density", JValue::Float(1.0));
    vm.instance_field_set(v.as_obj(), "scaledDensity", JValue::Float(1.0));
    set(vm, a[0], "displayMetrics", v);
    Ok(v)
}
fn configuration(vm: &mut Vm, _: &[JValue]) -> R {
    if let Some(host) = installed_activity(vm) {
        let current = get(vm, host, "configuration");
        if !current.is_null_ref() {
            return Ok(current);
        }
    }
    let config = allocate(vm, "Landroid/content/res/Configuration;")?;
    // UI_MODE_TYPE_NORMAL; a headless host has no forced night mode.
    vm.instance_field_set(config.as_obj(), "uiMode", JValue::Int(1));
    Ok(config)
}
fn locales(vm: &mut Vm, _: &[JValue]) -> R {
    allocate(vm, "Landroid/os/LocaleList;")
}
fn locale(vm: &mut Vm, _: &[JValue]) -> R {
    vm.invoke_static(
        "Ljava/util/Locale;",
        "getDefault",
        "()Ljava/util/Locale;",
        vec![],
    )
    .map_err(NatErr::Fatal)
}
pub fn install(vm: &mut Vm) -> Result<(), String> {
    register(
        vm,
        "Landroid/content/Context;",
        "obtainStyledAttributes",
        "([I)Landroid/content/res/TypedArray;",
        true,
        styled_attributes,
    )?;
    register(vm, TYPED_ARRAY, "getColor", "(II)I", true, fallback_color)?;
    register(vm, TYPED_ARRAY, "recycle", "()V", true, recycle_attributes)?;
    register(
        vm,
        "Landroidx/fragment/app/Fragment;",
        "getResources",
        "()Landroid/content/res/Resources;",
        true,
        resources,
    )?;
    register(
        vm,
        "Landroid/content/res/Resources;",
        "getConfiguration",
        "()Landroid/content/res/Configuration;",
        true,
        configuration,
    )?;
    register(
        vm,
        "Landroid/content/res/Configuration;",
        "getLocales",
        "()Landroid/os/LocaleList;",
        true,
        locales,
    )?;
    register(
        vm,
        "Landroid/os/LocaleList;",
        "get",
        "(I)Ljava/util/Locale;",
        true,
        locale,
    )?;
    register(
        vm,
        "Landroid/content/Context;",
        "getResources",
        "()Landroid/content/res/Resources;",
        true,
        resources,
    )?;
    register(
        vm,
        "Landroid/view/View;",
        "getResources",
        "()Landroid/content/res/Resources;",
        true,
        resources,
    )?;
    register(
        vm,
        "Lcom/lagradost/cloudstream3/plugins/Plugin;",
        "getResources",
        "()Landroid/content/res/Resources;",
        true,
        resources,
    )?;
    register(
        vm,
        "Landroid/content/res/Resources;",
        "getLayout",
        "(I)Landroid/content/res/XmlResourceParser;",
        true,
        layout,
    )?;
    register(
        vm,
        "Landroid/content/res/Resources;",
        "getDisplayMetrics",
        "()Landroid/util/DisplayMetrics;",
        true,
        metrics,
    )?;
    for sig in [
        "(I)Ljava/lang/String;",
        "(I[Ljava/lang/Object;)Ljava/lang/String;",
    ] {
        register(
            vm,
            "Landroid/content/res/Resources;",
            "getString",
            sig,
            true,
            string_resource,
        )?;
    }
    for owner in ["Landroid/app/Activity;", "Landroid/app/Dialog;", "Landroidx/fragment/app/Fragment;"] {
        register(vm, owner, "getLayoutInflater", "()Landroid/view/LayoutInflater;", true, owner_inflater)?;
    }
    register(vm, "Landroid/view/LayoutInflater;", "getContext", "()Landroid/content/Context;", true, |vm,a| {
        let context = get(vm, a[0], "context");
        if context.is_null_ref() { activity(vm, &[]) } else { Ok(context) }
    })?;
    register(
        vm,
        "Landroid/view/LayoutInflater;",
        "from",
        "(Landroid/content/Context;)Landroid/view/LayoutInflater;",
        false,
        inflater,
    )?;
    for sig in [
        "(Lorg/xmlpull/v1/XmlPullParser;Landroid/view/ViewGroup;Z)Landroid/view/View;",
        "(Lorg/xmlpull/v1/XmlPullParser;Landroid/view/ViewGroup;)Landroid/view/View;",
        "(ILandroid/view/ViewGroup;)Landroid/view/View;",
        "(ILandroid/view/ViewGroup;Z)Landroid/view/View;",
    ] {
        register(
            vm,
            "Landroid/view/LayoutInflater;",
            "inflate",
            sig,
            true,
            inflate,
        )?;
    }
    Ok(())
}

#[test]
fn settings_webview_uses_a_brokered_page_until_the_user_closes_it() {
    use std::{cell::RefCell, rc::Rc};
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    super::install(&mut vm).unwrap();
    let operations = Rc::new(RefCell::new(Vec::new()));
    let log = operations.clone();
    vm.browser = Some(Rc::new(move |request| {
        let c = &request["command"];
        let operation = c["op"].as_str().unwrap();
        log.borrow_mut().push((operation.to_owned(), c["visible"].as_bool()));
        Ok(match operation {
            "create" => json!({"session":"settings-fixture", "userAgent":"Fixture"}),
            "dialog" => json!({}),
            "poll" => json!({"events":[{"kind":"cancel"}]}),
            other => panic!("unexpected browser operation {other}"),
        })
    }));
    let view = element(
        &mut vm,
        LayoutElement {
            name: "WebView".into(),
            attributes: [("id".into(), ResEntry::Int(123))].into(),
            children: Vec::new(),
        },
        &dexvm::manifest::ResourceTable::default(),
    )
    .unwrap();
    assert!(matches!(vm.arena.objects[view.as_obj() as usize].native, Some(Native::BrowserView(_))));
    assert_eq!(get(&vm, view, "viewId"), JValue::Int(123));
    assert_eq!(operations.borrow().as_slice(), &[("create".into(), None)]);
    let owner = new(&mut vm, "Landroid/widget/LinearLayout;").unwrap();
    add(&mut vm, owner, view).unwrap();
    screen(&mut vm, owner).unwrap();
    let id = snapshot(&mut vm).unwrap()["children"][0]["id"].clone();
    assert!(act(&mut vm, &json!({"kind":"browser", "id":id, "title":"wrong"})).is_err());
    act(&mut vm, &json!({"kind":"browser", "id":id, "title":"Open browser"})).unwrap();
    assert_eq!(operations.borrow().as_slice(), &[
        ("create".into(), None),
        ("dialog".into(), Some(true)),
        ("poll".into(), None),
        ("dialog".into(), Some(false)),
    ]);
    assert_eq!(snapshot(&mut vm).unwrap()["children"][0]["kind"], "browser");
}
