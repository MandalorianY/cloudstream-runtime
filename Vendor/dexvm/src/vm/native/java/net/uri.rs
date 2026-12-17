//! java.net.URI host shims.

use crate::vm::native::*;

fn scheme(value: &str) -> Option<&str> {
    let (scheme, _) = value.split_once(':')?;
    (scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')))
    .then_some(scheme)
}

fn get_scheme(vm: &mut Vm, args: &[JValue]) -> R {
    let value = text(vm, args)?;
    Ok(scheme(&value).map_or(JValue::Null, |scheme| new_str(vm, scheme)))
}

fn is_absolute(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(JValue::Int(i32::from(!matches!(
        get_scheme(vm, args)?,
        JValue::Null
    ))))
}

fn init(vm: &mut Vm, args: &[JValue]) -> R {
    let value = jstr(vm, args[1])?;
    vm.arena.objects[args[0].as_obj() as usize].native = Some(Native::URI(value));
    Ok(JValue::Null)
}

fn quote_component(output: &mut String, value: &str, extra: &str) {
    quote(output, value, extra, true);
}

fn quote(output: &mut String, value: &str, extra: &str, allow_at: bool) {
    use std::fmt::Write;
    for character in value.chars() {
        if character.is_ascii_alphanumeric()
            || "-_.!~*'();:&=+$,".contains(character)
            || (allow_at && character == '@')
            || extra.contains(character)
            || (!character.is_ascii() && !character.is_control() && !character.is_whitespace())
        {
            output.push(character);
        } else {
            for byte in character.encode_utf8(&mut [0; 4]).bytes() {
                let _ = write!(output, "%{byte:02X}");
            }
        }
    }
}

fn init_components(vm: &mut Vm, args: &[JValue]) -> R {
    let mut optional = |value: JValue| (!value.is_null_ref()).then(|| jstr(vm, value)).transpose();
    let scheme_value = optional(args[1])?;
    let split_host = args.len() == 8;
    let tail = args.len() - 3;
    let path = optional(args[tail])?.unwrap_or_default();
    let query = optional(args[tail + 1])?;
    let fragment = optional(args[tail + 2])?;
    let authority = if split_host {
        let user = optional(args[2])?;
        let host = optional(args[3])?;
        let port = args[4].as_int();
        if let Some(host) = host {
            let mut auth = String::new();
            if let Some(user) = user {
                quote(&mut auth, &user, "", false);
                auth.push('@');
            }
            if host.is_empty()
                || host.contains(['/', '?', '#', '@'])
                || host.contains(char::is_whitespace)
                || port < -1
            {
                return Err(guest_exception(
                    vm,
                    "Ljava/net/URISyntaxException;",
                    "invalid server authority",
                ));
            }
            if host.contains(':') {
                let address = host
                    .strip_prefix('[')
                    .and_then(|v| v.strip_suffix(']'))
                    .unwrap_or(&host);
                if address
                    .split('%')
                    .next()
                    .unwrap_or("")
                    .parse::<std::net::Ipv6Addr>()
                    .is_err()
                {
                    return Err(guest_exception(
                        vm,
                        "Ljava/net/URISyntaxException;",
                        "invalid IPv6 host",
                    ));
                }
                auth.push('[');
                auth.push_str(address);
                auth.push(']');
            } else {
                auth.push_str(&host);
            }
            if port >= 0 {
                auth.push(':');
                auth.push_str(&port.to_string());
            }
            Some(auth)
        } else {
            None
        }
    } else {
        optional(args[2])?
    };
    let mut value = String::new();
    if let Some(value_scheme) = scheme_value {
        value.push_str(&value_scheme);
        value.push(':');
        if scheme(&value) != Some(value_scheme.as_str())
            || (!path.is_empty() && !path.starts_with('/'))
            || (authority.is_none() && path.is_empty() && query.is_none())
        {
            return Err(guest_exception(
                vm,
                "Ljava/net/URISyntaxException;",
                "Invalid absolute URI components",
            ));
        }
    }
    if let Some(authority) = authority {
        value.push_str("//");
        if split_host {
            value.push_str(&authority);
        } else {
            quote_component(&mut value, &authority, "[]");
        }
    }
    quote_component(&mut value, &path, "/");
    if let Some(query) = query {
        value.push('?');
        quote_component(&mut value, &query, "/?[]");
    }
    if let Some(fragment) = fragment {
        value.push('#');
        quote_component(&mut value, &fragment, "/?[]");
    }
    vm.arena.objects[args[0].as_obj() as usize].native = Some(Native::URI(value));
    Ok(JValue::Null)
}

fn authority(value: &str) -> Option<&str> {
    let remainder = value
        .strip_prefix("//")
        .or_else(|| value.get(scheme(value)?.len() + 1..)?.strip_prefix("//"))?;
    Some(remainder.split(['/', '?', '#']).next().unwrap_or(""))
}
fn text(vm: &mut Vm, args: &[JValue]) -> Result<String, NatErr> {
    require_payload!(vm, args[0] => Native::URI(v));
    Ok(v.clone())
}
fn get_host(vm: &mut Vm, args: &[JValue]) -> R {
    let value = text(vm, args)?;
    let Some(auth) = authority(&value) else {
        return Ok(JValue::Null);
    };
    let hostport = auth.rsplit('@').next().unwrap_or("");
    let host = if hostport.starts_with('[') {
        hostport.find(']').map(|i| &hostport[..=i]).unwrap_or("")
    } else {
        hostport.split(':').next().unwrap_or("")
    };
    if host.is_empty() {
        Ok(JValue::Null)
    } else {
        Ok(new_str(vm, host))
    }
}
fn get_user_info(vm: &mut Vm, args: &[JValue]) -> R {
    let value = text(vm, args)?;
    match authority(&value).and_then(|s| s.rsplit_once('@').map(|(u, _)| u)) {
        Some(v) => Ok(new_str(vm, v)),
        None => Ok(JValue::Null),
    }
}
fn get_path(vm: &mut Vm, args: &[JValue]) -> R {
    let value = text(vm, args)?;
    let path = if let Some(auth) = authority(&value) {
        let start = scheme(&value).map_or(0, |name| name.len() + 1) + 2 + auth.len();
        &value[start..]
    } else {
        value.split_once(':').map(|(_, p)| p).unwrap_or(&value)
    };
    Ok(new_str(vm, path.split(['?', '#']).next().unwrap_or("")))
}
fn get_port(vm: &mut Vm, args: &[JValue]) -> R {
    let value = text(vm, args)?;
    let port = authority(&value)
        .and_then(|a| a.rsplit('@').next())
        .and_then(|h| {
            if h.starts_with('[') {
                h.split_once(']').and_then(|(_, p)| p.strip_prefix(':'))
            } else {
                h.split_once(':').map(|(_, p)| p)
            }
        })
        .and_then(|p| p.parse::<i32>().ok())
        .unwrap_or(-1);
    Ok(JValue::Int(port))
}
fn get_query(vm: &mut Vm, args: &[JValue]) -> R {
    let value = text(vm, args)?;
    match value
        .split('#')
        .next()
        .and_then(|v| v.split_once('?').map(|(_, q)| q))
    {
        Some(q) => Ok(new_str(vm, q)),
        None => Ok(JValue::Null),
    }
}
fn get_fragment(vm: &mut Vm, args: &[JValue]) -> R {
    let value = text(vm, args)?;
    match value.split_once('#') {
        Some((_, q)) => Ok(new_str(vm, q)),
        None => Ok(JValue::Null),
    }
}
fn get_decoded_fragment(vm: &mut Vm, args: &[JValue]) -> R {
    let value = get_fragment(vm, args)?;
    decode_component(vm, value)
}
fn decode_component(vm: &mut Vm, value: JValue) -> R {
    if matches!(value, JValue::Null) {
        return Ok(value);
    }
    let input = jstr(vm, value)?;
    let decoded = percent_encoding::percent_decode_str(&input).decode_utf8_lossy();
    Ok(new_str(vm, &decoded))
}
fn get_authority(vm: &mut Vm, args: &[JValue]) -> R {
    let value = text(vm, args)?;
    match authority(&value).filter(|value| !value.is_empty()) {
        Some(v) => Ok(new_str(vm, v)),
        None => Ok(JValue::Null),
    }
}
#[cfg(feature = "okhttp")]
fn resolve(vm: &mut Vm, args: &[JValue]) -> R {
    let base = text(vm, args)?;
    let link = match payload(vm, args[1]) {
        Some(Native::URI(value)) => value.clone(),
        _ => jstr(vm, args[1])?,
    };
    let resolved = crate::vm::native::okhttp::http_resolve(&base, &link);
    alloc(vm, "Ljava/net/URI;", Native::URI(resolved))
}

// Operate on raw path segments, not decoded URL components. Unlike a browser,
// java.net.URI retains unmatched parent segments even on absolute paths.
fn normalized(value: &str) -> String {
    let start = scheme(value).map_or(0, |name| name.len() + 1);
    if start != 0 && !value[start..].starts_with('/') {
        return value.to_owned();
    }
    let authority = authority(value);
    let offset = start + authority.map_or(0, |host| host.len() + 2);
    let rest = &value[offset..];
    let end = rest.find(['?', '#']).unwrap_or(rest.len());
    let path = &rest[..end];
    let mut parts = Vec::new();
    let mut trailing = false;
    for segment in path.split('/') {
        trailing = match segment {
            "" | "." => true,
            ".." if parts.last().is_some_and(|p| *p != "..") => {
                parts.pop();
                true
            }
            _ => {
                parts.push(segment);
                false
            }
        };
    }
    let mut result = String::new();
    if path.starts_with('/') {
        result.push('/');
    } else if parts.first().is_some_and(|part| part.contains(':')) {
        result.push_str("./");
    }
    result.push_str(&parts.join("/"));
    if trailing && !parts.is_empty() {
        result.push('/');
    }
    if path == result {
        return value.to_owned();
    }
    let prefix = if authority == Some("") { start } else { offset };
    format!("{}{}{}", &value[..prefix], result, &rest[end..])
}

fn normalize(vm: &mut Vm, args: &[JValue]) -> R {
    let value = text(vm, args)?;
    let result = normalized(&value);
    if value == result {
        return Ok(args[0]);
    }
    alloc(vm, "Ljava/net/URI;", Native::URI(result))
}

fn to_ascii_string(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::URI(value));
    let value = value.clone();
    Ok(new_str(vm, &value))
}

