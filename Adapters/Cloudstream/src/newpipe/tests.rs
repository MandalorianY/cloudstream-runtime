use super::*;
use dexvm::vm::native::http::HttpResp;
use serde_json::{json, Value};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};

const WATCH: &str = "https://www.youtube.com/watch?v=fixture_123";
const VISITOR: &str = "https://www.youtube.com/youtubei/v1/visitor_id?prettyPrint=false";
const PLAYER: &str = "https://youtubei.googleapis.com/youtubei/v1/player?prettyPrint=false";

fn page(data: Value, live: bool) -> String {
    json!({"videoDetails":{"videoId":"fixture_123","isLive":live},
        "playabilityStatus":{"status":"OK"},"streamingData":data,
        "captions":{"playerCaptionsTracklistRenderer":{"captionTracks":[
            {"baseUrl":"https://media.example/sub","languageCode":"fr","name":{"simpleText":"French"}}]}}})
    .to_string()
}

fn adaptive() -> Value {
    json!({"adaptiveFormats":[
        {"url":"https://media.example/video.mp4","height":720,"mimeType":"video/mp4; codecs=\"avc1.42\""},
        {"url":"https://media.example/audio.m4a","mimeType":"audio/mp4"}]})
}

fn extract_url(input: &str, response: String) -> Value {
    let mut runtime = crate::Runtime::prepare(
        include_bytes!("../../../../Tests/Fixtures/custom-settings.cs3"),
        crate::bundled_sdk::BUNDLED_SDK,
    )
    .unwrap();
    let calls = Arc::new(AtomicUsize::new(0));
    let observed = calls.clone();
    runtime.set_http(move |request| {
        let index = observed.fetch_add(1, Ordering::SeqCst);
        assert_eq!(request.method, "POST");
        let body: Value = serde_json::from_slice(request.body.as_ref().unwrap()).unwrap();
        assert_eq!(body["context"]["client"]["clientName"], "VISIONOS");
        assert_eq!(
            request.headers[0],
            ("Content-Type".into(), "application/json".into())
        );
        if index == 0 {
            assert_eq!(request.url, VISITOR);
            assert!(body["context"]["client"]["visitorData"].is_null());
            return Ok(HttpResp::ok(
                json!({"responseContext":{"visitorData":"client-visitor"}}).to_string(),
            ));
        }
        assert_eq!(
            index, 1,
            "player requests must not retry or share another invocation's visitor"
        );
        assert_eq!(request.url, PLAYER);
        assert_eq!(body["videoId"], "fixture_123");
        assert_eq!(body["context"]["client"]["visitorData"], "client-visitor");
        Ok(HttpResp::ok(response.clone()))
    });
    let result = runtime.extract(input, "").unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    result
}

fn extract(data: Value, live: bool) -> Value {
    extract_url(WATCH, page(data, live))
}

#[test]
fn live_sdk_callback() {
    let result = extract(
        json!({"hlsManifestUrl":"https://media.example/live.m3u8"}),
        true,
    );
    assert_eq!(
        result["links"][0]["url"], "https://media.example/live.m3u8",
        "{result}"
    );
    assert_eq!(result["links"][0]["name"], "YouTube Live");
}

#[test]
fn adaptive_sdk_callbacks() {
    let result = extract(adaptive(), false);
    assert_eq!(result["links"][0]["quality"], 720, "{result}");
    assert_eq!(
        result["links"][0]["audioTracks"][0]["url"],
        "https://media.example/audio.m4a"
    );
    assert_eq!(
        result["subtitles"][0]["url"],
        "https://media.example/sub?fmt=vtt"
    );
}

#[test]
fn rejects_broken_unavailable_and_oversized_sections() {
    let payload = page(adaptive(), false);
    for invalid in [
        payload.replace("fixture_123", "another_123"),
        payload.replace("OK", "LOGIN_REQUIRED"),
        payload.replace("https://", "file://"),
        String::new(),
        format!("{payload} trailing"),
    ] {
        assert!(player::parse(invalid.as_bytes(), "fixture_123").is_err());
    }
    let mut response: Value = serde_json::from_str(&payload).unwrap();
    response["streamingData"] = json!({"oversized":"x".repeat(256 * 1024)});
    assert_eq!(
        player::parse(response.to_string().as_bytes(), "fixture_123").err(),
        Some("oversized player section")
    );
}

