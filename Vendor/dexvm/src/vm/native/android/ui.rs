//! Browser-backed dialog lifecycle. The host renders the browser; guest widget
//! trees retain callbacks and content without embedding an Android renderer.
use super::*;
use crate::vm::browser::request;
use crate::vm::object::AndroidDialogState;
use serde_json::json;

const ANDROID_CONTENT_ID: i32 = 0x0102_0002;
const BUTTON_NEGATIVE: i32 = -2;

fn view_init(vm: &mut Vm, args: &[JValue]) -> R {
    vm.arena.objects[args[0].as_obj() as usize].native = Some(Native::AndroidView {
        properties: Box::default(),
        context: args[1],
        parent: JValue::Null,
        children: vec![],
        text: JValue::Null,
        click: JValue::Null,
    });
    Ok(JValue::Null)
}
/// Reads the first pointer coordinate pair from an `obtain` payload array.
fn first_pointer(vm: &Vm, coords: JValue) -> (f32, f32) {
    let Some(Native::Array(ArrayData::Obj(items))) = payload(vm, coords) else {
        return (0.0, 0.0);
    };
    let Some(&first) = items.first() else {
        return (0.0, 0.0);
    };
    let read = |field: &str| match vm.instance_field(first.as_obj(), field) {
        Some(JValue::Float(value)) => value,
        Some(JValue::Int(raw)) => f32::from_bits(raw as u32),
        _ => 0.0,
    };
    (read("x"), read("y"))
}

fn properties(vm: &mut Vm, view: JValue) -> Result<&mut crate::vm::object::ViewProperties, NatErr> {
    if view.is_null_ref() {
        return Err(npe(vm));
    }
    if !matches!(
        payload(vm, view),
        Some(Native::AndroidView { .. } | Native::BrowserView(_))
    ) {
        return Err(iae(vm, "invalid view receiver"));
    }
    match payload_mut(vm, view) {
        Some(Native::AndroidView { properties, .. }) => Ok(properties),
        Some(Native::BrowserView(view)) => Ok(&mut view.properties),
        _ => unreachable!("checked view payload"),
    }
}

// Native views, browser sessions and property animators share one alpha.
pub(super) fn set_alpha(vm: &mut Vm, args: &[JValue]) -> R {
    let alpha = match args[1] {
        JValue::Float(f) => f,
        JValue::Int(i) => f32::from_bits(i as u32),
        _ => return Err(iae(vm, "invalid view alpha")),
    };
    properties(vm, args[0])?.alpha = alpha;
    Ok(JValue::Null)
}

pub(super) fn get_alpha(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(JValue::Float(properties(vm, args[0])?.alpha))
}

fn activity_find_view(vm: &mut Vm, args: &[JValue]) -> R {
    if args[1].as_int() != ANDROID_CONTENT_ID {
        return Ok(JValue::Null);
    }
    match payload(vm, args[0]) {
        Some(Native::Activity { content_view, .. }) if !content_view.is_null_ref() => {
            return Ok(*content_view);
        }
        Some(Native::Activity { .. }) => {}
        _ => return Err(npe(vm)),
    }
    let view = opaque_object(vm, "Landroid/widget/FrameLayout;")?;
    view_init(vm, &[view, args[0]])?;
    if let Some(Native::Activity { content_view, .. }) = payload_mut(vm, args[0]) {
        *content_view = view;
    }
    Ok(view)
}
// Keep each headless window scoped to its activity, not the browser session.
fn activity_window(vm: &mut Vm, args: &[JValue]) -> R {
    if let Some(Native::Activity { window, .. }) = payload(vm, args[0]) {
        if !window.is_null_ref() {
            return Ok(*window);
        }
    }
    let content = activity_find_view(vm, &[args[0], JValue::Int(ANDROID_CONTENT_ID)])?;
    let decor = opaque_object(vm, "Landroid/widget/FrameLayout;")?;
    view_init(vm, &[decor, args[0]])?;
    let class = vm
        .ensure_class_by_desc("Landroid/view/WindowManager$LayoutParams;")
        .map_err(NatErr::Fatal)?;
    let attributes = JValue::Obj(vm.alloc_instance(class).map_err(NatErr::Fatal)?);
    let window = alloc(
        vm,
        "Landroid/view/Window;",
        Native::AndroidWindow {
            decor,
            attributes,
            bar_colors: [0; 2],
        },
    )?;
    add(vm, &[decor, content])?;
    if let Some(Native::Activity { window: target, .. }) = payload_mut(vm, args[0]) {
        *target = window;
    }
    Ok(window)
}

impl Vm {
    /// Settings renderers and native dialogs have different owners but share window state.
    pub fn new_dialog_window(&mut self, context: JValue) -> Result<JValue, NatErr> {
        let decor = opaque_object(self, "Landroid/widget/FrameLayout;")?;
        view_init(self, &[decor, context])?;
        let class = self
            .ensure_class_by_desc("Landroid/view/WindowManager$LayoutParams;")
            .map_err(NatErr::Fatal)?;
        let attributes = JValue::Obj(self.alloc_instance(class).map_err(NatErr::Fatal)?);
        alloc(
            self,
            "Landroid/view/Window;",
            Native::AndroidWindow {
            decor,
            attributes,
            bar_colors: [0; 2],
        },
        )
    }
}

fn dialog_window(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(Native::AndroidDialog(dialog)) = payload(vm, args[0]) else {
        return Err(npe(vm));
    };
    if !dialog.window.is_null_ref() || dialog.context.is_null_ref() {
        return Ok(dialog.window);
    }
    let window = vm.new_dialog_window(dialog.context)?;
    if let Some(Native::AndroidDialog(dialog)) = payload_mut(vm, args[0]) {
        dialog.window = window;
    }
    Ok(window)
}

fn insets_controller(vm: &mut Vm, args: &[JValue]) -> R {
    let decor = window_decor(vm, args)?;
    let existing = properties(vm, decor)?.insets;
    if !existing.is_null_ref() {
        return Ok(existing);
    }
    let class = vm
        .ensure_class_by_desc("Landroid/view/WindowInsetsController;")
        .map_err(NatErr::Fatal)?;
    let controller = JValue::Obj(vm.alloc_instance(class).map_err(NatErr::Fatal)?);
    properties(vm, decor)?.insets = controller;
    Ok(controller)
}

fn inset_mask(vm: &mut Vm, a: &[JValue], hide: bool) -> R {
    let id = a[0].as_obj();
    let old = vm
        .instance_field(id, "hiddenTypes")
        .ok_or_else(|| npe(vm))?
        .as_int();
    let mask = a[1].as_int();
    vm.instance_field_set(
        id,
        "hiddenTypes",
        JValue::Int(if hide { old | mask } else { old & !mask }),
    );
    Ok(JValue::Null)
}

fn window_decor(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::AndroidWindow { decor, .. });
    Ok(*decor)
}

fn window_attributes(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::AndroidWindow { attributes, .. });
    Ok(*attributes)
}

fn set_pair(vm: &mut Vm, obj: JValue, fields: [&str; 2], values: [JValue; 2]) -> R {
    if obj.is_null_ref() {
        return Err(npe(vm));
    }
    for (field, value) in fields.into_iter().zip(values) {
        if !vm.instance_field_set(obj.as_obj(), field, value) {
            return Err(iae(vm, "missing dimension"));
        }
    }
    Ok(JValue::Null)
}

fn update_window(vm: &mut Vm, args: &[JValue], fields: &[&str]) -> R {
    let attributes = window_attributes(vm, args)?.as_obj();
    for (field, value) in fields.iter().zip(&args[1..]) {
        if !vm.instance_field_set(attributes, field, *value) {
            return Err(iae(vm, "missing window attribute"));
        }
    }
    Ok(JValue::Null)
}

fn window_flags(vm: &mut Vm, args: &[JValue], flags: i32, mask: i32) -> R {
    let attributes = window_attributes(vm, args)?.as_obj();
    let old = vm
        .instance_field(attributes, "flags")
        .unwrap_or(JValue::Int(0))
        .as_int();
    let value = JValue::Int((old & !mask) | (flags & mask));
    update_window(vm, &[args[0], value], &["flags"])
}

pub(super) fn child_count(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::AndroidView { children, .. }) => Ok(JValue::Int(children.len() as i32)),
        _ => Ok(JValue::Int(0)),
    }
}

pub(super) fn child_at(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::AndroidView { children, .. }) => Ok(children
            .get(args[1].as_int() as usize)
            .copied()
            .unwrap_or(JValue::Null)),
        _ => Ok(JValue::Null),
    }
}

