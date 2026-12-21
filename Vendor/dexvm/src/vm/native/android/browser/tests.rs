use super::*;
use std::{cell::RefCell, rc::Rc};
fn vm() -> Vm {
    Vm::new(vec![], Box::new(std::io::sink())).unwrap()
}
fn view(vm: &mut Vm) -> JValue {
    opaque_object(vm, "Landroid/webkit/WebView;").unwrap()
}
#[test]
fn only_clients_with_request_callbacks_defer_fetches() {
    let mut vm = vm();
    let base = alloc(&mut vm, "Landroid/webkit/WebViewClient;", Native::Opaque).unwrap();
    assert!(!intercepts_requests(&mut vm, base));
    assert!(!intercepts_requests(&mut vm, JValue::Null));
    vm.register_native(ne!(
        "Ltest/UrlClient;",
        "shouldInterceptRequest",
        "(Landroid/webkit/WebView;Ljava/lang/String;)Landroid/webkit/WebResourceResponse;",
        true,
        |vm, args| {
            assert_eq!(jstr(vm, args[2])?, "https://example.org/media");
            Ok(args[0])
        }
    ))
    .unwrap();
    let client = alloc(&mut vm, "Ltest/UrlClient;", Native::Opaque).unwrap();
    vm.register_native(ne!(
        "Ltest/InheritedClient;",
        "onPageFinished",
        "(Landroid/webkit/WebView;Ljava/lang/String;)V",
        true,
        return_void
    ))
    .unwrap();
    let subclass = alloc(&mut vm, "Ltest/InheritedClient;", Native::Opaque).unwrap();
    let class = vm.object_class(client).unwrap();
    let sub = vm.object_class(subclass).unwrap();
    vm.classes[class as usize].superclass = vm.object_class(base);
    vm.classes[sub as usize].superclass = Some(class);
    assert!(intercepts_requests(&mut vm, subclass));
    let resource = alloc(
        &mut vm,
        "Landroid/webkit/WebResourceRequest;",
        Native::BrowserRequest {
            url: "https://example.org/media".into(),
            method: "GET".into(),
            headers: vec![],
            main_frame: false,
        },
    )
    .unwrap();
    let web = view(&mut vm);
    let args = [web, resource];
    assert_eq!(
        inv_virt(
            &mut vm,
            subclass,
            "shouldInterceptRequest",
            INTERCEPT_REQUEST,
            &args
        )
        .unwrap(),
        subclass
    );
    assert_eq!(
        inv_virt(
            &mut vm,
            base,
            "shouldInterceptRequest",
            INTERCEPT_REQUEST,
            &args
        )
        .unwrap(),
        JValue::Null
    );
}

#[test]
fn absent_browser_fails_instead_of_accepting_a_noop() {
    let mut vm = vm();
    let view = view(&mut vm);
    assert!(matches!(
        webview_init(&mut vm, &[view, JValue::Null]),
        Err(NatErr::Fatal(_))
    ));
}
#[test]
fn network_only_browser_keeps_restrictions_and_delegates_navigation() {
    let mut vm = vm();
    let calls = Rc::new(RefCell::new(Vec::new()));
    let recorded = calls.clone();
    vm.browser = Some(Rc::new(move |request| {
        let op = request["command"]["op"].as_str().unwrap();
        recorded.borrow_mut().push(op.to_owned());
        Ok(json!({"session":"isolated","networkOnly":true,"value":op=="canGoBack"}))
    }));
    let view = view(&mut vm);
    webview_init(&mut vm, &[view, JValue::Null]).unwrap();
    let settings = web_settings_instance(&mut vm, &[view]).unwrap();
    for suffix in ["AllowContentAccess", "AllowFileAccess"] {
        vm.invoke_virtual_args(
            settings,
            &format!("set{suffix}"),
            "(Z)V",
            vec![JValue::Int(1)],
        )
        .unwrap();
        assert_eq!(
            vm.invoke_virtual_args(settings, &format!("get{suffix}"), "()Z", vec![])
                .unwrap(),
            JValue::Int(0)
        );
    }
    vm.invoke_virtual_args(
        settings,
        "setMixedContentMode",
        "(I)V",
        vec![JValue::Int(0)],
    )
    .unwrap();
    assert_eq!(
        vm.invoke_virtual_args(settings, "getMixedContentMode", "()I", vec![])
            .unwrap(),
        JValue::Int(1)
    );
    assert_eq!(
        vm.invoke_virtual_args(view, "canGoBack", "()Z", vec![])
            .unwrap(),
        JValue::Int(1)
    );
    for method in ["goBack", "reload", "clearHistory"] {
        vm.invoke_virtual_args(view, method, "()V", vec![]).unwrap();
    }
    assert_eq!(
        *calls.borrow(),
        ["create", "canGoBack", "goBack", "reload", "clearHistory"]
    );
}

