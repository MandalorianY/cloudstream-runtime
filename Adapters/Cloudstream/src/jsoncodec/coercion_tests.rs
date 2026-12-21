use super::decoding::{decode_value, integer, DecodeSchemas};
use super::*;
#[test]
fn repeated_models_reuse_metadata_but_keep_independent_values() {
    let mut runtime = crate::Runtime::prepare(
        include_bytes!("../../../../Tests/Fixtures/runtime-fixture.dex"),
        crate::bundled_sdk::BUNDLED_SDK,
    )
    .unwrap();
    let vm = runtime.context.vm();
    let ty =
        parse_ty("Ljava/util/List<Lapp/cloudstream/RuntimeFixture$AnnotatedMetadata;>;").unwrap();
    let input = json!([{"original_title":"First"}, {"original_title":"Second"}]);
    let mut schemas = DecodeSchemas::new();
    let result = decode_value(
        vm,
        input,
        &ty,
        0,
        DecodeFeatures::default(),
        &mut schemas,
        &str::to_owned,
    )
    .unwrap();
    assert_eq!(schemas.len(), 1);
    let output = encode(vm, result, 0).unwrap();
    assert_eq!(output[0]["original_title"], "First");
    assert_eq!(output[1]["original_title"], "Second");
}

#[test]
fn empty_json_coercion_is_opt_in_and_keeps_real_empty_values() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let string = parse_ty("Ljava/lang/String;").unwrap();
    let list = parse_ty("Ljava/util/List<Ljava/lang/String;>;").unwrap();
    let mut features = DecodeFeatures::default();
    assert!(decode(&mut vm, json!([]), &string, 0, features).is_err());
    features.empty_array_as_null = true;
    features.empty_string_as_null = true;
    assert_eq!(
        decode(&mut vm, json!([]), &string, 0, features).unwrap(),
        JValue::Null
    );
    assert_eq!(
        decode(&mut vm, json!(""), &list, 0, features).unwrap(),
        JValue::Null
    );
    assert!(!decode(&mut vm, json!([]), &list, 0, features)
        .unwrap()
        .is_null_ref());
    assert!(!decode(&mut vm, json!(""), &string, 0, features)
        .unwrap()
        .is_null_ref());
    assert!(decode(&mut vm, json!(["one"]), &string, 0, features).is_err());
}

#[test]
fn nested_collection_mismatches_are_catchable_by_the_guest() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    for (target, input) in [
        (
            "Ljava/util/List<Ljava/util/List<Ljava/lang/String;>;>;",
            json!([{}]),
        ),
        (
            "Ljava/util/Map<Ljava/lang/String;Ljava/lang/String;>;",
            json!([]),
        ),
    ] {
        let ty = parse_ty(target).unwrap();
        let result = decode(&mut vm, input, &ty, 0, DecodeFeatures::default());
        assert!(matches!(result, Err(NatErr::Throw(_))), "{result:?}");
    }
}

#[test]
fn jackson_single_value_as_array_uses_the_mapper_setting() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let ty = parse_ty("Ljava/util/List<Ljava/lang/String;>;").unwrap();
    let mut features = DecodeFeatures {
        accept_float_as_int: true,
        ..Default::default()
    };
    assert!(decode(&mut vm, json!("artist"), &ty, 0, features).is_err());
    features.accept_single_value_as_array = true;
    let list = decode(&mut vm, json!("artist"), &ty, 0, features).unwrap();
    let Some(Native::List(values)) = vm
        .arena
        .get(list.as_obj())
        .and_then(|object| object.native.as_ref())
    else {
        panic!("expected a list");
    };
    assert_eq!(values.len(), 1);
    assert_eq!(text(&vm, values[0]).unwrap(), "artist");
}

#[test]
fn jackson_decodes_boxed_floats_from_numbers_and_numeric_strings() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let ty = parse_ty("Ljava/lang/Float;").unwrap();
    let features = DecodeFeatures {
        accept_float_as_int: true,
        ..Default::default()
    };
    for input in [json!(1234.5), json!(" 1234.5 ")] {
        let decoded = decode(&mut vm, input, &ty, 0, features).unwrap();
        assert!(
            matches!(vm.arena.get(decoded.as_obj()).and_then(|object| object.native.as_ref()),
                         Some(Native::FloatBox(value)) if *value == 1234.5)
        );
    }
    assert_eq!(
        decode(&mut vm, Value::Null, &ty, 0, features).unwrap(),
        JValue::Null
    );
    assert!(decode(&mut vm, json!({}), &ty, 0, features).is_err());
}

#[test]
fn jackson_integral_coercion_truncates_only_when_enabled_and_checks_bounds() {
    for (input, expected) in [
        (json!(1420.9), 1420),
        (json!(-1.9), -1),
        (json!(" 42 "), 42),
        (json!(i64::MAX), i64::MAX),
    ] {
        assert_eq!(integer(&input, true).unwrap(), expected);
    }
    assert!(integer(&json!(1.1), false).is_err());
    assert_eq!(integer(&json!(42), false).unwrap(), 42);
    for invalid in [
        json!(9223372036854775808u64),
        json!(9223372036854775808.0),
        json!(-1e30),
        json!("oops"),
        json!(true),
        json!({}),
    ] {
        assert!(integer(&invalid, true).is_err());
    }
}

#[test]
fn enum_json_round_trips_the_guest_constant_and_rejects_unknown_names() {
    let mut runtime = crate::Runtime::prepare(
        include_bytes!("../../../../Tests/Fixtures/runtime-fixture.dex"),
        crate::bundled_sdk::BUNDLED_SDK,
    )
    .unwrap();
    let vm = runtime.context.vm();
    let ty = parse_ty("Lcom/lagradost/cloudstream3/TvType;").unwrap();
    let movie = decode(vm, json!("Movie"), &ty, 0, DecodeFeatures::default()).unwrap();
    assert_eq!(encode(vm, movie, 0).unwrap(), json!("Movie"));
    assert_eq!(
        movie,
        decode(vm, json!("Movie"), &ty, 0, DecodeFeatures::default()).unwrap()
    );
    assert!(matches!(
        decode(
            vm,
            json!("notAnEnumConstant"),
            &ty,
            0,
            DecodeFeatures::default()
        ),
        Err(NatErr::Throw(_))
    ));
}
