use super::*;
#[test]
fn card_titles_are_normalized_on_every_catalog_path() {
    let url = r#"{"route":{"episode":4},"t\u0069tle":"Épisode \ud83c\udfac"}"#;
    let card = json!({"name":" \u{200b}\u{00a0}", "url":url, "type":"Live"});
    let expected = json!({"name":"Épisode 🎬", "url":url, "type":"Live", "mediaKind":"live"});
    for (operation, mut reply, path) in [
        (
            Operation::Home,
            json!({"shelves":[{"items":[card]}]}),
            "/shelves/0/items/0",
        ),
        (Operation::Search, json!([card]), "/items/0"),
        (
            Operation::Details,
            json!({"recommendations":[card]}),
            "/recommendations/0",
        ),
        (
            Operation::SeasonDetails,
            json!({"recommendations":[card]}),
            "/recommendations/0",
        ),
    ] {
        normalize(operation, &mut reply);
        assert_eq!(reply.pointer(path), Some(&expected));
        let once = reply.clone();
        normalize(operation, &mut reply);
        assert_eq!(once, reply);
    }
}

#[test]
fn card_title_does_not_override_names_or_guess_from_bad_locators() {
    let sized = |length| {
        let empty = r#"{"title":"Exact limit","padding":""}"#;
        empty.replacen(
            r#""""#,
            &format!(r#""{}""#, "x".repeat(length - empty.len())),
            1,
        )
    };
    for (name, url, expected) in [
        ("Provided", r#"{"title":"Other"}"#.into(), "Provided"),
        ("", r#"{"data":{"title":"Nested"}}"#.into(), ""),
        ("", r#"{"title":"One","title":"Two"}"#.into(), ""),
        ("", r#"{"title":null}"#.into(), ""),
        ("", r#"{"title":"\u200b\u00a0"}"#.into(), ""),
        ("", r#"{"title":"\ud800"}"#.into(), ""),
        ("", r#"{"title":"Name",}"#.into(), ""),
        ("", r#"{"title":"Name"}extra"#.into(), ""),
        ("", r#"{"title":"Name","other":"\ud800"}"#.into(), "Name"),
        ("", sized(64 * 1024), "Exact limit"),
        ("", sized(64 * 1024 + 1), ""),
    ] {
        let mut reply = json!([{"name":name, "url":url}]);
        normalize(Operation::Search, &mut reply);
        assert_eq!(reply["items"][0]["name"], expected);
        assert_eq!(reply["items"][0]["url"], url);
    }
}

#[test]
fn episode_air_dates_are_portable_without_changing_raw_dates() {
    let input = json!({
        "episodes": [
            {"data":"positive","date":1700000000123u64},
            {"data":"zero","date":0},
            {"data":"negative","date":-1},
            {"data":"null","date":null},
            {"data":"wrong-type","date":"tomorrow"},
            {"data":"omitted","airDateSeconds":42}
        ]
    });
    for operation in [Operation::Details, Operation::SeasonDetails] {
        let mut value = input.clone();
        normalize(operation, &mut value);
        let rows = value["episodes"].as_array().unwrap();
        assert_eq!(rows[0]["airDateSeconds"], json!(1700000000.123));
        assert_eq!(rows[1]["airDateSeconds"], json!(0.0));
        for row in &rows[2..5] {
            assert_eq!(row.get("airDateSeconds"), Some(&Value::Null));
        }
        assert!(rows[5].get("airDateSeconds").is_none());
        for (row, old) in rows.iter().zip(input["episodes"].as_array().unwrap()) {
            assert_eq!(row["data"], old["data"]);
            assert_eq!(row.get("date"), old.get("date"));
        }
        let normalized = value.clone();
        normalize(operation, &mut value);
        assert_eq!(normalized, value);
    }
}

#[test]
fn search_and_episode_generations_share_one_shape() {
    let mut v = json!([{"rating":8250}]);
    normalize(Operation::Search, &mut v);
    assert_eq!(
        v,
        json!({"items":[{"normalizedRating":8.25}],"hasNext":false})
    );
    let mut page = json!({"items":[{"score":{"data":825000000}}]});
    normalize(Operation::Search, &mut page);
    assert_eq!(
        page,
        json!({"items":[{"normalizedRating":8.25}],"hasNext":true})
    );
    let mut detail = json!({"rating":10001,"episodes":{"None":[{"data":"a"},{"data":"a"}],"Subbed":[{"data":"a","rating":90}]}});
    normalize(Operation::Details, &mut detail);
    assert!(detail["normalizedRating"].is_null());
    assert_eq!(
        detail["episodes"],
        json!([{"data":"a","variant":null,"displayNumber":1},{"data":"a","variant":"Subbed","normalizedRating":9.0,"displayNumber":1}])
    );
}
#[test]
fn legacy_streams_preserve_typed_precedence_and_signed_uuid() {
    let mut value = json!([{"isM3u8":true,"isDash":true,"quality":400,"uuid":{"mostSigBits":0,"leastSigBits":-1}},{"type":"M3U8","isDash":true,"referer":"r","headers":{"refERer":"explicit"}}]);
    streams(&mut value);
    assert_eq!(value["links"][0]["type"], "DASH");
    assert!(value["links"][0].get("isM3u8").is_none());
    assert!(value["links"][0].get("isDash").is_none());
    assert!(value["links"][1].get("referer").is_none());
    assert!(value["links"][0]["quality"].is_null());
    assert_eq!(
        value["links"][0]["uuid"],
        "00000000-0000-0000-ffff-ffffffffffff"
    );
    assert_eq!(value["links"][1]["type"], "M3U8");
    assert_eq!(value["links"][1]["headers"], json!({"refERer":"explicit"}));
}
#[test]
fn subtitle_ownership_uses_the_longest_extractor() {
    let mut v = json!({"links":[{"source":"A"},{"source":"A B"}],"subtitles":[{"lang":"A B en","url":"x"},{"lang":"A B en","url":"x"},{"lang":"Upload captions","url":"x"}]});
    streams(&mut v);
    assert_eq!(
        v["subtitles"],
        json!([{"lang":"A B en","url":"x","langTag":"en","resolvedSource":"a b"}])
    );
}

#[test]
fn subtitle_duplicates_keep_distinct_transport_and_language_in_order() {
    let url = "https://media.example/caption.vtt?format=original";
    let mut reply = json!({
        "links": [{"source":"Mirror"}],
        "subtitles": [
            {"lang":"Mirror English","url":url,"headers":{"Referer":1}},
            {"lang":"Mirror English","url":url,"headers":{"Referer":"https://first.example/"}},
            {"lang":"Mirror English","url":url,"langTag":"en","headers":{"referer":"https://first.example/"}},
            {"lang":"Mirror English","url":url,"headers":{"Referer":"https://second.example/"}},
            {"lang":"Mirror English","url":url,"langTag":"en-GB","headers":{"Referer":"https://first.example/"}}
        ]
    });
    normalize(Operation::Streams, &mut reply);
    let tracks = reply["subtitles"].as_array().unwrap();
    assert_eq!(tracks.len(), 4);
    assert!(tracks[0]["headers"]["Referer"].is_number());
    assert_eq!(tracks[1]["headers"]["Referer"], "https://first.example/");
    assert_eq!(tracks[2]["headers"]["Referer"], "https://second.example/");
    assert_eq!(tracks[3]["langTag"], "en-GB");
    assert!(tracks.iter().all(|track| track["url"] == url));
    let once = reply.clone();
    normalize(Operation::Streams, &mut reply);
    assert_eq!(reply, once);
}

#[test]
fn subtitle_language_codes_require_a_complete_known_label() {
    let mut v = json!({
        "links": [{"source":"Mirror"}],
        "subtitles": [
            {"lang":"Mirror  fr","url":"one","headers":{"Referer":"https://catalog.example/"}},
            {"lang":"Mirror ast","url":"two"},
            {"lang":"Mirror fr-CA","url":"three","langTag":"fr-CA"},
            {"lang":"Mirror Ga","url":"four"},
            {"lang":"Mirror French","url":"five"},
            {"lang":"Mirror zz","url":"six"},
            {"lang":"Unknown station en","url":"seven"}
        ]
    });
    streams(&mut v);
    assert_eq!(
        v["subtitles"],
        json!([
            {"lang":"Mirror  fr","url":"one","langTag":"fr","resolvedSource":"mirror","headers":{"Referer":"https://catalog.example/"}},
            {"lang":"Mirror ast","url":"two","langTag":"ast","resolvedSource":"mirror"},
            {"lang":"Mirror fr-CA","url":"three","langTag":"fr-CA","resolvedSource":"mirror"},
            {"lang":"Mirror Ga","url":"four","langTag":"gaa","resolvedSource":"mirror"},
            {"lang":"Mirror French","url":"five","langTag":"fr","resolvedSource":"mirror"},
            {"lang":"Mirror zz","url":"six","resolvedSource":"mirror"},
            {"lang":"Unknown station en","url":"seven","resolvedSource":null}
        ])
    );
}

#[test]
fn empty_subtitles_still_normalize_links() {
    for mut reply in [
        json!([{"source":"A","isM3u8":true}]),
        json!({"links":[{"source":"A","isM3u8":true}]}),
    ] {
        streams(&mut reply);
        assert_eq!(reply["links"][0]["type"], "M3U8");
        assert!(reply["links"][0].get("isM3u8").is_none());
    }
}

#[test]
fn equal_length_sources_keep_the_longest_unicode_match() {
    let mut reply = json!({
        "links":[{"source":"É"},{"source":"É X"},{"source":"É Y"},{"source":"É X"}],
        "subtitles":[{"lang":"É X en","url":"caption"}]
    });
    streams(&mut reply);
    assert_eq!(reply["subtitles"][0]["resolvedSource"], "é x");
    assert_eq!(reply["subtitles"][0]["langTag"], "en");
}