fn parent_of(vm: &Vm, view: JValue) -> JValue {
    match payload(vm, view) {
        Some(Native::AndroidView { parent, .. }) => *parent,
        Some(Native::BrowserView(view)) => view.parent,
        _ => JValue::Null,
    }
}
fn set_parent(vm: &mut Vm, view: JValue, value: JValue) {
    match payload_mut(vm, view) {
        Some(Native::AndroidView { parent, .. }) => *parent = value,
        Some(Native::BrowserView(view)) => view.parent = value,
        _ => {}
    }
}
fn browser_attached(vm: &mut Vm, args: &[JValue]) -> R {
    let attached = matches!(payload(vm, args[0]), Some(Native::BrowserView(view)) if !view.dialog.is_null_ref());
    Ok(JValue::Int(i32::from(attached)))
}
fn text_set(vm: &mut Vm, args: &[JValue]) -> R {
    match payload_mut(vm, args[0]) {
        Some(Native::AndroidView { text, .. }) => {
            *text = args[1];
            Ok(JValue::Null)
        }
        _ => Err(npe(vm)),
    }
}
fn text_get(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::AndroidView { text, .. }) => {
            let value = *text;
            Ok(if value.is_null_ref() {
                new_str(vm, "")
            } else {
                value
            })
        }
        _ => Err(npe(vm)),
    }
}
fn click_set(vm: &mut Vm, args: &[JValue]) -> R {
    match payload_mut(vm, args[0]) {
        Some(Native::AndroidView {
            click, properties, ..
        }) => {
            *click = args[1];
            properties.clickable = JValue::Int(1);
            Ok(JValue::Null)
        }
        _ => Err(npe(vm)),
    }
}
fn click(vm: &mut Vm, args: &[JValue]) -> R {
    let callback = require_payload!(vm, args[0] => Native::AndroidView { click, .. } => *click);
    if callback.is_null_ref() {
        return Ok(JValue::Int(0));
    }
    inv_virt(
        vm,
        callback,
        "onClick",
        "(Landroid/view/View;)V",
        &[args[0]],
    )?;
    Ok(JValue::Int(1))
}
fn add_indexed(vm: &mut Vm, args: &[JValue]) -> R {
    add(vm, &[args[0], args[1], args[2], JValue::Null])
}

fn set_direction(vm: &mut Vm, args: &[JValue]) -> R {
    properties(vm, args[0])?.layout_direction = (args[1].as_int() & 3) as u8;
    Ok(JValue::Null)
}

fn direction(vm: &mut Vm, args: &[JValue]) -> R {
    let mut current = args[0];
    for _ in 0..256 {
        match properties(vm, current)?.layout_direction {
            2 => {
                current = parent_of(vm, current);
                if current.is_null_ref() {
                    break;
                }
            }
            3 => break,
            value => return Ok(JValue::Int(value.into())),
        }
    }
    Ok(JValue::Int(crate::vm::browser::locale_rtl(vm)?.into()))
}

fn bring_to_front(vm: &mut Vm, args: &[JValue]) -> R {
    let parent = parent_of(vm, args[0]);
    if !parent.is_null_ref() {
        if let Some(Native::AndroidView { children, .. }) = payload_mut(vm, parent) {
            if let Some(index) = children.iter().position(|v| *v == args[0]) {
                children[index..].rotate_left(1);
            }
        }
    }
    Ok(JValue::Null)
}

fn add(vm: &mut Vm, args: &[JValue]) -> R {
    let index = if args.len() == 4 {
        args[2].as_int()
    } else {
        -1
    };
    if args[1].is_null_ref() {
        return Err(npe(vm));
    }
    if !parent_of(vm, args[1]).is_null_ref() {
        return Err(iae(vm, "view already has a parent"));
    }
    // Reject cycles and duplicate children before retaining a callback graph.
    let mut current = vec![args[1]];
    let mut visited = std::collections::HashSet::new();
    while let Some(value) = current.pop() {
        if value == args[0] || visited.len() >= 256 {
            return Err(iae(vm, "invalid view tree"));
        }
        if visited.insert(value.as_obj()) {
            if let Some(Native::AndroidView { children, .. }) = payload(vm, value) {
                current.extend(children);
            }
        }
    }
    match payload_mut(vm, args[0]) {
        Some(Native::AndroidView { children, .. })
            if children.len() < 128 && !children.contains(&args[1]) =>
        {
            let index = usize::try_from(index).unwrap_or(children.len());
            if index > children.len() {
                return Err(iae(vm, "invalid view index"));
            }
            children.insert(index, args[1]);
            if args.len() >= 3 && !args[args.len() - 1].is_null_ref() {
                if let Ok(state) = properties(vm, args[1]) {
                    state.layout = args[args.len() - 1];
                }
            }
            set_parent(vm, args[1], args[0]);
            Ok(JValue::Null)
        }
        _ => Err(iae(vm, "invalid view group")),
    }
}
fn clear(vm: &mut Vm, args: &[JValue]) -> R {
    let removed = match payload_mut(vm, args[0]) {
        Some(Native::AndroidView { children, .. }) => std::mem::take(children),
        Some(Native::BrowserView(_)) => return Ok(JValue::Null),
        _ => return Err(npe(vm)),
    };
    for view in removed {
        set_parent(vm, view, JValue::Null);
    }
    Ok(JValue::Null)
}
fn remove(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::AndroidView { children, .. });
    if let Some(index) = children.iter().position(|&child| child == args[1]) {
        children.remove(index);
        set_parent(vm, args[1], JValue::Null);
    }
    Ok(JValue::Null)
}
fn context(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::AndroidView { context, .. }) => Ok(*context),
        Some(Native::BrowserView(view)) => Ok(view.context),
        _ => Err(npe(vm)),
    }
}
fn dialog_init(vm: &mut Vm, args: &[JValue]) -> R {
    vm.arena.objects[args[0].as_obj() as usize].native =
        Some(Native::AndroidDialog(Box::new(AndroidDialogState {
            sheet_behavior: JValue::Null,
            context: args.get(1).copied().unwrap_or(JValue::Null),
            title: JValue::Null,
            content: JValue::Null,
            cancel: JValue::Null,
            dismiss: JValue::Null,
            on_show: JValue::Null,
            key_listener: JValue::Null,
            negative_button: JValue::Null,
            browser: JValue::Null,
            showing: false,
            cancelable: true,
            window: JValue::Null,
            outside_cancel: false,
        })));
    Ok(JValue::Null)
}
fn builder_negative_button(vm: &mut Vm, args: &[JValue]) -> R {
    if !args[2].is_null_ref() {
        return Err(uoe(vm, "custom browser dialog button action"));
    }
    require_payload!(vm, args[0] => Native::AndroidDialog(dialog));
    let context = dialog.context;
    let button = opaque_object(vm, "Landroid/widget/Button;")?;
    view_init(vm, &[button, context])?;
    if let Some(Native::AndroidDialog(dialog)) = payload_mut(vm, args[0]) {
        dialog.negative_button = button;
    }
    Ok(args[0])
}
fn view_handler(vm: &mut Vm, args: &[JValue]) -> R {
    let handler = properties(vm, args[0])?.handler;
    if !handler.is_null_ref() {
        return Ok(handler);
    }
    let handler = opaque_object(vm, "Landroid/os/Handler;")?;
    properties(vm, args[0])?.handler = handler;
    Ok(handler)
}

fn tree_observer(vm: &mut Vm, args: &[JValue]) -> R {
    let observer = properties(vm, args[0])?.observer;
    if !observer.is_null_ref() {
        return Ok(observer);
    }
    let observer = alloc(
        vm,
        "Landroid/view/ViewTreeObserver;",
        Native::List(Vec::new()),
    )?;
    properties(vm, args[0])?.observer = observer;
    Ok(observer)
}

fn dimension<const WIDTH: bool>(vm: &mut Vm, args: &[JValue]) -> R {
    // Relative sizes have no pixel extent until measured by a renderer.
    let size = match properties(vm, args[0])?.layout {
        JValue::Obj(id) => vm
            .instance_field(id, if WIDTH { "width" } else { "height" })
            .map(|value| value.as_int().max(0))
            .unwrap_or(0),
        _ => 0,
    };
    Ok(JValue::Int(size))
}

fn layout_listener<const ADD: bool>(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::List(listeners));
    if ADD {
        if listeners.len() >= 32 || args[1].is_null_ref() {
            return Err(iae(vm, "invalid layout listener"));
        }
        listeners.push(args[1]);
    } else {
        listeners.retain(|listener| *listener != args[1]);
    }
    Ok(JValue::Null)
}

fn builder_create(vm: &mut Vm, args: &[JValue], class: &str) -> R {
    let Some(dialog @ Native::AndroidDialog(_)) = payload(vm, args[0]).cloned() else {
        return Err(npe(vm));
    };
    alloc(vm, class, dialog)
}
fn dialog_button(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::AndroidDialog(dialog))
            if dialog.showing && args[1].as_int() == BUTTON_NEGATIVE =>
        {
            Ok(dialog.negative_button)
        }
        Some(Native::AndroidDialog(_)) => Ok(JValue::Null),
        _ => Err(npe(vm)),
    }
}
fn update_dialog(
    vm: &mut Vm,
    args: &[JValue],
    set: impl FnOnce(&mut AndroidDialogState, JValue),
) -> R {
    require_payload!(mut vm, args[0] => Native::AndroidDialog(dialog));
    set(dialog, args[1]);
    Ok(JValue::Null)
}

fn is_showing(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::AndroidDialog(dialog));
    Ok(JValue::Int(i32::from(dialog.showing)))
}
fn dialog_title_text(vm: &mut Vm, title: JValue) -> Result<Option<String>, NatErr> {
    if title.is_null_ref() {
        return Ok(None);
    }
    if let Some(s) = peek_str(vm, title) {
        return Ok(Some(s.to_owned()));
    }
    let string = inv_virt(vm, title, "toString", "()Ljava/lang/String;", &[])?;
    jstr(vm, string).map(Some)
}

fn set_title(vm: &mut Vm, args: &[JValue]) -> R {
    let browser = require_payload!(vm, args[0] => Native::AndroidDialog(dialog) => dialog.browser);
    if let Some(Native::BrowserView(view)) = payload(vm, browser) {
        let session = view.session.clone();
        let title = dialog_title_text(vm, args[1])?;
        request(
            vm,
            json!({"op":"dialogTitle", "session":session, "title":title}),
        )?;
    }
    if let Some(Native::AndroidDialog(dialog)) = payload_mut(vm, args[0]) {
        dialog.title = args[1];
    }
    Ok(JValue::Null)
}

