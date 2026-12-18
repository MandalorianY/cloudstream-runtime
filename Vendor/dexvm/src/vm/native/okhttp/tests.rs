//! Unit tests for the okhttp3 host shims (Request/Response/Headers/HttpUrl).

use super::*;
use crate::context::Context;
use crate::vm::native::test_support::{bool_of, int_of, s, s_of};

/// Build a Request via the standard builder chain.
fn request_of(vm: &mut Vm, url: &str, method: &str) -> JValue {
    let b = request_builder_init(vm, &[]).unwrap();
    let u = s(vm, url);
    let b = request_builder_url(vm, &[b, u]).unwrap();
    let m = s(vm, method);
    let b = request_builder_method(vm, &[b, m, JValue::Null]).unwrap();
    request_builder_build(vm, &[b]).unwrap()
}

#[test]
fn request_builder_chain() {
    with_vm(|vm| {
        let req = request_of(vm, "https://api.example.com/media/5", "POST");
        assert_eq!(s_of!(vm, request_method(vm, &[req])), "POST");
        let url = request_url(vm, &[req]).unwrap();
        assert_eq!(
            s_of!(vm, http_url_to_string(vm, &[url])),
            "https://api.example.com/media/5"
        );
    });
}

#[test]
fn request_method_normalized_to_uppercase() {
    with_vm(|vm| {
        let req = request_of(vm, "https://api.example.com/x", "get");
        assert_eq!(s_of!(vm, request_method(vm, &[req])), "GET");
    });
}

#[test]
fn request_headers_roundtrip() {
    with_vm(|vm| {
        let b = request_builder_init(vm, &[]).unwrap();
        let u = s(vm, "https://api.example.com/x");
        let b = request_builder_url(vm, &[b, u]).unwrap();

        let k = s(vm, "X-Key");
        let v = s(vm, "abc");
        let b = request_builder_header(vm, &[b, k, v]).unwrap();
        // header() replaces an existing value; addHeader() appends.
        let k = s(vm, "X-Key");
        let v = s(vm, "def");
        let b = request_builder_header(vm, &[b, k, v]).unwrap();
        let k = s(vm, "X-Multi");
        let v = s(vm, "one");
        let b = request_builder_add_header(vm, &[b, k, v]).unwrap();
        let k = s(vm, "X-Multi");
        let v = s(vm, "two");
        let b = request_builder_add_header(vm, &[b, k, v]).unwrap();

        let req = request_builder_build(vm, &[b]).unwrap();
        let k = s(vm, "x-key");
        assert_eq!(s_of!(vm, request_header(vm, &[req, k])), "def");
        let k = s(vm, "x-multi");
        assert_eq!(s_of!(vm, request_header(vm, &[req, k])), "two");
        let k = s(vm, "Missing");
        assert!(request_header(vm, &[req, k]).unwrap().is_null());
    });
}

#[test]
fn cache_control_builder_preserves_no_cache() {
    with_vm(|vm| {
        let builder = cache_control_builder_init(vm, &[]).unwrap();
        let builder = cache_control_builder_no_cache(vm, &[builder]).unwrap();
        let control = cache_control_builder_build(vm, &[builder]).unwrap();
        assert!(bool_of(cache_control_no_cache(vm, &[control]).unwrap()));
    });
}

#[test]
fn request_new_builder_copies() {
    with_vm(|vm| {
        let req = request_of(vm, "https://api.example.com/a", "GET");
        let nb = request_new_builder(vm, &[req]).unwrap();
        let built = request_builder_build(vm, &[nb]).unwrap();
        assert_eq!(s_of!(vm, request_method(vm, &[built])), "GET");
        let url = request_url(vm, &[built]).unwrap();
        assert_eq!(
            s_of!(vm, http_url_to_string(vm, &[url])),
            "https://api.example.com/a"
        );
    });
}

