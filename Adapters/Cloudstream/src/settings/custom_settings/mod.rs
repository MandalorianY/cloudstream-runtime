//! Execute extension-owned Android settings callbacks into a bounded, renderer-neutral tree.
mod animation;
mod app_preferences;
mod color_states;
mod compose;
mod controls;
mod dialogs;
mod host_events;
mod lifecycle;
mod live_data;
mod menus;
mod preference_fragments;
mod prompt_fragments;
mod recycler;
mod resources;
mod sheets;
mod spinner;
mod state_animator;
mod transactions;
mod vector_drawables;
mod widgets;
use dexvm::vm::{
    native::{NatErr, NativeEntry, NativeFn},
    object::Native,
    value::JValue,
    Vm,
};
use serde_json::{json, Value};
const ROOT: &str = "Lapp/cloudstream/SettingsRoots;";
type R = Result<JValue, NatErr>;

fn failure(vm: &mut Vm, message: &str) -> NatErr {
    NatErr::Throw(vm.err_iae(message))
}
fn roots(vm: &mut Vm) -> Result<u32, NatErr> {
    vm.ensure_class_by_desc(ROOT).map_err(NatErr::Fatal)
}
fn retain(vm: &mut Vm, value: JValue) -> R {
    let id = roots(vm)?;
    if vm.classes[id as usize].statics.contains(&value) {
        return Ok(value);
    }
    if let Some(slot) = vm.classes[id as usize]
        .statics
        .iter_mut()
        .skip(2)
        .find(|slot| slot.is_null_ref())
    {
        *slot = value;
        return Ok(value);
    }
    if vm.classes[id as usize].statics.len() >= 4096 {
        return Err(failure(vm, "settings view limit"));
    }
    vm.classes[id as usize].statics.push(value);
    Ok(value)
}
fn allocate(vm: &mut Vm, class: &str) -> R {
    let cid = vm.ensure_class_by_desc(class).map_err(NatErr::Fatal)?;
    let value = JValue::Obj(vm.alloc_instance(cid).map_err(NatErr::Fatal)?);
    vm.arena.objects[value.as_obj() as usize].native = Some(Native::Map(vec![]));
    Ok(value)
}
fn new(vm: &mut Vm, class: &str) -> R {
    let value = allocate(vm, class)?;
    retain(vm, value)
}
fn text(vm: &Vm, value: JValue) -> String {
    match value {
        JValue::Obj(id) => match &vm.arena.objects[id as usize].native {
            Some(
                Native::Str(s) | Native::StringBuilder(s) | Native::StyledText { text: s, .. },
            ) => s.clone(),
            _ => String::new(),
        },
        _ => String::new(),
    }
}
fn control_storage(vm: &Vm, value: JValue) -> JValue {
    if let JValue::Obj(id) = value {
        if let Some(Native::BrowserView(browser)) = &vm.arena.objects[id as usize].native {
            return browser.settings_metadata;
        }
    }
    value
}
fn get(vm: &Vm, value: JValue, key: &str) -> JValue {
    if let JValue::Obj(id) = control_storage(vm, value) {
        if let Some(Native::Map(entries)) = &vm.arena.objects[id as usize].native {
            return entries
                .iter()
                .find(|(k, _)| text(vm, *k) == key)
                .map(|(_, v)| *v)
                .unwrap_or(JValue::Null);
        }
    }
    JValue::Null
}
fn set(vm: &mut Vm, value: JValue, key: &str, data: JValue) {
    let JValue::Obj(id) = control_storage(vm, value) else {
        return;
    };
    let found = match &vm.arena.objects[id as usize].native {
        Some(Native::Map(entries)) => entries.iter().position(|(k, _)| text(vm, *k) == key),
        _ => None,
    };
    let key_value = if found.is_none() {
        vm.alloc_string(key)
    } else {
        JValue::Null
    };
    let native = &mut vm.arena.objects[id as usize].native;
    if !matches!(native, Some(Native::Map(_))) {
        *native = Some(Native::Map(vec![]));
    }
    if let Some(Native::Map(entries)) = native {
        if let Some(index) = found {
            entries[index].1 = data;
        } else {
            entries.push((key_value, data));
        }
    }
}
fn string(vm: &mut Vm, object: JValue, key: &str, value: &str) {
    let s = vm.alloc_string(value);
    set(vm, object, key, s);
}
fn list(vm: &Vm, value: JValue) -> Vec<JValue> {
    let JValue::Obj(id) = value else {
        return vec![];
    };
    match &vm.arena.objects[id as usize].native {
        Some(Native::List(values)) => values.clone(),
        Some(Native::Array(dexvm::vm::object::ArrayData::Obj(values))) => values.clone(),
        _ => vec![],
    }
}
fn array(vm: &mut Vm, values: Vec<JValue>) -> R {
    let value = allocate(vm, "Ljava/util/ArrayList;")?;
    vm.arena.objects[value.as_obj() as usize].native = Some(Native::List(values));
    Ok(value)
}
fn add(vm: &mut Vm, parent: JValue, child: JValue) -> R {
    append_child(vm, parent, child)?;
    set(vm, child, "viewParent", parent);
    controls::attach_radio(vm, parent, child)
}
fn append_child(vm: &mut Vm, parent: JValue, child: JValue) -> R {
    if let JValue::Obj(id) = get(vm, parent, "children") {
        if let Some(Native::List(values)) = &mut vm.arena.objects[id as usize].native {
            if values.len() >= 512 {
                return Err(failure(vm, "settings child limit"));
            }
            values.push(child);
            return Ok(JValue::Null);
        }
    }
    let cid = vm
        .ensure_class_by_desc("Ljava/util/ArrayList;")
        .map_err(NatErr::Fatal)?;
    let value = JValue::Obj(vm.alloc_instance(cid).map_err(NatErr::Fatal)?);
    vm.arena.objects[value.as_obj() as usize].native = Some(Native::List(vec![child]));
    set(vm, parent, "children", value);
    Ok(JValue::Null)
}
fn invoke(vm: &mut Vm, receiver: JValue, name: &str, signature: &str, args: Vec<JValue>) -> R {
    if receiver.is_null_ref() {
        return Ok(JValue::Null);
    }
    // Let guest callers catch exceptions thrown by nested lifecycle callbacks.
    vm.invoke_virtual_args(receiver, name, signature, args)
        .map_err(|error| match error {
            dexvm::vm::error::JvmError::Uncaught(id) => NatErr::Throw(id),
            other => NatErr::Fatal(other),
        })
}
pub fn installed_activity(vm: &mut Vm) -> Option<JValue> {
    let descriptor = vm.intern(ROOT);
    let class = *vm.class_by_desc.get(&descriptor)?;
    vm.classes[class as usize].statics.first().copied()
}
pub fn activity(vm: &mut Vm, _: &[JValue]) -> R {
    let id = roots(vm)?;
    Ok(vm.classes[id as usize].statics[0])
}
fn screen(vm: &mut Vm, value: JValue) -> R {
    let id = roots(vm)?;
    let current = vm.classes[id as usize].statics[1];
    if current != value {
        set(vm, value, "previous", current);
    }
    vm.classes[id as usize].statics[1] = value;
    Ok(value)
}
type MethodBinding = (&'static str, &'static str, NativeFn);

