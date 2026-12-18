//! Host cookie operations and guest request inspection.

use super::*;

pub(in super::super) fn cookie_manager_get(vm: &mut Vm, args: &[JValue]) -> R {
    let url = jstr(vm, args[1])?;
    let response = request(vm, json!({"op":"cookies","url":url}))?;
    match response["value"].as_str().filter(|s| !s.is_empty()) {
        Some(s) => Ok(new_str(vm, s)),
        None => Ok(JValue::Null),
    }
}
pub(in super::super) fn cookie_manager_set(vm: &mut Vm, args: &[JValue]) -> R {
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
pub(in super::super) fn cookie_manager_remove_all(vm: &mut Vm, args: &[JValue]) -> R {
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
pub(in super::super) fn web_request_url(vm: &mut Vm, args: &[JValue]) -> R {
    let url = require_payload!(vm, args[0] => Native::BrowserRequest { url, .. } => url.clone());
    let value = new_str(vm, &url);
    uri_parse(vm, &[value])
}
pub(in super::super) fn web_request_method(vm: &mut Vm, args: &[JValue]) -> R {
    let method =
        require_payload!(vm, args[0] => Native::BrowserRequest { method, .. } => method.clone());
    Ok(new_str(vm, &method))
}
pub(in super::super) fn web_request_main(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::BrowserRequest { main_frame, .. });
    Ok(JValue::Int(i32::from(*main_frame)))
}
pub(in super::super) fn web_request_headers(vm: &mut Vm, args: &[JValue]) -> R {
    let pairs =
        require_payload!(vm, args[0] => Native::BrowserRequest { headers, .. } => headers.clone());
    let entries = pairs
        .into_iter()
        .map(|(k, v)| (new_str(vm, &k), new_str(vm, &v)))
        .collect();
    alloc(vm, "Ljava/util/HashMap;", Native::Map(entries))
}
