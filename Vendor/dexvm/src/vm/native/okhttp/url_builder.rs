//! Mutation methods for the guest HttpUrl builder.

use super::*;

pub(super) fn http_url_builder_init(vm: &mut Vm, args: &[JValue]) -> R {
    // Keep an empty scheme and authority until the caller supplies both.
    vm.arena.objects[args[0].as_obj() as usize].native = Some(Native::HttpUrl(":///".into()));
    Ok(JValue::Null)
}

pub(super) fn okhttp_http_url_new_builder(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::HttpUrl(url));
    alloc(
        vm,
        "Lokhttp3/HttpUrl$Builder;",
        Native::HttpUrl(url.clone()),
    )
}

// DEX const/4 zero represents null in a reference slot, not the string "0".
fn nullable_url_string(vm: &mut Vm, value: JValue) -> Result<Option<String>, NatErr> {
    if value.is_null_ref() {
        Ok(None)
    } else {
        jstr(vm, value).map(Some)
    }
}

pub(super) fn okhttp_http_url_builder_add_query(vm: &mut Vm, args: &[JValue]) -> R {
    let name = jstr(vm, args[1])?;
    let value = nullable_url_string(vm, args[2])?;
    require_payload!(mut vm, args[0] => Native::HttpUrl(url));
    let fragment = url.split_off(url.find('#').unwrap_or(url.len()));
    url.push(if url.contains('?') { '&' } else { '?' });
    url.push_str(&name);
    if let Some(value) = value {
        url.push('=');
        url.push_str(&value);
    }
    url.push_str(&fragment);
    Ok(args[0])
}

fn encode_path_segment(segment: &str) -> String {
    let mut encoded = String::with_capacity(segment.len());
    for byte in segment.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~!$&'()*+,;=:@".contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            use std::fmt::Write as _;
            write!(encoded, "%{byte:02X}").expect("writing to String cannot fail");
        }
    }
    encoded
}

fn append_path_segment(url: &mut String, segment: &str) {
    let suffix_at = url.find(['?', '#']).unwrap_or(url.len());
    let suffix = url.split_off(suffix_at);
    if !url.ends_with('/') {
        url.push('/');
    }
    url.push_str(&encode_path_segment(segment));
    url.push_str(&suffix);
}

pub(super) fn okhttp_http_url_builder_add_path_segment(vm: &mut Vm, args: &[JValue]) -> R {
    let segment = jstr(vm, args[1])?;
    require_payload!(mut vm, args[0] => Native::HttpUrl(url));
    append_path_segment(url, &segment);
    Ok(args[0])
}

pub(super) fn okhttp_http_url_builder_add_path_segments(vm: &mut Vm, args: &[JValue]) -> R {
    let path = jstr(vm, args[1])?;
    require_payload!(mut vm, args[0] => Native::HttpUrl(url));
    for segment in path.split(['/', '\\']) {
        append_path_segment(url, segment);
    }
    Ok(args[0])
}

pub(super) fn okhttp_http_url_builder_set_path_segment(vm: &mut Vm, args: &[JValue]) -> R {
    let index = int_of(vm, args[1]);
    let segment = jstr(vm, args[2])?;
    if index < 0 {
        return Err(iae(vm, "unexpected path segment index"));
    }
    require_payload!(mut vm, args[0] => Native::HttpUrl(url));
    let suffix_at = url.find(['?', '#']).unwrap_or(url.len());
    let suffix = url[suffix_at..].to_string();
    let prefix_end = url
        .find("://")
        .map(|scheme| scheme + 3)
        .and_then(|start| url[start..].find('/').map(|slash| start + slash))
        .unwrap_or(suffix_at);
    let prefix = url[..prefix_end].to_string();
    let mut segments: Vec<String> = http_url_encoded_path_value(url)
        .trim_start_matches('/')
        .split('/')
        .map(str::to_string)
        .collect();
    let Some(slot) = segments.get_mut(index as usize) else {
        return Err(iae(vm, "unexpected path segment index"));
    };
    *slot = encode_path_segment(&segment);
    *url = format!("{prefix}/{}{suffix}", segments.join("/"));
    Ok(args[0])
}

pub(super) fn okhttp_http_url_builder_fragment(vm: &mut Vm, args: &[JValue]) -> R {
    let fragment = nullable_url_string(vm, args[1])?;
    require_payload!(mut vm, args[0] => Native::HttpUrl(url));
    if let Some(index) = url.find('#') {
        url.truncate(index);
    }
    if let Some(fragment) = fragment {
        url.push('#');
        url.push_str(&fragment.replace(' ', "%20"));
    }
    Ok(args[0])
}

pub(super) fn okhttp_http_url_builder_build(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::HttpUrl(url));
    if !valid_http_url(url) {
        return Err(NatErr::Throw(vm.throwable_of(
            "Ljava/lang/IllegalStateException;",
            "invalid or incomplete HTTP URL",
        )));
    }
    alloc(vm, "Lokhttp3/HttpUrl;", Native::HttpUrl(url.clone()))
}

pub(super) fn okhttp_http_url_builder_set_query(vm: &mut Vm, args: &[JValue]) -> R {
    http_url_builder_remove_all_query_parameters(vm, args)?;
    okhttp_http_url_builder_add_query(vm, args)
}

pub(super) fn okhttp_http_url_builder_to_string(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::HttpUrl(url));
    let s = url.clone();
    Ok(vm.alloc_string(&s))
}