fn register_methods(
    vm: &mut Vm,
    class: &'static str,
    instance: bool,
    methods: &[MethodBinding],
) -> Result<(), String> {
    for &(name, sig, f) in methods {
        register(vm, class, name, sig, instance, f)?;
    }
    Ok(())
}

fn register(
    vm: &mut Vm,
    class: &'static str,
    name: &'static str,
    sig: &'static str,
    instance: bool,
    f: NativeFn,
) -> Result<(), String> {
    let entry = NativeEntry {
        class,
        name,
        sig,
        instance,
        f,
    };
    vm.register_native(entry).map_err(|e| e.to_string())?;
    let cid = vm.ensure_class_by_desc(class).map_err(|e| e.to_string())?;
    let key = (vm.intern(class), vm.intern(name), vm.intern(sig));
    for method in &mut vm.classes[cid as usize].methods {
        if method.name == key.1 && method.sig == key.2 {
            method.native_key = Some(key);
        }
    }
    Ok(())
}
pub(crate) fn install_prompt_styles(vm: &mut Vm) -> Result<(), String> {
    compose::install_values(vm)?;
    menus::install_list(vm)?;
    color_states::install(vm)?;
    controls::install_typefaces(vm)?;
    dialogs::install_manager(vm)?;
    transactions::install(vm)?;
    prompt_fragments::install(vm)?;
    dialogs::back::install(vm)?;
    sheets::install(vm)?;
    app_preferences::install(vm)?;
    recycler::install(vm)?;
    widgets::install_layout_params(vm)?;
    widgets::install_drawable_styles(vm)?;
    widgets::install_colors(vm)
}

