//! SDK delivery identity precedes consumer-specific TLS upgrades, renderer
//! header changes and player capability filtering.
use dexvm::vm::execution::package_fingerprint;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashSet};

fn headers(value: &Value) -> BTreeMap<String, BTreeSet<&str>> {
    let mut result = BTreeMap::<String, BTreeSet<&str>>::new();
    if let Some(fields) = value.as_object() {
        for (name, value) in fields {
            if let Some(text) = value.as_str() {
                result
                    .entry(name.to_ascii_lowercase())
                    .or_default()
                    .insert(text);
            }
        }
    }
    result
}

fn digest(value: &Value) -> String {
    package_fingerprint(value.to_string().as_bytes())
}

// Do not rewrite any URL here. The consumer must still admit the destination,
// but a public HTTP resource upgraded by that policy retains its identity.
fn identity_url(url: &str) -> std::borrow::Cow<'_, str> {
    match url.strip_prefix("http://") {
        Some(rest) => format!("https://{rest}").into(),
        None => url.into(),
    }
}

fn valid_headers(value: &Value) -> bool {
    value.is_null()
        || value
            .as_object()
            .is_some_and(|fields| fields.values().all(Value::is_string))
}

pub(crate) fn subtitle_identity(track: &Value) -> Option<String> {
    // Malformed callbacks must not erase a valid sibling with the same locator.
    if !valid_headers(&track["headers"])
        || !matches!(&track["langTag"], Value::Null | Value::String(_))
    {
        return None;
    }
    Some(digest(&json!([
        track["url"],
        track["lang"],
        track["langTag"],
        headers(&track["headers"]),
    ])))
}

fn normalize(link: &mut Value) {
    let Some(url) = link["url"].as_str() else {
        return;
    };
    let path = url
        .split(['?', '#'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let format = match link["type"].as_str() {
        Some("TORRENT" | "MAGNET") => "unsupported",
        Some("DASH") => "dash",
        _ if path.ends_with(".mpd") => "dash",
        Some("M3U8") => "hls",
        _ if path.ends_with(".m3u8") || !link["guestMedia"].is_null() => "hls",
        _ => "mp4",
    };
    let mut identity = json!([identity_url(url), format, headers(&link["headers"])]);
    for key in [
        "extractorData",
        "uuid",
        "kid",
        "key",
        "kty",
        "licenseUrl",
        "keyRequestParameters",
    ] {
        if !link[key].is_null() {
            identity
                .as_array_mut()
                .unwrap()
                .push(json!([key, link[key]]));
            if key == "extractorData" {
                identity
                    .as_array_mut()
                    .unwrap()
                    .push(link["source"].clone());
            }
        }
    }
    let id = digest(&identity);
    link["format"] = json!(format);
    if let Some(audio) = link.get_mut("audioTracks").and_then(Value::as_array_mut) {
        let mut seen = HashSet::new();
        audio.retain_mut(|resource| {
            let Some(url) = resource["url"].as_str() else {
                return true;
            };
            let key = digest(&json!([
                id,
                identity_url(url),
                headers(&resource["headers"])
            ]));
            if valid_headers(&resource["headers"]) && !seen.insert((key.clone(), url.to_owned())) {
                return false;
            }
            resource["deliveryID"] = Value::String(key);
            true
        });
    }
    link["deliveryID"] = Value::String(id);
}

pub fn normalize_links(links: &mut Vec<Value>) {
    let mut seen = HashSet::new();
    links.retain_mut(|link| {
        if !link["name"].is_string() || !link["url"].is_string() {
            return true;
        }
        normalize(link);
        // Distinct owners may attach different captions. Guest snapshots are
        // opaque and must not be coalesced by their synthetic URL.
        if !link["guestMedia"].is_null()
            || !link["guestPlaylists"].is_null()
            || !valid_headers(&link["headers"])
            || !link["audioTracks"].is_null() && !link["audioTracks"].is_array()
            || !link["quality"].is_null() && !link["quality"].is_i64()
        {
            return true;
        }
        let audio = link["audioTracks"].as_array().map(|tracks| {
            tracks
                .iter()
                .map(|v| {
                    (
                        v["deliveryID"].as_str().map(str::to_owned),
                        v["url"].as_str().map(str::to_owned),
                    )
                })
                .collect::<Vec<_>>()
        });
        seen.insert((
            link["deliveryID"].as_str().unwrap().to_owned(),
            link["url"].as_str().unwrap().to_owned(),
            link["source"].as_str().map(str::to_owned),
            audio,
        ))
    });
}

#[test]
fn separate_credentials_and_preserve_signed_paths() {
    let mut links = vec![
        json!({"url":"https://v.example/a.m3u8?x=.mpd","name":"a","key":"a","headers":{"Authorization":"a"}}),
        json!({"url":"https://v.example/a.m3u8?x=.mpd","name":"a","key":"a","headers":{"authorization":"a"}}),
        json!({"url":"https://v.example/a.m3u8?x=.mpd","name":"a","key":"b","headers":{"authorization":"a"}}),
        json!({"url":"https://v.example/a.m3u8?x=.mpd","name":"a","key":"a","headers":{"authorization":"b"}}),
        json!({"url":"http://v.example/a.m3u8?x=.mpd","name":"a","key":"a","headers":{"authorization":"a"}}),
    ];
    normalize_links(&mut links);
    assert_eq!(links.len(), 4);
    assert_eq!(links[0]["format"], "hls");
    assert_ne!(links[0]["deliveryID"], links[1]["deliveryID"]);
    assert_ne!(links[0]["deliveryID"], links[2]["deliveryID"]);
    assert_eq!(links[0]["deliveryID"], links[3]["deliveryID"]);
    assert!(links[3]["url"].as_str().unwrap().starts_with("http://"));
}
