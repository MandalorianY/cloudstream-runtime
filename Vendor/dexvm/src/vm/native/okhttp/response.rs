//! Response and response-body construction and access.

use super::*;

pub(super) fn response_code(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Response { code, .. });
    Ok(JValue::Int(*code))
}

pub(super) fn response_message(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Response { message, .. });
    let m = message.clone();
    Ok(vm.alloc_string(&m))
}

pub(super) fn response_is_successful(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Response { code, .. });
    Ok(JValue::Int(i32::from((200..300).contains(code))))
}

pub(super) fn response_header(vm: &mut Vm, args: &[JValue]) -> R {
    let fallback = args.get(2).copied().unwrap_or(JValue::Null);
    let Some(name) = peek_str(vm, args[1]) else {
        return Ok(fallback);
    };
    let Some(Native::Response { headers, .. }) = payload(vm, args[0]) else {
        return Ok(fallback);
    };
    Ok(last_header(headers, name).map_or(fallback, |value| vm.alloc_owned_string(value)))
}

pub(super) fn response_body(vm: &mut Vm, args: &[JValue]) -> R {
    if let Some(body) = guest_body::from_response(vm, args[0]) {
        return Ok(body);
    }
    require_payload!(vm, args[0] => Native::Response { body, .. });
    let body = body
        .clone()
        .unwrap_or_else(|| ResponseContent::from(Vec::new()));
    alloc(vm, "Lokhttp3/ResponseBody;", Native::RespBody(body))
}

pub(super) fn response_body_bytes_stream(vm: &mut Vm, args: &[JValue]) -> R {
    if guest_body::is_guest(vm, args[0]) {
        return guest_body::stream(vm, args[0]);
    }
    if let Some(Native::RespBody(body)) = payload(vm, args[0]) {
        if let Some(bytes) = body.take_prefix() {
            return alloc(
                vm,
                "Ljava/io/InputStream;",
                Native::InterruptedStream { bytes, pos: 0 },
            );
        }
    }
    let bytes = resp_body_bytes(vm, args[0])?;
    byte_input(vm, bytes)
}

pub(super) fn response_body_bytes_arr(vm: &mut Vm, args: &[JValue]) -> R {
    if guest_body::is_guest(vm, args[0]) {
        return guest_body::bytes(vm, args[0]);
    }
    let bytes = match payload(vm, args[0]) {
        Some(Native::RespBody(body)) => body
            .take_bytes()
            .ok_or_else(|| ioe(vm, "closed response body"))?,
        _ => resp_body_bytes(vm, args[0])?,
    };
    alloc_arr(vm, "B", bytes.len(), move || {
        let bytes = std::rc::Rc::unwrap_or_clone(bytes);
        ArrayData::Byte(bytes.into_iter().map(|byte| byte as i8).collect())
    })
}

pub(crate) fn resp_body_bytes(vm: &mut Vm, v: JValue) -> Result<std::rc::Rc<Vec<u8>>, NatErr> {
    match payload(vm, v) {
        Some(Native::RespBody(b)) => b.bytes().ok_or_else(|| ioe(vm, "closed response body")),
        Some(Native::Str(s)) => Ok(s.as_bytes().to_vec().into()),
        _ => Err(npe(vm)),
    }
}

pub(super) fn response_request(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Response { request, .. });
    Ok(*request)
}

pub(super) fn response_close(vm: &mut Vm, args: &[JValue]) -> R {
    if let Some(body) = guest_body::from_response(vm, args[0]) {
        return inv_virt(vm, body, "close", "()V", &[]);
    }
    if guest_body::is_guest(vm, args[0]) {
        return guest_body::close(vm, args[0]);
    }
    match args.first().and_then(|&arg| payload(vm, arg)) {
        Some(
            Native::Response {
                body: Some(body), ..
            }
            | Native::RespBody(body),
        ) => {
            body.take_bytes();
        }
        _ => {}
    }
    Ok(JValue::Null)
}