pub fn install(vm: &mut Vm) -> Result<(), String> {
    fn noop(_: &mut Vm, _: &[JValue]) -> R {
        Ok(JValue::Null)
    }
    for class in [
        ROOT,
        "Landroidx/recyclerview/widget/RecyclerView$LayoutManager;",
        "Landroid/content/DialogInterface$OnClickListener;",
        "Landroid/widget/CompoundButton$OnCheckedChangeListener;",
        "Landroid/view/View$OnFocusChangeListener;",
        "Landroid/widget/TextView$OnEditorActionListener;",
        "Lorg/xmlpull/v1/XmlPullParser;",
        "Landroid/widget/CompoundButton;",
        "Landroid/widget/CheckBox;",
        "Landroidx/recyclerview/widget/RecyclerView;",
        "Landroidx/fragment/app/Fragment;",
        "Landroidx/fragment/app/FragmentManager;",
        "Lcom/google/android/material/bottomsheet/BottomSheetDialogFragment;",
        "Landroid/app/AlertDialog$Builder;",
        "Landroidx/appcompat/app/AlertDialog$Builder;",
        "Landroid/app/AlertDialog;",
        "Landroidx/appcompat/app/AlertDialog;",
        "Landroidx/appcompat/app/AppCompatDialog;",
        "Landroid/content/res/XmlResourceParser;",
        "Landroid/util/DisplayMetrics;",
    ] {
        register(vm, class, "__settingsRetain", "()V", false, noop)?;
    }
    let id = roots(vm).map_err(|e| format!("{e:?}"))?;
    let host =
        new(vm, "Landroidx/appcompat/app/AppCompatActivity;").map_err(|e| format!("{e:?}"))?;
    vm.classes[id as usize].statics = vec![host, JValue::Null];
    let parser = vm
        .ensure_class_by_desc("Lorg/xmlpull/v1/XmlPullParser;")
        .map_err(|e| e.to_string())?;
    let xml = vm
        .ensure_class_by_desc("Landroid/content/res/XmlResourceParser;")
        .map_err(|e| e.to_string())?;
    vm.classes[xml as usize].interfaces.push(parser);
    host_events::install(vm)?;
    app_preferences::install(vm)?;
    widgets::install(vm)?;
    controls::install(vm)?;
    spinner::install(vm)?;
    menus::install(vm)?;
    animation::install(vm)?;
    resources::install(vm)?;
    dialogs::install(vm)?;
    sheets::install(vm)?;
    preference_fragments::install(vm)?;
    vector_drawables::install(vm)?;
    compose::install(vm)?;
    register(
        vm,
        "Lcom/lagradost/cloudstream3/CommonActivity;",
        "getActivity",
        "()Landroid/app/Activity;",
        true,
        activity,
    )
}
fn id(vm: &mut Vm, value: JValue) -> Result<usize, String> {
    let root = roots(vm).map_err(|e| format!("{e:?}"))?;
    vm.classes[root as usize]
        .statics
        .iter()
        .enumerate()
        .skip(2)
        .find(|(_, v)| **v == value)
        .map(|(index, _)| index)
        .ok_or("unknown control".into())
}
fn clickable(vm: &Vm, value: JValue) -> bool {
    !get(vm, value, "click").is_null_ref() || spinner::has_autocomplete_choices(vm, value)
}
fn node(
    vm: &mut Vm,
    value: JValue,
    depth: usize,
    seen: &mut std::collections::HashSet<usize>,
    text_bytes: &mut usize,
) -> Result<Value, String> {
    if depth > 20 || seen.len() >= 1024 {
        return Err("settings tree limit".into());
    }
    let id = id(vm, value)?;
    if !seen.insert(id) {
        return Err("settings view has multiple parents".into());
    }
    let children = list(vm, get(vm, value, "children"))
        .into_iter()
        .filter(|v| get(vm, *v, "visibility").as_int() == 0)
        .collect::<Vec<_>>();
    let kind = text(vm, get(vm, value, "kind"));
    let password = kind == "password";
    let mut title = if password { String::new() } else { text(vm, get(vm, value, "text")) };
    if !password && depth == 0 && title.is_empty() {
        title = children
            .iter()
            .find_map(|child| {
                let title = text(vm, get(vm, *child, "screenTitle"));
                (!title.is_empty()).then_some(title)
            })
            .unwrap_or_default();
    }
    let mut error = text(vm, get(vm, value, "error"));
    let mut hint = text(vm, get(vm, value, "hint"));
    if password {
        let secret = text(vm, get(vm, value, "text"));
        if !secret.is_empty() {
            if error.contains(&secret) { error.clear(); }
            if hint.contains(&secret) { hint.clear(); }
        }
    }
    *text_bytes += kind.len() + title.len() + error.len() + hint.len();
    if *text_bytes > 256 * 1024 {
        return Err("settings text limit".into());
    }
    let children = children
        .into_iter()
        .map(|v| node(vm, v, depth + 1, seen, text_bytes))
        .collect::<Result<Vec<_>, _>>()?;
    let mut result = json!({"id":id,"kind":kind,"title":title,"enabled":get(vm,value,"enabled")!=JValue::Int(0),"checked":get(vm,value,"checked")==JValue::Int(1),"clickable":clickable(vm,value),"error":error,"hint":hint,"canGoBack":dialogs::back::available(vm,value),"horizontal":get(vm,value,"orientation")==JValue::Int(0),"children":children});
    if let JValue::Int(color) = get(vm, get(vm, value, "backgroundTint"), "defaultColor") {
        result["backgroundTint"] = json!(color as u32);
    }
    if get(vm, value, "textSelectable").truthy() {
        result["textSelectable"] = json!(true);
    }
    if let JValue::Int(clip) = get(vm, value, "clipChildren") {
        result["clipping"] = json!(if clip == 0 { "visible" } else { "bounds" });
    }
    match get(vm, value, "direction") {
        JValue::Int(value @ 0..=1) => result["direction"] = json!(value),
        JValue::Int(3) => {
            let rtl =
                dexvm::vm::browser::locale_rtl(vm).map_err(|_| "locale unavailable".to_string())?;
            result["direction"] = json!(i32::from(rtl));
        }
        _ => {}
    }
    // Radio selection is mutually exclusive; it is not a Boolean setting.
    if !get(vm, value, "radioParent").is_null_ref() {
        result["selectionRole"] = json!("radio");
    }
    Ok(result)
}
pub fn snapshot(vm: &mut Vm) -> Result<Value, String> {
    let current = visible_screen(vm).map_err(|e| format!("{e:?}"))?;
    if current.is_null_ref() {
        return Ok(Value::Null);
    }
    node(
        vm,
        current,
        0,
        &mut std::collections::HashSet::new(),
        &mut 0,
    )
}

