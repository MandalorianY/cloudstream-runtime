//! Android URI query enumeration, independent of any provider or UI renderer.
use super::*;

pub(super) fn checked_query(vm: &mut Vm, uri: JValue) -> Result<Option<String>, NatErr> {
    let parts = uri_parts_of(vm, uri)?;
    if parts.path.is_none() {
        return Err(uoe(vm, "query parameters require a hierarchical URI"));
    }
    Ok(parts.query)
}

pub(super) fn parameter_names(vm: &mut Vm, args: &[JValue]) -> R {
    let mut names = Vec::new();
    if let Some(query) = checked_query(vm, args[0])? {
        let mut seen = std::collections::HashSet::new();
        // A trailing separator does not introduce another name. An explicitly
        // empty query, unlike an absent query, still has the empty name.
        for field in query.strip_suffix('&').unwrap_or(&query).split('&') {
            let name = percent_decode(field.split_once('=').map_or(field, |(key, _)| key));
            if seen.insert(name.clone()) {
                names.push(vm.alloc_owned_string(name));
            }
        }
    }
    let set = alloc(vm, "Ljava/util/LinkedHashSet;", Native::Set(names))?;
    vm.invoke_static(
        "Ljava/util/Collections;",
        "unmodifiableSet",
        "(Ljava/util/Set;)Ljava/util/Set;",
        vec![set],
    )
    .map_err(NatErr::Fatal)
}

pub(super) fn parameter_values(vm: &mut Vm, args: &[JValue]) -> R {
    let query = checked_query(vm, args[0])?;
    if args[1].is_null_ref() {
        return Err(npe(vm));
    }
    // Android uses form encoding for the requested key, but URI decoding for
    // each returned value: literal plus signs in values stay plus signs.
    let key = crate::vm::native::java::form_encode(jstr(vm, args[1])?.as_bytes());
    let mut values = Vec::new();
    if let Some(query) = query {
        for field in query.strip_suffix('&').unwrap_or(&query).split('&') {
            let (name, value) = field.split_once('=').unwrap_or((field, ""));
            if name == key {
                values.push(vm.alloc_owned_string(percent_decode(value)));
            }
        }
    }
    immutable_strings(vm, values)
}

pub(super) fn immutable_strings(vm: &mut Vm, values: Vec<JValue>) -> R {
    let list = alloc(vm, "Ljava/util/ArrayList;", Native::List(values))?;
    vm.invoke_static(
        "Ljava/util/Collections;",
        "unmodifiableList",
        "(Ljava/util/List;)Ljava/util/List;",
        vec![list],
    )
    .map_err(NatErr::Fatal)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_names_preserve_order_decode_names_and_distinguish_absent_query() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        for (uri, expected) in [
            (
                "https://fixture.invalid/?b=1&a=2&b=3&%61=4&caf%C3%A9=x&a+b=1&empty&=v#ignored=x",
                vec!["b", "a", "café", "a+b", "empty", ""],
            ),
            ("/relative?b=1&a=2&", vec!["b", "a"]),
            ("https://fixture.invalid/?", vec![""]),
            ("https://fixture.invalid/#?ignored=x", vec![]),
        ] {
            let value = alloc(&mut vm, "Landroid/net/Uri;", Native::URI(uri.into())).unwrap();
            let result = parameter_names(&mut vm, &[value]).unwrap();
            let values = coll_elems(&mut vm, result).unwrap();
            let actual: Vec<_> = values
                .into_iter()
                .map(|value| jstr(&mut vm, value).unwrap())
                .collect();
            assert_eq!(actual, expected);
        }
        let opaque = alloc(
            &mut vm,
            "Landroid/net/Uri;",
            Native::URI("mailto:user@example.invalid?subject=x".into()),
        )
        .unwrap();
        assert!(matches!(
            parameter_names(&mut vm, &[opaque]),
            Err(NatErr::Throw(_))
        ));
    }

    #[test]
    fn query_values_keep_duplicates_empty_values_and_literal_plus() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let uri = alloc(
            &mut vm,
            "Landroid/net/Uri;",
            Native::URI("/path?a+b=one+two&a+b=three%20four&a+b&other=x#ignored".into()),
        )
        .unwrap();
        let key = vm.alloc_string("a b");
        let result = parameter_values(&mut vm, &[uri, key]).unwrap();
        let values = coll_elems(&mut vm, result).unwrap();
        let actual: Vec<_> = values
            .into_iter()
            .map(|value| jstr(&mut vm, value).unwrap())
            .collect();
        assert_eq!(actual, ["one+two", "three four", ""]);
        assert!(matches!(
            parameter_values(&mut vm, &[uri, JValue::Null]),
            Err(NatErr::Throw(_))
        ));
    }
}
