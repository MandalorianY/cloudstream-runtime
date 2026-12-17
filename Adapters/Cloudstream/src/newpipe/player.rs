//! Only consume directly published media. No challenge, cipher, or DRM processing.
use serde_json::{value::RawValue, Value};
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct Track {
    pub mime: String,
    pub ranges: [i32; 4],
    pub audio_id: Option<String>,
}
impl Track {
    fn parse(f: &Value, mime: &str) -> Self {
        let span = |key: &str| {
            let number = |field: &str| {
                f[key][field]
                    .as_str()
                    .and_then(|v| v.parse::<i32>().ok())
                    .or_else(|| f[key][field].as_u64().and_then(|v| i32::try_from(v).ok()))
            };
            match (number("start"), number("end")) {
                (Some(a), Some(b)) if a >= 0 && b >= a => [a, b],
                _ => [-1, -1],
            }
        };
        let [a, b] = span("initRange");
        let [c, d] = span("indexRange");
        Self {
            mime: mime.split(';').next().unwrap_or("").trim().into(),
            ranges: [a, b, c, d],
            audio_id: f["audioTrack"]["id"].as_str().map(str::to_owned),
        }
    }
}
#[derive(Default)]
pub(super) struct Video {
    pub track: Track,
    pub width: i32,
    pub fps: i32,
    pub bitrate: i32,
    pub url: String,
    pub height: i32,
    pub codec: String,
    pub muxed: bool,
}
pub(super) struct Audio {
    pub track: Track,
    pub url: String,
    pub codec: String,
    pub bitrate: i32,
    pub average: i32,
}
pub(super) struct Caption {
    pub url: String,
    pub lang: String,
    pub name: String,
}
#[derive(Default)]
pub(super) struct Streams {
    pub kind: &'static str,
    pub hls: Option<String>,
    pub video: Vec<Video>,
    pub audio: Vec<Audio>,
    pub title: String,
    pub description: String,
    pub thumbnails: Vec<String>,
    pub avatars: Vec<String>,
    pub tags: Vec<String>,
    pub likes: i64,
    pub author: String,
    pub duration: i64,
    pub views: i64,
    pub dash: Option<String>,
    pub captions: Vec<Caption>,
}

fn url(value: &Value) -> Option<&str> {
    let s = value.as_str()?;
    let host = s.strip_prefix("https://")?.split('/').next()?;
    (!host.is_empty()
        && !host.contains('@')
        && s.len() <= 8192
        && !s.chars().any(|c| c.is_control() || c.is_whitespace()))
    .then_some(s)
}

pub(super) struct Player<'a>(BTreeMap<&'a str, &'a RawValue>);

impl<'a> Player<'a> {
    pub fn from_json(body: &'a [u8]) -> Result<Self, &'static str> {
        serde_json::from_slice(body)
            .map(Self)
            .map_err(|_| "invalid player response")
    }

    pub fn section(&self, name: &str, limit: usize) -> Result<Value, &'static str> {
        let Some(raw) = self.0.get(name) else {
            return Ok(Value::Null);
        };
        if raw.get().len() > limit {
            return Err("oversized player section");
        }
        serde_json::from_str(raw.get()).map_err(|_| "invalid player section")
    }

    pub fn streams(&self, id: &str) -> Result<Streams, &'static str> {
        streams(self, id)
    }
}

// Read only the assigned JSON object. No DOM, script evaluation or copied page.
pub(super) fn embedded(body: &[u8], id: &str) -> Result<Streams, &'static str> {
    const MARKER: &[u8] = b"ytInitialPlayerResponse";
    for (offset, _) in body
        .windows(MARKER.len())
        .enumerate()
        .filter(|(_, bytes)| *bytes == MARKER)
        .take(16)
    {
        let start = body[offset + MARKER.len()..].trim_ascii_start();
        let Some(value) = start.strip_prefix(b"=") else {
            continue;
        };
        let mut objects =
            serde_json::Deserializer::from_slice(value).into_iter::<BTreeMap<&str, &RawValue>>();
        if let Some(Ok(fields)) = objects.next() {
            if fields.contains_key("playabilityStatus") {
                return Player(fields).streams(id);
            }
        }
    }
    Err("missing player response")
}