#[test]
fn encrypted_or_unpaired_media_is_not_returned() {
    for video in [
        json!({"drmFamilies":["protected"]}),
        json!({"signatureCipher":"opaque"}),
        json!({"url":"file:///test"}),
    ] {
        let mut data = adaptive();
        data["adaptiveFormats"][0]
            .as_object_mut()
            .unwrap()
            .extend(video.as_object().unwrap().clone());
        assert!(player::parse(page(data, false).as_bytes(), "fixture_123").is_err());
    }
}

#[test]
fn progressive_sdk_link_does_not_inherit_a_separate_soundtrack() {
    let result = extract(
        json!({
            "adaptiveFormats":[{"url":"https://media.example/audio","mimeType":"audio/mp4"}],
            "formats":[{"url":"https://media.example/movie.mp4","height":360,"mimeType":"video/mp4","audioChannels":2}]
        }),
        false,
    );
    assert_eq!(
        result["links"][0]["url"], "https://media.example/movie.mp4",
        "{result}"
    );
    assert!(result["links"][0]["audioTracks"]
        .as_array()
        .is_none_or(Vec::is_empty));
}

#[test]
fn vod_hls_uses_guest_type_inference_without_fake_live_or_external_audio() {
    let result = extract(
        json!({"hlsManifestUrl":"https://media.example/vod.m3u8"}),
        false,
    );
    assert_eq!(
        result["links"][0]["url"], "https://media.example/vod.m3u8",
        "{result}"
    );
    assert_eq!(result["links"][0]["type"], "M3U8", "{result}");
    assert_eq!(result["links"][0]["name"], "YouTube HLS", "{result}");
    assert!(result["links"][0]["audioTracks"]
        .as_array()
        .is_none_or(Vec::is_empty));
    assert_eq!(
        result["subtitles"][0]["url"],
        "https://media.example/sub?fmt=vtt"
    );
}

#[test]
fn unavailable_player_does_not_retry_other_clients() {
    for status in ["LOGIN_REQUIRED", "UNPLAYABLE", "ERROR"] {
        let result = extract_url(
            WATCH,
            json!({"playabilityStatus":{"status":status}}).to_string(),
        );
        assert!(
            result["links"].as_array().is_none_or(Vec::is_empty),
            "{result}"
        );
    }
}

#[test]
fn sdk_url_variants_share_the_same_player_contract() {
    for input in [
        "https://youtu.be/fixture_123",
        "https://m.youtube.com/watch?v=fixture_123",
        "https://www.youtube-nocookie.com/embed/fixture_123",
        "https://www.youtube.com/shorts/fixture_123",
    ] {
        let result = extract_url(input, page(adaptive(), false));
        assert_eq!(result["links"][0]["quality"], 720, "{result}");
    }
    for invalid in [
        "https://youtube.com.evil/watch?v=fixture_123",
        "https://youtube.com@evil/watch?v=fixture_123",
        "file:///fixture_123",
        "https://www.youtube.com/watch?v=invalid",
        "https://youtu.be/fixture_123/extra",
    ] {
        assert!(client::video_id(invalid).is_none());
    }
}

#[test]
fn independent_vms_overlap_player_requests() {
    std::thread::scope(|scope| {
        let barrier = Arc::new((std::sync::Mutex::new(0), std::sync::Condvar::new()));
        let workers: Vec<_> = (0..2)
            .map(|_| {
                let barrier = barrier.clone();
                scope.spawn(move || {
                    let mut runtime = crate::Runtime::prepare(
                        include_bytes!("../../../../Tests/Fixtures/custom-settings.cs3"),
                        crate::bundled_sdk::BUNDLED_SDK,
                    )
                    .unwrap();
                    runtime.set_http(move |request| {
                        if request.url == VISITOR {
                            let (count, ready) = &*barrier;
                            let mut active = count.lock().unwrap();
                            *active += 1;
                            ready.notify_all();
                            let (active, _) = ready
                                .wait_timeout_while(
                                    active,
                                    std::time::Duration::from_secs(2),
                                    |n| *n < 2,
                                )
                                .unwrap();
                            assert_eq!(*active, 2, "independent player requests must overlap");
                            Ok(HttpResp::ok(
                                json!({"responseContext":{"visitorData":"isolated"}}).to_string(),
                            ))
                        } else {
                            Ok(HttpResp::ok(page(adaptive(), false)))
                        }
                    });
                    assert_eq!(
                        runtime.extract(WATCH, "").unwrap()["links"][0]["quality"],
                        720
                    );
                })
            })
            .collect();
        for worker in workers {
            worker.join().unwrap();
        }
    });
}

