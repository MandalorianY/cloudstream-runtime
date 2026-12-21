use super::*;
use serde_json::Value;
use std::collections::HashSet;

// Both search-scoped sets are bounded separately: VOD cards cannot crowd out Shorts.
const STREAM_ITEM: &str = "Lorg/schabi/newpipe/extractor/stream/StreamInfoItem;";
const SEARCH_SHORTS: usize = 2;
const SEARCH_VOD: usize = 3;

pub(crate) struct SearchFacts {
    shorts: HashSet<String>,
    vod_urls: HashSet<String>,
}

pub(crate) fn begin(vm: &mut Vm) {
    if let Some(service) = installed_service(vm) {
        let _ = set(vm, service, SEARCH_SHORTS, JValue::Int(0));
        let _ = set(vm, service, SEARCH_VOD, JValue::Int(0));
    }
}

pub(super) fn item_url(vm: &mut Vm, args: &[JValue]) -> ResultValue {
    let item = args[0];
    let url = slot(vm, item, 3);
    let which = match (slot(vm, item, 5), slot(vm, item, 6)) {
        (JValue::Int(1), _) => SEARCH_SHORTS,
        (_, JValue::Int(1)) if native_class_is(vm, item, STREAM_ITEM) => SEARCH_VOD,
        _ => return Ok(url),
    };
    if vm
        .str_ref_of_jvalue(url)
        .and_then(client::video_id)
        .is_none()
    {
        return Ok(url);
    }
    let Some(service) = installed_service(vm) else {
        return Ok(url);
    };
    let markers = match slot(vm, service, which) {
        JValue::Int(0) => {
            let list = object(vm, LIST, vec![])?;
            set(vm, service, which, list)?;
            list
        }
        markers => markers,
    };
    if let JValue::Obj(id) = markers {
        if let Some(Native::List(values)) = &mut vm.arena.objects[id as usize].native {
            if values.len() < 128 && !values.contains(&url) {
                values.push(url);
            }
        }
    }
    Ok(url)
}

fn take(vm: &mut Vm, which: usize, key: fn(&str) -> Option<&str>) -> HashSet<String> {
    let Some(service) = installed_service(vm) else {
        return HashSet::new();
    };
    let markers = slot(vm, service, which);
    let _ = set(vm, service, which, JValue::Null);
    let JValue::Obj(id) = markers else {
        return HashSet::new();
    };
    let Some(Native::List(values)) = &vm.arena.objects[id as usize].native else {
        return HashSet::new();
    };
    values
        .iter()
        .filter_map(|&url| key(vm.str_ref_of_jvalue(url)?).map(str::to_owned))
        .collect()
}

pub(crate) fn finish(vm: &mut Vm) -> SearchFacts {
    SearchFacts {
        shorts: take(vm, SEARCH_SHORTS, client::video_id),
        vod_urls: take(vm, SEARCH_VOD, |url| Some(url)),
    }
}

pub(crate) fn annotate(response: &mut Value, facts: &SearchFacts) {
    if facts.shorts.is_empty() && facts.vod_urls.is_empty() {
        return;
    }
    let cards = response.get_mut("items").and_then(Value::as_array_mut);
    for card in cards.into_iter().flatten() {
        // The extension still owns the URL. Match its returned video to the native marker without rewriting it.
        if card["url"]
            .as_str()
            .and_then(client::video_id)
            .is_some_and(|id| facts.shorts.contains(id))
        {
            card["videoFormat"] = Value::String("short".into());
        } else if card["type"] == "Others"
            && card["mediaKind"].is_null()
            && card["url"]
                .as_str()
                .is_some_and(|url| facts.vod_urls.contains(url))
        {
            card["mediaKind"] = Value::String("movie".into());
        }
    }
}

#[test]
fn explicit_marker_survives_search_encoding_without_changing_identity() {
    use serde_json::json;
    let mut runtime = crate::Runtime::prepare(
        include_bytes!("../../../../../Tests/Fixtures/custom-settings.cs3"),
        crate::bundled_sdk::BUNDLED_SDK,
    )
    .unwrap();
    let vm = runtime.context.vm();
    install(vm).unwrap();
    begin(vm);
    let short = "https://www.youtube.com/watch?v=fixture_123";
    let regular = "https://www.youtube.com/watch?v=another_456";
    let vod = "https://www.youtube.com/watch?v=realvod_123";
    for (address, marked, video) in [(short, 1, 0), (regular, 0, 0), (vod, 0, 1)] {
        let url = vm.alloc_string(address);
        let item = object(
            vm,
            &Kind::Stream.class("InfoItem"),
            vec![
                JValue::Null,
                JValue::Null,
                JValue::Null,
                url,
                JValue::Long(25),
                JValue::Int(marked),
                JValue::Int(video),
            ],
        )
        .unwrap();
        let returned = vm
            .invoke_virtual_args(item, "getUrl", "()Ljava/lang/String;", vec![])
            .unwrap();
        assert_eq!(vm.str_of_jvalue(returned).as_deref(), Some(address));
    }
    let mut response = json!({"hasNext":true,"items":[
        {"url":short,"name":"A video"},
        {"url":regular,"name":"#Shorts in the title"},
        {"url":"https://other.invalid/watch?v=fixture_123","name":"Unrelated"},
        {"url":vod,"name":"Verified","type":"Others"},
        {"url":vod,"name":"Live SDK type","type":"Live"},
        {"url":vod,"name":"Verified declared kind","type":"Others","mediaKind":"series"},
        {"url":format!("{vod}&some=value"),"name":"Different locator","type":"Others"}
    ]});
    crate::canonical::normalize(crate::operation::Operation::Search, &mut response);
    annotate(&mut response, &finish(vm));
    assert_eq!(response["items"][0]["videoFormat"], "short");
    assert_eq!(response["items"][0]["url"], short);
    assert!(response["items"][1].get("videoFormat").is_none());
    assert!(response["items"][2].get("videoFormat").is_none());
    assert_eq!(response["items"][3]["mediaKind"], "movie");
    assert_eq!(response["items"][4]["mediaKind"], "live");
    assert_eq!(response["items"][5]["mediaKind"], "series");
    assert!(response["items"][6]["mediaKind"].is_null());
    assert_eq!(response["hasNext"], true);
    let after = finish(vm);
    assert!(after.shorts.is_empty() && after.vod_urls.is_empty());
}