fn content(vm: &mut Vm, args: &[JValue]) -> R {
    match payload_mut(vm, args[0]) {
        Some(Native::AndroidDialog(dialog)) if !dialog.showing => {
            dialog.content = args[1];
            Ok(JValue::Null)
        }
        _ => Err(iae(vm, "invalid dialog content")),
    }
}
fn cancelable(vm: &mut Vm, args: &[JValue]) -> R {
    update_dialog(vm, args, |dialog, value| {
        dialog.cancelable = value.as_int() != 0
    })
}
// A custom dialog often has a styled header instead of Dialog.setTitle.
// Only export short, visible native labels, never DOM content or edit fields.
#[derive(Default)]
struct DialogChrome {
    heading: Option<String>,
    actions: Vec<(JValue, String)>,
}

fn dialog_chrome(vm: &Vm, root: JValue) -> DialogChrome {
    let mut chrome = DialogChrome::default();
    let mut pending = vec![root];
    let mut before_page = true;
    for _ in 0..256 {
        let Some(view) = pending.pop() else { break };
        if matches!(payload(vm, view), Some(Native::BrowserView(_))) {
            before_page = false;
            continue;
        }
        let Some(Native::AndroidView {
            children,
            properties,
            text,
            click,
            ..
        }) = payload(vm, view)
        else {
            continue;
        };
        if properties.visibility != 0 || properties.alpha <= 0.0 || !properties.enabled {
            continue;
        }
        pending.extend(children.iter().rev().copied());
        let Some(label) = peek_str(vm, *text).map(str::trim) else {
            continue;
        };
        if label.is_empty() || label.len() > 160 || label.chars().any(char::is_control) {
            continue;
        }
        // class_desc_str returns a dotted display name. Compare raw descriptors
        // so the allowlist cannot accidentally include editable subclasses.
        let id = vm.arena.objects[view.as_obj() as usize].class;
        let class = vm.str_of(vm.classes[id as usize].descriptor);
        if !matches!(
            class,
            "Landroid/widget/Button;" | "Landroid/widget/TextView;"
        ) {
            continue;
        }
        if !click.is_null_ref() {
            if chrome.actions.len() < 12 && properties.clickable != JValue::Int(0) {
                chrome.actions.push((view, label.to_owned()));
            }
        } else if before_page
            && chrome.heading.is_none()
            && class == "Landroid/widget/TextView;"
            && !properties.typeface.is_null_ref()
            && vm
                .instance_field(properties.typeface.as_obj(), "style")
                .is_some_and(|s| s.as_int() & 1 != 0)
        {
            chrome.heading = Some(label.to_owned());
        }
    }
    chrome
}

// Never dispatch an arbitrary arena handle supplied by the renderer. Recheck
// membership, visibility, label and ownership against the live guest tree.
pub(super) fn dialog_action(vm: &mut Vm, browser: JValue, event: &serde_json::Value) -> R {
    let Some(Native::BrowserView(page)) = payload(vm, browser) else {
        return Ok(JValue::Null);
    };
    let Some(Native::AndroidDialog(dialog)) = payload(vm, page.dialog) else {
        return Ok(JValue::Null);
    };
    if !dialog.showing || dialog.browser != browser {
        return Ok(JValue::Null);
    }
    let chrome = dialog_chrome(vm, dialog.content);
    for (view, label) in chrome.actions {
        if event["id"].as_u64() == Some(u64::from(view.as_obj()))
            && event["label"].as_str() == Some(label.as_str())
        {
            return click(vm, &[view]);
        }
    }
    Ok(JValue::Null)
}

fn show(vm: &mut Vm, args: &[JValue]) -> R {
    let (root, title) = match payload(vm, args[0]) {
        Some(Native::AndroidDialog(dialog)) if dialog.showing => return Ok(JValue::Null),
        Some(Native::AndroidDialog(dialog)) => (dialog.content, dialog.title),
        _ => return Err(npe(vm)),
    };
    let mut pending = vec![root];
    let mut visited = std::collections::HashSet::new();
    let mut browser = None;
    let mut listeners = Vec::new();
    while let Some(value) = pending.pop() {
        if value.is_null_ref() || !visited.insert(value.as_obj()) {
            continue;
        }
        if visited.len() > 256 {
            return Err(iae(vm, "dialog tree limit"));
        }
        let observer = properties(vm, value)?.observer;
        if !observer.is_null_ref() {
            if let Some(Native::List(callbacks)) = payload(vm, observer) {
                if listeners.len() + callbacks.len() > 256 {
                    return Err(iae(vm, "dialog callback limit"));
                }
                listeners.extend_from_slice(callbacks);
            }
        }
        match payload(vm, value) {
            Some(Native::BrowserView(view)) => {
                if browser.is_some() || !view.dialog.is_null_ref() {
                    return Err(iae(vm, "dialog browser ownership"));
                }
                browser = Some((value, view.session.clone()));
            }
            Some(Native::AndroidView { children, .. }) => pending.extend(children),
            _ => {}
        }
    }
    let Some((view, session)) = browser else {
        return Err(guest_exception(
            vm,
            "Ljava/lang/UnsupportedOperationException;",
            "dialog requires a browser host",
        ));
    };
    let chrome = dialog_chrome(vm, root);
    let title = dialog_title_text(vm, title)?
        .filter(|s| !s.trim().is_empty())
        .or(chrome.heading);
    let actions: Vec<_> = chrome
        .actions
        .iter()
        .map(|(view, label)| json!({"id":view.as_obj(),"label":label}))
        .collect();
    request(
        vm,
        json!({"op":"dialog", "session":session, "visible":true, "title":title, "actions":actions}),
    )?;
    if let Some(Native::BrowserView(browser)) = payload_mut(vm, view) {
        browser.dialog = args[0];
    }
    if let Some(Native::AndroidDialog(dialog)) = payload_mut(vm, args[0]) {
        dialog.showing = true;
        dialog.browser = view;
        let listener = dialog.on_show;
        if !listener.is_null_ref() {
            if let Err(error) = inv_virt(
                vm,
                listener,
                "onShow",
                "(Landroid/content/DialogInterface;)V",
                &[args[0]],
            ) {
                let _ = dismiss(vm, args);
                return Err(error);
            }
        }
    }
    // A listener can unregister itself during its own callback.
    if let Err(error) = vm.with_native_roots(&listeners, |vm, callbacks| {
        for &listener in callbacks {
            inv_virt(vm, listener, "onGlobalLayout", "()V", &[])?;
        }
        Ok(())
    }) {
        let _ = dismiss(vm, args);
        return Err(error);
    }
    Ok(JValue::Null)
}
/// Present a single existing WebView with the ordinary host browser UI.
pub(crate) fn present_settings_page(
    vm: &mut Vm,
    view: JValue,
    title: JValue,
    keep_open: impl Fn(&mut Vm) -> bool,
) -> R {
    require_payload!(vm, view => Native::BrowserView(_));
    vm.with_native_roots(&[view, title], |vm, _| {
        let dialog = opaque_object(vm, "Landroid/app/Dialog;")?;
        dialog_init(vm, &[dialog])?;
        if let Some(Native::AndroidDialog(state)) = payload_mut(vm, dialog) {
            state.content = view;
            state.title = title;
        }
        show(vm, &[dialog])?;
        while matches!(payload(vm, dialog), Some(Native::AndroidDialog(state)) if state.showing) {
            if !keep_open(vm) {
                break;
            }
            if let Err(error) = crate::vm::browser::pump(vm) {
                let _ = dismiss(vm, &[dialog]);
                return Err(error);
            }
        }
        dismiss(vm, &[dialog])
    })
}

fn dismiss(vm: &mut Vm, args: &[JValue]) -> R {
    let (browser, callback) = match payload_mut(vm, args[0]) {
        Some(Native::AndroidDialog(dialog)) if !dialog.showing => return Ok(JValue::Null),
        Some(Native::AndroidDialog(dialog)) => {
            dialog.showing = false;
            let value = (dialog.browser, dialog.dismiss);
            dialog.browser = JValue::Null;
            value
        }
        _ => return Err(npe(vm)),
    };
    if let Some(Native::BrowserView(view)) = payload_mut(vm, browser) {
        let session = view.session.clone();
        view.dialog = JValue::Null;
        request(
            vm,
            json!({"op":"dialog", "session":session, "visible":false}),
        )?;
    }
    if !callback.is_null_ref() {
        inv_virt(
            vm,
            callback,
            "onDismiss",
            "(Landroid/content/DialogInterface;)V",
            &[args[0]],
        )?;
    }
    Ok(JValue::Null)
}
pub(super) fn cancel(vm: &mut Vm, args: &[JValue]) -> R {
    let callback = match payload(vm, args[0]) {
        Some(Native::AndroidDialog(dialog)) if dialog.showing => dialog.cancel,
        _ => return Ok(JValue::Null),
    };
    // Clear before invoking guest code to prevent a reentrant duplicate cancel.
    if let Some(Native::AndroidDialog(dialog)) = payload_mut(vm, args[0]) {
        dialog.cancel = JValue::Null;
    }
    if !callback.is_null_ref() {
        inv_virt(
            vm,
            callback,
            "onCancel",
            "(Landroid/content/DialogInterface;)V",
            &[args[0]],
        )?;
    }
    dismiss(vm, args)
}

