//! Android URI parsing, query handling, and builder state.

use super::{intent::existing_native, *};

/// Percent-encode like `Uri.encode`: everything but letters, digits and
/// `-_.!~*'()` becomes %XX.
pub(super) fn uri_encode_impl(s: &str) -> String {
    encode_allowing(s, "")
}

fn encode_allowing(s: &str, allow: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if c.is_ascii_alphanumeric() || "-_.!~*'()".contains(c) || allow.contains(c) {
            out.push(c);
        } else {
            for b in c.encode_utf8(&mut [0; 4]).bytes() {
                out.push_str(percent_encoding::percent_encode_byte(b));
            }
        }
    }
    out
}

pub(super) fn uri_encode(vm: &mut Vm, args: &[JValue]) -> R {
    if args[0].is_null_ref() {
        return Ok(JValue::Null);
    }
    let input = jstr(vm, args[0])?;
    let allow = match args.get(1) {
        Some(&v) if !v.is_null_ref() => jstr(vm, v)?,
        _ => String::new(),
    };
    Ok(vm.alloc_owned_string(encode_allowing(&input, &allow)))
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
    let end = s.find('#').unwrap_or(s.len());
    let separator = match s[..end].split_once('?') {
        None => "?",
        Some((_, "")) => "",
        Some(_) => "&",
    };
    s.insert_str(end, &format!("{separator}{key}={value}"));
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
    let end = s.find(['?', '#']).unwrap_or(s.len());
    let slash = if s[..end].ends_with('/') { "" } else { "/" };
    s.insert_str(end, &format!("{slash}{segment}"));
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
    pub(super) authority: Option<String>,
    pub(super) path: Option<String>,
    pub(super) query: Option<String>,
    pub(super) fragment: Option<String>,
}

fn scheme_and_rest(source: &str) -> (Option<&str>, &str) {
    match source.split_once(':') {
        Some((scheme, rest)) if !scheme.contains(['/', '?', '#']) => (Some(scheme), rest),
        _ => (None, source),
    }
}

pub(super) fn uri_parts_of(vm: &mut Vm, v: JValue) -> Result<UriParts, NatErr> {
    let s = uri_string_of(vm, v)?;
    let (scheme, rest) = scheme_and_rest(&s);
    let (rest, fragment) = rest
        .split_once('#')
        .map_or((rest, None), |(a, b)| (a, Some(b.to_owned())));
    if scheme.is_some() && !rest.starts_with('/') {
        return Ok(UriParts {
            authority: None,
            path: None,
            query: None,
            fragment,
        });
    }
    let (rest, query) = rest
        .split_once('?')
        .map_or((rest, None), |(a, b)| (a, Some(b.to_owned())));
    let (authority, path) = match rest.strip_prefix("//") {
        Some(r) => {
            let end = r.find('/').unwrap_or(r.len());
            (Some(r[..end].to_owned()), &r[end..])
        }
        None => (None, rest),
    };
    Ok(UriParts {
        authority,
        path: Some(path.to_owned()),
        query,
        fragment,
    })
}

impl UriParts {
    pub(super) fn host_port(&self) -> (Option<&str>, i32) {
        let Some(authority) = self.authority.as_deref() else {
            return (None, -1);
        };
        let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
        match host.rsplit_once(':') {
            Some((h, p)) if p.bytes().all(|b| b.is_ascii_digit()) => {
                (Some(h), p.parse().unwrap_or(-1))
            }
            _ => (Some(host), -1),
        }
    }

    pub(super) fn segments(&self) -> impl DoubleEndedIterator<Item = &str> {
        self.path
            .as_deref()
            .unwrap_or_default()
            .split('/')
            .filter(|s| !s.is_empty())
    }
}

pub(super) fn uri_get_scheme(vm: &mut Vm, args: &[JValue]) -> R {
    let source = uri_string_of(vm, args[0])?;
    Ok(scheme_and_rest(&source)
        .0
        .map_or(JValue::Null, |s| new_str(vm, s)))
}

