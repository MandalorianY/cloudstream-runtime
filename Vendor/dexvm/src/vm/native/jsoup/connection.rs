//! Mutable guest request options. Both get() and execute() enter the shared host HTTP path.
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
    vm.arena.objects[owner.as_obj() as usize].native = Some(Native::Map(vec![]));
    store(vm, owner, "url", args[0])?;
    store(vm, owner, "timeout", JValue::Int(30000))?;
    store(vm, owner, "limit", JValue::Int(2 * 1024 * 1024))?;
    store(vm, owner, "follow", JValue::Int(1))
}

pub(super) fn agent(vm: &mut Vm, args: &[JValue]) -> R {
    let key = vm.alloc_string("User-Agent");
    header(vm, &[args[0], key, args[1]])
}

pub(super) fn header(vm: &mut Vm, args: &[JValue]) -> R {
    let key = jstr(vm, args[1])?;
    if key.is_empty()
        || !key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
        || jstr(vm, args[2])?.chars().any(char::is_control)
    {
        return Err(iae(vm, "invalid HTTP header"));
    }
    require_payload!(vm,args[0]=>Native::Map(entries));
    let index = entries
        .iter()
        .position(|(k, _)| peek_str(vm, *k).is_some_and(|k| k.eq_ignore_ascii_case(&key)));
    require_payload!(mut vm,args[0]=>Native::Map(entries));
    let pair = (args[1], args[2]);
    if let Some(i) = index {
        entries[i] = pair
    } else {
        entries.push(pair)
    }
    Ok(args[0])
}

pub(super) fn option(vm: &mut Vm, args: &[JValue], key: &str) -> R {
    if args[1].as_int() < 0 {
        return Err(iae(vm, "expected a nonnegative connection option"));
    }
    store(vm, args[0], key, args[1])
}

pub(super) fn get(vm: &mut Vm, args: &[JValue]) -> R {
    let response = execute(vm, args)?;
    parse(vm, &[response])
}

pub(super) fn execute(vm: &mut Vm, args: &[JValue]) -> R {
    let field = |key| {
        vm.instance_field(args[0].as_obj(), key)
            .unwrap_or(JValue::Null)
    };
    let any_content = !field("anyContent").is_zero();
    let url = field("url");
    let follow = !field("follow").is_zero();
    let ignore = !field("ignore").is_zero();
    let timeout = Some(field("timeout").as_int() as u32);
    let limit = field("limit").as_int() as usize;
    let url = jstr(vm, url)?;
    require_payload!(vm,args[0]=>Native::Map(entries));
    let mut headers = Vec::with_capacity(entries.len());
    for (key, value) in entries.clone() {
        headers.push((jstr(vm, key)?, jstr(vm, value)?));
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
            pool_epoch: 0,
            client_identity: Vec::new(),
        },
    )?;
    if !ignore && !(200..400).contains(&response.code) {
        return Err(ioe(vm, format!("HTTP status {}", response.code)));
    }
    if response.media_prefix.is_some() {
        return Err(ioe(vm, "incomplete HTTP response"));
    }
    if !any_content {
        if let Some((_, mime)) = response
            .headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("content-type"))
        {
            let mime = mime
                .split(';')
                .next()
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase();
            if !mime.starts_with("text/") && mime != "application/xml" && !mime.ends_with("+xml") {
                return Err(ioe(vm, "unsupported content type"));
            }
        }
    }
    let mut body = response.body.unwrap_or_default();
    if limit != 0 {
        body.truncate(limit);
    }
    let result = opaque_object(vm, "Lorg/jsoup/helper/HttpConnection$Response;")?;
    let data = vm.alloc_owned_string(String::from_utf8_lossy(&body).into_owned());
    let base = vm.alloc_owned_string(response.redirect.map_or(url, |r| r.url));
    store(vm, result, "body", data)?;
    store(vm, result, "url", base)?;
    store(vm, result, "status", JValue::Int(response.code))
}

pub(super) fn field(vm: &mut Vm, owner: JValue, key: &str) -> R {
    vm.instance_field(owner.as_obj(), key)
        .ok_or_else(|| npe(vm))
}

pub(super) fn parse(vm: &mut Vm, args: &[JValue]) -> R {
    let data = field(vm, args[0], "body")?;
    let base = field(vm, args[0], "url")?;
    let mut doc = JsoupDocRef::from_html(jstr(vm, data)?, &vm.document_cache);
    doc.base = Some(jstr(vm, base)?);
    alloc(vm, "Lorg/jsoup/nodes/Document;", Native::JsoupDoc(doc))
}
