//! Android browser API mapping. Browser execution and cookies are supplied by the host.
use super::*;
use crate::vm::browser::{request, DeferredCall};
use crate::vm::object::BrowserViewState;
use serde_json::json;
use std::time::{Duration, Instant};

mod events;
mod rendering;
pub(super) use rendering::{draw_page, finish_alert};
pub(super) mod find;
mod resources;
#[cfg(test)]
mod tests;

pub(crate) use events::poll;
pub(super) use resources::{
    cookie_manager_get, cookie_manager_remove_all, cookie_manager_set, web_request_headers,
    web_request_main, web_request_method, web_request_url, web_storage_clear,
    web_storage_delete_origin, web_storage_instance,
};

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
            find_listener: JValue::Null,
            find_query: None,
            chrome_client: JValue::Null,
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
        vm.instance_field_set(view, "downloadListener", JValue::Null);
        vm.instance_field_set(view, "windowToken", JValue::Null);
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

pub(super) fn set_chrome(vm: &mut Vm, a: &[JValue]) -> R {
    require_payload!(mut vm,a[0]=>Native::BrowserView(view));
    view.chrome_client = a[1];
    Ok(JValue::Null)
}

// WebViewClient's request overload delegates to the legacy virtual method.
pub(super) fn override_request(vm: &mut Vm, a: &[JValue]) -> R {
    require_payload!(vm,a[2]=>Native::BrowserRequest{url,..});
    let url = url.clone();
    let text = new_str(vm, &url);
    inv_virt(
        vm,
        a[0],
        "shouldOverrideUrlLoading",
        "(Landroid/webkit/WebView;Ljava/lang/String;)Z",
        &[a[1], text],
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
        let dex = vm.dex_at(method.dex_idx);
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
pub(super) fn web_contents_debugging(vm: &mut Vm, args: &[JValue]) -> R {
    let reply = request(
        vm,
        json!({"op":"webContentsDebugging","enabled":args[0].as_int()!=0}),
    )?;
    if reply["accepted"] != true {
        return Err(guest_exception(
            vm,
            "Ljava/lang/SecurityException;",
            "host declined browser inspection",
        ));
    }
    Ok(JValue::Null)
}

pub(super) fn web_settings_geolocation(vm: &mut Vm, args: &[JValue]) -> R {
    if args[1].as_int() != 0 {
        return Err(guest_exception(
            vm,
            "Ljava/lang/SecurityException;",
            "guest location is unavailable",
        ));
    }
    settings_boolean(vm, args, "geolocation")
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

pub(super) fn webview_window_visibility(vm: &mut Vm, args: &[JValue]) -> R {
    let visible = match args[1].as_int() {
        0 => true,
        4 | 8 => false,
        _ => return Err(iae(vm, "invalid window visibility")),
    };
    let id = session(vm, args[0])?;
    request(
        vm,
        json!({"op":"windowVisibility", "session":id, "visible":visible}),
    )?;
    Ok(JValue::Null)
}

pub(super) fn webview_viewport<const ACTION: u8>(vm: &mut Vm, args: &[JValue]) -> R {
    let id = session(vm, args[0])?;
    let mut command = json!({"op":"viewport", "session":id});
    if ACTION == 3 {
        command["dx"] = json!(args[1].as_int());
        command["dy"] = json!(args[2].as_int());
    }
    let reply = request(vm, command)?;
    let pixels = |key: &str| {
        let n = reply[key].as_u64()?;
        i32::try_from(n).ok()
    };
    let scale = reply["scale"].as_f64().map(|n| n as f32);
    match (pixels("y"), pixels("maxY"), scale) {
        (Some(y), Some(limit), Some(scale)) if y <= limit && scale.is_finite() && scale > 0.0 => {
            Ok(match ACTION {
                0 => JValue::Int(y),
                1 => JValue::Int(i32::from(if args[1].as_int() < 0 {
                    y > 0
                } else {
                    y < limit
                })),
                2 => JValue::Float(scale),
                _ => JValue::Null,
            })
        }
        _ => Err(guest_exception(
            vm,
            "Ljava/lang/IllegalStateException;",
            "invalid browser viewport",
        )),
    }
}

pub(super) fn webview_progress(vm: &mut Vm, args: &[JValue]) -> R {
    let id = session(vm, args[0])?;
    let reply = request(vm, json!({"op":"progress","session":id}))?;
    let estimate = reply["value"]
        .as_f64()
        .filter(|value| (0.0..=1.0).contains(value))
        .ok_or_else(|| {
            guest_exception(
                vm,
                "Ljava/lang/IllegalStateException;",
                "invalid browser navigation progress",
            )
        })?;
    // Truncate rather than round: only a complete navigation may report 100.
    Ok(JValue::Int((estimate * 100.0) as i32))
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