pub(super) fn uri_component(
    vm: &mut Vm,
    v: JValue,
    select: impl FnOnce(&UriParts) -> Option<&str>,
    encoded: bool,
) -> R {
    let parts = uri_parts_of(vm, v)?;
    Ok(match select(&parts) {
        None => JValue::Null,
        Some(text) if encoded => new_str(vm, text),
        Some(text) => vm.alloc_owned_string(percent_decode(text)),
    })
}

pub(super) fn uri_path_segments(vm: &mut Vm, args: &[JValue]) -> R {
    let parts = uri_parts_of(vm, args[0])?;
    let segments = parts
        .segments()
        .map(|s| vm.alloc_owned_string(percent_decode(s)))
        .collect();
    uri_query::immutable_strings(vm, segments)
}

pub(super) fn uri_port(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(JValue::Int(uri_parts_of(vm, args[0])?.host_port().1))
}

pub(super) fn uri_get_query_parameter(vm: &mut Vm, args: &[JValue]) -> R {
    let query = uri_query::checked_query(vm, args[0])?;
    if args[1].is_null_ref() {
        return Err(npe(vm));
    }
    let key = uri_encode_impl(&jstr(vm, args[1])?);
    let Some(query) = query.filter(|value| !value.is_empty()) else {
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

pub(super) fn uri_hash(vm: &mut Vm, a: &[JValue]) -> R {
    let encoded = uri_string_of(vm, a[0])?;
    let hash = encoded
        .encode_utf16()
        .fold(0_i32, |h, u| h.wrapping_mul(31).wrapping_add(i32::from(u)));
    Ok(JValue::Int(hash))
}

pub(super) fn uri_equals(vm: &mut Vm, a: &[JValue]) -> R {
    let same = vm.object_class(a[0]) == vm.object_class(a[1])
        && uri_string_of(vm, a[0])? == uri_string_of(vm, a[1])?;
    Ok(JValue::Int(i32::from(same)))
}

// Split before decoding: document IDs may themselves contain slashes.
fn tree_document_id(vm: &mut Vm, parts: &UriParts) -> Result<String, NatErr> {
    let mut segments = parts.segments().map(percent_decode);
    match (segments.next().as_deref(), segments.next()) {
        (Some("tree"), Some(id)) => Ok(id),
        _ => Err(iae(vm, "Invalid tree URI")),
    }
}

pub(super) fn tree_id(vm: &mut Vm, a: &[JValue]) -> R {
    let parts = uri_parts_of(vm, a[0])?;
    let id = tree_document_id(vm, &parts)?;
    Ok(vm.alloc_owned_string(id))
}

pub(super) fn tree_document(vm: &mut Vm, a: &[JValue], children: bool) -> R {
    let parts = uri_parts_of(vm, a[0])?;
    let root = uri_encode_impl(&tree_document_id(vm, &parts)?);
    let authority = parts
        .authority
        .ok_or_else(|| iae(vm, "Missing tree authority"))?;
    let id = uri_encode_impl(&jstr(vm, a[1])?);
    let suffix = if children { "/children" } else { "" };
    alloc(
        vm,
        "Landroid/net/Uri;",
        Native::URI(format!(
            "content://{authority}/tree/{root}/document/{id}{suffix}"
        )),
    )
}

#[test]
fn uri_components_keep_encoded_separators_and_split_authority() {
    with_vm(|vm| {
        let uri = alloc(
            vm,
            "Landroid/net/Uri;",
            Native::URI("https://a%20b:pwd@[::1]:8443/a/b%2Fc//?q=x%23y+z#part%201".into()),
        )
        .unwrap();
        for (method, expected) in [
            ("getHost", "[::1]"),
            ("getAuthority", "a b:pwd@[::1]:8443"),
            ("getLastPathSegment", "b/c"),
            ("getQuery", "q=x#y+z"),
            ("getFragment", "part 1"),
            ("getEncodedFragment", "part%201"),
        ] {
            let got = vm
                .invoke_virtual(uri, method, "()Ljava/lang/String;")
                .unwrap();
            assert_eq!(peek_str(vm, got), Some(expected), "{method}");
        }
        assert_eq!(
            vm.invoke_virtual(uri, "getPort", "()I").unwrap(),
            JValue::Int(8443)
        );
        let list = vm
            .invoke_virtual(uri, "getPathSegments", "()Ljava/util/List;")
            .unwrap();
        let segments = coll_elems(vm, list).unwrap();
        assert_eq!(
            segments
                .iter()
                .map(|&v| peek_str(vm, v))
                .collect::<Vec<_>>(),
            [Some("a"), Some("b/c")]
        );
    });
}

#[test]
fn uri_builder_keeps_query_and_fragment_after_path() {
    with_vm(|vm| {
        let uri = alloc(
            vm,
            "Landroid/net/Uri;",
            Native::URI("//example.org:8080/a?next=a:b#frag".into()),
        )
        .unwrap();
        let key = vm.alloc_string("next");
        let value = uri_get_query_parameter(vm, &[uri, key]).unwrap();
        assert_eq!(peek_str(vm, value), Some("a:b"));
        let builder = vm
            .invoke_virtual(uri, "buildUpon", "()Landroid/net/Uri$Builder;")
            .unwrap();
        let path = vm.alloc_string("b/c");
        uri_builder_append_segment(vm, &[builder, path], false).unwrap();
        uri_builder_append_query(vm, &[builder, key, path]).unwrap();
        assert_eq!(
            uri_string_of(vm, builder).unwrap(),
            "//example.org:8080/a/b%2Fc?next=a:b&next=b%2Fc#frag"
        );
    });
}

#[test]
fn uri_encode_allows_selected_characters() {
    with_vm(|vm| {
        let text = vm.alloc_string("a/b +é");
        let allow = vm.alloc_string("/é");
        let encoded = vm
            .invoke_static(
                "Landroid/net/Uri;",
                "encode",
                "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
                vec![text, allow],
            )
            .unwrap();
        assert_eq!(peek_str(vm, encoded), Some("a/b%20%2Bé"));
    });
}

#[test]
fn tree_ids_preserve_slashes_and_literal_escapes() {
    with_vm(|vm| {
        let tree = alloc(
            vm,
            "Landroid/net/Uri;",
            Native::URI("content://docs/tree/main%3Aa%2Fb/document/old?q#f".into()),
        )
        .unwrap();
        let contract = "Landroid/provider/DocumentsContract;";
        let sig = "(Landroid/net/Uri;)Ljava/lang/String;";
        let root = vm
            .invoke_static(contract, "getTreeDocumentId", sig, vec![tree])
            .unwrap();
        assert_eq!(peek_str(vm, root), Some("main:a/b"));
        let doc = new_str(vm, "a/%2F#b");
        for (method, suffix) in [
            ("buildChildDocumentsUriUsingTree", "/children"),
            ("buildDocumentUriUsingTree", ""),
        ] {
            let got = vm
                .invoke_static(
                    contract,
                    method,
                    "(Landroid/net/Uri;Ljava/lang/String;)Landroid/net/Uri;",
                    vec![tree, doc],
                )
                .unwrap();
            let expected =
                format!("content://docs/tree/main%3Aa%2Fb/document/a%2F%252F%23b{suffix}");
            assert_eq!(uri_string_of(vm, got).unwrap(), expected);
            let copy = alloc(vm, "Landroid/net/Uri;", Native::URI(expected)).unwrap();
            assert_eq!(
                inv_virt(vm, got, "equals", "(Ljava/lang/Object;)Z", &[copy]).unwrap(),
                JValue::Int(1)
            );
            assert_eq!(java_hash(vm, got), java_hash(vm, copy));
        }
        let invalid = alloc(
            vm,
            "Landroid/net/Uri;",
            Native::URI("content://docs/document/1".into()),
        )
        .unwrap();
        assert!(vm
            .invoke_static(contract, "getTreeDocumentId", sig, vec![invalid])
            .is_err());
    })
}
