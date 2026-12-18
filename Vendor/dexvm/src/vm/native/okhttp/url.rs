//! HttpUrl parsing, component access and URL builders.

use super::*;

pub(super) fn http_url_default_port(vm: &mut Vm, args: &[JValue]) -> R {
    let scheme = jstr(vm, args[args.len() - 1])?;
    Ok(JValue::Int(match scheme.as_str() {
        "http" => 80,
        "https" => 443,
        _ => -1,
    }))
}

pub(super) fn http_url_host(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::HttpUrl(url));
    let url = url.clone();
    let host = url
        .split("://")
        .nth(1)
        .and_then(|r| r.split(['/', '?']).next())
        .unwrap_or("");
    let h = host.to_string();
    Ok(vm.alloc_string(&h))
}

pub(super) fn http_url_scheme(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::HttpUrl(url));
    let url = url.clone();
    let scheme = url.split("://").next().unwrap_or("");
    let s = scheme.to_string();
    Ok(vm.alloc_string(&s))
}

pub(super) fn url_userinfo(vm: &mut Vm, receiver: JValue, password: bool) -> R {
    require_payload!(vm, receiver => Native::HttpUrl(url));
    let authority = url
        .split_once("://")
        .map_or("", |(_, s)| s.split(['/', '?', '#']).next().unwrap_or(""));
    let info = authority.rsplit_once('@').map_or("", |(s, _)| s);
    let (user, pass) = info.split_once(':').unwrap_or((info, ""));
    // Plus is literal in userinfo, unlike form-encoded query parameters.
    let bytes = form_decode(&(if password { pass } else { user }).replace('+', "%2B"));
    Ok(vm.alloc_string(&String::from_utf8_lossy(&bytes)))
}

pub(super) fn url_query_at(vm: &mut Vm, args: &[JValue], value: bool) -> R {
    require_payload!(vm, args[0] => Native::HttpUrl(url));
    let query = url
        .split('#')
        .next()
        .and_then(|s| s.split_once('?'))
        .map(|(_, q)| q);
    if args.len() == 1 {
        return Ok(JValue::Int(
            query.map_or(0, |q| q.split('&').count() as i32),
        ));
    }
    let i = args[1].as_int();
    let Some(field) = query.and_then(|s| s.split('&').nth(i as usize)) else {
        return Err(ioobe(vm, i));
    };
    let raw = match (field.split_once('='), value) {
        (Some((_, v)), true) => v,
        (Some((k, _)), false) => k,
        (None, false) => field,
        (None, true) => return Ok(JValue::Null),
    };
    let decoded = form_decode(raw);
    Ok(vm.alloc_string(&String::from_utf8_lossy(&decoded)))
}

pub(super) fn http_url_query_parameter(vm: &mut Vm, args: &[JValue]) -> R {
    let url = match payload(vm, args[0]) {
        Some(Native::HttpUrl(url)) => url.clone(),
        _ => return Ok(JValue::Null),
    };
    let Some(name) = jstr(vm, args[1]).ok() else {
        return Ok(JValue::Null);
    };
    let query = url.split('?').nth(1).unwrap_or("");
    let mut out = None;
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            if k == name.as_str() {
                out = Some(v.to_string());
                break;
            }
        }
    }
    Ok(out.map(|s| vm.alloc_string(&s)).unwrap_or(JValue::Null))
}

pub(super) fn http_url_path_segments(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::HttpUrl(url));
    let path = url
        .split("://")
        .nth(1)
        .and_then(|s| s.split(['?', '#']).next())
        .unwrap_or("");
    let path_owned = path.to_string();
    // The authority (host[:port]) precedes the first '/'; path segments
    // start after it.
    let segments = match path_owned.split_once('/') {
        Some((_, rest)) => rest
            .split('/')
            .filter(|s| !s.is_empty())
            .map(|s| vm.alloc_string(s))
            .collect::<Vec<_>>(),
        None => Vec::new(),
    };
    list_alloc(vm, segments)
}

pub(super) fn http_url_to_string(vm: &mut Vm, args: &[JValue]) -> R {
    let s = require_payload!(vm, args[0] => Native::HttpUrl(url) => url.clone());
    Ok(vm.alloc_string(&s))
}

pub(super) fn http_url_encoded_path_value(url: &str) -> &str {
    let after_authority = url.find("://").map(|index| index + 3).unwrap_or_default();
    let path_start = url[after_authority..]
        .find('/')
        .map(|index| after_authority + index);
    let suffix_start = url[after_authority..]
        .find(['?', '#'])
        .map(|index| after_authority + index)
        .unwrap_or(url.len());
    path_start
        .filter(|start| *start < suffix_start)
        .map(|start| &url[start..suffix_start])
        .unwrap_or("/")
}

pub(super) fn http_url_encoded_path(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::HttpUrl(url));
    let path = http_url_encoded_path_value(url).to_string();
    Ok(new_str(vm, &path))
}

