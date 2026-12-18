//! Extract plain request data from guest OkHttp objects.

use super::*;

pub(super) fn request_body_bytes(vm: &Vm, body: &Option<JValue>) -> Option<Vec<u8>> {
    let Some(JValue::Obj(id)) = body.as_ref() else {
        return None;
    };
    let o = vm.arena.get(*id)?;
    match o.native.as_ref()? {
        Native::FormBody(fields) => Some(
            fields
                .iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect::<Vec<_>>()
                .join("&")
                .into_bytes(),
        ),
        Native::Str(s) => Some(s.as_bytes().to_vec()),
        Native::RespBody(body) => body.bytes().map(|bytes| bytes.to_vec()),
        Native::RequestBody { data, .. } => Some(data.clone()),
        _ => None,
    }
}

pub(super) type RequestParts = (String, String, Vec<(String, String)>, Option<JValue>);

pub(super) fn request_parts(vm: &mut Vm, v: JValue) -> Result<RequestParts, NatErr> {
    let v = match payload(vm, v) {
        Some(Native::Call { request, .. }) => *request,
        _ => v,
    };
    let Some(Native::Request {
        url,
        method,
        headers,
        body,
    }) = payload(vm, v)
    else {
        return Err(npe(vm));
    };
    Ok((url.clone(), method.clone(), headers.clone(), *body))
}
