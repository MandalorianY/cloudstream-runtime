//! Header storage, lookup and builder operations.

use super::*;

pub(super) enum HeaderEdit {
    Append,
    Replace,
    Remove,
}

pub(super) fn edit_headers(
    vm: &mut Vm,
    args: &[JValue],
    edit: HeaderEdit,
    select: impl FnOnce(&mut Native) -> Option<&mut Vec<(String, String)>>,
) -> R {
    let name = jstr(vm, args[1])?;
    let value = match edit {
        HeaderEdit::Remove => None,
        _ => Some(jstr(vm, args[2])?),
    };
    let Some(headers) = payload_mut(vm, args[0]).and_then(select) else {
        return Err(npe(vm));
    };
    match (edit, value) {
        (HeaderEdit::Append, Some(value)) => headers.push((name, value)),
        (_, value) => http::replace_header(headers, name, value),
    }
    Ok(args[0])
}

pub(super) fn request_fields(native: &mut Native) -> Option<&mut Vec<(String, String)>> {
    match native {
        Native::RequestBuilder { headers, .. } => Some(headers),
        _ => None,
    }
}

pub(super) fn response_fields(native: &mut Native) -> Option<&mut Vec<(String, String)>> {
    match native {
        Native::ResponseBuilder { headers, .. } => Some(headers),
        _ => None,
    }
}

pub(super) fn header_fields(native: &mut Native) -> Option<&mut Vec<(String, String)>> {
    match native {
        Native::Headers(headers) => Some(headers),
        _ => None,
    }
}

// OkHttp returns the last matching value, not the first.
pub(super) fn last_header(headers: &[(String, String)], name: &str) -> Option<String> {
    http::header_values(headers, name)
        .next_back()
        .map(str::to_owned)
}

pub(super) fn headers_builder_init(vm: &mut Vm, _args: &[JValue]) -> R {
    alloc(vm, "Lokhttp3/Headers$Builder;", Native::Headers(Vec::new()))
}

pub(super) fn headers_builder_add(vm: &mut Vm, args: &[JValue]) -> R {
    edit_headers(vm, args, HeaderEdit::Append, header_fields)
}

pub(super) fn headers_builder_set(vm: &mut Vm, args: &[JValue]) -> R {
    edit_headers(vm, args, HeaderEdit::Replace, header_fields)
}

pub(super) fn headers_builder_build(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Headers(headers));
    alloc(vm, HEADERS, Native::Headers(headers.clone()))
}

pub(super) fn headers_new_builder(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Headers(headers));
    alloc(
        vm,
        "Lokhttp3/Headers$Builder;",
        Native::Headers(headers.clone()),
    )
}

pub(super) fn headers_size(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Headers(headers));
    Ok(JValue::Int(headers.len() as i32))
}

pub(super) fn headers_get(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(n) = jstr(vm, args[1]).ok() else {
        return Ok(JValue::Null);
    };
    let Some(Native::Headers(headers)) = payload(vm, args[0]) else {
        return Ok(JValue::Null);
    };
    let v = last_header(headers, &n).map(|value| vm.alloc_owned_string(value));
    Ok(v.unwrap_or(JValue::Null))
}

pub(super) fn matching_values(headers: &[(String, String)], name: &str) -> Vec<String> {
    http::header_values(headers, name)
        .map(str::to_owned)
        .collect()
}

pub(super) fn string_list(vm: &mut Vm, values: Vec<String>) -> R {
    let items = values
        .into_iter()
        .map(|value| vm.alloc_owned_string(value))
        .collect();
    list_alloc(vm, items)
}

pub(super) fn headers_values(vm: &mut Vm, args: &[JValue]) -> R {
    let name = jstr(vm, args[1])?;
    require_payload!(vm, args[0] => Native::Headers(headers));
    let values = matching_values(headers, &name);
    string_list(vm, values)
}

pub(super) fn headers_to_string(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Headers(headers));
    let s = headers
        .iter()
        .map(|(k, v)| format!("{k}: {v}"))
        .collect::<Vec<_>>()
        .join("\n");
    Ok(vm.alloc_string(&s))
}

pub(super) fn headers_companion_of_array(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[1] => Native::Array(ArrayData::Obj(items)));
    let items = items.clone();
    let mut headers = Vec::new();
    let mut iter = items.iter();
    while let (Some(k), Some(v)) = (iter.next(), iter.next()) {
        headers.push((jstr(vm, *k)?, jstr(vm, *v)?));
    }
    alloc(vm, HEADERS, Native::Headers(headers))
}

pub(super) fn headers_companion_of_map(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[1] => Native::Map(pairs));
    let pairs = pairs.clone();
    let mut headers = Vec::new();
    for (k, v) in pairs {
        headers.push((jstr(vm, k)?, jstr(vm, v)?));
    }
    alloc(vm, HEADERS, Native::Headers(headers))
}

pub(super) fn headers_builder_add_line(vm: &mut Vm, args: &[JValue]) -> R {
    let line = jstr(vm, args[1])?;
    let Some((name, value)) = line.split_once(':') else {
        return Err(iae(vm, "Header must contain a ':'"));
    };
    require_payload!(mut vm, args[0] => Native::Headers(headers));
    headers.push((name.trim().to_string(), value.trim().to_string()));
    Ok(args[0])
}

pub(super) fn headers_builder_add_all(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[1] => Native::Headers(src));
    let src = src.clone();
    require_payload!(mut vm, args[0] => Native::Headers(headers));
    headers.extend(src);
    Ok(args[0])
}

pub(super) fn headers_iterator(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Headers(headers));
    let headers = headers.clone();
    let mut pairs = Vec::with_capacity(headers.len());
    for (name, value) in headers {
        let name = vm.alloc_string(&name);
        let value = vm.alloc_string(&value);
        pairs.push(alloc(vm, "Lkotlin/Pair;", Native::Pair(name, value))?);
    }
    let list = list_alloc(vm, pairs)?;
    alloc(
        vm,
        "Ljava/util/Iterator;",
        Native::Iter(IterKind::List {
            list: list.as_obj(),
            idx: 0,
        }),
    )
}

pub(super) fn headers_names(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Headers(headers));
    let mut seen = std::collections::HashSet::new();
    let names: Vec<_> = headers
        .iter()
        .map(|(key, _)| key)
        .filter(|key| seen.insert(key.to_ascii_lowercase()))
        .cloned()
        .collect();
    let items = names
        .into_iter()
        .map(|name| vm.alloc_owned_string(name))
        .collect();
    set_alloc(vm, items)
}

pub(super) fn headers_to_multimap(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Headers(headers));
    let groups = http::grouped_headers(headers);
    let mut pairs = Vec::new();
    for (k, vals) in groups {
        pairs.push((vm.alloc_owned_string(k), string_list(vm, vals)?));
    }
    alloc(vm, "Ljava/util/LinkedHashMap;", Native::Map(pairs))
}

pub(super) fn headers_date(vm: &mut Vm, args: &[JValue]) -> R {
    let name = jstr(vm, args[1])?;
    require_payload!(vm, args[0] => Native::Headers(headers));
    match last_header(headers, &name)
        .as_deref()
        .and_then(cookie::expires_date)
    {
        Some(ms) => alloc(vm, "Ljava/util/Date;", Native::Date(ms)),
        None => Ok(JValue::Null),
    }
}
