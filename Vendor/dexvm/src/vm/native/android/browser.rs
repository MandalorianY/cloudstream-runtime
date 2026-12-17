//! Android browser API mapping. Browser execution and cookies are supplied by the host.
use super::*;
use crate::vm::browser::{request, DeferredCall};
use crate::vm::object::BrowserViewState;
use serde_json::json;
use std::time::{Duration, Instant};
fn session(vm: &mut Vm, value: JValue) -> Result<String, NatErr> {
    match payload(vm, value) {
        Some(Native::BrowserView(view)) => Ok(view.session.clone()),
        Some(Native::BrowserSettings { session, .. }) => Ok(session.clone()),
        _ => Err(iae(vm, "browser view is closed")),
    }
}
pub(super) fn runnable_post(vm: &mut Vm, args: &[JValue]) -> R {
    if args[1].is_null_ref() {
        return Err(npe(vm));
    }
    if vm.deferred.len() >= 256 {
        return Err(iae(vm, "deferred callback limit"));
    }
    let delay = args.get(2).map_or(0, |v| v.as_long()).max(0) as u64;
    let due = Instant::now()
        .checked_add(Duration::from_millis(delay))
        .ok_or_else(|| iae(vm, "callback delay overflow"))?;
    vm.deferred.push(DeferredCall {
        receiver: args[0],
        runnable: args[1],
        due,
    });
    Ok(JValue::Int(1))
}
pub(super) fn runnable_remove(vm: &mut Vm, args: &[JValue]) -> R {
    vm.deferred
        .retain(|call| call.receiver != args[0] || call.runnable != args[1]);
    Ok(JValue::Null)
}
pub(super) fn remove_callbacks_and_messages(vm: &mut Vm, args: &[JValue]) -> R {
    // Handler.post and the two-argument postDelayed enqueue untagged callbacks.
    // A non-null token cannot match one of these callbacks.
    if args[1].is_null_ref() {
        vm.deferred.retain(|call| call.receiver != args[0]);
    }
    Ok(JValue::Null)
}
pub(super) fn webview_init(vm: &mut Vm, args: &[JValue]) -> R {
    if vm.browser_views.len() >= 2 {
        return Err(iae(vm, "browser view limit"));
    }
    let reply = request(vm, json!({"op":"create","initiallyVisible":false}))?;
    let id = reply["session"]
        .as_str()
        .filter(|s| !s.is_empty() && s.len() <= 128)
        .ok_or_else(|| iae(vm, "invalid browser session"))?
        .to_owned();
    let settings = alloc(
        vm,
        "Landroid/webkit/WebSettings;",
        Native::BrowserSettings {
            network_only: reply["networkOnly"] == true,
            zoom: [true, false, true],
            text_zoom: 100,
            session: id.clone(),
            user_agent: reply["userAgent"].as_str().unwrap_or("").into(),
        },
    )?;
    let JValue::Obj(view) = args[0] else {
        return Err(npe(vm));
    };
    vm.arena.objects[view as usize].native =
        Some(Native::BrowserView(Box::new(BrowserViewState {
            settings_metadata: JValue::Null,
            properties: Default::default(),
            session: id,
            translation: [0.0; 2],
            interaction: [true; 5],
            dialog: JValue::Null,
            context: args[1],
            parent: JValue::Null,
            settings,
            client: JValue::Null,
            intercepts_requests: false,
            interfaces: vec![],
        })));
    vm.browser_views.push(view);
    Ok(JValue::Null)
}
pub(super) fn webview_set_translation<const AXIS: usize>(vm: &mut Vm, args: &[JValue]) -> R {
    let value = match args[1] {
        JValue::Float(f) => f,
        JValue::Int(i) => f32::from_bits(i as u32),
        _ => return Err(iae(vm, "invalid translation")),
    };
    if let Some(Native::BrowserView(view)) = payload_mut(vm, args[0]) {
        view.translation[AXIS] = value;
        return Ok(JValue::Null);
    }
    Err(iae(vm, "browser view is closed"))
}
pub(super) fn webview_get_translation<const AXIS: usize>(vm: &mut Vm, args: &[JValue]) -> R {
    if let Some(Native::BrowserView(view)) = payload(vm, args[0]) {
        return Ok(JValue::Float(view.translation[AXIS]));
    }
    Err(iae(vm, "browser view is closed"))
}
// Interaction flags describe guest state, not permission to display a browser.
pub(super) fn webview_set_flag<const INDEX: usize>(vm: &mut Vm, args: &[JValue]) -> R {
    if let Some(Native::BrowserView(view)) = payload_mut(vm, args[0]) {
        view.interaction[INDEX] = args[1].as_int() != 0;
        return Ok(JValue::Null);
    }
    Err(iae(vm, "browser view is closed"))
}
pub(super) fn webview_get_flag<const INDEX: usize>(vm: &mut Vm, args: &[JValue]) -> R {
    if let Some(Native::BrowserView(view)) = payload(vm, args[0]) {
        return Ok(JValue::Int(view.interaction[INDEX] as i32));
    }
    Err(iae(vm, "browser view is closed"))
}
pub(super) fn webview_destroy(vm: &mut Vm, args: &[JValue]) -> R {
    // Destroy is idempotent; release guest callback graphs even if the host has already stopped.
    if let Some(Native::BrowserView(view)) = payload(vm, args[0]) {
        let id = view.session.clone();
        let result = request(vm, json!({"op":"destroy","session":id}));
        let view = args[0].as_obj();
        vm.arena.objects[view as usize].native = Some(Native::Opaque);
        vm.browser_views.retain(|v| *v != view);
        result?;
    }
    Ok(JValue::Null)
}
pub(super) fn webview_stop(vm: &mut Vm, args: &[JValue]) -> R {
    let id = session(vm, args[0])?;
    request(vm, json!({"op":"stop","session":id}))?;
    Ok(JValue::Null)
}
pub(super) fn web_settings_instance(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::BrowserView(view));
    Ok(view.settings)
}
pub(super) fn web_settings_user_agent(vm: &mut Vm, args: &[JValue]) -> R {
    let id = session(vm, args[0])?;
    let ua = jstr(vm, args[1])?;
    if ua.len() > 2048 {
        return Err(iae(vm, "user agent limit"));
    }
    request(vm, json!({"op":"userAgent","session":id,"value":ua}))?;
    if let Some(Native::BrowserSettings { user_agent, .. }) = payload_mut(vm, args[0]) {
        *user_agent = ua;
    }
    Ok(JValue::Null)
}
pub(super) fn default_user_agent(vm: &mut Vm, args: &[JValue]) -> R {
    if let Some(Native::BrowserSettings { user_agent, .. }) = payload(vm, args[0]) {
        let ua = user_agent.clone();
        return Ok(new_str(vm, &ua));
    }
    let reply = request(vm, json!({"op":"defaultUserAgent"}))?;
    Ok(new_str(vm, reply["value"].as_str().unwrap_or("")))
}
const INTERCEPT_REQUEST: &str = "(Landroid/webkit/WebView;Landroid/webkit/WebResourceRequest;)Landroid/webkit/WebResourceResponse;";
const INTERCEPT_URL: &str =
    "(Landroid/webkit/WebView;Ljava/lang/String;)Landroid/webkit/WebResourceResponse;";

