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
fn web_storage_is_vm_local_and_requires_distinct_confirmed_commands() {
    let mut vm = vm();
    let instance = |vm: &mut Vm| {
        vm.invoke_static(
            "Landroid/webkit/WebStorage;",
            "getInstance",
            "()Landroid/webkit/WebStorage;",
            vec![],
        )
        .unwrap()
    };
    let storage = instance(&mut vm);
    assert!(!storage.is_null_ref());
    vm.gc(&[]);
    assert_eq!(storage, instance(&mut vm));
    let calls = Rc::new(RefCell::new(Vec::new()));
    let recorded = calls.clone();
    vm.browser = Some(Rc::new(move |request| {
        recorded.borrow_mut().push(request["command"].clone());
        Ok(json!({"accepted":true}))
    }));
    assert!(web_storage_delete_origin(&mut vm, &[storage, JValue::Null]).is_err());
    let origin = new_str(&mut vm, "https://sub.example.org:8443");
    vm.invoke_virtual_args(
        storage,
        "deleteOrigin",
        "(Ljava/lang/String;)V",
        vec![origin],
    )
    .unwrap();
    vm.invoke_virtual(storage, "deleteAllData", "()V").unwrap();
    assert_eq!(
        *calls.borrow(),
        [
            json!({"op":"deleteWebSQLOrigin","url":"https://sub.example.org:8443"}),
            json!({"op":"clearWebStorage"}),
        ]
    );
    vm.browser = Some(Rc::new(|_| Ok(json!({}))));
    assert!(matches!(
        vm.invoke_virtual(storage, "deleteAllData", "()V"),
        Err(JvmError::Uncaught(_))
    ));
    vm.browser = None;
    assert!(matches!(
        web_storage_clear(&mut vm, &[storage]),
        Err(NatErr::Fatal(_))
    ));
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
fn webview_queries_live_viewport_and_delegates_signed_scroll_deltas() {
    let mut vm = vm();
    let mut_y = Rc::new(std::cell::Cell::new(0));
    let offset = mut_y.clone();
    vm.browser = Some(Rc::new(move |request| {
        let cmd = &request["command"];
        if cmd["op"] == "create" {
            return Ok(json!({"session":"viewport"}));
        }
        assert_eq!(cmd["session"], "viewport");
        assert_eq!(cmd["op"], "viewport");
        if let Some(delta) = cmd["dy"].as_i64() {
            assert_eq!(cmd["dx"], -2);
            offset.set(delta);
        }
        Ok(json!({"y":offset.get(),"maxY":200,"scale":1.5}))
    }));
    let view = view(&mut vm);
    webview_init(&mut vm, &[view, JValue::Null]).unwrap();
    let can = |vm: &mut Vm, direction| {
        vm.invoke_virtual_args(
            view,
            "canScrollVertically",
            "(I)Z",
            vec![JValue::Int(direction)],
        )
        .unwrap()
    };
    assert_eq!(can(&mut vm, -1), JValue::Int(0));
    assert_eq!(can(&mut vm, 1), JValue::Int(1));
    vm.invoke_virtual_args(
        view,
        "scrollBy",
        "(II)V",
        vec![JValue::Int(-2), JValue::Int(200)],
    )
    .unwrap();
    assert_eq!(can(&mut vm, 1), JValue::Int(0));
    assert_eq!(can(&mut vm, -1), JValue::Int(1));
    assert_eq!(
        vm.invoke_virtual_args(view, "getScrollY", "()I", vec![])
            .unwrap(),
        JValue::Int(200)
    );
    assert_eq!(
        vm.invoke_virtual_args(view, "getScale", "()F", vec![])
            .unwrap(),
        JValue::Float(1.5)
    );
    mut_y.set(201);
    assert!(vm
        .invoke_virtual_args(view, "getScrollY", "()I", vec![])
        .is_err());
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
        vm.invoke_virtual_args(
            other,
            "removeCallbacks",
            "(Ljava/lang/Runnable;)Z",
            vec![runnable]
        )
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

#[test]
fn navigation_progress_is_fresh_and_only_reports_completion_at_one() {
    let mut vm = vm();
    let replies = RefCell::new(
        [
            json!(0),
            json!(0.375),
            json!(0.999),
            json!(1),
            json!(0.1),
            json!(-1),
            json!(1.01),
            json!("1"),
            json!(null),
        ]
        .into_iter(),
    );
    vm.browser = Some(Rc::new(move |request| {
        let command = &request["command"];
        match command["op"].as_str() {
            Some("create") => Ok(json!({"session":"isolated","networkOnly":true})),
            Some("progress") => {
                assert_eq!(command["session"], "isolated");
                Ok(json!({"value":replies.borrow_mut().next().unwrap()}))
            }
            _ => panic!("unexpected browser operation"),
        }
    }));
    let view = view(&mut vm);
    webview_init(&mut vm, &[view, JValue::Null]).unwrap();
    let progress = |vm: &mut Vm| vm.invoke_virtual_args(view, "getProgress", "()I", vec![]);
    for value in [0, 37, 99, 100, 10] {
        assert_eq!(progress(&mut vm).unwrap(), JValue::Int(value));
    }
    for _ in 0..4 {
        assert!(matches!(progress(&mut vm), Err(JvmError::Uncaught(_))));
    }
}

#[test]
fn download_metadata_reaches_only_the_current_listener() {
    let mut vm = vm();
    vm.browser = Some(Rc::new(|r| {
        if r["command"]["op"] == "create" {
            return Ok(json!({"session":"page","userAgent":"Test UA"}));
        }
        Ok(
            json!({"events":[{"kind":"download","url":"https://example.org/file","mime":"application/octet-stream","disposition":"attachment","length":8589934592i64}]}),
        )
    }));
    vm.register_native(ne!(
        "Ltest/Downloads;",
        "onDownloadStart",
        "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;J)V",
        true,
        |vm, a| {
            assert_eq!(jstr(vm, a[1])?, "https://example.org/file");
            assert_eq!(jstr(vm, a[2])?, "Test UA");
            assert_eq!(jstr(vm, a[3])?, "attachment");
            assert_eq!(jstr(vm, a[4])?, "application/octet-stream");
            assert_eq!(a[5].as_long(), 8589934592);
            require_payload!(mut vm, a[0] => Native::List(calls));
            calls.push(a[5]);
            Ok(JValue::Null)
        }
    ))
    .unwrap();
    let page = view(&mut vm);
    webview_init(&mut vm, &[page, JValue::Null]).unwrap();
    let listener = alloc(&mut vm, "Ltest/Downloads;", Native::List(Vec::new())).unwrap();
    for target in [listener, JValue::Null] {
        inv_virt(
            &mut vm,
            page,
            "setDownloadListener",
            "(Landroid/webkit/DownloadListener;)V",
            &[target],
        )
        .unwrap();
        poll(&mut vm).unwrap();
    }
    assert!(matches!(payload(&vm,listener),Some(Native::List(values)) if values.len()==1));
}

#[test]
fn endpoint_geolocation_disable_is_scoped_and_never_grants_location() {
    let mut vm = vm();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = seen.clone();
    vm.browser = Some(Rc::new(move |req| {
        let cmd = &req["command"];
        log.borrow_mut().push(cmd.clone());
        Ok(json!({"session":"isolated","networkOnly":true}))
    }));
    let page = view(&mut vm);
    webview_init(&mut vm, &[page, JValue::Null]).unwrap();
    let settings = web_settings_instance(&mut vm, &[page]).unwrap();
    inv_virt(
        &mut vm,
        settings,
        "setGeolocationEnabled",
        "(Z)V",
        &[JValue::Int(0)],
    )
    .unwrap();
    assert!(matches!(
        inv_virt(
            &mut vm,
            settings,
            "setGeolocationEnabled",
            "(Z)V",
            &[JValue::Int(1)]
        ),
        Err(NatErr::Throw(_))
    ));
    assert_eq!(
        seen.borrow().last().unwrap(),
        &json!({"op":"settings","name":"geolocation","session":"isolated","enabled":false})
    );
}

#[test]
fn endpoint_inspection_requires_host_acknowledgement() {
    let mut vm = vm();
    vm.browser = Some(Rc::new(move |req| {
        let cmd = &req["command"];
        assert_eq!(cmd["op"], "webContentsDebugging");
        Ok(json!({"accepted":cmd["enabled"]==false}))
    }));
    let class = "Landroid/webkit/WebView;";
    let name = "setWebContentsDebuggingEnabled";
    vm.invoke_static(class, name, "(Z)V", vec![JValue::Int(0)])
        .unwrap();
    assert!(vm
        .invoke_static(class, name, "(Z)V", vec![JValue::Int(1)])
        .is_err());
}

#[test]
fn chrome_receives_navigation_without_a_page_client_and_can_be_removed() {
    let mut vm = vm();
    vm.browser = Some(Rc::new(|r| match r["command"]["op"].as_str() {
        Some("create") => Ok(json!({"session":"s"})),
        Some("poll") => Ok(json!({"events":[{"kind":"started"},{"kind":"finished"}]})),
        Some("evaluate") => Ok(json!({"value":"\"Page\""})),
        _ => panic!("unexpected command"),
    }));
    let web = view(&mut vm);
    webview_init(&mut vm, &[web, JValue::Null]).unwrap();
    vm.register_native(ne!(
        "Ltest/Chrome;",
        "onProgressChanged",
        "(Landroid/webkit/WebView;I)V",
        true,
        |vm, a| {
            require_payload!(mut vm,a[0]=>Native::List(items));
            items.push(a[2]);
            Ok(JValue::Null)
        }
    ))
    .unwrap();
    vm.register_native(ne!(
        "Ltest/Chrome;",
        "onReceivedTitle",
        "(Landroid/webkit/WebView;Ljava/lang/String;)V",
        true,
        |vm, a| {
            assert_eq!(jstr(vm, a[2])?, "Page");
            require_payload!(mut vm,a[0]=>Native::List(items));
            items.push(JValue::Int(50));
            Ok(JValue::Null)
        }
    ))
    .unwrap();
    let client = alloc(&mut vm, "Ltest/Chrome;", Native::List(vec![])).unwrap();
    let set = |vm: &mut Vm, value| {
        vm.invoke_virtual_args(
            web,
            "setWebChromeClient",
            "(Landroid/webkit/WebChromeClient;)V",
            vec![value],
        )
        .unwrap()
    };
    set(&mut vm, client);
    vm.gc(&[web.as_obj()]);
    events::poll(&mut vm).unwrap();
    set(&mut vm, JValue::Null);
    events::poll(&mut vm).unwrap();
    assert!(
        matches!(payload(&vm,client),Some(Native::List(v)) if *v==[JValue::Int(0),JValue::Int(50),JValue::Int(100)])
    );
}

#[test]
fn find_is_deferred_replaced_and_cleared() {
    let mut vm = vm();
    let query = "a'\\b.*";
    vm.browser = Some(Rc::new(move |r| {
        let c = &r["command"];
        match c["op"].as_str() {
            Some("create") => Ok(json!({"session":"search"})),
            Some("evaluate") => {
                let js = c["script"].as_str().unwrap();
                if js.ends_with("(\"\")") {
                    return Ok(json!({"value":"0"}));
                }
                assert!(js.ends_with(&format!("({})", json!(query))));
                Ok(json!({"value":"2"}))
            }
            Some("poll") => Ok(json!({"events":[]})),
            _ => panic!("unexpected command"),
        }
    }));
    let web = view(&mut vm);
    webview_init(&mut vm, &[web, JValue::Null]).unwrap();
    vm.register_native(ne!(
        "Ltest/Find;",
        "onFindResultReceived",
        "(IIZ)V",
        true,
        |vm, a| {
            require_payload!(mut vm,a[0]=>Native::List(items));
            items.extend_from_slice(&a[1..]);
            Ok(JValue::Null)
        }
    ))
    .unwrap();
    let cb = alloc(&mut vm, "Ltest/Find;", Native::List(vec![])).unwrap();
    vm.invoke_virtual_args(
        web,
        "setFindListener",
        "(Landroid/webkit/WebView$FindListener;)V",
        vec![cb],
    )
    .unwrap();
    for s in ["old", query] {
        let term = vm.alloc_string(s);
        vm.invoke_virtual_args(web, "findAllAsync", "(Ljava/lang/String;)V", vec![term])
            .unwrap();
    }
    vm.gc(&[web.as_obj()]);
    assert!(matches!(payload(&vm,cb),Some(Native::List(v)) if v.is_empty()));
    events::poll(&mut vm).unwrap();
    let term = vm.alloc_string("ignored");
    vm.invoke_virtual_args(web, "findAllAsync", "(Ljava/lang/String;)V", vec![term])
        .unwrap();
    vm.invoke_virtual_args(web, "clearMatches", "()V", vec![])
        .unwrap();
    events::poll(&mut vm).unwrap();
    assert!(
        matches!(payload(&vm,cb),Some(Native::List(v)) if *v==[JValue::Int(0),JValue::Int(2),JValue::Int(1)])
    );
}

#[test]
fn webview_window_visibility_targets_only_its_renderer() {
    let mut vm = vm();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let changes = seen.clone();
    vm.browser = Some(Rc::new(move |request| {
        let cmd = &request["command"];
        if cmd["op"] == "create" {
            return Ok(json!({"session":"window"}));
        }
        assert_eq!(cmd["session"], "window");
        assert_eq!(cmd["op"], "windowVisibility");
        changes.borrow_mut().push(cmd["visible"].as_bool().unwrap());
        Ok(json!({}))
    }));
    let view = view(&mut vm);
    webview_init(&mut vm, &[view, JValue::Null]).unwrap();
    let mut change = |v| {
        vm.invoke_virtual_args(
            view,
            "onWindowVisibilityChanged",
            "(I)V",
            vec![JValue::Int(v)],
        )
    };
    for v in [4, 0, 8] {
        change(v).unwrap();
    }
    assert!(change(2).is_err());
    assert_eq!(*seen.borrow(), [false, true, false]);
}

#[test]
fn js_alert_routes_once_to_current_client() {
    let mut vm = vm();
    let calls = Rc::new(RefCell::new(0));
    let finished = calls.clone();
    vm.browser = Some(Rc::new(move |r| match r["command"]["op"].as_str() {
        Some("create") => Ok(json!({"session":"a"})),
        Some("poll") => Ok(json!({"events":[{"kind":"jsAlert","id":"one","message":"hello"}]})),
        Some("finishAlert") => {
            assert_eq!(r["command"]["session"], "a");
            assert_eq!(r["command"]["id"], "one");
            *finished.borrow_mut() += 1;
            Ok(json!({}))
        }
        _ => panic!(),
    }));
    let web = view(&mut vm);
    webview_init(&mut vm, &[web, JValue::Null]).unwrap();
    vm.register_native(ne!(
        "Ltest/Alerts;",
        "onJsAlert",
        "(Landroid/webkit/WebView;Ljava/lang/String;Ljava/lang/String;Landroid/webkit/JsResult;)Z",
        true,
        |vm, a| {
            assert_eq!(jstr(vm, a[3])?, "hello");
            inv_virt(vm, a[4], "confirm", "()V", &[])?;
            inv_virt(vm, a[4], "cancel", "()V", &[])?;
            Ok(JValue::Int(1))
        }
    ))
    .unwrap();
    let client = alloc(&mut vm, "Ltest/Alerts;", Native::Opaque).unwrap();
    set_chrome(&mut vm, &[web, client]).unwrap();
    events::poll(&mut vm).unwrap();
    assert_eq!(*calls.borrow(), 1);
}