pub(super) fn response_body_len(vm: &mut Vm, args: &[JValue]) -> R {
    let len = match payload(vm, args[0]) {
        Some(Native::RespBody(b)) => b.content_length(),
        Some(Native::Str(s)) => s.len(),
        _ => return Err(npe(vm)),
    };
    Ok(JValue::Long(if len == usize::MAX {
        -1
    } else {
        len as i64
    }))
}

pub(super) fn response_body_string(vm: &mut Vm, args: &[JValue]) -> R {
    if guest_body::is_guest(vm, args[0]) {
        return guest_body::string(vm, args[0]);
    }
    let s = match payload(vm, args[0]) {
        Some(Native::RespBody(body)) => {
            let charset = declared_charset(body.media_type().unwrap_or("")).unwrap_or("UTF-8");
            let Some(bytes) = body.take_bytes() else {
                return Err(ioe(vm, "closed response body"));
            };
            super::http::decode_text(std::rc::Rc::unwrap_or_clone(bytes), charset)
        }
        _ => match jstr(vm, args[0]) {
            Ok(s) => s,
            Err(_) => return Err(npe(vm)),
        },
    };
    Ok(vm.alloc_text(s.into()))
}

/// `Response.priorResponse()` — the response before a redirect chain, or
/// null when there is none (the host bridge never redirects).
pub(super) fn response_prior_response(vm: &mut Vm, args: &[JValue]) -> R {
    let prior = require_payload!(vm, args[0] => Native::Response { prior, .. } => *prior);
    Ok(prior)
}

/// `Response.Builder.priorResponse(Response)` — real setter.
pub(super) fn response_builder_prior_response(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::ResponseBuilder { prior, .. });
    *prior = Some(args[1]);
    Ok(args[0])
}

pub(super) fn build_response_body(
    vm: &mut Vm,
    bytes: impl Into<std::rc::Rc<Vec<u8>>>,
    media_type: JValue,
) -> R {
    let media_type = media_type_of(vm, media_type);
    alloc(
        vm,
        "Lokhttp3/ResponseBody;",
        Native::RespBody(ResponseContent::new(bytes.into(), media_type)),
    )
}

pub(crate) fn response_body_companion_create_source(vm: &mut Vm, args: &[JValue]) -> R {
    let bytes = match payload(vm, args[1]) {
        // Whole buffers are immutable snapshots: Okio detaches on write.
        Some(Native::OkioBuf { bytes, pos: 0 }) => bytes.clone(),
        Some(Native::OkioBuf { bytes, pos }) => bytes[*pos..].to_vec().into(),
        _ => Default::default(),
    };
    build_response_body(vm, bytes, args[2])
}

pub(super) fn response_body_content_type(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::RespBody(body)) => match body.media_type().map(str::to_owned) {
            Some(text) => alloc(vm, "Lokhttp3/MediaType;", Native::Str(text)),
            None => Ok(JValue::Null),
        },
        _ => Err(npe(vm)),
    }
}

pub(super) fn response_peek_body(vm: &mut Vm, args: &[JValue]) -> R {
    let limit = usize::try_from(args[1].as_long()).map_err(|_| iae(vm, "negative byte count"))?;
    if let Some(body) = guest_body::from_response(vm, args[0]) {
        return guest_body::peek(vm, body, limit);
    }
    let content = match payload(vm, args[0]) {
        Some(Native::Response {
            body: Some(body), ..
        }) => {
            let Some(bytes) = body.bytes() else {
                return Err(ioe(vm, "closed response body"));
            };
            let bytes = if bytes.len() > limit {
                bytes[..limit].to_vec().into()
            } else {
                bytes
            };
            ResponseContent::new(bytes, body.media_type().map(str::to_owned))
        }
        Some(Native::Response { body: None, .. }) => ResponseContent::from(Vec::new()),
        _ => return Err(npe(vm)),
    };
    alloc(vm, "Lokhttp3/ResponseBody;", Native::RespBody(content))
}