#[test]
fn view_settings_callbacks_and_destroy_have_owned_lifetimes() {
    let mut vm = vm();
    let calls = Rc::new(RefCell::new(vec![]));
    let recorded = calls.clone();
    vm.browser = Some(Rc::new(move |request| {
        recorded.borrow_mut().push(request["command"].clone());
        Ok(json!({"session":"fixture","userAgent":"actual-host-agent","events":[]}))
    }));
    let view = view(&mut vm);
    webview_init(&mut vm, &[view, JValue::Null]).unwrap();
    assert_eq!(
        vm.invoke_virtual(view, "getAlpha", "()F").unwrap(),
        JValue::Float(1.0)
    );
    vm.invoke_virtual_args(
        view,
        "setAlpha",
        "(F)V",
        vec![JValue::Int(0.25f32.to_bits() as i32)],
    )
    .unwrap();
    assert_eq!(
        vm.invoke_virtual(view, "getAlpha", "()F").unwrap(),
        JValue::Float(0.25)
    );
    vm.invoke_virtual_args(view, "setTranslationX", "(F)V", vec![JValue::Float(5.0)])
        .unwrap();
    assert_eq!(
        webview_get_translation::<0>(&mut vm, &[view]).unwrap(),
        JValue::Float(5.0)
    );
    assert_eq!(
        webview_get_translation::<1>(&mut vm, &[view]).unwrap(),
        JValue::Float(0.0)
    );
    vm.invoke_virtual_args(view, "setClickable", "(Z)V", vec![JValue::Int(0)])
        .unwrap();
    assert_eq!(
        webview_get_flag::<0>(&mut vm, &[view]).unwrap(),
        JValue::Int(0)
    );
    let settings = web_settings_instance(&mut vm, &[view]).unwrap();
    for method in ["setAllowFileAccess", "setAllowContentAccess"] {
        vm.invoke_virtual_args(settings, method, "(Z)V", vec![JValue::Int(0)])
            .unwrap();
        assert!(vm
            .invoke_virtual_args(settings, method, "(Z)V", vec![JValue::Int(1)])
            .is_err());
    }
    let ua = default_user_agent(&mut vm, &[settings]).unwrap();
    assert_eq!(jstr(&mut vm, ua).unwrap(), "actual-host-agent");
    let custom = new_str(&mut vm, "custom-agent");
    web_settings_user_agent(&mut vm, &[settings, custom]).unwrap();
    let ua = default_user_agent(&mut vm, &[settings]).unwrap();
    assert_eq!(jstr(&mut vm, ua).unwrap(), "custom-agent");
    vm.gc(&[]);
    assert!(vm.arena.is_allocated(view.as_obj()));
    assert!(vm.arena.is_allocated(settings.as_obj()));
    webview_destroy(&mut vm, &[view]).unwrap();
    webview_destroy(&mut vm, &[view]).unwrap();
    assert_eq!(
        calls
            .borrow()
            .iter()
            .filter(|c| c["op"] == "destroy")
            .count(),
        1
    );
    assert!(vm.browser_views.is_empty());
    vm.gc(&[]);
    assert!(!vm.arena.is_allocated(settings.as_obj()));
}
#[test]
fn clearing_a_handler_preserves_other_handlers_and_respects_tokens() {
    let mut vm = vm();
    let handler = alloc(&mut vm, "Landroid/os/Handler;", Native::Opaque).unwrap();
    let other = alloc(&mut vm, "Landroid/os/Handler;", Native::Opaque).unwrap();
    for receiver in [handler, other, handler] {
        runnable_post(&mut vm, &[receiver, other, JValue::Long(1000)]).unwrap();
    }
    let clear = |vm: &mut Vm, token| {
        vm.invoke_virtual_args(
            handler,
            "removeCallbacksAndMessages",
            "(Ljava/lang/Object;)V",
            vec![token],
        )
        .unwrap();
    };
    clear(&mut vm, other);
    assert_eq!(vm.deferred.len(), 3);
    clear(&mut vm, JValue::Null);
    assert_eq!(vm.deferred.len(), 1);
    assert_eq!(vm.deferred[0].receiver, other);
}
#[test]
fn delayed_calls_are_queued_rooted_and_removed_per_handler() {
    let mut vm = vm();
    let handler = alloc(&mut vm, "Landroid/os/Handler;", Native::Opaque).unwrap();
    let other = alloc(&mut vm, "Landroid/view/View;", Native::Opaque).unwrap();
    let runnable = alloc(&mut vm, "Ljava/lang/Runnable;", Native::Opaque).unwrap();
    runnable_post(&mut vm, &[handler, runnable, JValue::Long(1000)]).unwrap();
    runnable_post(&mut vm, &[other, runnable, JValue::Long(1000)]).unwrap();
    assert!(vm.deferred[0].due > Instant::now());
    vm.gc(&[]);
    assert!(vm.arena.is_allocated(runnable.as_obj()));
    runnable_remove(&mut vm, &[handler, runnable]).unwrap();
    assert_eq!(vm.deferred.len(), 1);
    assert_eq!(
        vm.invoke_virtual_args(other, "removeCallbacks", "(Ljava/lang/Runnable;)Z", vec![runnable])
            .unwrap(),
        JValue::Int(1)
    );
    assert!(vm.deferred.is_empty());
    vm.gc(&[]);
    assert!(!vm.arena.is_allocated(runnable.as_obj()));
}
#[test]
fn browser_callback_cannot_ignore_deadline_or_response_limits() {
    let mut vm = vm();
    vm.execution.deadline = Some(Instant::now());
    vm.browser = Some(Rc::new(|_| panic!("expired request reached renderer")));
    assert!(request(&mut vm, json!({"op":"create"})).is_err());
    vm.execution.deadline = None;
    vm.browser = Some(Rc::new(|_| Ok(json!({"value":"x".repeat(1024*1024)}))));
    assert!(request(&mut vm, json!({"op":"create"})).is_err());
}