#[test]
fn subtitle_format_preserves_signed_query_and_replaces_only_fmt() {
    let payload = page(adaptive(), false).replace(
        "https://media.example/sub",
        "https://media.example/sub?sig=a%2Bb&fmt=ttml&lang=tr",
    );
    let result = extract_url(WATCH, payload);
    assert_eq!(
        result["subtitles"][0]["url"],
        "https://media.example/sub?sig=a%2Bb&lang=tr&fmt=vtt"
    );
}

#[test]
fn vod_master_does_not_hide_adaptive_or_progressive_links() {
    let mut data = adaptive();
    data["hlsManifestUrl"] = json!("https://media.example/master.m3u8");
    data["formats"] = json!([{"url":"https://media.example/full.mp4","mimeType":"video/mp4","height":360,"audioChannels":2}]);
    let result = extract(data, false);
    let links = result["links"].as_array().unwrap();
    assert_eq!(links.len(), 3, "{result}");
    assert_eq!(links[0]["type"], "M3U8");
    for link in &links[..2] {
        assert!(
            link["audioTracks"].as_array().is_none_or(Vec::is_empty),
            "{link}"
        );
    }
    assert_eq!(
        links[2]["audioTracks"][0]["url"],
        "https://media.example/audio.m4a"
    );
}

#[test]
fn incomplete_public_response_can_use_web_player_for_the_same_video() {
    let html = format!(
        "var ytInitialPlayerResponse = null; ytInitialPlayerResponse = {}; </script>",
        page(adaptive(), false)
    );
    assert!(player::embedded(html.as_bytes(), "other_video").is_err());
    let mut runtime = crate::Runtime::prepare(
        include_bytes!("../../../../Tests/Fixtures/custom-settings.cs3"),
        crate::bundled_sdk::BUNDLED_SDK,
    )
    .unwrap();
    runtime.set_http(move |request| match request.url.as_str() {
        VISITOR => Ok(HttpResp::ok(json!({"responseContext":{"visitorData":"visitor"}}).to_string())),
        PLAYER => Ok(HttpResp::ok(page(json!({}), false))),
        WATCH => {
            assert_eq!(request.method, "GET");
            assert!(request.body.is_none());
            Ok(HttpResp::ok(html.clone()))
        }
        _ => panic!("unexpected request"),
    });
    let result = runtime.extract(WATCH, "").unwrap();
    assert_eq!(result["links"][0]["url"], "https://media.example/video.mp4");
}

#[test]
fn metadata_tracks_and_live_captions_are_retained() {
    let mut data = adaptive();
    data["adaptiveFormats"][0]["width"] = json!(1280);
    data["adaptiveFormats"][0]["fps"] = json!(60);
    data["adaptiveFormats"][1]["bitrate"] = json!(128000);
    data["dashManifestUrl"] = json!("https://media.example/manifest.mpd");
    let mut raw: Value = serde_json::from_str(&page(data, false)).unwrap();
    raw["videoDetails"]["lengthSeconds"] = json!("320");
    raw["videoDetails"]["viewCount"] = json!("5000000000");
    let tracks = player::parse(raw.to_string().as_bytes(), "fixture_123").unwrap();
    assert_eq!((tracks.views, tracks.duration), (5000000000, 320));
    assert_eq!((tracks.video[0].width, tracks.video[0].fps), (1280, 60));
    assert_eq!(tracks.audio[0].bitrate, 128000);
    assert_eq!(
        tracks.dash.as_deref(),
        Some("https://media.example/manifest.mpd")
    );
    let live = page(
        json!({"hlsManifestUrl":"https://media.example/live.m3u8"}),
        true,
    );
    assert_eq!(
        player::parse(live.as_bytes(), "fixture_123")
            .unwrap()
            .captions
            .len(),
        1
    );
}
