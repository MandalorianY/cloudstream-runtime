//! Mutable guest request options. Only get() enters the shared host HTTP path.
use super::*;

fn store(vm: &mut Vm, owner: JValue, key: &str, value: JValue) -> R {
    if !vm.instance_field_set(owner.as_obj(), key, value) {
        return Err(iae(vm, "invalid Jsoup connection"));
    }
    Ok(owner)
}

pub(super) fn connect(vm: &mut Vm, args: &[JValue]) -> R {
    let url = jstr(vm, args[0])?;
    if http::origin(&url).is_none()
        || !url.split_once("://").is_some_and(|(scheme, _)| {
            scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http")
        })
    {
        return Err(iae(vm, "expected HTTP(S) URL"));
    }
    let class = vm
        .ensure_class_by_desc("Lorg/jsoup/helper/HttpConnection;")
        .map_err(nat_fatal)?;
    let owner = JValue::Obj(vm.alloc_instance(class).map_err(nat_fatal)?);
    store(vm, owner, "url", args[0])?;
    store(vm, owner, "timeout", JValue::Int(30000))?;
    store(vm, owner, "limit", JValue::Int(2 * 1024 * 1024))?;
    store(vm, owner, "follow", JValue::Int(1))
}

pub(super) fn agent(vm: &mut Vm, args: &[JValue]) -> R {
    if jstr(vm, args[1])?.chars().any(char::is_control) {
        return Err(iae(vm, "invalid User-Agent"));
    }
    store(vm, args[0], "agent", args[1])
}

pub(super) fn option(vm: &mut Vm, args: &[JValue], key: &str) -> R {
    if args[1].as_int() < 0 {
        return Err(iae(vm, "expected a nonnegative connection option"));
    }
    store(vm, args[0], key, args[1])
}

pub(super) fn get(vm: &mut Vm, args: &[JValue]) -> R {
    let field = |key| {
        vm.instance_field(args[0].as_obj(), key)
            .unwrap_or(JValue::Null)
    };
    let agent = field("agent");
    let url = field("url");
    let follow = !field("follow").is_zero();
    let ignore = !field("ignore").is_zero();
    let timeout = Some(field("timeout").as_int() as u32);
    let limit = field("limit").as_int() as usize;
    let url = jstr(vm, url)?;
    let mut headers = Vec::new();
    if !agent.is_null_ref() {
        headers.push(("User-Agent".into(), jstr(vm, agent)?));
    }
    let response = http::checked_request(
        vm,
        http::HttpData {
            url: url.clone(),
            method: "GET".into(),
            headers,
            body: None,
            connect_timeout_ms: timeout,
            read_timeout_ms: timeout,
            proxy: None,
            follow_redirects: Some(follow),
            use_caches: None,
        },
    )?;
    if !ignore && !(200..400).contains(&response.code) {
        return Err(ioe(vm, format!("HTTP status {}", response.code)));
    }
    if response.media_prefix.is_some() {
        return Err(ioe(vm, "incomplete HTTP response"));
    }
    let mut body = response.body.unwrap_or_default();
    if limit != 0 {
        body.truncate(limit);
    }
    let html = String::from_utf8_lossy(&body);
    let mut doc = JsoupDocRef::from_html(html.into_owned(), &vm.document_cache);
    doc.base = Some(response.redirect.map_or(url, |r| r.url));
    alloc(vm, "Lorg/jsoup/nodes/Document;", Native::JsoupDoc(doc))
}