pub(super) fn http_url_fragment(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::HttpUrl(url));
    let fragment = url
        .split_once('#')
        .map(|(_, fragment)| fragment.to_string());
    Ok(fragment
        .map(|fragment| new_str(vm, &fragment))
        .unwrap_or(JValue::Null))
}

pub(super) fn http_url_port(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::HttpUrl(url));
    let scheme = url.split("://").next().unwrap_or_default();
    let authority = url
        .split("://")
        .nth(1)
        .unwrap_or_default()
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default();
    let port = authority
        .rsplit_once(':')
        .and_then(|(_, port)| port.parse::<i32>().ok())
        .unwrap_or(if scheme.eq_ignore_ascii_case("https") {
            443
        } else {
            80
        });
    Ok(JValue::Int(port))
}

pub(super) fn okhttp_http_url_parse(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(url) = jstr(vm, args[1]).ok() else {
        return Err(npe(vm));
    };
    let url = url.trim();
    if !valid_http_url(url) {
        return Ok(JValue::Null);
    }
    alloc(
        vm,
        "Lokhttp3/HttpUrl;",
        Native::HttpUrl(okhttp_url_encode(url)),
    )
}

/// okhttp percent-encodes characters that are illegal in a raw URL when
/// parsing a string (spaces, control chars, `"`, `<`, `>`, `{}`, `|`, `\`,
/// `^`, backtick, non-ASCII). We mirror that minimally so the transport
/// layer always receives a well-formed request (e.g. search queries
/// containing spaces). Already-encoded `%XX` sequences are left untouched.
pub(super) fn okhttp_url_encode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'%' {
            let hex_ok = i + 2 < bytes.len()
                && bytes[i + 1].is_ascii_hexdigit()
                && bytes[i + 2].is_ascii_hexdigit();
            if hex_ok {
                out.push_str(&s[i..i + 3]);
                i += 3;
                continue;
            }
        }
        let raw_ok = b.is_ascii_alphanumeric()
            || matches!(
                b,
                b'-' | b'.'
                    | b'_'
                    | b'~'
                    | b':'
                    | b'/'
                    | b'?'
                    | b'#'
                    | b'['
                    | b']'
                    | b'@'
                    | b'!'
                    | b'$'
                    | b'&'
                    | b'\''
                    | b'('
                    | b')'
                    | b'*'
                    | b'+'
                    | b','
                    | b';'
                    | b'='
            );
        if raw_ok {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
        i += 1;
    }
    out
}

/// okhttp's `HttpUrl.parse` returns `null` for anything that is not a
/// well-formed URL (missing scheme, missing host, invalid characters).
pub(super) fn valid_http_url(s: &str) -> bool {
    let Some((scheme, rest)) = s.split_once("://") else {
        return false;
    };
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return false;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let hostport = authority.rsplit('@').next().unwrap_or("");
    let host = if hostport.starts_with('[') {
        hostport
            .find(']')
            .map(|end| &hostport[1..end])
            .unwrap_or("")
    } else {
        hostport.split(':').next().unwrap_or("")
    };
    !host.is_empty()
}

pub(crate) fn has_uri_scheme(uri: &str) -> bool {
    uri.split_once(':').is_some_and(|(scheme, _)| {
        scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    })
}

pub(crate) fn http_resolve(base: &str, link: &str) -> String {
    if has_uri_scheme(link) {
        return normalize_dot_segments(link);
    }
    let Some((scheme, authority, path, suffix)) = http_url_parts(base) else {
        return link.to_string();
    };
    if link.starts_with("//") {
        return normalize_dot_segments(&format!("{scheme}:{link}"));
    }
    let origin = format!("{scheme}://{authority}");
    if link.is_empty() {
        return base.to_string();
    }
    if link.starts_with('?') {
        return format!("{origin}{path}{link}");
    }
    if link.starts_with('#') {
        return format!(
            "{origin}{path}{}{link}",
            suffix.split('#').next().unwrap_or("")
        );
    }
    let joined = if link.starts_with('/') {
        format!("{origin}{link}")
    } else {
        let dir = path.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
        format!("{origin}{dir}/{link}")
    };
    normalize_dot_segments(&joined)
}

pub(super) fn http_url_host_opt(vm: &Vm, v: JValue) -> Option<String> {
    let url = match payload(vm, v) {
        Some(Native::HttpUrl(url)) => url.clone(),
        _ => return None,
    };
    Some(
        url.split("://")
            .nth(1)?
            .split(['/', '?', '#'])
            .next()
            .unwrap_or("")
            .to_string(),
    )
}

