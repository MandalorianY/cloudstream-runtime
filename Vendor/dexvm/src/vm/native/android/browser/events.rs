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