pub(super) fn http_url_builder_scheme(vm: &mut Vm, args: &[JValue]) -> R {
    let scheme = jstr(vm, args[1])?;
    if scheme != "http" && scheme != "https" {
        return Err(iae(vm, "unexpected scheme"));
    }
    require_payload!(mut vm, args[0] => Native::HttpUrl(url));
    if let Some(end) = url.find("://") {
        url.replace_range(..end, &scheme);
    }
    Ok(args[0])
}

pub(super) fn http_url_builder_host(vm: &mut Vm, args: &[JValue]) -> R {
    let host = jstr(vm, args[1])?;
    require_payload!(mut vm, args[0] => Native::HttpUrl(url));
    let Some((scheme, authority, path, suffix)) = http_url_parts(url) else {
        return Err(iae(vm, "unexpected url"));
    };
    let port = authority
        .rsplit_once(':')
        .map(|(_, p)| format!(":{p}"))
        .unwrap_or_default();
    *url = format!("{scheme}://{host}{port}{path}{suffix}");
    Ok(args[0])
}

pub(super) fn http_url_builder_port(vm: &mut Vm, args: &[JValue]) -> R {
    let port = int_of(vm, args[1]);
    require_payload!(mut vm, args[0] => Native::HttpUrl(url));
    let Some((scheme, authority, path, suffix)) = http_url_parts(url) else {
        return Err(iae(vm, "unexpected url"));
    };
    let host = authority
        .split(':')
        .next()
        .unwrap_or(&authority)
        .to_string();
    *url = format!("{scheme}://{host}:{port}{path}{suffix}");
    Ok(args[0])
}

fn http_url_builder_set_query_impl(vm: &mut Vm, args: &[JValue]) -> R {
    let new_query = nullable_url_string(vm, args[1])?;
    require_payload!(mut vm, args[0] => Native::HttpUrl(url));
    let Some((scheme, authority, path, suffix)) = http_url_parts(url) else {
        return Err(iae(vm, "unexpected url"));
    };
    let (_, fragment) = split_query_fragment(&suffix);
    let query = new_query.map(|q| format!("?{q}")).unwrap_or_default();
    *url = format!("{scheme}://{authority}{path}{query}{fragment}");
    Ok(args[0])
}

pub(super) fn http_url_builder_query(vm: &mut Vm, args: &[JValue]) -> R {
    http_url_builder_set_query_impl(vm, args)
}

pub(super) fn http_url_builder_encoded_query(vm: &mut Vm, args: &[JValue]) -> R {
    http_url_builder_set_query_impl(vm, args)
}

pub(super) fn http_url_builder_remove_all_query_parameters(vm: &mut Vm, args: &[JValue]) -> R {
    let name = jstr(vm, args[1])?;
    require_payload!(mut vm, args[0] => Native::HttpUrl(url));
    let Some((scheme, authority, path, suffix)) = http_url_parts(url) else {
        return Err(iae(vm, "unexpected url"));
    };
    let (query, fragment) = split_query_fragment(&suffix);
    // Keep unrelated fields byte-for-byte, including bare flags and signed values.
    let kept = query
        .split('&')
        .filter(|pair| pair.split_once('=').map_or(*pair, |(key, _)| key) != name)
        .collect::<Vec<_>>()
        .join("&");
    let separator = if kept.is_empty() { "" } else { "?" };
    *url = format!("{scheme}://{authority}{path}{separator}{kept}{fragment}");
    Ok(args[0])
}

pub(super) fn http_url_builder_set_encoded_query_parameter(vm: &mut Vm, args: &[JValue]) -> R {
    okhttp_http_url_builder_set_query(vm, args)
}

pub(super) fn http_url_builder_encoded_path(vm: &mut Vm, args: &[JValue]) -> R {
    let path = jstr(vm, args[1])?;
    if !path.is_empty() && !path.starts_with('/') {
        return Err(iae(vm, format!("unexpected path: {path}")));
    }
    require_payload!(mut vm, args[0] => Native::HttpUrl(url));
    let Some((scheme, authority, _, suffix)) = http_url_parts(url) else {
        return Err(iae(vm, "unexpected url"));
    };
    *url = format!("{scheme}://{authority}{path}{suffix}");
    Ok(args[0])
}

pub(super) fn http_url_builder_add_encoded_path_segment(vm: &mut Vm, args: &[JValue]) -> R {
    let segment = jstr(vm, args[1])?;
    require_payload!(mut vm, args[0] => Native::HttpUrl(url));
    append_raw_path_segment(url, &segment);
    Ok(args[0])
}

pub(super) fn http_url_builder_add_encoded_path_segments(vm: &mut Vm, args: &[JValue]) -> R {
    let path = jstr(vm, args[1])?;
    require_payload!(mut vm, args[0] => Native::HttpUrl(url));
    for segment in path.split(['/', '\\']) {
        append_raw_path_segment(url, segment);
    }
    Ok(args[0])
}

pub(super) fn http_url_builder_remove_path_segment(vm: &mut Vm, args: &[JValue]) -> R {
    let index = int_of(vm, args[1]);
    if index < 0 {
        return Err(iae(vm, "unexpected path segment index"));
    }
    require_payload!(mut vm, args[0] => Native::HttpUrl(url));
    let Some((scheme, authority, path, suffix)) = http_url_parts(url) else {
        return Err(iae(vm, "unexpected url"));
    };
    let mut segments: Vec<String> = path
        .trim_start_matches('/')
        .split('/')
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    if index as usize >= segments.len() {
        return Err(iae(vm, "unexpected path segment index"));
    }
    segments.remove(index as usize);
    let new_path = if segments.is_empty() {
        String::new()
    } else {
        format!("/{}", segments.join("/"))
    };
    *url = format!("{scheme}://{authority}{new_path}{suffix}");
    Ok(args[0])
}
