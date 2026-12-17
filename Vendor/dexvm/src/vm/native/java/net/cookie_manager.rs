//! Explicit java.net cookie jars use the same HTTP cookie parser as OkHttp.
use crate::vm::native::{http_cookie, *};

const MANAGER: &str = "Ljava/net/CookieManager;";
const STORE: &str = "Ljava/net/CookieStore;";
const POLICY: &str = "Ljava/net/CookiePolicy;";
const COOKIE: &str = "Ljava/net/HttpCookie;";
const MAX_COOKIES: usize = 256;

pub(crate) fn accept_all_cookies(vm: &mut Vm) -> JValue {
    alloc(vm, POLICY, Native::CookiePolicy(true)).expect("cookie policy class")
}

pub(crate) fn accept_original_cookies(vm: &mut Vm) -> JValue {
    // The parser validates the issuing domain before either policy stores the cookie.
    accept_all_cookies(vm)
}

pub(crate) fn accept_no_cookies(vm: &mut Vm) -> JValue {
    alloc(vm, POLICY, Native::CookiePolicy(false)).expect("cookie policy class")
}

fn init(vm: &mut Vm, args: &[JValue]) -> R {
    let store = match args.get(1).copied().filter(|value| !value.is_null_ref()) {
        Some(store) => store,
        None => alloc(vm, STORE, Native::CookieStore(Vec::new()))?,
    };
    let policy = args.get(2).copied().unwrap_or(JValue::Null);
    vm.arena.objects[args[0].as_obj() as usize].native =
        Some(Native::CookieManager { store, policy });
    Ok(JValue::Null)
}

fn store_of(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::CookieManager { store, .. });
    Ok(*store)
}

fn uri_text(vm: &mut Vm, value: JValue) -> Result<String, NatErr> {
    match payload(vm, value) {
        Some(Native::URI(uri)) => Ok(uri.clone()),
        _ => Err(iae(vm, "cookie URI required")),
    }
}

fn put(vm: &mut Vm, args: &[JValue]) -> R {
    let uri = uri_text(vm, args[1])?;
    require_payload!(vm, args[0] => Native::CookieManager { store, policy });
    let (store, policy) = (*store, *policy);
    let Some(Native::Map(headers)) = payload(vm, args[2]) else {
        return Err(iae(vm, "cookie response headers required"));
    };
    let headers = headers.clone();
    for (name, values) in headers {
        if name.is_null_ref() || !jstr(vm, name)?.eq_ignore_ascii_case("set-cookie") {
            continue;
        }
        for value in coll_elems(vm, values)? {
            let value = jstr(vm, value)?;
            if value.len() > 4096 {
                continue;
            }
            let Some(cookie) = http_cookie::parse(&uri, &value, now_millis()) else {
                continue;
            };
            let cookie = alloc(vm, COOKIE, cookie)?;
            let accepted = match payload(vm, policy) {
                Some(Native::CookiePolicy(accepted)) => *accepted,
                _ if policy.is_null_ref() => true,
                _ => {
                    inv_virt(
                        vm,
                        policy,
                        "shouldAccept",
                        "(Ljava/net/URI;Ljava/net/HttpCookie;)Z",
                        &[args[1], cookie],
                    )?
                    .as_int()
                        != 0
                }
            };
            if accepted {
                inv_virt(
                    vm,
                    store,
                    "add",
                    "(Ljava/net/URI;Ljava/net/HttpCookie;)V",
                    &[args[1], cookie],
                )?;
            }
        }
    }
    Ok(JValue::Null)
}

fn get(vm: &mut Vm, args: &[JValue]) -> R {
    uri_text(vm, args[1])?;
    if args[2].is_null_ref() {
        return Err(iae(vm, "cookie request headers required"));
    }
    let store = store_of(vm, args)?;
    let list = inv_virt(
        vm,
        store,
        "get",
        "(Ljava/net/URI;)Ljava/util/List;",
        &[args[1]],
    )?;
    let cookies = coll_elems(vm, list)?;
    let mut headers = Vec::new();
    for cookie in cookies {
        if let Some(Native::Cookie { name, value, .. }) = payload(vm, cookie) {
            let header = format!("{name}={value}");
            headers.push(vm.alloc_owned_string(header));
        }
    }
    let mut result = Vec::new();
    if !headers.is_empty() {
        let values = list_alloc(vm, headers)?;
        result.push((vm.alloc_string("Cookie"), values));
    }
    alloc(vm, "Ljava/util/LinkedHashMap;", Native::Map(result))
}

fn store_add(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(Native::Cookie {
        name,
        scope: Some(scope),
        expires_at,
        ..
    }) = payload(vm, args[2])
    else {
        return Err(iae(vm, "scoped HTTP cookie required"));
    };
    let (name, scope, expires_at) = (name.clone(), scope.clone(), *expires_at);
    let now = now_millis();
    require_payload!(vm, args[0] => Native::CookieStore(items));
    let mut items = items.clone();
    items.retain(|&cookie| match payload(vm, cookie) {
        Some(Native::Cookie {
            name: previous,
            scope: Some(previous_scope),
            expires_at,
            ..
        }) => {
            *expires_at > now
                && (&name != previous
                    || scope.host != previous_scope.host
                    || scope.path != previous_scope.path)
        }
        _ => false,
    });
    if expires_at > now {
        if items.len() >= MAX_COOKIES {
            items.remove(0);
        }
        items.push(args[2]);
    }
    require_payload!(mut vm, args[0] => Native::CookieStore(slot));
    *slot = items;
    Ok(JValue::Null)
}

