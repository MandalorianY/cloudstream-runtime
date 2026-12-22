//! Guest input is confined to the focused WebView's window, never system-wide.
use super::*;

use crate::vm::browser::request;
use serde_json::json;

pub(super) fn init(vm: &mut Vm, a: &[JValue]) -> R {
    let (action, code, repeat, flags) = match a {
        [_, action, code] => (*action, *code, JValue::Int(0), JValue::Int(0)),
        [_, _, _, action, code, repeat, _, _, _, flags] => (*action, *code, *repeat, *flags),
        _ => return Err(iae(vm, "invalid key event")),
    };
    for (name, value) in [
        ("action", action),
        ("keyCode", code),
        ("repeatCount", repeat),
        ("flags", flags),
    ] {
        widget_state::store(vm, &[a[0], value], name)?;
    }
    Ok(JValue::Null)
}

fn presented(vm: &Vm, web: JValue) -> Option<&str> {
    match payload(vm, web) {
        Some(Native::BrowserView(view)) if !view.dialog.is_null_ref() => Some(&view.session),
        _ => None,
    }
}

pub(super) fn window_token(vm: &mut Vm, a: &[JValue]) -> R {
    if presented(vm, a[0]).is_none() {
        return Ok(JValue::Null);
    }
    let previous = widget_state::read(vm, a, "windowToken")?;
    if !previous.is_null_ref() {
        return Ok(previous);
    }
    let token = opaque_object(vm, "Landroid/os/Binder;")?;
    widget_state::store(vm, &[a[0], token], "windowToken")?;
    Ok(token)
}

// Use only the owning page's existing browser capability. A DOM focus request
// does not promise that WebKit or the user's hardware will show a keyboard.
fn evaluate(vm: &mut Vm, web: JValue, script: &str) -> R {
    let Some(session) = presented(vm, web) else {
        return Ok(JValue::Int(0));
    };
    let cmd = json!({"op":"evaluate","session":session,"script":script});
    let reply = request(vm, cmd)?;
    Ok(JValue::Int(i32::from(reply["value"] == "true")))
}

pub(super) fn show(vm: &mut Vm, a: &[JValue]) -> R {
    let web = a[1];
    if web.is_null_ref() {
        return Err(npe(vm));
    }
    if presented(vm, web).is_none() || inv_virt(vm, web, "hasFocus", "()Z", &[])?.is_zero() {
        return Ok(JValue::Int(0));
    }
    evaluate(
        vm,
        web,
        r#"(() => {
        const e = document.activeElement;
        if (!e || !(e.isContentEditable || e.matches('textarea:enabled:not([readonly]),input:enabled:not([readonly])'))) return false;
        e.focus();
        return document.hasFocus() && document.activeElement === e;
    })()"#,
    )
}

pub(super) fn hide(vm: &mut Vm, a: &[JValue]) -> R {
    let token = a[1];
    if token.is_null_ref() {
        return Ok(JValue::Int(0));
    }
    let Some(id) = vm
        .browser_views
        .iter()
        .copied()
        .find(|&id| vm.instance_field(id, "windowToken") == Some(token))
    else {
        return Ok(JValue::Int(0));
    };
    evaluate(
        vm,
        JValue::Obj(id),
        r#"(() => {
        const e = document.activeElement;
        if (!e || !(e.isContentEditable || e.matches('textarea,input'))) return false;
        e.blur();
        return document.activeElement !== e;
    })()"#,
    )
}