fn visible_screen(vm: &mut Vm) -> R {
    let root = roots(vm)?;
    let current = vm.classes[root as usize].statics[1];
    let mut pending = vec![current];
    for _ in 0..4096 {
        let Some(value) = pending.pop() else {
            break;
        };
        let dialog = get(vm, value, "composeDialog");
        if !dialog.is_null_ref() {
            return Ok(dialog);
        }
        pending.extend(list(vm, get(vm, value, "children")));
    }
    Ok(current)
}
pub(super) fn refresh_spinners(vm: &mut Vm) -> Result<(), NatErr> {
    let mut pending = vec![visible_screen(vm)?];
    let mut seen = std::collections::HashSet::new();
    while let Some(value) = pending.pop() {
        if value.is_null_ref() || !seen.insert(value.as_obj()) {
            continue;
        }
        if seen.len() > 4096 {
            return Err(failure(vm, "settings view limit"));
        }
        if get(vm, value, "visibility").as_int() != 0 {
            continue;
        }
        spinner::refresh(vm, value)?;
        menus::refresh(vm, value)?;
        pending.extend(list(vm, get(vm, value, "children")).into_iter().rev());
    }
    Ok(())
}
pub fn act(vm: &mut Vm, action: &Value) -> Result<(), String> {
    let root = roots(vm).map_err(|e| format!("{e:?}"))?;
    let index = action["id"].as_u64().ok_or("missing control")? as usize;
    let target = *vm.classes[root as usize]
        .statics
        .get(index)
        .ok_or("unknown control")?;
    let current = visible_screen(vm).map_err(|e| format!("{e:?}"))?;
    let mut pending = vec![current];
    let mut reachable = false;
    for _ in 0..4096 {
        let Some(value) = pending.pop() else {
            break;
        };
        if get(vm, value, "enabled") == JValue::Int(0) || get(vm, value, "visibility").as_int() != 0
        {
            continue;
        }
        if value == target {
            reachable = true;
            break;
        }
        pending.extend(list(vm, get(vm, value, "children")));
    }
    if !reachable {
        return Err("control is no longer visible".into());
    }
    let kind = text(vm, get(vm, target, "kind"));
    let valid = match action["kind"].as_str() {
        Some("click") => {
            clickable(vm, target) || kind == "button" || kind == "choice"
        }
        Some("browser") => kind == "browser",
        Some("toggle") => kind == "toggle",
        Some("text") => matches!(kind.as_str(), "text" | "password"),
        Some("back") => target == current && dialogs::back::available(vm, target),
        _ => false,
    };
    if !valid {
        return Err("invalid control action".into());
    }
    let title = if kind == "password" { String::new() } else { text(vm, get(vm, target, "text")) };
    if title != action["title"].as_str().unwrap_or("") {
        return Err("settings changed; reopen the screen".into());
    }
    if get(vm, target, "enabled") == JValue::Int(0) {
        return Err("disabled control".into());
    }
    if get(vm, target, "composeCallback") == JValue::Int(1)
        || (action["kind"] == "back" && !get(vm, target, "backHandler").is_null_ref())
    {
        return compose::act(vm, target, action)
            .map(|_| ())
            .map_err(|e| format!("settings callback: {e:?}"));
    }
    let result = match action["kind"].as_str() {
        Some("click") if !get(vm, target, "preferenceClick").is_null_ref() => invoke(
            vm,
            get(vm, target, "preferenceClick"),
            "onPreferenceClick",
            "(Landroidx/preference/Preference;)Z",
            vec![target],
        ),
        Some("toggle") if get(vm, target, "preferenceToggle") == JValue::Int(1) => {
            preference_fragments::change(
                vm,
                target,
                action["checked"].as_bool().ok_or("missing toggle")?,
            )
        }
        Some("click") => preference_fragments::click(vm, target)
            .unwrap_or_else(|| widgets::click(vm, &[target])),
        Some("browser") => {
            let title = get(vm, target, "text");
            dexvm::vm::browser::present_settings_page(vm, target, title, |vm| {
                visible_screen(vm).ok() == Some(current)
            })
        }

        Some("toggle") => widgets::checked(
            vm,
            &[
                target,
                JValue::Int(i32::from(
                    action["checked"].as_bool().ok_or("missing toggle")?,
                )),
            ],
        ),
        Some("text") => {
            let s = action["text"].as_str().ok_or("missing text")?;
            if s.len() > 8192 {
                return Err("text limit".into());
            }
            let s = vm.alloc_string(s);
            widgets::set_text(vm, &[target, s])
        }
        Some("back") => dialogs::back::handle(vm, target),
        _ => return Err("unknown settings action".into()),
    };
    result
        .and_then(|_| refresh_spinners(vm))
        .map_err(|e| format!("settings callback: {e:?}"))
}

#[cfg(test)]
mod tests;