// A navigation-only WebViewClient never needs a round trip through the VM for
// fetch(). In particular, waiting for that round trip can stall a page whose
// guest is waiting for onPageFinished. Inherited overrides still count.
fn intercepts_requests(vm: &mut Vm, client: JValue) -> bool {
    let JValue::Obj(id) = client else {
        return false;
    };
    let name = vm.intern("shouldInterceptRequest");
    let keys = [
        (name, vm.intern(INTERCEPT_REQUEST)),
        (name, vm.intern(INTERCEPT_URL)),
    ];
    let mut class = Some(vm.arena.objects[id as usize].class);
    for _ in 0..vm.classes.len() {
        let Some(index) = class else { break };
        let entry = &vm.classes[index as usize];
        if vm.str_of(entry.descriptor) == "Landroid/webkit/WebViewClient;" {
            break;
        }
        if keys.iter().any(|key| entry.dispatch.contains_key(key)) {
            return true;
        }
        class = entry.superclass;
    }
    false
}

// The default request overload delegates to the legacy URL overload.
pub(super) fn intercept_request(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[2] => Native::BrowserRequest { url, .. });
    let url = url.clone();
    let text = new_str(vm, &url);
    inv_virt(
        vm,
        args[0],
        "shouldInterceptRequest",
        INTERCEPT_URL,
        &[args[1], text],
    )
}

