//! Delivery of host browser events to live guest objects.

use super::*;

pub(crate) fn poll(vm: &mut Vm) -> Result<(), NatErr> {
    // A long wait must not hold up a timer, another page, or a runnable callback.
    let wait = if vm.browser_views.len() == 1 && vm.deferred.is_empty() && vm.alarms.is_empty() {
        250
    } else {
        0
    };
    for view in vm.browser_views.clone() {
        let receiver = JValue::Obj(view);
        if !matches!(payload(vm, receiver), Some(Native::BrowserView(_))) {
            continue;
        }
        find::deliver(vm, receiver)?;
        if !matches!(payload(vm, receiver), Some(Native::BrowserView(_))) {
            continue;
        }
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
                "jsAlert" => rendering::alert(vm, receiver, event)?,
                "download" => download(vm, receiver, event)?,
                "dialogAction" => {
                    ui::dialog_action(vm, receiver, event)?;
                }
                "cancel" => {
                    let dialog = match payload(vm, receiver) {
                        Some(Native::BrowserView(view)) => view.dialog,
                        _ => JValue::Null,
                    };
                    if !dialog.is_null_ref() {
                        ui::cancel(vm, &[dialog])?;
                    }
                }
                "started" | "finished" => {
                    chrome_navigation(vm, receiver, event["kind"] == "finished")?;
                    // A callback can destroy the view or replace either client.
                    let Some(Native::BrowserView(current)) = payload(vm, receiver) else {
                        break;
                    };
                    let client = current.client;
                    if client.is_null_ref() {
                        continue;
                    }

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
                        let response = resource::response_value(vm, replacement)?;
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

// A renderer declined this response. Deliver metadata only, never fetch a body.
fn download(vm: &mut Vm, receiver: JValue, event: &serde_json::Value) -> Result<(), NatErr> {
    let listener = widget_state::read(vm, &[receiver], "downloadListener")?;
    if listener.is_null_ref() {
        return Ok(());
    }
    let Some(url) = event["url"].as_str().filter(|s| !s.is_empty()) else {
        return Err(iae(vm, "missing download URL"));
    };
    let settings = web_settings_instance(vm, &[receiver])?;
    let agent = default_user_agent(vm, &[settings])?;
    let url = new_str(vm, url);
    let disposition = new_str(vm, event["disposition"].as_str().unwrap_or(""));
    let mime = new_str(vm, event["mime"].as_str().unwrap_or(""));
    let length = JValue::Long(event["length"].as_i64().unwrap_or(-1));
    inv_virt(
        vm,
        listener,
        "onDownloadStart",
        "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;J)V",
        &[url, agent, disposition, mime, length],
    )?;
    Ok(())
}

// The broker exposes page boundaries. Do not invent intermediate percentages.
fn chrome_navigation(vm: &mut Vm, receiver: JValue, finished: bool) -> R {
    let Some(Native::BrowserView(view)) = payload(vm, receiver) else {
        return Ok(JValue::Null);
    };
    let client = view.chrome_client;
    if client.is_null_ref() {
        return Ok(JValue::Null);
    }
    if finished {
        let title = webview_title(vm, &[receiver])?;
        if !title.is_null_ref() {
            inv_virt(
                vm,
                client,
                "onReceivedTitle",
                "(Landroid/webkit/WebView;Ljava/lang/String;)V",
                &[receiver, title],
            )?;
        }
        if !matches!(payload(vm,receiver),Some(Native::BrowserView(v)) if v.chrome_client==client) {
            return Ok(JValue::Null);
        }
    }
    inv_virt(
        vm,
        client,
        "onProgressChanged",
        "(Landroid/webkit/WebView;I)V",
        &[receiver, JValue::Int(if finished { 100 } else { 0 })],
    )
}