pub(super) fn dispatch(vm: &mut Vm, a: &[JValue]) -> R {
    let (view, event) = (a[0], a[1]);
    if event.is_null_ref() {
        return Err(npe(vm));
    }
    let code = widget_state::read(vm, &[event], "keyCode")?;
    let listener = widget_state::read(vm, a, "keyListener")?;
    if !listener.is_null_ref()
        && !inv_virt(
            vm,
            listener,
            "onKey",
            "(Landroid/view/View;ILandroid/view/KeyEvent;)Z",
            &[view, code, event],
        )?
        .is_zero()
    {
        return Ok(JValue::Int(1));
    }
    if presented(vm, view).is_none() || inv_virt(vm, view, "hasFocus", "()Z", &[])?.is_zero() {
        return Ok(JValue::Int(0));
    }
    let kind = match widget_state::read(vm, &[event], "action")?.as_int() {
        0 => "keydown",
        1 => "keyup",
        _ => return Ok(JValue::Int(0)),
    };
    let (key, physical) = match code.as_int() {
        19 => ("ArrowUp", "ArrowUp"),
        20 => ("ArrowDown", "ArrowDown"),
        21 => ("ArrowLeft", "ArrowLeft"),
        22 => ("ArrowRight", "ArrowRight"),
        23 | 66 => ("Enter", "Enter"),
        61 => ("Tab", "Tab"),
        62 => (" ", "Space"),
        67 => ("Backspace", "Backspace"),
        111 => ("Escape", "Escape"),
        _ => return Ok(JValue::Int(0)),
    };
    // These are ordinary untrusted DOM events. Only a page that consumes
    // the event (preventDefault) counts as handled; never synthesize taps.
    let script = format!(
        "!document.activeElement.dispatchEvent(new KeyboardEvent('{kind}', \
        {{key:'{key}',code:'{physical}',bubbles:true,cancelable:true}}))"
    );
    evaluate(vm, view, &script)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::{cell::RefCell, rc::Rc};

    #[test]
    fn only_a_presented_browser_can_submit_input_and_tokens_expire() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let calls = Rc::new(RefCell::new(Vec::new()));
        let log = calls.clone();
        vm.browser = Some(Rc::new(move |request| {
            let cmd = &request["command"];
            if cmd["op"] == "evaluate" {
                assert_eq!(cmd["session"], "page");
                log.borrow_mut()
                    .push(cmd["script"].as_str().unwrap().to_owned());
            }
            Ok(json!({"session":"page","value":"true"}))
        }));
        let activity = opaque_object(&mut vm, "Landroid/app/Activity;").unwrap();
        activity_init(&mut vm, &[activity]).unwrap();
        let name = vm.alloc_string("input_method");
        let manager = context_system_service(&mut vm, &[activity, name]).unwrap();
        assert!(!manager.is_null_ref());
        let web = opaque_object(&mut vm, "Landroid/webkit/WebView;").unwrap();
        browser::webview_init(&mut vm, &[web, activity]).unwrap();
        let key = opaque_object(&mut vm, "Landroid/view/KeyEvent;").unwrap();
        inv_virt(
            &mut vm,
            key,
            "<init>",
            "(II)V",
            &[JValue::Int(0), JValue::Int(61)],
        )
        .unwrap();
        assert_eq!(
            inv_virt(&mut vm, key, "getKeyCode", "()I", &[]).unwrap(),
            JValue::Int(61)
        );
        assert!(inv_virt(&mut vm, key, "isCanceled", "()Z", &[])
            .unwrap()
            .is_zero());
        let send = |vm: &mut Vm| {
            inv_virt(
                vm,
                web,
                "dispatchKeyEvent",
                "(Landroid/view/KeyEvent;)Z",
                &[key],
            )
            .unwrap()
        };
        let token = |vm: &mut Vm| {
            inv_virt(vm, web, "getWindowToken", "()Landroid/os/IBinder;", &[]).unwrap()
        };
        let show = |vm: &mut Vm| {
            inv_virt(
                vm,
                manager,
                "showSoftInput",
                "(Landroid/view/View;I)Z",
                &[web, JValue::Int(0)],
            )
            .unwrap()
        };
        assert_eq!(token(&mut vm), JValue::Null);
        assert!(send(&mut vm).is_zero());
        assert!(show(&mut vm).is_zero());
        assert!(calls.borrow().is_empty());
        let dialog = opaque_object(&mut vm, "Landroid/app/Dialog;").unwrap();
        inv_virt(
            &mut vm,
            dialog,
            "<init>",
            "(Landroid/content/Context;)V",
            &[activity],
        )
        .unwrap();
        inv_virt(
            &mut vm,
            dialog,
            "setContentView",
            "(Landroid/view/View;)V",
            &[web],
        )
        .unwrap();
        inv_virt(&mut vm, dialog, "show", "()V", &[]).unwrap();
        let first = token(&mut vm);
        assert!(!first.is_null_ref());
        assert_eq!(first, token(&mut vm));
        assert!(show(&mut vm).is_zero());
        inv_virt(&mut vm, web, "requestFocus", "()Z", &[]).unwrap();
        assert_eq!(send(&mut vm), JValue::Int(1));
        assert!(calls.borrow()[0].contains("Tab"));
        assert_eq!(show(&mut vm), JValue::Int(1));
        let hide = |vm: &mut Vm| {
            inv_virt(
                vm,
                manager,
                "hideSoftInputFromWindow",
                "(Landroid/os/IBinder;I)Z",
                &[first, JValue::Int(0)],
            )
            .unwrap()
        };
        assert_eq!(hide(&mut vm), JValue::Int(1));
        inv_virt(&mut vm, dialog, "dismiss", "()V", &[]).unwrap();
        assert!(hide(&mut vm).is_zero());
        inv_virt(&mut vm, dialog, "show", "()V", &[]).unwrap();
        assert_ne!(first, token(&mut vm));
        assert!(hide(&mut vm).is_zero());
        assert_eq!(calls.borrow().len(), 3);
    }

    #[test]
    fn on_key_listener_gets_original_event_before_web_content() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        vm.register_native(ne!(
            "Ltest/Keys;",
            "onKey",
            "(Landroid/view/View;ILandroid/view/KeyEvent;)Z",
            true,
            |vm, args| {
                assert_eq!(args[2], JValue::Int(66));
                inv_virt(vm, args[3], "getAction", "()I", &[])
            }
        ))
        .unwrap();
        let listener = opaque_object(&mut vm, "Ltest/Keys;").unwrap();
        let view = opaque_object(&mut vm, "Landroid/widget/Button;").unwrap();
        let key = opaque_object(&mut vm, "Landroid/view/KeyEvent;").unwrap();
        inv_virt(
            &mut vm,
            key,
            "<init>",
            "(II)V",
            &[JValue::Int(1), JValue::Int(66)],
        )
        .unwrap();
        for (target, handled) in [(listener, 1), (JValue::Null, 0)] {
            inv_virt(
                &mut vm,
                view,
                "setOnKeyListener",
                "(Landroid/view/View$OnKeyListener;)V",
                &[target],
            )
            .unwrap();
            assert_eq!(
                inv_virt(
                    &mut vm,
                    view,
                    "dispatchKeyEvent",
                    "(Landroid/view/KeyEvent;)Z",
                    &[key]
                )
                .unwrap(),
                JValue::Int(handled)
            );
        }
    }
}
