//! Guest request objects and their builder.

use super::*;

pub(super) fn request_builder_init(vm: &mut Vm, _args: &[JValue]) -> R {
    alloc(
        vm,
        "Lokhttp3/Request$Builder;",
        Native::RequestBuilder {
            url: String::new(),
            method: "GET".into(),
            headers: Vec::new(),
            body: None,
        },
    )
}

pub(super) fn request_builder_url(vm: &mut Vm, args: &[JValue]) -> R {
    let s = match jstr(vm, args[1]) {
        Ok(s) => s,
        Err(_) => return Err(npe(vm)),
    };
    let s = s.trim();
    let s = if s
        .get(..3)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("ws:"))
    {
        format!("http:{}", &s[3..])
    } else if s
        .get(..4)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("wss:"))
    {
        format!("https:{}", &s[4..])
    } else {
        s.to_owned()
    };
    if !valid_http_url(&s) {
        return Err(iae(vm, "invalid HTTP URL"));
    }
    require_payload!(mut vm, args[0] => Native::RequestBuilder { url, .. });
    *url = okhttp_url_encode(&s);
    Ok(args[0])
}

pub(super) fn set_request_method(
    vm: &mut Vm,
    receiver: JValue,
    name: String,
    content: Option<JValue>,
) -> R {
    require_payload!(mut vm, receiver => Native::RequestBuilder { method, body, .. });
    *method = name;
    *body = content;
    Ok(receiver)
}

pub(super) fn request_builder_method(vm: &mut Vm, args: &[JValue]) -> R {
    let name = jstr(vm, args[1])?;
    let content = (!name.eq_ignore_ascii_case("GET")).then(|| args[2]);
    set_request_method(vm, args[0], name.to_uppercase(), content)
}

pub(super) fn request_builder_header(vm: &mut Vm, args: &[JValue]) -> R {
    edit_headers(vm, args, HeaderEdit::Replace, request_fields)
}

pub(super) fn request_builder_add_header(vm: &mut Vm, args: &[JValue]) -> R {
    edit_headers(vm, args, HeaderEdit::Append, request_fields)
}

/// `Request$Builder.headers(Headers)` — copy all headers from the Headers
/// object into the builder.
pub(super) fn request_builder_headers(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[1] => Native::Headers(src));
    let src = src.clone();
    require_payload!(mut vm, args[0] => Native::RequestBuilder { headers, .. });
    headers.extend(src);
    Ok(args[0])
}

/// `Request$Builder.cacheControl(CacheControl)` — materializes the
/// `Cache-Control` header the interceptor chain sees on the final request.
pub(super) fn request_builder_cache_control(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[1] => Native::CacheControl { max_age, no_cache, .. });
    let mut hdr = String::new();
    if *no_cache {
        hdr.push_str("no-cache");
    }
    if *max_age >= 0 {
        if !hdr.is_empty() {
            hdr.push_str(", ");
        }
        hdr.push_str(&format!("max-age={max_age}"));
    }
    require_payload!(mut vm, args[0] => Native::RequestBuilder { headers, .. });
    if !hdr.is_empty() {
        headers.push(("Cache-Control".to_string(), hdr));
    }
    Ok(args[0])
}

pub(super) fn request_builder_build(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::RequestBuilder { url, method, headers, body });
    if url.is_empty() {
        return Err(NatErr::Throw(vm.err_ise("url == null")));
    }
    let copy = Native::Request {
        url: url.clone(),
        method: method.clone(),
        headers: headers.clone(),
        body: *body,
    };
    alloc(vm, REQUEST, copy)
}

pub(super) fn request_url(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Request { url, .. });
    alloc(vm, HTTP_URL, Native::HttpUrl(url.clone()))
}

pub(super) fn request_method(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Request { method, .. });
    let m = method.clone();
    Ok(vm.alloc_string(&m))
}

pub(super) fn request_header(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(n) = jstr(vm, args[1]).ok() else {
        return Err(npe(vm));
    };
    require_payload!(vm, args[0] => Native::Request { headers, .. });
    let v = last_header(headers, &n).map(|value| vm.alloc_owned_string(value));
    Ok(v.unwrap_or(JValue::Null))
}

pub(super) fn request_new_builder(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Request { url, method, headers, body });
    let copy = Native::RequestBuilder {
        url: url.clone(),
        method: method.clone(),
        headers: headers.clone(),
        body: *body,
    };
    alloc(vm, "Lokhttp3/Request$Builder;", copy)
}

pub(super) fn okhttp_request_builder_url(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(url) = payload(vm, args[1]).and_then(|n| match n {
        Native::HttpUrl(u) => Some(u.clone()),
        _ => None,
    }) else {
        return Err(npe(vm));
    };
    require_payload!(mut vm, args[0] => Native::RequestBuilder { url: dst, .. });
    *dst = url.clone();
    Ok(args[0])
}

pub(super) fn request_builder_patch(vm: &mut Vm, args: &[JValue]) -> R {
    if args[1].is_null_ref() {
        return Err(npe(vm));
    }
    set_request_method(vm, args[0], "PATCH".into(), Some(args[1]))
}
