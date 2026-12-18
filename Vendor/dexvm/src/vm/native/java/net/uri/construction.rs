//! Component-based URI construction and percent quoting.

use super::*;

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

pub(super) fn init_components(vm: &mut Vm, args: &[JValue]) -> R {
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
