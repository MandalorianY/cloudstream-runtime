//! Browser-backed native dialogs and guest callback lifecycle.

use super::*;
use crate::vm::{browser::request, object::AndroidDialogState};
use serde_json::json;

pub(super) const BUTTON_NEGATIVE: i32 = -2;
pub(super) fn dialog_init(vm: &mut Vm, args: &[JValue]) -> R {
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
pub(super) fn builder_negative_button(vm: &mut Vm, args: &[JValue]) -> R {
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
pub(super) fn builder_create(vm: &mut Vm, args: &[JValue], class: &str) -> R {
    let Some(dialog @ Native::AndroidDialog(_)) = payload(vm, args[0]).cloned() else {
        return Err(npe(vm));
    };
    alloc(vm, class, dialog)
}
pub(super) fn dialog_button(vm: &mut Vm, args: &[JValue]) -> R {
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
pub(super) fn update_dialog(
    vm: &mut Vm,
    args: &[JValue],
    set: impl FnOnce(&mut AndroidDialogState, JValue),
) -> R {
    require_payload!(mut vm, args[0] => Native::AndroidDialog(dialog));
    set(dialog, args[1]);
    Ok(JValue::Null)
}

pub(super) fn is_showing(vm: &mut Vm, args: &[JValue]) -> R {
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

pub(super) fn set_title(vm: &mut Vm, args: &[JValue]) -> R {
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

pub(super) fn content(vm: &mut Vm, args: &[JValue]) -> R {
    match payload_mut(vm, args[0]) {
        Some(Native::AndroidDialog(dialog)) if !dialog.showing => {
            dialog.content = args[1];
            Ok(JValue::Null)
        }
        _ => Err(iae(vm, "invalid dialog content")),
    }
}
pub(super) fn cancelable(vm: &mut Vm, args: &[JValue]) -> R {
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
pub(in super::super) fn dialog_action(
    vm: &mut Vm,
    browser: JValue,
    event: &serde_json::Value,
) -> R {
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

pub(super) fn show(vm: &mut Vm, args: &[JValue]) -> R {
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

pub(super) fn dismiss(vm: &mut Vm, args: &[JValue]) -> R {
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
pub(in super::super) fn cancel(vm: &mut Vm, args: &[JValue]) -> R {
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