#[test]
fn headers_builder_and_lookup() {
    with_vm(|vm| {
        let hb = headers_builder_init(vm, &[]).unwrap();
        let k = s(vm, "Content-Type");
        let v = s(vm, "application/json");
        let hb = headers_builder_add(vm, &[hb, k, v]).unwrap();
        let k = s(vm, "User-Agent");
        let v = s(vm, "dexvm/1");
        let hb = headers_builder_add(vm, &[hb, k, v]).unwrap();
        let hs = headers_builder_build(vm, &[hb]).unwrap();

        assert_eq!(int_of(headers_size(vm, &[hs]).unwrap()), 2);
        let k = s(vm, "content-type");
        assert_eq!(s_of!(vm, headers_get(vm, &[hs, k])), "application/json");
        let k = s(vm, "nope");
        assert!(headers_get(vm, &[hs, k]).unwrap().is_null());

        let tostr = headers_to_string(vm, &[hs]).unwrap();
        let st = match payload(vm, tostr) {
            Some(Native::Str(st)) => st,
            _ => panic!("expected string"),
        };
        assert!(st.contains("Content-Type: application/json"));
        assert!(st.contains("User-Agent: dexvm/1"));
    });
}

#[test]
fn headers_values_preserve_matching_entries_in_order() {
    with_vm(|vm| {
        let builder = headers_builder_init(vm, &[]).unwrap();
        for (name, value) in [
            ("Set-Cookie", "first=one"),
            ("Content-Type", "text/html"),
            ("set-cookie", "second=two"),
        ] {
            let name = s(vm, name);
            let value = s(vm, value);
            headers_builder_add(vm, &[builder, name, value]).unwrap();
        }
        let headers = headers_builder_build(vm, &[builder]).unwrap();
        let name = s(vm, "SET-COOKIE");
        let values = inv_virt(
            vm,
            headers,
            "values",
            "(Ljava/lang/String;)Ljava/util/List;",
            &[name],
        )
        .unwrap();
        let values = coll_elems(vm, values).unwrap();
        let values: Vec<_> = values
            .into_iter()
            .map(|value| jstr(vm, value).unwrap())
            .collect();
        assert_eq!(values, ["first=one", "second=two"]);
        let missing = s(vm, "Missing");
        let values = headers_values(vm, &[headers, missing]).unwrap();
        assert!(coll_elems(vm, values).unwrap().is_empty());
    });
}

#[test]
fn set_cookie_exposes_session_value_expiry_and_scope() {
    with_vm(|vm| {
        let companion = crate::vm::FieldRef {
            class_desc: vm.intern("Lokhttp3/Cookie;"),
            name: vm.intern("Companion"),
            ty: vm.intern("Lokhttp3/Cookie$Companion;"),
        };
        let companion = vm.static_field_get(companion).unwrap();
        let raw_url = s(vm, "https://example.com/film/inception");
        let url = okhttp_http_url_parse(vm, &[JValue::Null, raw_url]).unwrap();
        let raw_cookie = s(vm, "PHPSESSID=abc=def; Path=/; Secure; HttpOnly");
        let cookie = inv_virt(
            vm,
            companion,
            "parse",
            "(Lokhttp3/HttpUrl;Ljava/lang/String;)Lokhttp3/Cookie;",
            &[url, raw_cookie],
        )
        .unwrap();
        assert_eq!(s_of!(vm, cookie_name(vm, &[cookie])), "PHPSESSID");
        assert_eq!(s_of!(vm, cookie_value(vm, &[cookie])), "abc=def");
        assert!(matches!(
            cookie_expires_at(vm, &[cookie]).unwrap(),
            JValue::Long(cookie::MAX_DATE)
        ));

        for (target, matches) in [
            ("https://example.com/engine/ajax", true),
            ("http://example.com/engine/ajax", false),
            ("https://different.example/engine/ajax", false),
        ] {
            let string = s(vm, target);
            let target = okhttp_http_url_parse(vm, &[JValue::Null, string]).unwrap();
            assert_eq!(
                bool_of(cookie_matches(vm, &[cookie, target]).unwrap()),
                matches
            );
        }
        let expired = s(vm, "PHPSESSID=old; Expires=Thu, 01 Jan 1970 00:00:00 GMT");
        let expired = cookie_parse_static(vm, &[url, expired]).unwrap();
        assert!(matches!(
            cookie_expires_at(vm, &[expired]).unwrap(),
            JValue::Long(0)
        ));
        let expired = s(
            vm,
            "PHPSESSID=old; Max-Age=0; Expires=Sun, 01 Jan 2090 00:00:00 GMT",
        );
        let expired = cookie_parse_static(vm, &[url, expired]).unwrap();
        assert!(matches!(
            cookie_expires_at(vm, &[expired]).unwrap(),
            JValue::Long(i64::MIN)
        ));
    });
}

