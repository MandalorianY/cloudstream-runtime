//! Guest cookie objects and the host-owned cookie jar boundary.

use super::*;

pub(super) fn cookie_companion_parse(vm: &mut Vm, args: &[JValue]) -> R {
    let raw = jstr(vm, args[2])?;
    require_payload!(vm, args[1] => Native::HttpUrl(url));
    match cookie::parse(url, &raw, now_millis()) {
        Some(cookie) => alloc(vm, "Lokhttp3/Cookie;", cookie),
        None => Ok(JValue::Null),
    }
}

pub(super) fn cookie_parse_all(vm: &mut Vm, args: &[JValue]) -> R {
    let [.., url, headers] = args else {
        return Err(npe(vm));
    };
    require_payload!(vm, *url => Native::HttpUrl(url));
    require_payload!(vm, *headers => Native::Headers(headers));
    let now = now_millis();
    let parsed: Vec<_> = headers
        .iter()
        .filter(|(name, _)| name.eq_ignore_ascii_case("set-cookie"))
        .filter_map(|(_, header)| cookie::parse(url, header, now))
        .collect();
    let mut cookies = Vec::with_capacity(parsed.len());
    for cookie in parsed {
        cookies.push(alloc(vm, "Lokhttp3/Cookie;", cookie)?);
    }
    list_alloc(vm, cookies)
}

pub(super) fn cookie_domain(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Cookie { scope: Some(scope), .. });
    let domain = scope
        .declared_domain
        .as_ref()
        .unwrap_or(&scope.host)
        .clone();
    Ok(vm.alloc_string(&domain))
}

pub(super) fn cookie_parse_static(vm: &mut Vm, args: &[JValue]) -> R {
    cookie_companion_parse(vm, &[JValue::Null, args[0], args[1]])
}

pub(super) fn cookie_name(vm: &mut Vm, args: &[JValue]) -> R {
    let name = match payload(vm, args[0]) {
        Some(Native::Cookie { name, .. }) => name.clone(),
        _ => return Ok(JValue::Null),
    };
    Ok(vm.alloc_string(&name))
}

pub(super) fn cookie_value(vm: &mut Vm, args: &[JValue]) -> R {
    let value = match payload(vm, args[0]) {
        Some(Native::Cookie { value, .. }) => value.clone(),
        _ => return Ok(JValue::Null),
    };
    Ok(vm.alloc_string(&value))
}

pub(super) fn cookie_to_string(vm: &mut Vm, args: &[JValue]) -> R {
    let (name, value) = match payload(vm, args[0]) {
        Some(Native::Cookie { name, value, .. }) => (name.clone(), value.clone()),
        _ => (String::new(), String::new()),
    };
    Ok(vm.alloc_string(&format!("{name}={value}")))
}

pub(super) fn cookie_expires_at(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Cookie { expires_at, .. });
    Ok(JValue::Long(*expires_at))
}

pub(super) fn cookie_matches(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Cookie { scope, .. });
    require_payload!(vm, args[1] => Native::HttpUrl(url));
    Ok(JValue::Int(i32::from(
        scope
            .as_deref()
            .is_none_or(|scope| cookie::matches(scope, url)),
    )))
}

pub(super) fn cookie_builder_init(vm: &mut Vm, args: &[JValue]) -> R {
    initialize_receiver!(
        vm,
        args,
        Native::Cookie {
            name: String::new(),
            value: String::new(),
            expires_at: cookie::MAX_DATE,
            scope: None,
        }
    )
}

pub(super) fn cookie_builder_set(vm: &mut Vm, args: &[JValue], set_value: bool) -> R {
    let s = jstr(vm, args[1])?;
    require_payload!(mut vm, args[0] => Native::Cookie { name, value, .. });
    if set_value {
        *value = s;
    } else {
        *name = s;
    }
    Ok(args[0])
}

pub(super) fn cookie_builder_build(vm: &mut Vm, args: &[JValue]) -> R {
    let cookie = match payload(vm, args[0]) {
        Some(cookie @ Native::Cookie { .. }) => cookie.clone(),
        _ => return Err(npe(vm)),
    };
    alloc(vm, "Lokhttp3/Cookie;", cookie)
}

/// Cookie persistence is host-owned (see [`Context::set_host_headers`]);
/// the in-VM jar stays empty.
pub(super) fn cookie_jar_load_for_request(vm: &mut Vm, _args: &[JValue]) -> R {
    list_alloc(vm, Vec::new())
}

/// `OkHttpClient.cookieJar()` — Cookie persistence is host-owned, so the
/// jar is an inert placeholder.
pub(super) fn okhttp_client_cookie_jar(vm: &mut Vm, _args: &[JValue]) -> R {
    opaque_object(vm, "Lokhttp3/CookieJar;")
}