pub(super) fn webview_set_client(vm: &mut Vm, args: &[JValue]) -> R {
    let enabled = intercepts_requests(vm, args[1]);
    let id = session(vm, args[0])?;
    request(
        vm,
        json!({"op":"interception","session":id,"enabled":enabled}),
    )?;
    match payload_mut(vm, args[0]) {
        Some(Native::BrowserView(view)) => {
            view.client = args[1];
            view.intercepts_requests = enabled;
            Ok(JValue::Null)
        }
        _ => Err(npe(vm)),
    }
}
// The browser capability only serves public network URLs and exposes no local content provider.
pub(super) fn web_settings_mixed_content(vm: &mut Vm, args: &[JValue]) -> R {
    session(vm, args[0])?;
    if !matches!(args[1].as_int(), 0..=2) {
        return Err(iae(vm, "invalid mixed content mode"));
    }
    // Never pass a request to relax the host's HTTPS policy to the renderer.
    Ok(JValue::Null)
}

pub(super) fn webview_navigation<const ACTION: u8>(vm: &mut Vm, args: &[JValue]) -> R {
    let id = session(vm, args[0])?;
    let op = ["canGoBack", "goBack", "reload", "clearHistory"][ACTION as usize];
    let reply = request(vm, json!({"op":op,"session":id}))?;
    if ACTION == 0 {
        return Ok(JValue::Int(i32::from(reply["value"] == true)));
    }
    Ok(JValue::Null)
}

