use super::*;

#[test]
fn only_a_matching_muxed_url_clears_audio_tracks() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let muxed_url = "https://media.example/muxed";
    let muxed = vm.alloc_string(muxed_url);
    let map = vm
        .alloc_native("Ljava/util/HashMap;", Native::Map(vec![]))
        .unwrap()
        .as_obj() as usize;
    vm.arena.objects[map]
        .fields
        .extend([JValue::Null, JValue::Int(0), muxed]);
    let audio = json!(["https://media.example/audio"]);
    let mut separate = json!({"url":"https://media.example/separate","audioTracks":audio});
    let mut combined = json!({"url":muxed_url,"audioTracks":audio});
    normalize_audio(&vm, map, &mut separate);
    normalize_audio(&vm, map, &mut combined);
    assert_eq!(separate["audioTracks"], audio);
    assert_eq!(combined["audioTracks"], json!([]));
}

#[test]
fn snapshot_budget_is_shared_across_renditions_and_counts_encoded_bytes() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let mut items = Vec::new();
    for quality in [360, 720, 1080] {
        items.push((JValue::Int(quality), vm.alloc_string("é")));
    }
    items.push((JValue::Int(2160), JValue::Null));
    let map = vm
        .alloc_native("Ljava/util/HashMap;", Native::Map(items))
        .unwrap()
        .as_obj() as usize;
    assert_eq!(
        remaining_snapshot_bytes(&vm, map),
        Some(MAX_SNAPSHOT_BYTES - 6)
    );
    let large = vm.alloc_string(&"x".repeat(MAX_SNAPSHOT_BYTES - 5));
    if let Some(Native::Map(items)) = &mut vm.arena.objects[map].native {
        items[3].1 = large;
    }
    assert_eq!(remaining_snapshot_bytes(&vm, map), None);
}

#[test]
fn sidecars_inherit_only_default_agent() {
    let mut links = vec![json!({"headers":{"Cookie":"video"},"audioTracks":[
        {"url":"https://audio.example/a"}, {"headers":{"user-agent":"custom"}}]})];
    inherit_user_agent(&mut links, "default");
    assert_eq!(
        links[0]["audioTracks"][0]["headers"],
        json!({"User-Agent":"default"})
    );
    assert_eq!(
        links[0]["audioTracks"][1]["headers"],
        json!({"user-agent":"custom"})
    );
}

#[test]
fn protected_links_do_not_end_first_link_search() {
    assert!(protected_link(&json!({"uuid":{"mostSignificantBits":42}})));
    assert!(protected_link(
        &json!({"licenseUrl":"https://license.example/"})
    ));
    assert!(!protected_link(
        &json!({"uuid":null,"url":"https://media.example/"})
    ));
}

#[test]
fn ogg_video_does_not_end_first_link_search() {
    for (url, kind, expected) in [
        ("https://media.example/film.ogv?download=1", "VIDEO", false),
        (
            "https://media.example/full%20hd%2EoGv?x=.mp4",
            "VIDEO",
            false,
        ),
        ("https://media.example/film.%6F%47%56", "VIDEO", false),
        (
            "https://media.example/film.mp4?hint=film.ogv",
            "VIDEO",
            true,
        ),
        ("https://media.ogv?hint=film.ogv", "VIDEO", true),
        ("https://media.example/recording.ogg", "VIDEO", true),
        ("https://media.example/playlist.ogv", "M3U8", true),
    ] {
        assert_eq!(
            early_candidate(&json!({"url":url,"type":kind})),
            expected,
            "{url}"
        );
    }
}

#[test]
fn guest_callback_reports_each_link_before_final_results() {
    use std::sync::{Arc, Mutex};

    let mut runtime = crate::Runtime::prepare(
        include_bytes!("../../../../../Tests/Fixtures/catalog.cs3"),
        &[include_bytes!(
            "../../../../../Resources/Cloudstream/cloudstream.dex"
        )],
    )
    .expect("prepare adapter runtime");
    let vm = runtime.context.vm();
    let delivered = Arc::new(Mutex::new(Vec::new()));
    let observed = Arc::clone(&delivered);
    vm.event_sink = Some(Arc::new(move |event| {
        observed.lock().unwrap().push(event.clone());
    }));

    let (subtitles, collector) = collectors(
        vm,
        LinkOptions {
            report_links: true,
            ..Default::default()
        },
    )
    .expect("link collector");
    let caption = vm.alloc_string("caption");
    capture(vm, &[subtitles, caption]).unwrap();
    let first = vm.alloc_string("first link");
    capture(vm, &[collector, first]).expect("first link");
    assert_eq!(
        delivered.lock().unwrap()[0]["runtimeEvent"]["links"],
        json!(["first link"])
    );
    assert!(delivered.lock().unwrap()[0]["runtimeEvent"]
        .get("subtitles")
        .is_none());
    assert_eq!(output(vm).unwrap()["subtitles"], json!(["caption"]));
    let second = vm.alloc_string("second link");
    capture(vm, &[collector, second]).expect("second link");
    assert_eq!(
        delivered.lock().unwrap()[1]["runtimeEvent"]["links"],
        json!(["second link"])
    );
    assert_eq!(
        output(vm).unwrap()["links"],
        json!(["first link", "second link"])
    );
}

#[test]
fn resources_inherit_sdk_agent_without_changing_signed_urls_or_credentials() {
    let original = json!({"url":"https://cdn.example/video?signature=opaque", "headers":{"Cookie":"session=fixture", "Referer":"https://catalog.example/"}});
    let mut resources = vec![
        original.clone(),
        json!({"url":"https://cdn.example/sub.vtt", "headers":null}),
        json!({"url":"https://cdn.example/other"}),
    ];
    inherit_user_agent(&mut resources, "sdk-agent");
    assert_eq!(resources[0]["url"], original["url"]);
    assert_eq!(
        resources[0]["headers"]["Cookie"],
        original["headers"]["Cookie"]
    );
    assert_eq!(
        resources[0]["headers"]["Referer"],
        original["headers"]["Referer"]
    );
    for resource in resources {
        assert_eq!(resource["headers"]["User-Agent"], "sdk-agent");
    }
}

#[test]
fn extension_agent_overrides_are_case_insensitive_and_not_replaced() {
    let mut resources = vec![
        json!({"headers":{"user-agent":"custom-agent"}}),
        json!({"headers":{"USER-AGENT":""}}),
    ];
    let original = resources.clone();
    inherit_user_agent(&mut resources, "sdk-agent");
    assert_eq!(resources, original);
}
