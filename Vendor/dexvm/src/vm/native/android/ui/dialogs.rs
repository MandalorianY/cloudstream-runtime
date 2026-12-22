//! Browser-backed native dialogs and guest callback lifecycle.

use super::*;
use crate::vm::{browser::request, object::AndroidDialogState};
use serde_json::json;

pub(super) const BUTTON_POSITIVE: i32 = -1;
pub(super) const BUTTON_NEGATIVE: i32 = -2;
pub(super) const BUTTON_NEUTRAL: i32 = -3;
pub(super) fn dialog_init(vm: &mut Vm, args: &[JValue]) -> R {
    vm.arena.objects[args[0].as_obj() as usize].native =
        Some(Native::AndroidDialog(Box::new(AndroidDialogState {
            created: false,
            custom_title: JValue::Null,
            no_title: false,
            sheet_behavior: JValue::Null,
            back_dispatcher: JValue::Null,
            message: JValue::Null,
            item_buttons: vec![],
            context: args.get(1).copied().unwrap_or(JValue::Null),
            title: JValue::Null,
            content: JValue::Null,
            cancel: JValue::Null,
            dismiss: JValue::Null,
            on_show: JValue::Null,
            key_listener: JValue::Null,
            negative_button: JValue::Null,
            positive_button: JValue::Null,
            neutral_button: JValue::Null,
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
    builder_button::<BUTTON_NEGATIVE>(vm, &[args[0], JValue::Null, args[2]])
}
pub(super) fn builder_button<const WHICH: i32>(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::AndroidDialog(dialog));
    let context = dialog.context;
    let button = opaque_object(vm, "Landroid/widget/Button;")?;
    view_init(vm, &[button, context])?;
    text_set(vm, &[button, args[1]])?;
    let props = properties(vm, button)?;
    props.dialog_click = args[2];
    props.clickable = JValue::Int(1);
    if let Some(Native::AndroidDialog(dialog)) = payload_mut(vm, args[0]) {
        match WHICH {
            BUTTON_POSITIVE => dialog.positive_button = button,
            BUTTON_NEUTRAL => dialog.neutral_button = button,
            _ => dialog.negative_button = button,
        }
    }
    Ok(args[0])
}
pub(super) fn builder_items(vm: &mut Vm, a: &[JValue]) -> R {
    require_payload!(vm,a[0]=>Native::AndroidDialog(dialog));
    let context = dialog.context;
    let labels = match payload(vm, a[1]) {
        Some(Native::Array(ArrayData::Obj(labels))) if labels.len() <= 12 => labels.clone(),
        _ if a[1].is_null_ref() => vec![],
        _ => return Err(iae(vm, "invalid dialog items or action limit exceeded")),
    };
    let mut buttons = Vec::with_capacity(labels.len());
    for label in labels {
        let button = opaque_object(vm, "Landroid/widget/Button;")?;
        view_init(vm, &[button, context])?;
        text_set(vm, &[button, label])?;
        let props = properties(vm, button)?;
        props.dialog_click = a[2];
        props.clickable = JValue::Int(1);
        buttons.push(button);
    }
    require_payload!(mut vm,a[0]=>Native::AndroidDialog(dialog));
    dialog.item_buttons = buttons;
    Ok(a[0])
}

pub(super) fn builder_create(vm: &mut Vm, args: &[JValue], class: &str) -> R {
    let Some(dialog @ Native::AndroidDialog(_)) = payload(vm, args[0]).cloned() else {
        return Err(npe(vm));
    };
    alloc(vm, class, dialog)
}
pub(super) fn dialog_button(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::AndroidDialog(dialog));
    if !dialog.showing {
        return Ok(JValue::Null);
    }
    Ok(match args[1].as_int() {
        BUTTON_NEGATIVE => dialog.negative_button,
        BUTTON_POSITIVE => dialog.positive_button,
        BUTTON_NEUTRAL => dialog.neutral_button,
        _ => JValue::Null,
    })
}

pub(super) fn appcompat_show(vm: &mut Vm, args: &[JValue]) -> R {
    let dialog = builder_create(vm, args, "Landroidx/appcompat/app/AlertDialog;")?;
    vm.with_native_roots(&[dialog], show)?;
    Ok(dialog)
}
pub(super) fn builder_show(vm: &mut Vm, args: &[JValue]) -> R {
    let dialog = builder_create(vm, args, "Landroid/app/AlertDialog;")?;
    vm.with_native_roots(&[dialog], show)?;
    Ok(dialog)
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
    let browser = require_payload!(vm, args[0] => Native::AndroidDialog(dialog) => if dialog.no_title || !dialog.custom_title.is_null_ref(){JValue::Null}else{dialog.browser});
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

fn is_sheet(vm: &mut Vm, dialog: JValue) -> Result<bool, NatErr> {
    let class = vm.intern("Lcom/google/android/material/bottomsheet/BottomSheetDialog;");
    let Some(&sheet) = vm.class_by_desc.get(&class) else {
        return Ok(false);
    };
    vm.is_assignable(obj_class(vm, dialog.as_obj()), sheet)
        .map_err(NatErr::Fatal)
}

pub(super) fn content(vm: &mut Vm, args: &[JValue]) -> R {
    if is_sheet(vm, args[0])? {
        require_payload!(vm,args[0]=>Native::AndroidDialog(dialog));
        if dialog.showing {
            return Err(iae(vm, "invalid dialog content"));
        }
        let old = dialog.content;
        if !old.is_null_ref() {
            properties(vm, old)?.sheet_owner = JValue::Null;
        }
        if !args[1].is_null_ref() {
            properties(vm, args[1])?.sheet_owner = args[0];
        }
    }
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

fn dialog_chrome(vm: &Vm, dialog: &AndroidDialogState) -> DialogChrome {
    let mut chrome = DialogChrome::default();
    let mut pending = vec![
        dialog.neutral_button,
        dialog.negative_button,
        dialog.positive_button,
        dialog.content,
        dialog.custom_title,
    ];
    if dialog.message.is_null_ref() {
        pending.extend(dialog.item_buttons.iter().rev().copied());
    }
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
        if !click.is_null_ref()
            || dialog.item_buttons.contains(&view)
            || [
                dialog.positive_button,
                dialog.negative_button,
                dialog.neutral_button,
            ]
            .contains(&view)
        {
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
    let id = page.dialog;
    let chrome = dialog_chrome(vm, dialog);
    let buttons = [
        (dialog.positive_button, BUTTON_POSITIVE),
        (dialog.negative_button, BUTTON_NEGATIVE),
        (dialog.neutral_button, BUTTON_NEUTRAL),
    ];
    let items = dialog.item_buttons.clone();
    for (view, label) in chrome.actions {
        if event["id"].as_u64() == Some(u64::from(view.as_obj()))
            && event["label"].as_str() == Some(label.as_str())
        {
            let Some(which) = buttons
                .into_iter()
                .find(|(button, _)| *button == view)
                .map(|(_, index)| index)
                .or_else(|| items.iter().position(|v| *v == view).map(|i| i as i32))
            else {
                return click(vm, &[view]);
            };
            // A guest View listener installed after show() replaces the default
            // AlertDialog button handler, including its automatic dismissal.
            if matches!(payload(vm,view),Some(Native::AndroidView{click,..}) if !click.is_null_ref())
            {
                return click(vm, &[view]);
            }
            let callback = properties(vm, view)?.dialog_click;
            return vm.with_native_roots(&[id, callback], |vm, _| {
                if !callback.is_null_ref() {
                    inv_virt(
                        vm,
                        callback,
                        "onClick",
                        "(Landroid/content/DialogInterface;I)V",
                        &[id, JValue::Int(which)],
                    )?;
                }
                dismiss(vm, &[id])
            });
        }
    }
    Ok(JValue::Null)
}

pub(super) fn create_dialog(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::AndroidDialog(dialog));
    if dialog.created {
        return Ok(JValue::Null);
    }
    dialog.created = true;
    let result = inv_virt(
        vm,
        args[0],
        "onCreate",
        "(Landroid/os/Bundle;)V",
        &[JValue::Null],
    );
    if result.is_err() {
        if let Some(Native::AndroidDialog(dialog)) = payload_mut(vm, args[0]) {
            dialog.created = false;
        }
    }
    result
}

pub(super) fn show(vm: &mut Vm, args: &[JValue]) -> R {
    create_dialog(vm, args)?;
    let (root, title) = match payload(vm, args[0]) {
        Some(Native::AndroidDialog(dialog)) if dialog.showing => return Ok(JValue::Null),
        Some(Native::AndroidDialog(dialog)) => (
            dialog.content,
            if dialog.custom_title.is_null_ref() {
                dialog.title
            } else {
                JValue::Null
            },
        ),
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
    require_payload!(vm, args[0] => Native::AndroidDialog(dialog));
    let chrome = dialog_chrome(vm, dialog);
    let message = dialog.message;
    let title = if dialog.no_title {
        None
    } else {
        dialog_title_text(vm, title)?
            .filter(|s| !s.trim().is_empty())
            .or(chrome.heading)
    };
    // The browser host exposes one heading and bounded actions, not a second text slot.
    let title = match dialog_title_text(vm, message)? {
        Some(body) if !body.trim().is_empty() => Some(match title {
            Some(t) => format!("{t} — {body}"),
            None => body,
        }),
        _ => title,
    };
    let actions: Vec<_> = chrome
        .actions
        .iter()
        .map(|(view, label)| json!({"id":view.as_obj(),"label":label}))
        .collect();
    request(
        vm,
        json!({"op":"dialog", "session":session, "visible":true, "title":title, "actions":actions}),
    )?;
    for id in visited {
        let props = properties(vm, JValue::Obj(id))?;
        props.layout_requested = false;
        props.laid_out = true;
    }
    if let Some(Native::BrowserView(browser)) = payload_mut(vm, view) {
        browser.dialog = args[0];
    }
    if let Some(Native::AndroidDialog(dialog)) = payload_mut(vm, args[0]) {
        dialog.showing = true;
        dialog.browser = view;
        let listener = dialog.on_show;
        if is_sheet(vm, args[0])? {
            if let Err(error) = inv_virt(vm, args[0], "onAttachedToWindow", "()V", &[]) {
                let _ = dismiss(vm, args);
                return Err(error);
            }
        }
        if !is_showing(vm, args)?.truthy() {
            return Ok(JValue::Null);
        }
        if let Err(error) = geometry::attachment(vm, root, true) {
            let _ = dismiss(vm, args);
            return Err(error);
        }
        if !is_showing(vm, args)?.truthy() {
            return Ok(JValue::Null);
        }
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
            // This is a prebuilt broker container, not a guest-created dialog.
            // Calling the settings adapter's onCreate would replace its payload.
            state.created = true;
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
    let (browser, callback, root) = match payload_mut(vm, args[0]) {
        Some(Native::AndroidDialog(dialog)) if !dialog.showing => return Ok(JValue::Null),
        Some(Native::AndroidDialog(dialog)) => {
            dialog.showing = false;
            let value = (dialog.browser, dialog.dismiss, dialog.content);
            dialog.browser = JValue::Null;
            value
        }
        _ => return Err(npe(vm)),
    };
    if let Some(Native::BrowserView(view)) = payload_mut(vm, browser) {
        let session = view.session.clone();
        view.dialog = JValue::Null;
        vm.instance_field_set(browser.as_obj(), "windowToken", JValue::Null);
        request(
            vm,
            json!({"op":"dialog", "session":session, "visible":false}),
        )?;
    }
    geometry::attachment(vm, root, false)?;
    if is_sheet(vm, args[0])? {
        inv_virt(vm, args[0], "onDetachedFromWindow", "()V", &[])?;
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