fn url_file(vm: &mut Vm, args: &[JValue]) -> R {
    let value = text(vm, args)?;
    let start = scheme(&value).map_or(0, |name| name.len() + 1)
        + authority(&value).map_or(0, |auth| auth.len() + 2);
    Ok(new_str(vm, value[start..].split('#').next().unwrap_or("")))
}

fn url_to_uri(vm: &mut Vm, args: &[JValue]) -> R {
    let value = text(vm, args)?;
    if value.contains(char::is_whitespace) || value.contains(char::is_control) {
        return Err(guest_exception(
            vm,
            "Ljava/net/URISyntaxException;",
            "invalid URL characters",
        ));
    }
    alloc(vm, "Ljava/net/URI;", Native::URI(value))
}

#[cfg(feature = "okhttp")]
fn url_relative(vm: &mut Vm, args: &[JValue]) -> R {
    let link = jstr(vm, args[2])?;
    let resolved = if args[1].is_null_ref() {
        link
    } else {
        let base = text(vm, &args[1..])?;
        crate::vm::native::okhttp::http_resolve(&base, &link)
    };
    if scheme(&resolved).is_none() {
        return Err(guest_exception(
            vm,
            "Ljava/net/MalformedURLException;",
            "missing protocol",
        ));
    }
    vm.arena.objects[args[0].as_obj() as usize].native = Some(Native::URI(resolved));
    Ok(JValue::Null)
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/net/URI;"]
        instance "<init>" "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;ILjava/lang/String;Ljava/lang/String;Ljava/lang/String;)V" => init_components;
        #[cfg(feature = "okhttp")]
        instance "resolve" "(Ljava/net/URI;)Ljava/net/URI;" => resolve;
    ["Ljava/net/URL;"]
        #[cfg(feature = "okhttp")]
        instance "<init>" "(Ljava/net/URL;Ljava/lang/String;)V" => url_relative;
        instance "getProtocol" "()Ljava/lang/String;" => get_scheme;
        instance "getHost" "()Ljava/lang/String;" => |vm, args| {
            let host = get_host(vm, args)?;
            Ok(if host.is_null_ref() { new_str(vm, "") } else { host })
        };
        instance "getPath" "()Ljava/lang/String;" => get_path;
        instance "getFile" "()Ljava/lang/String;" => url_file;
        instance "getPort" "()I" => get_port;
        instance "getQuery" "()Ljava/lang/String;" => get_query;
        instance "getRef" "()Ljava/lang/String;" => get_fragment;
        instance "getAuthority" "()Ljava/lang/String;" => get_authority;
        instance "getUserInfo" "()Ljava/lang/String;" => get_user_info;
        instance "toExternalForm" "()Ljava/lang/String;" => to_ascii_string;
        instance "toString" "()Ljava/lang/String;" => to_ascii_string;
        instance "toURI" "()Ljava/net/URI;" => url_to_uri;
    ["Ljava/net/URI;"]
        static "create" "(Ljava/lang/String;)Ljava/net/URI;" => |vm,a| {
            let value = jstr(vm,a[0])?;
            if value.contains([' ', '\t', '\n', '\r']) || value.match_indices('%').any(|(i,_)| {
                !value.as_bytes().get(i+1..i+3).is_some_and(|s| s.iter().all(u8::is_ascii_hexdigit))
            }) { return Err(iae(vm,"invalid URI")); }
            alloc(vm,"Ljava/net/URI;",Native::URI(value))
        };
        instance "getSchemeSpecificPart" "()Ljava/lang/String;" => |vm,a| {
            let raw = text(vm,a)?;
            let start = scheme(&raw).map_or(0, |s| s.len()+1);
            let part = new_str(vm, raw[start..].split('#').next().unwrap_or_default());
            decode_component(vm,part)
        };
        instance "normalize" "()Ljava/net/URI;" => normalize;
        instance "isAbsolute" "()Z" => is_absolute;
        instance "getFragment" "()Ljava/lang/String;" => get_decoded_fragment;
        instance "getQuery" "()Ljava/lang/String;" => |vm, args| {
            let value = get_query(vm, args)?;
            decode_component(vm, value)
        };
        #[cfg(feature = "okhttp")]
        instance "resolve" "(Ljava/lang/String;)Ljava/net/URI;" => resolve;
    ["Landroid/net/Uri;"]
        instance "getEncodedFragment" "()Ljava/lang/String;" => get_fragment;
        instance "getPort" "()I" => get_port;
    ["Ljava/net/URI;"]
        instance "getPort" "()I" => get_port;
        instance "getRawQuery" "()Ljava/lang/String;" => get_query;
        instance "getRawFragment" "()Ljava/lang/String;" => get_fragment;
        instance "getAuthority" "()Ljava/lang/String;" => |vm, args| {
            let value = get_authority(vm, args)?;
            decode_component(vm, value)
        };
        instance "getRawAuthority" "()Ljava/lang/String;" => get_authority;
        instance "getRawPath" "()Ljava/lang/String;" => get_path;
        instance "getRawUserInfo" "()Ljava/lang/String;" => get_user_info;
        instance "toString" "()Ljava/lang/String;" => to_ascii_string;
        instance "getUserInfo" "()Ljava/lang/String;" => get_user_info;
        instance "getScheme" "()Ljava/lang/String;" => get_scheme;
        instance "<init>" "(Ljava/lang/String;)V" => init;
        instance "<init>" "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)V" => init_components;
        instance "getHost" "()Ljava/lang/String;" => get_host;
        instance "getPath" "()Ljava/lang/String;" => get_path;
        instance "toASCIIString" "()Ljava/lang/String;" => to_ascii_string;
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_preserves_raw_components_and_identity() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        for (input, expected) in [
            ("http://host/a//x/../?z=./../#.", "http://host/a/?z=./../#."),
            ("a/../b:c", "./b:c"),
            ("a/..", ""),
            ("a/../..", ".."),
            ("/../a", "/../a"),
            ("//foo/a/..", "//foo/"),
            ("file:///a/../b", "file:/b"),
            ("foo:abc/../b", "foo:abc/../b"),
            ("./", ""),
            ("../.", "../"),
            ("a/b/..", "a/"),
            ("a//b/", "a/b/"),
            ("/%2E/a/../b", "/%2E/b"),
            ("./a:b", "./a:b"),
            ("/a/../../", "/../"),
            ("http://host", "http://host"),
            ("./a/..", ""),
            ("../..", "../.."),
            ("a/../x:y/z", "./x:y/z"),
        ] {
            let uri = alloc(&mut vm, "Ljava/net/URI;", Native::URI(input.to_owned())).unwrap();
            let result = vm
                .invoke_virtual_args(uri, "normalize", "()Ljava/net/URI;", vec![])
                .unwrap();
            assert_eq!(text(&mut vm, &[result]).unwrap(), expected, "{input}");
            assert_eq!(uri.as_obj() == result.as_obj(), input == expected);
        }
    }

    #[test]
    fn absolute_uri_requires_a_scheme_including_opaque_uris() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        for (input, expected) in [
            ("https://example.org/a", 1),
            ("mailto:a@example.org", 1),
            ("//example.org/a", 0),
            ("/a", 0),
            ("a/b:c", 0),
            ("1bad:a", 0),
        ] {
            let uri = alloc(&mut vm, "Ljava/net/URI;", Native::URI(input.to_owned())).unwrap();
            let result = vm
                .invoke_virtual_args(uri, "isAbsolute", "()Z", vec![])
                .unwrap();
            assert_eq!(result.as_int(), expected);
        }
    }

    #[test]
    fn decoded_query_and_fragment_preserve_literal_plus_and_nullable_components() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let uri = alloc(
            &mut vm,
            "Ljava/net/URI;",
            Native::URI("https://example.org/?q=%C3%A9+#a%20b".to_owned()),
        )
        .unwrap();
        for (method, expected) in [
            ("getQuery", "q=é+"),
            ("getFragment", "a b"),
            ("getRawFragment", "a%20b"),
        ] {
            let value = vm
                .invoke_virtual_args(uri, method, "()Ljava/lang/String;", vec![])
                .unwrap();
            assert_eq!(jstr(&mut vm, value).unwrap(), expected);
        }
        let absent = alloc(&mut vm, "Ljava/net/URI;", Native::URI("/a".to_owned())).unwrap();
        assert!(matches!(
            get_decoded_fragment(&mut vm, &[absent]).unwrap(),
            JValue::Null
        ));
    }
    #[test]
    fn decoded_authority_preserves_raw_authority_and_null() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let uri = alloc(
            &mut vm,
            "Ljava/net/URI;",
            Native::URI("https://a%20b+@example.org:8080/path".to_owned()),
        )
        .unwrap();
        for (method, expected) in [
            ("getAuthority", "a b+@example.org:8080"),
            ("getRawAuthority", "a%20b+@example.org:8080"),
        ] {
            let value = vm
                .invoke_virtual_args(uri, method, "()Ljava/lang/String;", vec![])
                .unwrap();
            assert_eq!(jstr(&mut vm, value).unwrap(), expected);
        }
        for value in ["file:///a", "/relative?url=https://example.org"] {
            let uri = alloc(&mut vm, "Ljava/net/URI;", Native::URI(value.to_owned())).unwrap();
            let value = vm
                .invoke_virtual_args(uri, "getAuthority", "()Ljava/lang/String;", vec![])
                .unwrap();
            assert!(value.is_null());
        }
    }

    #[test]
    fn component_constructor_quotes_separators_and_keeps_ipv6() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let uri = alloc(&mut vm, "Ljava/net/URI;", Native::URI(String::new())).unwrap();
        let args = ["https", "[::1]:8080", "/a[1]/%20", "a=x y#z", "x/y"]
            .map(|part| new_str(&mut vm, part));
        vm.invoke_virtual_args(
            uri,
            "<init>",
            "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)V",
            args.to_vec(),
        ).unwrap();
        let value = vm
            .invoke_virtual_args(uri, "toString", "()Ljava/lang/String;", vec![])
            .unwrap();
        assert_eq!(
            jstr(&mut vm, value).unwrap(),
            "https://[::1]:8080/a%5B1%5D/%2520?a=x%20y%23z#x/y"
        );
    }
}