fn store_get(vm: &mut Vm, args: &[JValue]) -> R {
    let uri = uri_text(vm, args[1])?;
    let now = now_millis();
    require_payload!(vm, args[0] => Native::CookieStore(items));
    let mut cookies: Vec<_> = items
        .iter()
        .filter_map(|&cookie| match payload(vm, cookie) {
            Some(Native::Cookie {
                scope: Some(scope),
                expires_at,
                ..
            }) if *expires_at > now && http_cookie::matches(scope, &uri) => {
                Some((scope.path.len(), cookie))
            }
            _ => None,
        })
        .collect();
    cookies.sort_by_key(|&(length, _)| std::cmp::Reverse(length));
    list_alloc(vm, cookies.into_iter().map(|(_, cookie)| cookie).collect())
}

fn clear(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::CookieStore(items));
    let changed = !items.is_empty();
    items.clear();
    Ok(JValue::Int(i32::from(changed)))
}

fn cookie_name(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Cookie { name, .. });
    Ok(vm.alloc_owned_string(name.clone()))
}

fn cookie_domain(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Cookie { scope: Some(scope), .. });
    Ok(vm.alloc_owned_string(scope.host.clone()))
}

pub(super) const TABLE: &[NativeEntry] = binding_table! {
    [MANAGER]
        instance "<init>" ["()V", "(Ljava/net/CookieStore;Ljava/net/CookiePolicy;)V"] => init;
        instance "getCookieStore" "()Ljava/net/CookieStore;" => store_of;
        instance "put" "(Ljava/net/URI;Ljava/util/Map;)V" => rooted_native!(put);
        instance "get" "(Ljava/net/URI;Ljava/util/Map;)Ljava/util/Map;" => rooted_native!(get);
    [STORE]
        instance "add" "(Ljava/net/URI;Ljava/net/HttpCookie;)V" => store_add;
        instance "get" "(Ljava/net/URI;)Ljava/util/List;" => store_get;
        instance "removeAll" "()Z" => clear;
    [COOKIE]
        instance "getName" "()Ljava/lang/String;" => cookie_name;
        instance "getDomain" "()Ljava/lang/String;" => cookie_domain;
};

#[cfg(test)]
mod tests {
    use super::*;

    fn uri(vm: &mut Vm, url: &str) -> JValue {
        alloc(vm, "Ljava/net/URI;", Native::URI(url.into())).unwrap()
    }

    fn headers(vm: &mut Vm, items: &[&str]) -> JValue {
        let name = vm.alloc_string("Set-Cookie");
        let values = items.iter().map(|value| vm.alloc_string(value)).collect();
        let list = list_alloc(vm, values).unwrap();
        alloc(
            vm,
            "Ljava/util/LinkedHashMap;",
            Native::Map(vec![(name, list)]),
        )
        .unwrap()
    }

    fn cookie_values(vm: &mut Vm, manager: JValue, uri: JValue) -> Vec<String> {
        let values = headers(vm, &[]);
        let result = get(vm, &[manager, uri, values]).unwrap();
        let Some(Native::Map(fields)) = payload(vm, result) else {
            panic!("expected cookie header map")
        };
        let Some(&(_, values)) = fields.first() else {
            return Vec::new();
        };
        let values = coll_elems(vm, values).unwrap();
        values
            .into_iter()
            .map(|value| jstr(vm, value).unwrap())
            .collect()
    }

    #[test]
    fn cookie_jar_keeps_secure_path_and_origin_scope_and_clears_via_store() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let manager = alloc(&mut vm, MANAGER, Native::Opaque).unwrap();
        let policy = accept_original_cookies(&mut vm);
        init(&mut vm, &[manager, JValue::Null, policy]).unwrap();
        let secure = uri(&mut vm, "https://example.test/media/index");
        let insecure = uri(&mut vm, "http://example.test/media/index");
        let unrelated = uri(&mut vm, "https://unrelated.test/media/index");
        let wrong_path = uri(&mut vm, "https://example.test/mediator");
        let response = headers(
            &mut vm,
            &[
                "session=valid; Secure; Path=/media",
                "wrong=1; Domain=unrelated.test",
            ],
        );
        put(&mut vm, &[manager, secure, response]).unwrap();
        assert_eq!(cookie_values(&mut vm, manager, secure), ["session=valid"]);
        assert!(cookie_values(&mut vm, manager, insecure).is_empty());
        assert!(cookie_values(&mut vm, manager, unrelated).is_empty());
        assert!(cookie_values(&mut vm, manager, wrong_path).is_empty());
        let deletion = headers(&mut vm, &["session=; Secure; Path=/media; Max-Age=0"]);
        put(&mut vm, &[manager, secure, deletion]).unwrap();
        assert!(cookie_values(&mut vm, manager, secure).is_empty());
        put(&mut vm, &[manager, secure, response]).unwrap();
        let store = store_of(&mut vm, &[manager]).unwrap();
        assert_eq!(clear(&mut vm, &[store]).unwrap(), JValue::Int(1));
        assert!(cookie_values(&mut vm, manager, secure).is_empty());
    }
}