#[test]
fn headers_set_and_new_builder_replace_case_insensitively() {
    with_vm(|vm| {
        let builder = headers_builder_init(vm, &[]).unwrap();
        let name = s(vm, "X-Test");
        let first = s(vm, "one");
        headers_builder_add(vm, &[builder, name, first]).unwrap();
        let name = s(vm, "x-test");
        let second = s(vm, "two");
        headers_builder_set(vm, &[builder, name, second]).unwrap();
        let headers = headers_builder_build(vm, &[builder]).unwrap();
        assert_eq!(int_of(headers_size(vm, &[headers]).unwrap()), 1);
        let copied = headers_new_builder(vm, &[headers]).unwrap();
        let copied_headers = headers_builder_build(vm, &[copied]).unwrap();
        let name = s(vm, "X-TEST");
        assert_eq!(s_of!(vm, headers_get(vm, &[copied_headers, name])), "two");
    });
}

#[test]
fn parsed_headers_preserve_cookie_order_scope_and_defaults() {
    with_vm(|vm| {
        let raw = s(vm, "https://media.example.com/videos/file");
        let url = okhttp_http_url_parse(vm, &[JValue::Null, raw]).unwrap();
        let builder = headers_builder_init(vm, &[]).unwrap();
        for header in [
            "a=1",
            "broken",
            "b=2; Domain=.example.com; Path=/custom",
            "c=3; Domain=other.org",
        ] {
            let name = s(vm, "set-cookie");
            let value = s(vm, header);
            headers_builder_add(vm, &[builder, name, value]).unwrap();
        }
        let headers = headers_builder_build(vm, &[builder]).unwrap();
        let list = vm
            .invoke_static(
                "Lokhttp3/Cookie;",
                "parseAll",
                "(Lokhttp3/HttpUrl;Lokhttp3/Headers;)Ljava/util/List;",
                vec![url, headers],
            )
            .unwrap();
        let items = coll_elems(vm, list).unwrap();
        assert_eq!(items.len(), 2);
        for (item, domain, path) in [
            (items[0], "media.example.com", "/videos"),
            (items[1], "example.com", "/custom"),
        ] {
            assert_eq!(
                s_of!(
                    vm,
                    inv_virt(vm, item, "domain", "()Ljava/lang/String;", &[])
                ),
                domain
            );
            assert_eq!(
                s_of!(vm, inv_virt(vm, item, "path", "()Ljava/lang/String;", &[])),
                path
            );
        }
        for (scheme, port) in [("https", 443), ("http", 80), ("other", -1)] {
            let arg = s(vm, scheme);
            assert_eq!(
                vm.invoke_static(
                    "Lokhttp3/HttpUrl;",
                    "defaultPort",
                    "(Ljava/lang/String;)I",
                    vec![arg]
                )
                .unwrap(),
                JValue::Int(port)
            );
        }
    });
}

mod bodies;
mod client;
mod dispatch;
mod websocket_callbacks;
mod wire_values;