pub(super) fn http_url_query_parameter_names(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::HttpUrl(url));
    let url = url.clone();
    let query = url
        .split_once('?')
        .map(|(_, q)| q.split('#').next().unwrap_or(""))
        .unwrap_or("");
    let mut names = Vec::new();
    let mut seen = Vec::new();
    for (k, _) in query_pairs(query) {
        if !seen.contains(&k) {
            seen.push(k.clone());
            names.push(vm.alloc_string(&k));
        }
    }
    set_alloc(vm, names)
}

pub(super) fn http_url_query_parameter_values(vm: &mut Vm, args: &[JValue]) -> R {
    let name = match jstr(vm, args[1]) {
        Ok(name) => name,
        Err(_) => return list_alloc(vm, Vec::new()),
    };
    require_payload!(vm, args[0] => Native::HttpUrl(url));
    let url = url.clone();
    let query = url
        .split_once('?')
        .map(|(_, q)| q.split('#').next().unwrap_or(""))
        .unwrap_or("");
    let values: Vec<JValue> = query_pairs(query)
        .into_iter()
        .filter(|(k, _)| k == &name)
        .map(|(_, v)| vm.alloc_string(&v))
        .collect();
    list_alloc(vm, values)
}

pub(super) fn http_url_path_size(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::HttpUrl(url));
    let count = http_url_encoded_path_value(url)
        .trim_start_matches('/')
        .split('/')
        .filter(|s| !s.is_empty())
        .count();
    Ok(JValue::Int(count as i32))
}

pub(super) fn http_url_encoded_query(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::HttpUrl(url));
    let url = url.clone();
    let query = url
        .split_once('?')
        .map(|(_, q)| q.split('#').next().unwrap_or(""))
        .unwrap_or("")
        .to_string();
    Ok(vm.alloc_string(&query))
}

pub(super) fn http_url_resolve(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::HttpUrl(base));
    let base = base.clone();
    let link = match jstr(vm, args[1]) {
        Ok(link) => link,
        Err(_) => return Ok(JValue::Null),
    };
    let resolved = http_resolve(&base, &link);
    alloc(vm, "Lokhttp3/HttpUrl;", Native::HttpUrl(resolved))
}

pub(super) fn http_url_new_builder_string(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::HttpUrl(base));
    let base = base.clone();
    let link = match jstr(vm, args[1]) {
        Ok(link) => link,
        Err(_) => return Err(npe(vm)),
    };
    let resolved = http_resolve(&base, &link);
    alloc(vm, "Lokhttp3/HttpUrl$Builder;", Native::HttpUrl(resolved))
}

pub(super) fn http_url_encoded_fragment(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::HttpUrl(url));
    let fragment = url
        .split_once('#')
        .map(|(_, fragment)| fragment.to_string());
    Ok(fragment
        .map(|fragment| new_str(vm, &fragment))
        .unwrap_or(JValue::Null))
}

pub(super) fn http_url_is_https(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::HttpUrl(url));
    let url = url.clone();
    Ok(JValue::Int(i32::from(url.starts_with("https://"))))
}

pub(super) fn http_url_query(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::HttpUrl(url));
    let query = url
        .split_once('?')
        .map(|(_, q)| q.split('#').next().unwrap_or("").to_string())
        .unwrap_or_default();
    if query.is_empty() {
        Ok(JValue::Null)
    } else {
        Ok(vm.alloc_string(&query))
    }
}

fn normalize_dot_segments(url: &str) -> String {
    let Some((scheme, authority, path, suffix)) = http_url_parts(url) else {
        return url.to_string();
    };
    if path.is_empty() {
        return url.to_string();
    }
    let mut segments = Vec::new();
    let mut components = path
        .strip_prefix('/')
        .unwrap_or(&path)
        .split('/')
        .peekable();
    while let Some(segment) = components.next() {
        match segment {
            "." | ".." => {
                if segment == ".." {
                    segments.pop();
                }
                if components.peek().is_none() {
                    segments.push("");
                }
            }
            part => segments.push(part),
        }
    }
    format!("{scheme}://{authority}/{}{suffix}", segments.join("/"))
}

pub(super) fn query_pairs(query: &str) -> Vec<(String, String)> {
    query
        .split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| match pair.split_once('=') {
            Some((k, v)) => (k.to_string(), v.to_string()),
            None => (pair.to_string(), String::new()),
        })
        .collect()
}

pub(super) fn split_query_fragment(suffix: &str) -> (String, String) {
    let index = suffix.find('#').unwrap_or(suffix.len());
    let (query, fragment) = suffix.split_at(index);
    (
        query.strip_prefix('?').unwrap_or("").to_string(),
        fragment.to_string(),
    )
}

pub(super) fn append_raw_path_segment(url: &mut String, segment: &str) {
    let suffix_at = url.find(['?', '#']).unwrap_or(url.len());
    let suffix = url.split_off(suffix_at);
    if !url.ends_with('/') {
        url.push('/');
    }
    url.push_str(segment);
    url.push_str(&suffix);
}