#[cfg(test)]
pub(super) fn parse(body: &[u8], id: &str) -> Result<Streams, &'static str> {
    Player::from_json(body)?.streams(id)
}

fn streams(player: &Player<'_>, id: &str) -> Result<Streams, &'static str> {
    let section = |name, limit| player.section(name, limit);
    let status = section("playabilityStatus", 65536)?;
    if status["status"] == "LOGIN_REQUIRED" {
        return Err("login required");
    }
    if status["status"] != "OK" {
        return Err("playback unavailable");
    }
    let details = section("videoDetails", 65536)?;
    if details["videoId"] != id {
        return Err("unexpected player video");
    }
    let data = section("streamingData", 256 * 1024)?;
    let count = |field: &str| {
        details[field]
            .as_i64()
            .or_else(|| details[field].as_str()?.parse().ok())
            .filter(|value| *value >= 0)
            .unwrap_or(-1)
    };
    let mut out = Streams {
        description: details["shortDescription"]
            .as_str()
            .unwrap_or_default()
            .into(),
        thumbnails: images(&details["thumbnail"]),
        avatars: images(&details["authorThumbnail"]),
        tags: details["keywords"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .take(128)
            .map(str::to_owned)
            .collect(),
        likes: count("likeCount"),
        title: details["title"].as_str().unwrap_or_default().into(),
        author: details["author"].as_str().unwrap_or_default().into(),
        duration: count("lengthSeconds"),
        views: count("viewCount"),
        dash: url(&data["dashManifestUrl"]).map(str::to_owned),
        kind: "VIDEO_STREAM",
        hls: url(&data["hlsManifestUrl"]).map(str::to_owned),
        ..Default::default()
    };
    if details["isLive"] == true {
        out.kind = "LIVE_STREAM";
    } else if details["isPostLiveDvr"] == true {
        out.kind = "POST_LIVE_STREAM";
    }
    if out.kind != "VIDEO_STREAM" && out.hls.is_some() {
        out.captions = captions(player)?;
        return Ok(out);
    }
    if let Some(hls) = &out.hls {
        // The guest SDK only reads hlsUrl for live streams. Expose a VOD HLS
        // presentation as a muxed alternative, just like progressive formats,
        // so its ordinary callback infers M3U8 without changing stream type or
        // attaching a second soundtrack to a complete HLS presentation.
        out.video.push(Video {
            url: hls.clone(),
            height: 0,
            codec: "HLS".into(),
            track: Track {
                mime: "application/x-mpegURL".into(),
                ranges: [-1; 4],
                audio_id: None,
            },
            muxed: true,
            ..Default::default()
        });
    }
    // A VOD master, progressive files and separate tracks can coexist.
    // Keep the master first for native automatic quality selection.
    collect_formats(&data["formats"], true, &mut out);
    let complete = out.video.len();
    collect_formats(&data["adaptiveFormats"], false, &mut out);
    if out.audio.is_empty() || out.video.len() == complete {
        out.video.truncate(complete);
        out.audio.clear();
        if out.video.is_empty() {
            if ["formats", "adaptiveFormats"].iter().any(|key| {
                data[*key].as_array().is_some_and(|items| {
                    items
                        .iter()
                        .any(|f| f["signatureCipher"].is_string() || f["cipher"].is_string())
                })
            }) {
                return Err("indirect stream descriptors");
            }
            return Err("no direct adaptive audio/video pair");
        }
    }
    out.captions = captions(player)?;
    Ok(out)
}

pub(super) fn captions(player: &Player<'_>) -> Result<Vec<Caption>, &'static str> {
    let captions = player.section("captions", 128 * 1024)?;
    let mut tracks = Vec::new();
    for item in captions["playerCaptionsTracklistRenderer"]["captionTracks"]
        .as_array()
        .into_iter()
        .flatten()
        .take(64)
    {
        let Some(link) = url(&item["baseUrl"]) else {
            continue;
        };
        let lang = item["languageCode"].as_str().unwrap_or("Unknown");
        let name = item["name"]["simpleText"]
            .as_str()
            .or_else(|| item["name"]["runs"][0]["text"].as_str())
            .unwrap_or(lang);
        tracks.push(Caption {
            url: caption_url(link),
            lang: lang.into(),
            name: name.into(),
        });
    }
    Ok(tracks)
}

// Request a concrete subtitle format understood by the SDK's consumers, rather
// than YouTube's default XML transcript. Preserve the signed query unchanged
// apart from its format selector (the same selector NewPipe negotiates).
fn caption_url(link: &str) -> String {
    let (link, fragment) = link.split_once('#').unwrap_or((link, ""));
    let (path, query) = link.split_once('?').unwrap_or((link, ""));
    let mut fields: Vec<&str> = query
        .split('&')
        .filter(|field| !field.is_empty() && !field.starts_with("fmt="))
        .collect();
    fields.push("fmt=vtt");
    let mut url = format!("{path}?{}", fields.join("&"));
    if !fragment.is_empty() {
        url.push('#');
        url.push_str(fragment);
    }
    url
}

fn collect_formats(formats: &Value, muxed: bool, out: &mut Streams) {
    for f in formats.as_array().into_iter().flatten().take(128) {
        if !f["drmFamilies"].is_null()
            || !f["licenseInfos"].is_null()
            || !f["signatureCipher"].is_null()
            || !f["cipher"].is_null()
        {
            continue;
        }
        let Some(link) = url(&f["url"]) else { continue };
        let mime = f["mimeType"].as_str().unwrap_or_default();
        let codec = mime
            .split_once("codecs=")
            .map(|(_, s)| {
                s.trim_matches('"')
                    .split([',', '"', ';'])
                    .next()
                    .unwrap_or("")
            })
            .unwrap_or("");
        let number = |name: &str| {
            f[name]
                .as_u64()
                .and_then(|n| i32::try_from(n).ok())
                .unwrap_or(-1)
        };
        if mime.starts_with("video/") {
            if muxed
                && !f["audioChannels"].as_u64().is_some_and(|n| n > 0)
                && f["audioQuality"].as_str().is_none()
                && !mime.contains("mp4a.")
                && !mime.contains("opus")
            {
                continue;
            }
            let Some(height) = f["height"].as_i64().filter(|h| (1..=16384).contains(h)) else {
                continue;
            };
            if !out.video.iter().any(|v| v.url == link) {
                out.video.push(Video {
                    track: Track::parse(f, mime),
                    muxed,
                    width: number("width"),
                    fps: number("fps"),
                    bitrate: number("bitrate"),
                    url: link.into(),
                    height: height as i32,
                    codec: codec.into(),
                });
            }
        } else if !muxed
            && mime.starts_with("audio/")
            && out.audio.len() < 16
            && !out.audio.iter().any(|v| v.url == link)
        {
            out.audio.push(Audio {
                track: Track::parse(f, mime),
                url: link.into(),
                codec: codec.into(),
                bitrate: number("bitrate"),
                average: number("averageBitrate"),
            });
        }
    }
}

pub(super) fn images(data: &Value) -> Vec<String> {
    data["thumbnails"]
        .as_array()
        .or_else(|| data["sources"].as_array())
        .into_iter()
        .flatten()
        .filter_map(|v| {
            let raw = &v["url"];
            if let Some(path) = raw.as_str()?.strip_prefix("//") {
                let absolute = Value::String(format!("https://{path}"));
                return url(&absolute).map(str::to_owned);
            }
            url(raw).map(str::to_owned)
        })
        .take(16)
        .collect()
}

#[test]
fn channel_artwork_accepts_scheme_relative_https_only() {
    let source = serde_json::json!({"thumbnails":[{"url":"//yt3.ggpht.com/icon"},{"url":"http://example.org/a"},{"url":"//user@host/icon"}]});
    assert_eq!(images(&source), ["https://yt3.ggpht.com/icon"]);
}