pub(super) fn web_settings_local_access(vm: &mut Vm, args: &[JValue]) -> R {
    session(vm, args[0])?;
    // A network-only host enforces its own scheme restrictions. Android
    // preferences cannot enable file/content URLs or change that policy.
    if args[1].as_int() != 0
        && !matches!(
            payload(vm, args[0]),
            Some(Native::BrowserSettings {
                network_only: true,
                ..
            })
        )
    {
        return Err(iae(vm, "local browser access is unavailable"));
    }
    Ok(JValue::Null)
}
pub(super) fn web_settings_javascript(vm: &mut Vm, args: &[JValue]) -> R {
    let id = session(vm, args[0])?;
    request(
        vm,
        json!({"op":"javascript","session":id,"enabled":args[1].as_int()!=0}),
    )?;
    Ok(JValue::Null)
}
pub(crate) fn add_document_script(vm: &mut Vm, args: &[JValue]) -> R {
    let id = session(vm, args[0])?;
    let script = jstr(vm, args[1])?;
    let rules = coll_elems(vm, args[2])?
        .into_iter()
        .map(|v| jstr(vm, v))
        .collect::<Result<Vec<_>, _>>()?;
    let result = request(
        vm,
        json!({"op":"script","session":id,"script":script,"origins":rules}),
    )?;
    let token = result["id"]
        .as_str()
        .ok_or_else(|| iae(vm, "invalid document script"))?
        .to_owned();
    alloc(
        vm,
        "Landroidx/webkit/ScriptHandler;",
        Native::BrowserScript {
            view: args[0],
            id: token,
        },
    )
}
pub(crate) fn remove_document_script(vm: &mut Vm, args: &[JValue]) -> R {
    let (view, token) = match payload(vm, args[0]) {
        Some(Native::BrowserScript { view, id }) => (*view, id.clone()),
        _ => return Err(npe(vm)),
    };
    let id = session(vm, view)?;
    request(vm, json!({"op":"removeScript","session":id,"id":token}))?;
    Ok(JValue::Null)
}
pub(super) fn webview_load_url(vm: &mut Vm, args: &[JValue]) -> R {
    let id = session(vm, args[0])?;
    let url = jstr(vm, args[1])?;
    if let Some(script) = url.strip_prefix("javascript:") {
        request(vm, json!({"op":"evaluate","session":id,"script":script}))?;
        return Ok(JValue::Null);
    }
    let mut headers = vec![];
    if let Some(value) = args.get(2) {
        if let Some(Native::Map(entries)) = payload(vm, *value) {
            let entries = entries.clone();
            for (key, value) in entries {
                headers.push((jstr(vm, key)?, jstr(vm, value)?));
            }
        }
    }
    request(
        vm,
        json!({"op":"load","session":id,"url":url,"headers":headers,"method":"GET"}),
    )?;
    Ok(JValue::Null)
}
pub(super) fn webview_post_url(vm: &mut Vm, args: &[JValue]) -> R {
    let id = session(vm, args[0])?;
    let url = jstr(vm, args[1])?;
    let bytes = match payload(vm, args[2]) {
        Some(Native::Array(ArrayData::Byte(bytes))) => {
            bytes.iter().map(|b| *b as u8).collect::<Vec<_>>()
        }
        _ => return Err(iae(vm, "invalid POST body")),
    };
    request(
        vm,
        json!({"op":"load","session":id,"url":url,"headers":[],"method":"POST","body":STANDARD.encode(bytes)}),
    )?;
    Ok(JValue::Null)
}
pub(super) fn webview_load_data(vm: &mut Vm, args: &[JValue]) -> R {
    let id = session(vm, args[0])?;
    let base = jstr(vm, args[1])?;
    let html = jstr(vm, args[2])?;
    request(vm, json!({"op":"html","session":id,"url":base,"html":html}))?;
    Ok(JValue::Null)
}
pub(super) fn webview_evaluate_js(vm: &mut Vm, args: &[JValue]) -> R {
    let id = session(vm, args[0])?;
    let script = jstr(vm, args[1])?;
    let response = request(vm, json!({"op":"evaluate","session":id,"script":script}))?;
    if !args[2].is_null_ref() {
        let value = new_str(vm, response["value"].as_str().unwrap_or("null"));
        inv_virt(
            vm,
            args[2],
            "onReceiveValue",
            "(Ljava/lang/Object;)V",
            &[value],
        )?;
    }
    Ok(JValue::Null)
}
pub(super) fn webview_add_js_interface(vm: &mut Vm, args: &[JValue]) -> R {
    // Only annotated void methods can be exposed: WebKit message delivery is asynchronous.
    let id = session(vm, args[0])?;
    let name = jstr(vm, args[2])?;
    let methods = exposed_methods(vm, args[1])?;
    if methods.is_empty() {
        return Err(iae(
            vm,
            "no supported annotated JavaScript interface methods",
        ));
    }
    request(
        vm,
        json!({"op":"interface","session":id,"name":name,"methods":methods.iter().map(|m|m.0.clone()).collect::<Vec<_>>()}),
    )?;
    match payload_mut(vm, args[0]) {
        Some(Native::BrowserView(view)) => {
            view.interfaces.retain(|(n, _)| n != &name);
            view.interfaces.push((name, args[1]));
        }
        _ => return Err(npe(vm)),
    }
    Ok(JValue::Null)
}
pub(super) fn webview_remove_interface(vm: &mut Vm, args: &[JValue]) -> R {
    let id = session(vm, args[0])?;
    let name = jstr(vm, args[1])?;
    request(vm, json!({"op":"removeInterface","session":id,"name":name}))?;
    if let Some(Native::BrowserView(view)) = payload_mut(vm, args[0]) {
        view.interfaces.retain(|(n, _)| n != &name);
    }
    Ok(JValue::Null)
}
fn exposed_methods(
    vm: &mut Vm,
    receiver: JValue,
) -> Result<Vec<(String, String, Vec<String>)>, NatErr> {
    let JValue::Obj(object) = receiver else {
        return Err(npe(vm));
    };
    let class = &vm.classes[vm.arena.objects[object as usize].class as usize];
    let desc = vm.str_of(class.descriptor);
    let mut result = vec![];
    for method in &class.methods {
        if method.static_method || method.access_flags & 1 == 0 || vm.str_of(method.ret) != "V" {
            continue;
        }
        let name = vm.str_of(method.name);
        let dex = &vm.dexes[method.dex_idx as usize];
        let annotated = dex
            .has_method_annotation(
                desc,
                name,
                vm.str_of(method.sig),
                "Landroid/webkit/JavascriptInterface;",
            )
            .map_err(|e| NatErr::Fatal(JvmError::Resolution(e.to_string())))?;
        if annotated {
            let args = method
                .args
                .iter()
                .map(|a| vm.str_of(*a).to_owned())
                .collect::<Vec<_>>();
            if args
                .iter()
                .all(|a| ["Ljava/lang/String;", "Z", "I", "J", "D", "F"].contains(&a.as_str()))
            {
                result.push((name.to_owned(), vm.str_of(method.sig).to_owned(), args));
            }
        }
    }
    if result.len() > 32 {
        return Err(iae(vm, "JavaScript interface limit"));
    }
    let mut names = std::collections::HashSet::new();
    if result.iter().any(|method| !names.insert(method.0.clone())) {
        return Err(iae(
            vm,
            "overloaded JavaScript interface methods unsupported",
        ));
    }
    Ok(result)
}
pub(crate) fn poll(vm: &mut Vm) -> Result<(), NatErr> {
    // A long wait must not hold up a timer, another page, or a runnable callback.
    let wait = if vm.browser_views.len() == 1 && vm.deferred.is_empty() && vm.alarms.is_empty() {
        250
    } else {
        0
    };
    for view in vm.browser_views.clone() {
        let receiver = JValue::Obj(view);
        let browser_id = session(vm, receiver)?;
        let response = request(
            vm,
            json!({"op":"poll","session":browser_id,"waitMillis":wait}),
        )?;
        let Some(events) = response["events"].as_array() else {
            continue;
        };
        if events.len() > 128 {
            return Err(iae(vm, "browser event limit"));
        }
        for event in events {
            let (client, intercepts, interfaces) = match payload(vm, receiver) {
                Some(Native::BrowserView(view)) => (
                    view.client,
                    view.intercepts_requests,
                    view.interfaces.clone(),
                ),
                _ => break,
            };
            let url = event["url"].as_str().unwrap_or("");
            match event["kind"].as_str().unwrap_or("") {
                "dialogAction" => {
                    super::ui::dialog_action(vm, receiver, event)?;
                }
                "cancel" => {
                    let dialog = match payload(vm, receiver) {
                        Some(Native::BrowserView(view)) => view.dialog,
                        _ => JValue::Null,
                    };
                    if !dialog.is_null_ref() {
                        super::ui::cancel(vm, &[dialog])?;
                    }
                }
                "started" | "finished" if !client.is_null_ref() => {
                    let url = new_str(vm, url);
                    if event["kind"] == "started" {
                        inv_virt(vm,client,"onPageStarted","(Landroid/webkit/WebView;Ljava/lang/String;Landroid/graphics/Bitmap;)V",&[receiver,url,JValue::Null])?;
                    } else {
                        inv_virt(
                            vm,
                            client,
                            "onPageFinished",
                            "(Landroid/webkit/WebView;Ljava/lang/String;)V",
                            &[receiver, url],
                        )?;
                    }
                }
                "message" => {
                    if let Some((_, interface)) = interfaces
                        .iter()
                        .find(|(name, _)| Some(name.as_str()) == event["name"].as_str())
                    {
                        let methods = exposed_methods(vm, *interface)?;
                        if let Some((_, sig, types)) = methods
                            .iter()
                            .find(|(name, _, _)| Some(name.as_str()) == event["method"].as_str())
                        {
                            let values = event["args"]
                                .as_array()
                                .ok_or_else(|| iae(vm, "invalid JavaScript arguments"))?;
                            if values.len() != types.len() {
                                return Err(iae(vm, "JavaScript argument count"));
                            }
                            let mut args = vec![];
                            for (value, ty) in values.iter().zip(types) {
                                args.push(match ty.as_str() {
                                    "Ljava/lang/String;" => {
                                        if value.is_null() {
                                            JValue::Null
                                        } else {
                                            {
                                                let text = value.as_str().ok_or_else(|| {
                                                    iae(vm, "JavaScript string expected")
                                                })?;
                                                new_str(vm, text)
                                            }
                                        }
                                    }
                                    "Z" => JValue::Int(i32::from(
                                        value
                                            .as_bool()
                                            .ok_or_else(|| iae(vm, "JavaScript bool expected"))?,
                                    )),
                                    "J" => {
                                        JValue::Long(value.as_i64().ok_or_else(|| {
                                            iae(vm, "JavaScript integer expected")
                                        })?)
                                    }
                                    "I" => JValue::Int(
                                        value
                                            .as_i64()
                                            .and_then(|v| i32::try_from(v).ok())
                                            .ok_or_else(|| {
                                                iae(vm, "JavaScript integer expected")
                                            })?,
                                    ),
                                    "F" => JValue::Float(
                                        value
                                            .as_f64()
                                            .ok_or_else(|| iae(vm, "JavaScript number expected"))?
                                            as f32,
                                    ),
                                    _ => JValue::Double(
                                        value
                                            .as_f64()
                                            .ok_or_else(|| iae(vm, "JavaScript number expected"))?,
                                    ),
                                });
                            }
                            inv_virt(
                                vm,
                                *interface,
                                &event["method"].as_str().unwrap_or(""),
                                sig,
                                &args,
                            )?;
                        }
                    }
                }
                "request" => {
                    if !intercepts {
                        if let Some(id) = event["requestID"].as_str() {
                            request(
                                vm,
                                json!({"op":"resourceResponse","session":browser_id,"id":id,"response":null}),
                            )?;
                        }
                        continue;
                    }
                    let method = event["method"].as_str().unwrap_or("GET").to_owned();
                    let headers = event["headers"]
                        .as_array()
                        .map(|pairs| {
                            pairs
                                .iter()
                                .filter_map(|p| {
                                    Some((p[0].as_str()?.to_owned(), p[1].as_str()?.to_owned()))
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    let resource = alloc(
                        vm,
                        "Landroid/webkit/WebResourceRequest;",
                        Native::BrowserRequest {
                            url: url.to_owned(),
                            method,
                            headers,
                            main_frame: event["mainFrame"].as_bool().unwrap_or(false),
                        },
                    )?;
                    let replacement = inv_virt(
                        vm,
                        client,
                        "shouldInterceptRequest",
                        INTERCEPT_REQUEST,
                        &[receiver, resource],
                    )?;
                    if let Some(id) = event["requestID"].as_str() {
                        let response = super::resource::response_value(vm, replacement)?;
                        request(
                            vm,
                            json!({"op":"resourceResponse","session":browser_id,"id":id,"response":response}),
                        )?;
                    } else if !replacement.is_null_ref() {
                        return Err(uoe(vm, "browser response replacement is unavailable"));
                    }
                }
                "error" => return Err(iae(vm, "browser navigation failed")),
                _ => {}
            }
        }
    }
    Ok(())
}
pub(super) fn cookie_manager_get(vm: &mut Vm, args: &[JValue]) -> R {
    let url = jstr(vm, args[1])?;
    let response = request(vm, json!({"op":"cookies","url":url}))?;
    match response["value"].as_str().filter(|s| !s.is_empty()) {
        Some(s) => Ok(new_str(vm, s)),
        None => Ok(JValue::Null),
    }
}
pub(super) fn cookie_manager_set(vm: &mut Vm, args: &[JValue]) -> R {
    let url = jstr(vm, args[1])?;
    let value = jstr(vm, args[2])?;
    let response = request(vm, json!({"op":"setCookie","url":url,"value":value}))?;
    if let Some(&callback) = args.get(3).filter(|v| !v.is_null_ref()) {
        let accepted = response["accepted"].as_bool().unwrap_or(false);
        let result = box_value::<bool>(vm, accepted)?;
        inv_virt(
            vm,
            callback,
            "onReceiveValue",
            "(Ljava/lang/Object;)V",
            &[result],
        )?;
    }
    Ok(JValue::Null)
}
pub(super) fn cookie_manager_remove_all(vm: &mut Vm, args: &[JValue]) -> R {
    let response = request(vm, json!({"op":"removeCookies"}))?;
    if !args[1].is_null_ref() {
        let value = box_value::<bool>(vm, response["removed"].as_bool().unwrap_or(false))?;
        inv_virt(
            vm,
            args[1],
            "onReceiveValue",
            "(Ljava/lang/Object;)V",
            &[value],
        )?;
    }
    Ok(JValue::Null)
}
pub(super) fn web_request_url(vm: &mut Vm, args: &[JValue]) -> R {
    let url = require_payload!(vm, args[0] => Native::BrowserRequest { url, .. } => url.clone());
    let value = new_str(vm, &url);
    super::uri_parse(vm, &[value])
}
pub(super) fn web_request_method(vm: &mut Vm, args: &[JValue]) -> R {
    let method =
        require_payload!(vm, args[0] => Native::BrowserRequest { method, .. } => method.clone());
    Ok(new_str(vm, &method))
}
pub(super) fn web_request_main(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::BrowserRequest { main_frame, .. });
    Ok(JValue::Int(i32::from(*main_frame)))
}
pub(super) fn web_request_headers(vm: &mut Vm, args: &[JValue]) -> R {
    let pairs =
        require_payload!(vm, args[0] => Native::BrowserRequest { headers, .. } => headers.clone());
    let entries = pairs
        .into_iter()
        .map(|(k, v)| (new_str(vm, &k), new_str(vm, &v)))
        .collect();
    alloc(vm, "Ljava/util/HashMap;", Native::Map(entries))
}

#[cfg(test)]
mod tests {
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
        let other = alloc(&mut vm, "Landroid/os/Handler;", Native::Opaque).unwrap();
        let runnable = alloc(&mut vm, "Ljava/lang/Runnable;", Native::Opaque).unwrap();
        runnable_post(&mut vm, &[handler, runnable, JValue::Long(1000)]).unwrap();
        runnable_post(&mut vm, &[other, runnable, JValue::Long(1000)]).unwrap();
        assert!(vm.deferred[0].due > Instant::now());
        vm.gc(&[]);
        assert!(vm.arena.is_allocated(runnable.as_obj()));
        runnable_remove(&mut vm, &[handler, runnable]).unwrap();
        assert_eq!(vm.deferred.len(), 1);
        runnable_remove(&mut vm, &[other, runnable]).unwrap();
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
}

pub fn application_context(vm: &mut Vm, _: &[JValue]) -> R {
    if let Some(value) = vm.application_context {
        return Ok(value);
    }
    let value = opaque_object(vm, "Landroid/app/Application;")?;
    vm.application_context = Some(value);
    Ok(value)
}
pub(super) fn activity_finishing(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Activity { finished, .. });
    Ok(JValue::Int(i32::from(*finished)))
}

fn settings_boolean(vm: &mut Vm, args: &[JValue], name: &str) -> R {
    let id = session(vm, args[0])?;
    request(
        vm,
        json!({"op":"settings", "session":id, "name":name, "enabled":args[1].as_int()!=0}),
    )?;
    Ok(JValue::Null)
}
pub(super) fn web_settings_media(vm: &mut Vm, args: &[JValue]) -> R {
    settings_boolean(vm, args, "mediaGesture")
}
pub(super) fn web_settings_windows(vm: &mut Vm, args: &[JValue]) -> R {
    settings_boolean(vm, args, "multipleWindows")
}
pub(super) fn web_settings_js_windows(vm: &mut Vm, args: &[JValue]) -> R {
    settings_boolean(vm, args, "javascriptWindows")
}
pub(super) fn web_settings_cache(vm: &mut Vm, args: &[JValue]) -> R {
    let id = session(vm, args[0])?;
    request(
        vm,
        json!({"op":"settings", "session":id, "name":"cacheMode", "value":args[1].as_int()}),
    )?;
    Ok(JValue::Null)
}

pub(super) fn webview_title(vm: &mut Vm, args: &[JValue]) -> R {
    let id = session(vm, args[0])?;
    let reply = request(
        vm,
        json!({"op":"evaluate","session":id,"script":"document.title"}),
    )?;
    let title = reply["value"]
        .as_str()
        .and_then(|v| serde_json::from_str::<String>(v).ok());
    Ok(title.map_or(JValue::Null, |v| new_str(vm, &v)))
}

pub(super) fn webview_url(vm: &mut Vm, args: &[JValue]) -> R {
    let id = session(vm, args[0])?;
    let reply = request(vm, json!({"op":"currentURL", "session":id}))?;
    Ok(reply["value"]
        .as_str()
        .map_or(JValue::Null, |url| new_str(vm, url)))
}

pub(super) fn web_settings_zoom<const INDEX: usize>(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::BrowserSettings { zoom, .. });
    if args.len() == 1 {
        return Ok(JValue::Int(i32::from(zoom[INDEX])));
    }
    let mut next = *zoom;
    next[INDEX] = args[1].as_int() != 0;
    // The host provides pinch zoom, not Android's overlay buttons.
    if INDEX != 2 {
        let id = session(vm, args[0])?;
        request(
            vm,
            json!({"op":"settings","session":id,"name":"pinchZoom","enabled":next[0] && next[1]}),
        )?;
    }
    if let Some(Native::BrowserSettings { zoom, .. }) = payload_mut(vm, args[0]) {
        *zoom = next;
    }
    Ok(JValue::Null)
}

pub(super) fn web_text_zoom(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::BrowserSettings { text_zoom, .. });
    if args.len() == 1 {
        return Ok(JValue::Int(*text_zoom));
    }
    let value = args[1].as_int().clamp(25, 500);
    let id = session(vm, args[0])?;
    request(
        vm,
        json!({"op":"settings","session":id,"name":"textZoom","value":value}),
    )?;
    if let Some(Native::BrowserSettings { text_zoom, .. }) = payload_mut(vm, args[0]) {
        *text_zoom = value;
    }
    Ok(JValue::Null)
}
