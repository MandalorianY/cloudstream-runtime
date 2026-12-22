//! Bounded NewPipe player requests. No watch-page DOM or global client state.
//! Client metadata follows the Android host's NewPipeExtractor v0.26.3 contract.
use super::{player, unavailable};
use dexvm::vm::{
    native::http::{checked_request, HttpData},
    NatErr, Vm,
};
use serde_json::{json, Value};

pub(super) fn streams(vm: &mut Vm, video: &str) -> Result<player::Streams, NatErr> {
    vm.execution
        .check_allocation(1024 * 1024)
        .map_err(NatErr::Fatal)?;
    let mut client = json!({
        "clientName":"VISIONOS", "clientVersion":"1.02", "clientScreen":"WATCH",
        "platform":"MOBILE", "deviceMake":"Apple", "deviceModel":"RealityDevice14,1",
        "osName":"visionOS", "osVersion":"25.6.0.23O471", "hl":"en", "gl":"US"
    });
    // Visitor data must belong to this client. Reusing the watch page's web
    // visitor can return LOGIN_REQUIRED even for an otherwise public video.
    let body = request(
        vm,
        "https://www.youtube.com/youtubei/v1/visitor_id?prettyPrint=false",
        json!({"context":{"client":client}}),
    )?;
    let context = player::Player::from_json(&body)
        .and_then(|p| p.section("responseContext", 65536))
        .map_err(|why| unavailable(vm, why))?;
    let visitor = context["visitorData"]
        .as_str()
        .filter(|v| !v.is_empty() && v.len() <= 16384)
        .ok_or_else(|| unavailable(vm, "missing visitor data"))?;
    client["visitorData"] = json!(visitor);
    drop(body);
    drop(context);
    let body = request(
        vm,
        "https://youtubei.googleapis.com/youtubei/v1/player?prettyPrint=false",
        json!({"context":{"client":client}, "videoId":video,
            "contentCheckOk":true, "racyCheckOk":true}),
    )?;
    let parsed = player::Player::from_json(&body).and_then(|p| p.streams(video));
    drop(body);
    match parsed {
        // Only an OK, matching response without a complete direct presentation
        // qualifies. Never retry a denial, authentication or identity failure.
        Err("no direct adaptive audio/video pair") => web_streams(vm, video),
        other => other.map_err(|why| unavailable(vm, why)),
    }
}

fn web_streams(vm: &mut Vm, video: &str) -> Result<player::Streams, NatErr> {
    const LIMIT: usize = 3 * 1024 * 1024;
    vm.execution
        .check_allocation(LIMIT)
        .map_err(NatErr::Fatal)?;
    let response = checked_request(
        vm,
        HttpData {
            url: format!("https://www.youtube.com/watch?v={video}"),
            method: "GET".into(),
            headers: vec![("Accept".into(), "text/html".into())],
            body: None,
            connect_timeout_ms: None,
            read_timeout_ms: None,
            proxy: None,
            follow_redirects: Some(true),
            use_caches: Some(false),
            pool_epoch: 0,
            client_identity: Vec::new(),
        },
    )?;
    let body = response.body.unwrap_or_default();
    if response.code != 200 || body.len() > LIMIT {
        return Err(unavailable(vm, "watch response unavailable"));
    }
    player::embedded(&body, video).map_err(|why| unavailable(vm, why))
}

fn request(vm: &mut Vm, url: &str, body: Value) -> Result<Vec<u8>, NatErr> {
    let response = checked_request(vm, HttpData {
        url: url.into(), method:"POST".into(),
        headers:vec![
            ("Content-Type".into(), "application/json".into()),
            ("User-Agent".into(), "Mozilla/5.0 (Macintosh; Intel Mac OS X 15_7_3) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15".into()),
        ],
        body:Some(body.to_string().into_bytes()), connect_timeout_ms:None, read_timeout_ms:None,
        proxy: None,
        follow_redirects:Some(true), use_caches:Some(false), pool_epoch:0,
        client_identity: Vec::new(),
    })?;
    let body = response.body.unwrap_or_default();
    if response.code != 200 || body.len() > 512 * 1024 {
        return Err(unavailable(vm, "player response unavailable"));
    }
    Ok(body)
}

// StreamInfo accepts all SDK YouTube variants; normalize before broker access.
pub(super) fn video_id(url: &str) -> Option<&str> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let (host, rest) = rest.split_once('/')?;
    if !matches!(
        host,
        "youtube.com"
            | "www.youtube.com"
            | "m.youtube.com"
            | "music.youtube.com"
            | "youtube-nocookie.com"
            | "www.youtube-nocookie.com"
            | "youtu.be"
            | "www.youtu.be"
    ) {
        return None;
    }
    let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
    let id = if path == "watch" {
        query.split('&').find_map(|p| p.strip_prefix("v="))?
    } else if matches!(host, "youtu.be" | "www.youtu.be") {
        path
    } else {
        path.strip_prefix("embed/")
            .or_else(|| path.strip_prefix("shorts/"))
            .or_else(|| path.strip_prefix("live/"))?
    };
    checked_video_id(id.split('#').next()?)
}

pub(super) fn checked_video_id(id: &str) -> Option<&str> {
    (id.len() == 11
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_')))
    .then_some(id)
}