pub(super) fn response_headers_string(vm: &mut Vm, args: &[JValue]) -> R {
    let name = match jstr(vm, args[1]) {
        Ok(name) => name,
        Err(_) => return list_alloc(vm, Vec::new()),
    };
    require_payload!(vm, args[0] => Native::Response { headers, .. });
    let values = matching_values(headers, &name);
    string_list(vm, values)
}

pub(super) fn response_builder_headers(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[1] => Native::Headers(src));
    let src = src.clone();
    require_payload!(mut vm, args[0] => Native::ResponseBuilder { headers, .. });
    *headers = src;
    Ok(args[0])
}

pub(super) fn response_builder_init(vm: &mut Vm, args: &[JValue]) -> R {
    vm.arena.objects[args[0].as_obj() as usize].native = Some(Native::ResponseBuilder {
        code: -1,
        message: String::new(),
        headers: Vec::new(),
        body: None,
        request: None,
        prior: None,
    });
    Ok(JValue::Null)
}

pub(super) fn response_new_builder(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Response { code, message, headers, body, request, prior });
    let (code, request, prior) = (*code, *request, *prior);
    let (message, headers, bytes) = (message.clone(), headers.clone(), body.clone());
    let body = match bytes {
        Some(bytes) => Some(alloc(
            vm,
            "Lokhttp3/ResponseBody;",
            Native::RespBody(bytes),
        )?),
        None => guest_body::from_response(vm, args[0]),
    };
    alloc(
        vm,
        "Lokhttp3/Response$Builder;",
        Native::ResponseBuilder {
            code,
            message,
            headers,
            body,
            request: Some(request),
            prior: Some(prior),
        },
    )
}

pub(super) fn response_builder_header(vm: &mut Vm, args: &[JValue]) -> R {
    edit_headers(vm, args, HeaderEdit::Replace, response_fields)
}

pub(super) fn response_builder_code(vm: &mut Vm, args: &[JValue]) -> R {
    let value = int_of(vm, args[1]);
    require_payload!(mut vm, args[0] => Native::ResponseBuilder { code, .. });
    *code = value;
    Ok(args[0])
}

pub(super) fn response_builder_message(vm: &mut Vm, args: &[JValue]) -> R {
    let message = jstr(vm, args[1])?;
    require_payload!(mut vm, args[0] => Native::ResponseBuilder { message: dst, .. });
    *dst = message;
    Ok(args[0])
}

pub(super) fn response_builder_build(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::ResponseBuilder { code, message, headers, body, request, prior });
    let (code, request, prior) = (*code, *request, *prior);
    if code < 0 || request.is_none_or(|value| value.is_null_ref()) {
        return Err(NatErr::Throw(vm.throwable_of(
            "Ljava/lang/IllegalStateException;",
            "missing response code or request",
        )));
    }
    let (message, headers, body) = (message.clone(), headers.clone(), *body);
    let guest = body.filter(|b| guest_body::is_guest(vm, *b));
    let body = match body {
        Some(_) if guest.is_some() => None,
        Some(b) => match payload(vm, b) {
            Some(Native::RespBody(bs)) => Some(bs.clone()),
            Some(Native::Str(s)) => Some(s.as_bytes().to_vec().into()),
            _ => vm.object_bytes(b).map(Into::into),
        },
        None => None,
    };
    let response = alloc(
        vm,
        RESPONSE,
        Native::Response {
            code,
            message,
            headers,
            body,
            request: request.unwrap_or(JValue::Null),
            prior: prior.unwrap_or(JValue::Null),
        },
    )?;
    if let Some(guest) = guest {
        if !vm.instance_field_set(response.as_obj(), "guestBody", guest) {
            return Err(iae(vm, "missing guest response storage"));
        }
    }
    Ok(response)
}
