//! Android URI parsing, query handling, and builder state.

use super::{intent::existing_native, *};

/// Percent-encode like `Uri.encode`: everything but letters, digits and
/// `-_.!~*'()` becomes %XX.
pub(super) fn uri_encode_impl(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for &b in s.as_bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(percent_encoding::percent_encode_byte(b));
        }
    }
    out
}

pub(crate) fn percent_decode(s: &str) -> String {
    percent_encoding::percent_decode_str(s)
        .decode_utf8_lossy()
        .into_owned()
}

pub(super) fn uri_string_of(vm: &mut Vm, v: JValue) -> Result<String, NatErr> {
    require_payload!(vm, v => Native::URI(s));
    Ok(s.clone())
}

/// Mutable access to a `Uri$Builder`'s accumulated string; fresh objects
/// (plain `new-instance`) get an empty payload on first use.
fn uri_builder_mut(vm: &mut Vm, v: JValue) -> Result<&mut Native, NatErr> {
    if !matches!(payload(vm, v), Some(Native::URI(_))) {
        let JValue::Obj(id) = v else {
            return Err(npe(vm));
        };
        let Some(object) = vm.arena.get_mut(id) else {
            return Err(npe(vm));
        };
        object.native = Some(Native::URI(String::new()));
    }
    existing_native(vm, v)
}

pub(super) fn uri_builder_append_query(vm: &mut Vm, args: &[JValue]) -> R {
    let key = uri_encode_impl(&jstr(vm, args[1])?);
    let value = uri_encode_impl(&jstr(vm, args[2])?);
    let Native::URI(s) = uri_builder_mut(vm, args[0])? else {
        unreachable!("payload installed by uri_builder_mut")
    };
    if s.contains('?') {
        s.push('&');
    } else {
        s.push('?');
    }
    s.push_str(&key);
    s.push('=');
    s.push_str(&value);
    Ok(args[0])
}

pub(super) fn uri_builder_append_segment(vm: &mut Vm, args: &[JValue], encoded: bool) -> R {
    let segment = jstr(vm, args[1])?;
    let segment = if encoded {
        segment
    } else {
        uri_encode_impl(&segment)
    };
    let Native::URI(s) = uri_builder_mut(vm, args[0])? else {
        unreachable!("payload installed by uri_builder_mut")
    };
    if !s.is_empty() && !s.ends_with('/') {
        s.push('/');
    }
    s.push_str(&segment);
    Ok(args[0])
}

pub(super) fn uri_builder_fragment(vm: &mut Vm, args: &[JValue]) -> R {
    let fragment = uri_encode_impl(&jstr(vm, args[1])?);
    let Native::URI(s) = uri_builder_mut(vm, args[0])? else {
        unreachable!("payload installed by uri_builder_mut")
    };
    if let Some(idx) = s.find('#') {
        s.truncate(idx);
    }
    s.push('#');
    s.push_str(&fragment);
    Ok(args[0])
}

/// `Uri.parse(String) -> Uri`.
pub(super) fn uri_parse(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    alloc(vm, "Landroid/net/Uri;", Native::URI(s))
}

pub(super) fn uri_decode(vm: &mut Vm, args: &[JValue]) -> R {
    if args[0].is_null_ref() {
        return Ok(JValue::Null);
    }
    let text = jstr(vm, args[0])?;
    Ok(vm.alloc_owned_string(percent_decode(&text)))
}

pub(super) fn uri_from_file(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::File { path });
    let encoded = path
        .split('/')
        .map(uri_encode_impl)
        .collect::<Vec<_>>()
        .join("/");
    let prefix = if encoded.starts_with('/') {
        "file://"
    } else {
        "file:///"
    };
    alloc(
        vm,
        "Landroid/net/Uri;",
        Native::URI(format!("{prefix}{encoded}")),
    )
}

pub(super) struct UriParts {
    host: Option<String>,
    pub(super) path: String,
    pub(super) query: Option<String>,
}

pub(super) fn uri_parts_of(vm: &mut Vm, v: JValue) -> Result<UriParts, NatErr> {
    let s = uri_string_of(vm, v)?;
    let before_fragment = s.split_once('#').map_or(&*s, |(a, _)| a);
    let (before_query, query) = match before_fragment.split_once('?') {
        Some((a, b)) => (a, Some(b.to_string())),
        None => (before_fragment, None),
    };
    let rest = before_query
        .split_once(':')
        .map_or(before_query, |(_, b)| b);
    let (host, path) = match rest.strip_prefix("//") {
        Some(r) => match r.split_once('/') {
            Some((h, p)) => (Some(h.to_string()), format!("/{p}")),
            None => (Some(r.to_string()), String::new()),
        },
        None => (None, rest.to_string()),
    };
    Ok(UriParts { host, path, query })
}

pub(super) fn uri_get_scheme(vm: &mut Vm, args: &[JValue]) -> R {
    let source = uri_string_of(vm, args[0])?;
    match source.split_once(':') {
        Some((scheme, _)) if !scheme.contains(['/', '?', '#']) => Ok(new_str(vm, scheme)),
        _ => Ok(JValue::Null),
    }
}

pub(super) fn uri_get_host(vm: &mut Vm, args: &[JValue]) -> R {
    match uri_parts_of(vm, args[0])?.host {
        Some(host) => Ok(new_str(vm, &host)),
        None => Ok(JValue::Null),
    }
}

pub(super) fn uri_get_encoded_query(vm: &mut Vm, args: &[JValue]) -> R {
    match uri_parts_of(vm, args[0])?.query {
        Some(query) => Ok(new_str(vm, &query)),
        None => Ok(JValue::Null),
    }
}

pub(super) fn uri_get_query_parameter(vm: &mut Vm, args: &[JValue]) -> R {
    let uri = uri_string_of(vm, args[0])?;
    if uri
        .split_once(':')
        .is_some_and(|(_, rest)| !rest.starts_with('/'))
    {
        return Err(uoe(vm, "query parameters require a hierarchical URI"));
    }
    if args[1].is_null_ref() {
        return Err(npe(vm));
    }
    let key = uri_encode_impl(&jstr(vm, args[1])?);
    let Some(query) = uri_parts_of(vm, args[0])?
        .query
        .filter(|value| !value.is_empty())
    else {
        return Ok(JValue::Null);
    };
    for pair in query.split('&') {
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        if name == key {
            return Ok(new_str(vm, &percent_decode(&value.replace('+', " "))));
        }
    }
    Ok(JValue::Null)
}