#[cfg(all(test, feature = "okhttp"))]
#[test]
fn server_components_and_relative_url_preserve_encoded_query() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    vm.register_natives();
    let uri = alloc(&mut vm, "Ljava/net/URI;", Native::URI(String::new())).unwrap();
    let [scheme, user, host, path, query] =
        ["https", "a@b", "::1", "/a b", "id=50%"].map(|s| new_str(&mut vm, s));
    vm.invoke_virtual_args(uri, "<init>",
        "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;ILjava/lang/String;Ljava/lang/String;Ljava/lang/String;)V",
        vec![scheme, user, host, JValue::Int(8443), path, query, JValue::Int(0)]).unwrap();
    assert_eq!(
        text(&mut vm, &[uri]).unwrap(),
        "https://a%40b@[::1]:8443/a%20b?id=50%25"
    );
    let base = alloc(
        &mut vm,
        "Ljava/net/URL;",
        Native::URI("https://h/a/b/master.m3u8".into()),
    )
    .unwrap();
    let url = alloc(&mut vm, "Ljava/net/URL;", Native::URI(String::new())).unwrap();
    let relative = new_str(&mut vm, "../clip.ts?q=%2B#tag");
    vm.invoke_virtual_args(
        url,
        "<init>",
        "(Ljava/net/URL;Ljava/lang/String;)V",
        vec![base, relative],
    )
    .unwrap();
    for (method, expected) in [
        ("getProtocol", "https"),
        ("getHost", "h"),
        ("getPath", "/a/clip.ts"),
        ("getQuery", "q=%2B"),
        ("getFile", "/a/clip.ts?q=%2B"),
        ("getRef", "tag"),
    ] {
        let value = vm
            .invoke_virtual_args(url, method, "()Ljava/lang/String;", vec![])
            .unwrap();
        assert_eq!(peek_str(&vm, value), Some(expected), "{method}");
    }
}