fn focus(vm: &mut Vm, args: &[JValue]) -> R {
    let activity = context(vm, args)?;
    if let Some(Native::Activity { focused_view, .. }) = payload_mut(vm, activity) {
        let old = std::mem::replace(focused_view, args[0]);
        if old != args[0] {
            vm.retain_native_values(&[old, args[0]]);
            for (view, focused) in [(old, 0), (args[0], 1)] {
                if view.is_null_ref() {
                    continue;
                }
                if focused == 1 && has_focus(vm, args)?.is_zero() {
                    break;
                }
                if let Some(listener) = vm
                    .instance_field(view.as_obj(), "focusListener")
                    .filter(|v| !v.is_null_ref())
                {
                    inv_virt(
                        vm,
                        listener,
                        "onFocusChange",
                        "(Landroid/view/View;Z)V",
                        &[view, JValue::Int(focused)],
                    )?;
                }
            }
        }
        return Ok(JValue::Int(1));
    }
    Ok(JValue::Int(0))
}
fn has_focus(vm: &mut Vm, args: &[JValue]) -> R {
    let activity = context(vm, args)?;
    let focused = matches!(payload(vm, activity), Some(Native::Activity { focused_view, .. }) if *focused_view == args[0]);
    Ok(JValue::Int(i32::from(focused)))
}

// Android decoration is projected onto the host's standard browser presentation.
// These properties do not render an Android window or influence page execution.
// Local state transitions run immediately after a property write. Setters
// that invoke guest callbacks or contact the host stay explicit.
// Preserve raw register bits for float and reference slots.
trait PropertySlot {
    fn read_register(self) -> JValue;
    fn write_register(&mut self, value: JValue);
}
impl PropertySlot for JValue {
    fn read_register(self) -> JValue {
        self
    }
    fn write_register(&mut self, value: JValue) {
        *self = value;
    }
}
impl PropertySlot for i32 {
    fn read_register(self) -> JValue {
        JValue::Int(self)
    }
    fn write_register(&mut self, value: JValue) {
        *self = value.as_int();
    }
}
impl PropertySlot for bool {
    fn read_register(self) -> JValue {
        JValue::Int(self.into())
    }
    fn write_register(&mut self, value: JValue) {
        *self = value.as_int() != 0;
    }
}

macro_rules! fluent {
    ($set:expr) => {
        |vm, args| {
            $set(vm, args)?;
            Ok(args[0])
        }
    };
}

// Registration only stores the listener. Invocation stays in the corresponding
// lifecycle transition, where callbacks can re-enter and change the dialog.
macro_rules! dialog_events {
    ($class:expr, $($event:literal => $slot:ident),+) => {
        &[$(ne!($class, concat!("setOn", $event, "Listener"),
            concat!("(Landroid/content/DialogInterface$On", $event, "Listener;)V"),
            true, |vm, a| update_dialog(vm, a, |dialog, value| dialog.$slot = value)
        )),+]
    };
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Lcom/google/android/material/bottomsheet/BottomSheetDialog;"]
        instance "<init>" ["(Landroid/content/Context;)V", "(Landroid/content/Context;I)V"] => dialog_init;
    ["Landroid/view/WindowManager;"]
        instance "getDefaultDisplay" "()Landroid/view/Display;" => |vm,_| opaque_object(vm, "Landroid/view/Display;");
    ["Landroid/graphics/Point;"]
        instance "<init>" "()V" => |vm,a| {
            set_pair(vm,a[0],["x","y"],[JValue::Int(0);2])
        };
    ["Landroid/view/Display;"]
        instance "getSize" "(Landroid/graphics/Point;)V" => |vm,a| {
            let metrics = resources_display_metrics(vm,a)?.as_obj();
            let size = ["widthPixels","heightPixels"].map(|field| vm.instance_field(metrics,field).unwrap_or(JValue::Int(0)));
            set_pair(vm,a[1],["x","y"],size)
        };
    ["Landroid/view/WindowManager$LayoutParams;"]
        instance "<init>" "(II)V" => |vm,a| {
            set_pair(vm,a[0],["width","height"],[a[1],a[2]])
        };
    ["Landroid/view/Window;"] instance "getInsetsController" "()Landroid/view/WindowInsetsController;" => insets_controller;
    ["Landroid/view/WindowInsetsController;"]
        instance "hide" "(I)V" => |vm,a| inset_mask(vm,a,true);
        instance "show" "(I)V" => |vm,a| inset_mask(vm,a,false);
        instance "setSystemBarsBehavior" "(I)V" => |vm,a| {
            if !vm.instance_field_set(a[0].as_obj(),"behavior",a[1]) { return Err(npe(vm)); }
            Ok(JValue::Null)
        };
        instance "getSystemBarsBehavior" "()I" => |vm,a| {
            vm.instance_field(a[0].as_obj(),"behavior").ok_or_else(|| npe(vm))
        };
    ["Landroid/view/Window;"]
        instance "setAttributes" "(Landroid/view/WindowManager$LayoutParams;)V" => |vm,a| {
            if a[1].is_null_ref() { return Err(npe(vm)); }
            let dest = window_attributes(vm,a)?.as_obj();
            for field in ["x","y","width","height","flags","gravity","dimAmount","windowAnimations","softInputMode"] {
                if let Some(value) = vm.instance_field(a[1].as_obj(),field) { vm.instance_field_set(dest,field,value); }
            }
            Ok(JValue::Null)
        };
        instance "setBackgroundDrawableResource" "(I)V" => |vm,a| {
            let decor = window_decor(vm,a)?;
            let props = properties(vm,decor)?;
            props.background = JValue::Null;
            props.background_resource = a[1].as_int();
            Ok(JValue::Null)
        };
    ["Landroid/widget/ScrollView;"] instance "<init>" "(Landroid/content/Context;)V" => view_init;
    ["Landroid/app/Dialog;"]
        instance "setContentView" "(Landroid/view/View;Landroid/view/ViewGroup$LayoutParams;)V" => |vm,a| {
            properties(vm,a[1])?.layout = a[2];
            content(vm,a)
        };
        instance "setCanceledOnTouchOutside" "(Z)V" => |vm,a| {
            let Some(Native::AndroidDialog(dialog)) = payload_mut(vm,a[0]) else { return Err(npe(vm)) };
            dialog.outside_cancel = a[1].as_int() != 0;
            dialog.cancelable |= dialog.outside_cancel;
            Ok(JValue::Null)
        };
    ["Landroid/app/AlertDialog$Builder;"]
        instance "setOnDismissListener" "(Landroid/content/DialogInterface$OnDismissListener;)Landroid/app/AlertDialog$Builder;" => |vm,a| {
            update_dialog(vm, a, |dialog, value| dialog.dismiss = value)?;
            Ok(a[0])
        };
    ["Landroid/view/WindowInsets$Type;"]
        static "statusBars" "()I" => return_int::<1>;
        static "navigationBars" "()I" => |_,_| Ok(JValue::Int(2));
        static "systemBars" "()I" => |_,_| Ok(JValue::Int(7));
        static "ime" "()I" => |_,_| Ok(JValue::Int(8));
        static "displayCutout" "()I" => |_,_| Ok(JValue::Int(128));
    ["Landroid/view/View;"]
        property "setMinimumHeight" ("getMinimumHeight", "I", minimum[1]) => properties;
        property "setMinimumWidth" ("getMinimumWidth", "I", minimum[0]) => properties;
        property "setSystemUiVisibility" ("getSystemUiVisibility", "I", system_ui) => properties;
        property "setVisibility" ("getVisibility", "I", visibility) => properties;
    ["Landroid/view/Window;"]
        instance "getAttributes" "()Landroid/view/WindowManager$LayoutParams;" => window_attributes;
        instance "setBackgroundDrawable" "(Landroid/graphics/drawable/Drawable;)V" => |vm, a| {
            let decor = window_decor(vm, a)?;
            properties(vm, decor)?.background = a[1];
            Ok(JValue::Null)
        };
        instance "addFlags" "(I)V" => |vm, a| window_flags(vm, a, a[1].as_int(), a[1].as_int());
        instance "clearFlags" "(I)V" => |vm, a| window_flags(vm, a, 0, a[1].as_int());
        instance "setFlags" "(II)V" => |vm, a| window_flags(vm, a, a[1].as_int(), a[2].as_int());
        instance "setLayout" "(II)V" => |vm, a| update_window(vm, a, &["width", "height"]);
        instance "setGravity" "(I)V" => |vm, a| update_window(vm, a, &["gravity"]);
        instance "setDimAmount" "(F)V" => |vm, a| update_window(vm, a, &["dimAmount"]);
        instance "setWindowAnimations" "(I)V" => |vm, a| update_window(vm, a, &["windowAnimations"]);
        instance "setSoftInputMode" "(I)V" => |vm, a| update_window(vm, a, &["softInputMode"]);
    ["Landroid/widget/TextView;"]
        instance "setLineSpacing" "(FF)V" => |vm, a| {
            properties(vm, a[0])?.line_spacing = [a[1], a[2]];
            Ok(JValue::Null)
        };
        instance "getLineSpacingExtra" "()F" => |vm, a| Ok(properties(vm, a[0])?.line_spacing[0]);
        instance "getLineSpacingMultiplier" "()F" => |vm, a| Ok(properties(vm, a[0])?.line_spacing[1]);
    ["Landroid/view/View;"]
        property "setClickable" ("isClickable", "Z", clickable) => properties;
        property "setClipToOutline" ("getClipToOutline", "Z", clip_to_outline) => properties;
    ["Landroid/widget/TextView;"]
        property "setAllCaps" ("isAllCaps", "Z", all_caps, |p| {
            p.transformation = JValue::Null;
        }) => properties;
    ["Landroid/widget/LinearLayout;"]
        property "setWeightSum" ("getWeightSum", "F", weight_sum) => properties;
    ["Landroid/view/View;"]
        property "setLayoutParams" ("getLayoutParams", "Landroid/view/ViewGroup$LayoutParams;", layout) => properties;
        property "setTag" ("getTag", "Ljava/lang/Object;", tag) => properties;
        property "setBackground" ("getBackground", "Landroid/graphics/drawable/Drawable;", background) => properties;
        property "setElevation" ("getElevation", "F", elevation) => properties;
        property "setTranslationX" ("getTranslationX", "F", translation_x) => properties;
    ["Landroid/widget/TextView;"]
        property "setMaxLines" ("getMaxLines", "I", max_lines) => properties;
    // Keep the guest's request per activity. Physical rotation belongs to the host.
    ["Landroid/app/Activity;"]
        instance "getRequestedOrientation" "()I" => |vm, a| {
            require_payload!(vm, a[0] => Native::Activity { requested_orientation, .. });
            Ok(JValue::Int(*requested_orientation))
        };
        instance "setRequestedOrientation" "(I)V" => |vm, a| {
            require_payload!(mut vm, a[0] => Native::Activity { requested_orientation, .. });
            *requested_orientation = a[1].as_int();
            Ok(JValue::Null)
        };
        instance "getWindow" "()Landroid/view/Window;" => activity_window;
    ["Landroid/view/Window;"] instance "getDecorView" "()Landroid/view/View;" => window_decor;
    ["Landroid/app/Activity;"]
        instance "findViewById" "(I)Landroid/view/View;" => activity_find_view;
        instance "getCurrentFocus" "()Landroid/view/View;" => getter!(Activity { focused_view, .. } => *focused_view);
    ["Landroid/view/View;"]
        instance "getParent" "()Landroid/view/ViewParent;" => |vm, args| Ok(parent_of(vm, args[0]));
        instance "hasFocus" "()Z" => has_focus;
        // A detached renderer cannot receive native Apple keyboard input.
        instance "isAttachedToWindow" "()Z" => browser_attached;
        instance "setTranslationY" "(F)V" => return_void;
        instance "setImportantForAccessibility" "(I)V" => return_void;
        instance "setOnKeyListener" "(Landroid/view/View$OnKeyListener;)V" => return_void;
    ["Landroid/view/ViewGroup;"] instance "removeView" "(Landroid/view/View;)V" => remove;
    ["Landroid/widget/ProgressBar;"]
        instance "<init>" ["(Landroid/content/Context;)V", "(Landroid/content/Context;Landroid/util/AttributeSet;I)V"] => view_init;
        property "setIndeterminate" ("isIndeterminate", "Z", indeterminate) => properties;
    ["Landroid/view/View;"]
        instance "getHandler" "()Landroid/os/Handler;" => view_handler;
        instance "getViewTreeObserver" "()Landroid/view/ViewTreeObserver;" => tree_observer;
    ["Landroid/view/ViewTreeObserver;"]
        instance "addOnGlobalLayoutListener" "(Landroid/view/ViewTreeObserver$OnGlobalLayoutListener;)V" => layout_listener::<true>;
        instance "removeOnGlobalLayoutListener" "(Landroid/view/ViewTreeObserver$OnGlobalLayoutListener;)V" => layout_listener::<false>;
    ["Landroid/view/View;"]
        instance "getWidth" "()I" => dimension::<true>;
        instance "getHeight" "()I" => dimension::<false>;
    ["Landroidx/appcompat/app/AlertDialog$Builder;"]
        instance "<init>" "(Landroid/content/Context;)V" => dialog_init;
        instance "setView" "(Landroid/view/View;)Landroidx/appcompat/app/AlertDialog$Builder;" => fluent!(content);
        instance "setCancelable" "(Z)Landroidx/appcompat/app/AlertDialog$Builder;" => fluent!(cancelable);
        instance "create" "()Landroidx/appcompat/app/AlertDialog;" => |vm, a| builder_create(vm, a, "Landroidx/appcompat/app/AlertDialog;");
    ["Landroid/app/AlertDialog$Builder;"]
        instance "setCancelable" "(Z)Landroid/app/AlertDialog$Builder;" => fluent!(cancelable);
        instance "<init>" "(Landroid/content/Context;)V" => dialog_init;
        instance "setTitle" "(Ljava/lang/CharSequence;)Landroid/app/AlertDialog$Builder;" => fluent!(set_title);
        instance "setView" "(Landroid/view/View;)Landroid/app/AlertDialog$Builder;" => fluent!(content);
        instance "setNegativeButton" "(ILandroid/content/DialogInterface$OnClickListener;)Landroid/app/AlertDialog$Builder;" => builder_negative_button;
        instance "create" "()Landroid/app/AlertDialog;" => |vm, a| builder_create(vm, a, "Landroid/app/AlertDialog;");
    ["Landroid/app/AlertDialog;"] instance "getButton" "(I)Landroid/widget/Button;" => dialog_button;
    ["Landroid/app/Dialog;"]
        family dialog_events ("Show" => on_show, "Key" => key_listener);
        instance "isShowing" "()Z" => is_showing;
    ["Landroid/view/View;"]
        instance "<init>" "(Landroid/content/Context;)V" => view_init;
        instance "getContext" "()Landroid/content/Context;" => context;
    ["Landroid/widget/FrameLayout;"] instance "<init>" "(Landroid/content/Context;)V" => view_init;
    ["Landroid/widget/FrameLayout$LayoutParams;"] instance "<init>" "(II)V" => return_void;
    ["Landroid/widget/LinearLayout;"] instance "<init>" "(Landroid/content/Context;)V" => view_init;
    ["Landroid/widget/TextView;"] instance "<init>" "(Landroid/content/Context;)V" => view_init;
    ["Landroid/widget/Button;"] instance "<init>" "(Landroid/content/Context;)V" => view_init;
    ["Landroid/widget/TextView;"]
        instance "setText" "(Ljava/lang/CharSequence;)V" => text_set;
        instance "getText" "()Ljava/lang/CharSequence;" => text_get;
    ["Landroid/view/View;"]
        instance "setOnClickListener" "(Landroid/view/View$OnClickListener;)V" => click_set;
        instance "performClick" "()Z" => click;
        instance "bringToFront" "()V" => bring_to_front;
        instance "setLayoutDirection" "(I)V" => set_direction;
        instance "getLayoutDirection" "()I" => direction;
    ["Landroid/view/ViewGroup;"]
        instance "addView" "(Landroid/view/View;I)V" => add_indexed;
        instance "addView" [
            "(Landroid/view/View;Landroid/view/ViewGroup$LayoutParams;)V",
            "(Landroid/view/View;ILandroid/view/ViewGroup$LayoutParams;)V", "(Landroid/view/View;)V",
        ] => add;
        instance "removeAllViews" "()V" => clear;
    ["Landroid/app/Dialog;"]
        instance "<init>" ["(Landroid/content/Context;I)V", "(Landroid/content/Context;)V"] => dialog_init;
        instance "setTitle" "(Ljava/lang/CharSequence;)V" => set_title;
        instance "setContentView" "(Landroid/view/View;)V" => content;
        instance "setCancelable" "(Z)V" => cancelable;
        family dialog_events ("Cancel" => cancel, "Dismiss" => dismiss);
        // Dialog windows hold guest layout state independently of the activity.
        instance "getWindow" "()Landroid/view/Window;" => dialog_window;
        instance "show" "()V" => rooted_native!(show);
        instance "dismiss" "()V" => rooted_native!(dismiss);
        instance "cancel" "()V" => cancel;
    ["Landroid/widget/LinearLayout;"]
        instance "setOrientation" "(I)V" => return_void;
        instance "setGravity" "(I)V" => return_void;
    ["Landroid/widget/TextView;"]
        instance "setGravity" "(I)V" => return_void;
        instance "setTextColor" "(I)V" => return_void;
        instance "setTextSize" "(F)V" => return_void;
    ["Landroid/view/View;"]
        instance "setBackgroundColor" "(I)V" => return_void;
        instance "setPadding" "(IIII)V" => return_void;
        instance "setAlpha" "(F)V" => set_alpha;
        instance "getAlpha" "()F" => get_alpha;
        property "setEnabled" ("isEnabled", "Z", enabled) => properties;
        property "setFocusable" ("isFocusable", "Z", focusable, |p| {
            if !p.focusable { p.touch_focusable = false; }
        }) => properties;
        property "setFocusableInTouchMode" ("isFocusableInTouchMode", "Z", touch_focusable, |p| {
            if p.touch_focusable { p.focusable = true; }
        }) => properties;
    ["Landroid/widget/ProgressBar;"]
        property "setProgressTintList" ("getProgressTintList", "Landroid/content/res/ColorStateList;", progress_tints[0]) => properties;
        property "setIndeterminateTintList" ("getIndeterminateTintList", "Landroid/content/res/ColorStateList;", progress_tints[1]) => properties;
    ["Landroid/widget/TextView;"]
        property "setTransformationMethod" ("getTransformationMethod", "Landroid/text/method/TransformationMethod;", transformation, |p| {
            p.all_caps = JValue::Int(0);
        }) => properties;
    ["Landroid/view/View;"] instance "requestFocus" "()Z" => rooted_native!(focus);
    ["Landroid/widget/LinearLayout$LayoutParams;"] instance "<init>" ["(II)V", "(IIF)V"] => return_void;
    // Headless animation and touch surfaces: state is projected onto the host
    // control tree without running an Android frame or input clock.
    ["Landroid/view/View;"]
        instance "animate" "()Landroid/view/ViewPropertyAnimator;" => |vm, a| {
            let animator = opaque_object(vm, "Landroid/view/ViewPropertyAnimator;")?;
            let id = animator.as_obj();
            vm.instance_field_set(id, "owner", a[0]);
            vm.instance_field_set(id, "hasAlpha", JValue::Int(0));
            vm.instance_field_set(id, "endAction", JValue::Null);
            Ok(animator)
        };
        instance "invalidate" "()V" => return_void;
        instance "postInvalidate" "()V" => return_void;
        instance "setOnTouchListener" "(Landroid/view/View$OnTouchListener;)V" => |vm, a| {
            properties(vm, a[0])?.touch_listener = a[1];
            Ok(JValue::Null)
        };
        instance "dispatchTouchEvent" "(Landroid/view/MotionEvent;)Z" => return_int::<1>;
    ["Landroid/widget/ScrollView;"] instance "fullScroll" "(I)Z" => return_int::<1>;
    ["Landroid/view/ViewPropertyAnimator;"]
        instance "alpha" "(F)Landroid/view/ViewPropertyAnimator;" => |vm, a| {
            let id = a[0].as_obj();
            vm.instance_field_set(id, "alpha", a[1]);
            vm.instance_field_set(id, "hasAlpha", JValue::Int(1));
            Ok(a[0])
        };
        instance "setDuration" "(J)Landroid/view/ViewPropertyAnimator;" => |vm, a| {
            vm.instance_field_set(a[0].as_obj(), "duration", a[1]);
            Ok(a[0])
        };
        instance "setStartDelay" "(J)Landroid/view/ViewPropertyAnimator;" => return_first;
        instance "withEndAction" "(Ljava/lang/Runnable;)Landroid/view/ViewPropertyAnimator;" => |vm, a| {
            vm.instance_field_set(a[0].as_obj(), "endAction", a[1]);
            Ok(a[0])
        };
        instance "withLayer" "()Landroid/view/ViewPropertyAnimator;" => return_first;
        instance "start" "()V" => |vm, a| {
            let id = a[0].as_obj();
            let owner = vm.instance_field(id, "owner").unwrap_or(JValue::Null);
            if vm.instance_field(id, "hasAlpha").map(|v| v.as_int()).unwrap_or(0) != 0 && !owner.is_null_ref() {
                if let JValue::Float(alpha) = vm.instance_field(id, "alpha").unwrap_or(JValue::Null) {
                    properties(vm, owner)?.alpha = alpha;
                }
                vm.instance_field_set(id, "hasAlpha", JValue::Int(0));
            }
            super::animation::commit_scale(vm, a[0], owner)?;
            let callback = vm.instance_field(id, "endAction").unwrap_or(JValue::Null);
            vm.instance_field_set(id, "endAction", JValue::Null);
            if !callback.is_null_ref() {
                inv_virt(vm, callback, "run", "()V", &[])?;
            }
            Ok(JValue::Null)
        };
        instance "cancel" "()V" => |vm, a| {
            let id = a[0].as_obj();
            for key in ["hasScaleX", "hasScaleY", "hasAlpha"] {
                vm.instance_field_set(id, key, JValue::Int(0));
            }
            vm.instance_field_set(id, "endAction", JValue::Null);
            Ok(JValue::Null)
        };
    ["Landroid/view/MotionEvent$PointerCoords;"]
        instance "<init>" "()V" => |vm, a| {
            let id = a[0].as_obj();
            vm.instance_field_set(id, "x", JValue::Float(0.0));
            vm.instance_field_set(id, "y", JValue::Float(0.0));
            vm.instance_field_set(id, "pressure", JValue::Float(1.0));
            vm.instance_field_set(id, "size", JValue::Float(1.0));
            vm.instance_field_set(id, "toolType", JValue::Int(1));
            Ok(JValue::Null)
        };
    ["Landroid/view/MotionEvent$PointerProperties;"]
        instance "<init>" "()V" => |vm, a| {
            let id = a[0].as_obj();
            vm.instance_field_set(id, "id", JValue::Int(0));
            vm.instance_field_set(id, "toolType", JValue::Int(1));
            Ok(JValue::Null)
        };
    ["Landroid/view/MotionEvent;"]
        static "obtain" "(JJII[Landroid/view/MotionEvent$PointerProperties;[Landroid/view/MotionEvent$PointerCoords;IIFFIIII)Landroid/view/MotionEvent;" => |vm, a| {
            let event = opaque_object(vm, "Landroid/view/MotionEvent;")?;
            let id = event.as_obj();
            let (x, y) = first_pointer(vm, a[6]);
            vm.instance_field_set(id, "action", a[4]);
            vm.instance_field_set(id, "x", JValue::Float(x));
            vm.instance_field_set(id, "y", JValue::Float(y));
            Ok(event)
        };
        static "obtain" "(Landroid/view/MotionEvent;)Landroid/view/MotionEvent;" => |vm, a| {
            let event = opaque_object(vm, "Landroid/view/MotionEvent;")?;
            let id = event.as_obj();
            for field in ["action", "x", "y"] {
                if let Some(value) = vm.instance_field(a[1].as_obj(), field) {
                    vm.instance_field_set(id, field, value);
                }
            }
            Ok(event)
        };
        instance "getAction" "()I" => |vm, a| {
            vm.instance_field(a[0].as_obj(), "action").ok_or_else(|| npe(vm))
        };
        instance "getActionMasked" "()I" => |vm, a| {
            let action = vm.instance_field(a[0].as_obj(), "action").map(|v| v.as_int()).unwrap_or(0);
            Ok(JValue::Int(action & 0xff))
        };
        instance "setAction" "(I)V" => |vm, a| {
            vm.instance_field_set(a[0].as_obj(), "action", a[1]);
            Ok(JValue::Null)
        };
        instance "getX" "()F" => |vm, a| {
            vm.instance_field(a[0].as_obj(), "x").ok_or_else(|| npe(vm))
        };
        instance "getY" "()F" => |vm, a| {
            vm.instance_field(a[0].as_obj(), "y").ok_or_else(|| npe(vm))
        };
        instance "getRawX" "()F" => |vm, a| {
            vm.instance_field(a[0].as_obj(), "x").ok_or_else(|| npe(vm))
        };
        instance "getRawY" "()F" => |vm, a| {
            vm.instance_field(a[0].as_obj(), "y").ok_or_else(|| npe(vm))
        };
        instance "getPointerCount" "()I" => return_int::<1>;
        instance "getEventTime" "()J" => |_, _| Ok(JValue::Long(0));
        instance "getDownTime" "()J" => |_, _| Ok(JValue::Long(0));
        instance "getSource" "()I" => return_int::<0>;
        instance "recycle" "()V" => return_void;
};

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell, rc::Rc};

    #[test]
    fn view_properties_apply_dependent_transitions() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let text = opaque_object(&mut vm, "Landroid/widget/TextView;").unwrap();
        view_init(&mut vm, &[text, JValue::Null]).unwrap();
        for (setter, value, getter) in [
            ("setFocusableInTouchMode", 1, "isFocusable"),
            ("setFocusable", 0, "isFocusableInTouchMode"),
        ] {
            vm.invoke_virtual_args(text, setter, "(Z)V", vec![JValue::Int(value)])
                .unwrap();
            assert_eq!(
                vm.invoke_virtual_args(text, getter, "()Z", vec![]).unwrap(),
                JValue::Int(value)
            );
        }
        let transform = opaque_object(&mut vm, "Ljava/lang/Object;").unwrap();
        vm.invoke_virtual_args(text, "setAllCaps", "(Z)V", vec![JValue::Int(1)])
            .unwrap();
        vm.invoke_virtual_args(
            text,
            "setTransformationMethod",
            "(Landroid/text/method/TransformationMethod;)V",
            vec![transform],
        )
        .unwrap();
        assert_eq!(properties(&mut vm, text).unwrap().all_caps, JValue::Int(0));
        vm.invoke_virtual_args(text, "setAllCaps", "(Z)V", vec![JValue::Int(1)])
            .unwrap();
        assert!(properties(&mut vm, text)
            .unwrap()
            .transformation
            .is_null_ref());
    }

    #[test]
    fn text_view_keeps_layout_tag_and_content_across_gc() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let text = alloc(&mut vm, "Landroid/widget/TextView;", Native::Opaque).unwrap();
        view_init(&mut vm, &[text, JValue::Null]).unwrap();
        let params = alloc(
            &mut vm,
            "Landroid/widget/LinearLayout$LayoutParams;",
            Native::Opaque,
        )
        .unwrap();
        let tag = new_str(&mut vm, "key");
        let value = new_str(&mut vm, "label");
        text_set(&mut vm, &[text, value]).unwrap();
        vm.invoke_virtual_args(
            text,
            "setLayoutParams",
            "(Landroid/view/ViewGroup$LayoutParams;)V",
            vec![params],
        )
        .unwrap();
        vm.invoke_virtual_args(text, "setTag", "(Ljava/lang/Object;)V", vec![tag])
            .unwrap();
        let listener = alloc(&mut vm, "Ljava/lang/Object;", Native::Opaque).unwrap();
        vm.invoke_virtual_args(
            text,
            "setOnTouchListener",
            "(Landroid/view/View$OnTouchListener;)V",
            vec![listener],
        )
        .unwrap();
        vm.gc(&[text.as_obj()]);
        assert!(matches!(payload(&vm, listener), Some(Native::Opaque)));
        assert_eq!(text_get(&mut vm, &[text]).unwrap(), value);
        let saved = vm
            .invoke_virtual_args(text, "getTag", "()Ljava/lang/Object;", vec![])
            .unwrap();
        assert_eq!(jstr(&mut vm, saved).unwrap(), "key");
        assert_eq!(
            vm.invoke_virtual_args(
                text,
                "getLayoutParams",
                "()Landroid/view/ViewGroup$LayoutParams;",
                vec![]
            )
            .unwrap(),
            params
        );
    }

    #[test]
    fn intent_round_trips_action_uri_and_flags_without_launching_an_activity() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let intent = alloc(&mut vm, "Landroid/content/Intent;", Native::Opaque).unwrap();
        let action = new_str(&mut vm, "android.intent.action.VIEW");
        let uri = alloc(
            &mut vm,
            "Landroid/net/Uri;",
            Native::URI("content://fixture/item".into()),
        )
        .unwrap();
        intent_init(&mut vm, &[intent, action, uri]).unwrap();
        let signature = "(I)Landroid/content/Intent;";
        for (method, mask) in [("addFlags", 1), ("setFlags", 4), ("addFlags", 2)] {
            assert_eq!(
                vm.invoke_virtual_args(intent, method, signature, vec![JValue::Int(mask)])
                    .unwrap(),
                intent
            );
        }
        assert_eq!(
            vm.invoke_virtual_args(intent, "getFlags", "()I", vec![])
                .unwrap(),
            JValue::Int(6)
        );
        let action = vm
            .invoke_virtual_args(intent, "getAction", "()Ljava/lang/String;", vec![])
            .unwrap();
        assert_eq!(jstr(&mut vm, action).unwrap(), "android.intent.action.VIEW");
        let data = intent_get_data(&mut vm, &[intent]).unwrap();
        assert_eq!(
            uri_string_of(&mut vm, data).unwrap(),
            "content://fixture/item"
        );
        vm.invoke_virtual_args(
            intent,
            "setData",
            "(Landroid/net/Uri;)Landroid/content/Intent;",
            vec![JValue::Null],
        )
        .unwrap();
        assert!(intent_get_data(&mut vm, &[intent]).unwrap().is_null_ref());
    }

    #[test]
    fn display_uses_host_dimensions() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        vm.environment = Some(std::sync::Arc::new(|_| {
            Ok(json!({"widthPixels": 780,"heightPixels": 1688}))
        }));
        let display = alloc(&mut vm, "Landroid/view/Display;", Native::Opaque).unwrap();
        let point = alloc(&mut vm, "Landroid/graphics/Point;", Native::Opaque).unwrap();
        vm.invoke_virtual_args(
            display,
            "getSize",
            "(Landroid/graphics/Point;)V",
            vec![point],
        )
        .unwrap();
        assert_eq!(
            vm.instance_field(point.as_obj(), "x"),
            Some(JValue::Int(780))
        );
        assert_eq!(
            vm.instance_field(point.as_obj(), "y"),
            Some(JValue::Int(1688))
        );
    }

    #[test]
    fn activity_window_preserves_content_tree_across_gc() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        vm.browser = Some(Rc::new(|_| {
            Ok(json!({"available":true,"session":"fixture"}))
        }));
        let activity = crate::vm::browser::activity(&mut vm).unwrap();
        let window = vm
            .invoke_virtual_args(activity, "getWindow", "()Landroid/view/Window;", vec![])
            .unwrap();
        vm.invoke_virtual_args(
            window,
            "setLayout",
            "(II)V",
            vec![JValue::Int(-1), JValue::Int(280)],
        )
        .unwrap();
        vm.invoke_virtual_args(window, "addFlags", "(I)V", vec![JValue::Int(7)])
            .unwrap();
        vm.invoke_virtual_args(
            window,
            "setFlags",
            "(II)V",
            vec![JValue::Int(8), JValue::Int(10)],
        )
        .unwrap();
        vm.invoke_virtual_args(window, "clearFlags", "(I)V", vec![JValue::Int(1)])
            .unwrap();
        vm.invoke_virtual_args(window, "setDimAmount", "(F)V", vec![JValue::Float(0.5)])
            .unwrap();
        vm.gc(&[activity.as_obj()]);
        let controller = insets_controller(&mut vm, &[window]).unwrap();
        vm.invoke_virtual_args(controller, "hide", "(I)V", vec![JValue::Int(3)])
            .unwrap();
        vm.invoke_virtual_args(controller, "show", "(I)V", vec![JValue::Int(1)])
            .unwrap();
        vm.gc(&[activity.as_obj()]);
        assert_eq!(insets_controller(&mut vm, &[window]).unwrap(), controller);
        assert_eq!(
            vm.instance_field(controller.as_obj(), "hiddenTypes"),
            Some(JValue::Int(2))
        );
        let attrs = window_attributes(&mut vm, &[window]).unwrap().as_obj();
        assert_eq!(vm.instance_field(attrs, "flags"), Some(JValue::Int(12)));
        assert_eq!(vm.instance_field(attrs, "width"), Some(JValue::Int(-1)));
        assert_eq!(vm.instance_field(attrs, "height"), Some(JValue::Int(280)));
        assert_eq!(
            vm.instance_field(attrs, "dimAmount"),
            Some(JValue::Float(0.5))
        );
        assert_eq!(activity_window(&mut vm, &[activity]).unwrap(), window);
        let decor = vm
            .invoke_virtual_args(window, "getDecorView", "()Landroid/view/View;", vec![])
            .unwrap();
        let content =
            activity_find_view(&mut vm, &[activity, JValue::Int(ANDROID_CONTENT_ID)]).unwrap();
        assert_eq!(parent_of(&vm, content), decor);
        assert_eq!(child_count(&mut vm, &[decor]).unwrap(), JValue::Int(1));
        assert_eq!(
            child_at(&mut vm, &[decor, JValue::Int(0)]).unwrap(),
            content
        );
        assert_eq!(
            child_at(&mut vm, &[decor, JValue::Int(-1)]).unwrap(),
            JValue::Null
        );
    }

    #[test]
    fn appcompat_prompt_keeps_a_browser_and_handler_across_gc() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        vm.browser = Some(Rc::new(|_| {
            Ok(json!({"available":true,"session":"fixture"}))
        }));
        let activity = crate::vm::browser::activity(&mut vm).unwrap();
        assert_eq!(
            vm.invoke_virtual_args(activity, "getRequestedOrientation", "()I", vec![])
                .unwrap(),
            JValue::Int(-1)
        );
        vm.invoke_virtual_args(
            activity,
            "setRequestedOrientation",
            "(I)V",
            vec![JValue::Int(6)],
        )
        .unwrap();
        assert_eq!(
            vm.invoke_virtual_args(activity, "getRequestedOrientation", "()I", vec![])
                .unwrap(),
            JValue::Int(6)
        );
        let frame = alloc(&mut vm, "Landroid/widget/FrameLayout;", Native::Opaque).unwrap();
        view_init(&mut vm, &[frame, activity]).unwrap();
        let progress = alloc(&mut vm, "Landroid/widget/ProgressBar;", Native::Opaque).unwrap();
        view_init(&mut vm, &[progress, activity]).unwrap();
        vm.invoke_virtual_args(progress, "setIndeterminate", "(Z)V", vec![JValue::Int(1)])
            .unwrap();
        add(&mut vm, &[frame, progress]).unwrap();
        let view = alloc(&mut vm, "Landroid/webkit/WebView;", Native::Opaque).unwrap();
        super::super::browser::webview_init(&mut vm, &[view, activity]).unwrap();
        add(&mut vm, &[frame, view]).unwrap();
        let handler = vm
            .invoke_virtual_args(view, "getHandler", "()Landroid/os/Handler;", vec![])
            .unwrap();
        let builder = alloc(
            &mut vm,
            "Landroidx/appcompat/app/AlertDialog$Builder;",
            Native::Opaque,
        )
        .unwrap();
        dialog_init(&mut vm, &[builder, activity]).unwrap();
        content(&mut vm, &[builder, frame]).unwrap();
        let dialog = vm
            .invoke_virtual_args(
                builder,
                "create",
                "()Landroidx/appcompat/app/AlertDialog;",
                vec![],
            )
            .unwrap();
        vm.invoke_virtual_args(dialog, "show", "()V", vec![])
            .unwrap();
        vm.gc(&[dialog.as_obj()]);
        assert!(vm.arena.is_allocated(handler.as_obj()));
        assert_eq!(
            vm.invoke_virtual_args(view, "getHandler", "()Landroid/os/Handler;", vec![])
                .unwrap(),
            handler
        );
        assert_eq!(
            vm.invoke_virtual_args(progress, "isIndeterminate", "()Z", vec![])
                .unwrap(),
            JValue::Int(1)
        );
        assert_eq!(browser_attached(&mut vm, &[view]).unwrap(), JValue::Int(1));
        dismiss(&mut vm, &[dialog]).unwrap();
        assert_eq!(browser_attached(&mut vm, &[view]).unwrap(), JValue::Int(0));
    }

    #[test]
    fn activity_can_move_its_browser_content_into_a_native_alert() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let commands = Rc::new(RefCell::new(Vec::new()));
        let captured = commands.clone();
        vm.browser = Some(Rc::new(move |message| {
            captured.borrow_mut().push(message["command"].clone());
            Ok(json!({"available":true,"session":"fixture"}))
        }));
        let activity = crate::vm::browser::activity(&mut vm).unwrap();
        let resources = vm
            .invoke_virtual_args(
                activity,
                "getResources",
                "()Landroid/content/res/Resources;",
                vec![],
            )
            .unwrap();
        assert!(!resources.is_null_ref());
        let root = vm
            .invoke_virtual_args(
                activity,
                "findViewById",
                "(I)Landroid/view/View;",
                vec![JValue::Int(ANDROID_CONTENT_ID)],
            )
            .unwrap();
        assert_eq!(
            activity_find_view(&mut vm, &[activity, JValue::Int(ANDROID_CONTENT_ID)]).unwrap(),
            root
        );
        let view = alloc(&mut vm, "Landroid/webkit/WebView;", Native::Opaque).unwrap();
        super::super::browser::webview_init(&mut vm, &[view, activity]).unwrap();
        let frame = alloc(&mut vm, "Landroid/widget/FrameLayout;", Native::Opaque).unwrap();
        view_init(&mut vm, &[frame, activity]).unwrap();
        add(&mut vm, &[frame, view]).unwrap();
        vm.invoke_virtual_args(
            root,
            "addView",
            "(Landroid/view/View;ILandroid/view/ViewGroup$LayoutParams;)V",
            vec![frame, JValue::Int(0), JValue::Null],
        )
        .unwrap();
        assert_eq!(parent_of(&vm, frame), root);
        assert_eq!(parent_of(&vm, view), frame);
        let other = alloc(&mut vm, "Landroid/widget/FrameLayout;", Native::Opaque).unwrap();
        view_init(&mut vm, &[other, activity]).unwrap();
        assert!(add_indexed(&mut vm, &[frame, other, JValue::Int(2)]).is_err());
        assert!(parent_of(&vm, other).is_null_ref());
        vm.invoke_virtual_args(
            frame,
            "addView",
            "(Landroid/view/View;I)V",
            vec![other, JValue::Int(0)],
        )
        .unwrap();
        assert_eq!(child_at(&mut vm, &[frame, JValue::Int(0)]).unwrap(), other);
        vm.invoke_virtual_args(other, "bringToFront", "()V", vec![])
            .unwrap();
        assert_eq!(child_at(&mut vm, &[frame, JValue::Int(0)]).unwrap(), view);
        vm.invoke_virtual_args(view, "bringToFront", "()V", vec![])
            .unwrap();
        assert_eq!(child_at(&mut vm, &[frame, JValue::Int(1)]).unwrap(), view);
        remove(&mut vm, &[frame, other]).unwrap();
        vm.invoke_virtual_args(frame, "setLayoutDirection", "(I)V", vec![JValue::Int(1)])
            .unwrap();
        assert_eq!(direction(&mut vm, &[view]).unwrap(), JValue::Int(1));
        set_direction(&mut vm, &[view, JValue::Int(0)]).unwrap();
        assert_eq!(direction(&mut vm, &[view]).unwrap(), JValue::Int(0));
        assert_eq!(browser_attached(&mut vm, &[view]).unwrap(), JValue::Int(0));
        remove(&mut vm, &[root, frame]).unwrap();
        assert!(parent_of(&vm, frame).is_null_ref());

        let builder = alloc(&mut vm, "Landroid/app/AlertDialog$Builder;", Native::Opaque).unwrap();
        dialog_init(&mut vm, &[builder, activity]).unwrap();
        content(&mut vm, &[builder, frame]).unwrap();
        builder_negative_button(&mut vm, &[builder, JValue::Int(0), JValue::Null]).unwrap();
        let dialog = vm
            .invoke_virtual_args(builder, "create", "()Landroid/app/AlertDialog;", vec![])
            .unwrap();
        vm.invoke_virtual_args(dialog, "show", "()V", vec![])
            .unwrap();
        assert_eq!(is_showing(&mut vm, &[dialog]).unwrap(), JValue::Int(1));
        assert_eq!(browser_attached(&mut vm, &[view]).unwrap(), JValue::Int(1));
        assert!(
            !dialog_button(&mut vm, &[dialog, JValue::Int(BUTTON_NEGATIVE)])
                .unwrap()
                .is_null_ref()
        );
        dismiss(&mut vm, &[dialog]).unwrap();
        assert_eq!(browser_attached(&mut vm, &[view]).unwrap(), JValue::Int(0));
        let visibility: Vec<_> = commands
            .borrow()
            .iter()
            .filter(|command| command["op"] == "dialog")
            .map(|command| command["visible"].clone())
            .collect();
        assert_eq!(visibility, vec![json!(true), json!(false)]);
    }

    #[test]
    fn guest_dialog_actions_follow_visible_controls_and_reject_stale_taps() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let commands = Rc::new(RefCell::new(Vec::new()));
        let recorded = commands.clone();
        vm.browser = Some(Rc::new(move |message| {
            recorded.borrow_mut().push(message["command"].clone());
            Ok(json!({"session":"fixture","events":[]}))
        }));
        let dialog = alloc(&mut vm, "Landroid/app/Dialog;", Native::Opaque).unwrap();
        dialog_init(&mut vm, &[dialog, JValue::Null]).unwrap();
        let mut widget = |class| {
            let item = alloc(&mut vm, class, Native::Opaque).unwrap();
            view_init(&mut vm, &[item, JValue::Null]).unwrap();
            item
        };
        let root = widget("Landroid/widget/LinearLayout;");
        let heading = widget("Landroid/widget/TextView;");
        let button = widget("Landroid/widget/Button;");
        let field = widget("Landroid/widget/EditText;");
        let page = alloc(&mut vm, "Landroid/webkit/WebView;", Native::Opaque).unwrap();
        super::super::browser::webview_init(&mut vm, &[page, JValue::Null]).unwrap();
        let ty = vm.intern("Landroid/graphics/Typeface;");
        let name = vm.intern("DEFAULT_BOLD");
        let face = vm
            .static_field_get(crate::vm::FieldRef {
                class_desc: ty,
                name,
                ty,
            })
            .unwrap();
        properties(&mut vm, heading).unwrap().typeface = face;
        properties(&mut vm, field).unwrap().typeface = face;
        let input = new_str(&mut vm, "private input");
        text_set(&mut vm, &[field, input]).unwrap();
        let title = new_str(&mut vm, "Open media");
        let label = new_str(&mut vm, "Select");
        text_set(&mut vm, &[heading, title]).unwrap();
        text_set(&mut vm, &[button, label]).unwrap();
        let class = "Lfixture/DialogAction;";
        vm.register_native(NativeEntry {
            class,
            name: "onClick",
            sig: "(Landroid/view/View;)V",
            instance: true,
            f: |vm, a| {
                let Some(Native::List(values)) = payload_mut(vm, a[0]) else {
                    return Err(npe(vm));
                };
                values.push(a[1]);
                Ok(JValue::Null)
            },
        })
        .unwrap();
        let callback = alloc(&mut vm, class, Native::List(Vec::new())).unwrap();
        click_set(&mut vm, &[button, callback]).unwrap();
        for child in [field, heading, page, button] {
            add(&mut vm, &[root, child]).unwrap();
        }
        content(&mut vm, &[dialog, root]).unwrap();
        show(&mut vm, &[dialog]).unwrap();
        let message = commands
            .borrow()
            .iter()
            .find(|c| c["op"] == "dialog")
            .unwrap()
            .clone();
        assert_eq!(message["title"], "Open media");
        assert!(!message.to_string().contains("private input"));
        let event = &message["actions"][0];
        assert_eq!(event["label"], "Select");
        dialog_action(
            &mut vm,
            page,
            &json!({"id":button.as_obj(),"label":"Other"}),
        )
        .unwrap();
        properties(&mut vm, button).unwrap().enabled = false;
        dialog_action(&mut vm, page, event).unwrap();
        properties(&mut vm, button).unwrap().enabled = true;
        dialog_action(&mut vm, page, event).unwrap();
        dismiss(&mut vm, &[dialog]).unwrap();
        dialog_action(&mut vm, page, event).unwrap();
        assert!(matches!(payload(&vm,callback), Some(Native::List(v)) if v==&[button]));
    }

    #[test]
    fn dialog_title_survives_gc_and_updates_the_visible_dialog() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let dialog = alloc(&mut vm, "Landroid/app/Dialog;", Native::Opaque).unwrap();
        dialog_init(&mut vm, &[dialog, JValue::Null]).unwrap();
        assert!(vm
            .invoke_virtual_args(dialog, "getWindow", "()Landroid/view/Window;", vec![])
            .unwrap()
            .is_null_ref());
        let set = |vm: &mut Vm, title| {
            vm.invoke_virtual_args(
                dialog,
                "setTitle",
                "(Ljava/lang/CharSequence;)V",
                vec![title],
            )
            .unwrap();
        };
        let first = new_str(&mut vm, "Media settings");
        set(&mut vm, first);
        vm.gc(&[dialog.as_obj()]);
        assert!(vm.arena.is_allocated(first.as_obj()));

        let commands = Rc::new(RefCell::new(Vec::new()));
        let recorded = commands.clone();
        vm.browser = Some(Rc::new(move |message| {
            recorded.borrow_mut().push(message["command"].clone());
            Ok(json!({"session":"fixture","events":[]}))
        }));
        let page = alloc(&mut vm, "Landroid/webkit/WebView;", Native::Opaque).unwrap();
        super::super::browser::webview_init(&mut vm, &[page, JValue::Null]).unwrap();
        content(&mut vm, &[dialog, page]).unwrap();
        show(&mut vm, &[dialog]).unwrap();
        let second = alloc(
            &mut vm,
            "Ljava/lang/StringBuilder;",
            Native::StringBuilder("Audio".into()),
        )
        .unwrap();
        set(&mut vm, second);
        set(&mut vm, JValue::Null);
        dismiss(&mut vm, &[dialog]).unwrap();
        set(&mut vm, first);
        let commands = commands.borrow();
        let dialogs: Vec<_> = commands
            .iter()
            .filter(|command| matches!(command["op"].as_str(), Some("dialog" | "dialogTitle")))
            .collect();
        assert_eq!(dialogs.len(), 4);
        assert_eq!(dialogs[0]["title"], "Media settings");
        assert_eq!(dialogs[1]["op"], "dialogTitle");
        assert_eq!(dialogs[1]["title"], "Audio");
        assert!(dialogs[2]["title"].is_null());
        assert_eq!(dialogs[3]["visible"], false);
    }
}
