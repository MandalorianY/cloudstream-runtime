//! A single-period static MPD can describe a pair of complete progressive
//! resources. Preserve separate audio instead of passing VM-local URLs to iOS.
//! This is deliberately not a general XML parser: no DTDs, prefixes, templates,
//! relative resources, encrypted tracks or multi-period stitching.
use serde_json::{json, Value};

fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    tag.split_ascii_whitespace()
        .find_map(|s| s.strip_prefix(name)?.strip_prefix("=\"")?.strip_suffix('"'))
}

fn resource(body: &str) -> Option<String> {
    let (_, rest) = body.split_once("<BaseURL>")?;
    let (value, after) = rest.split_once("</BaseURL>")?;
    if after.contains("<BaseURL")
        || value.len() > 8192
        || value.contains(['<', '>', '\\'])
        || value.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return None;
    }
    let host = value.strip_prefix("https://")?.split('/').next()?;
    if host.is_empty() || host.contains('@') {
        return None;
    }
    Some(value.replace("&amp;", "&"))
}

pub(super) fn progressive(body: &str) -> Option<Value> {
    let body = body.trim();
    let (header, rest) = body.strip_prefix("<MPD ")?.split_once('>')?;
    if attribute(header, "type") != Some("static")
        || !rest.ends_with("</MPD>")
        || rest.matches("<Period").count() != 1
        || [
            "<!",
            "<?",
            "ContentProtection",
            "SegmentTemplate",
            "SegmentList",
            "sourceURL=",
            "xlink:",
        ]
        .iter()
        .any(|k| body.contains(k))
    {
        return None;
    }
    let mut video = None;
    let mut audio = Vec::new();
    for set in rest.split("<AdaptationSet ").skip(1) {
        let (tag, data) = set.split_once('>')?;
        let (data, _) = data.split_once("</AdaptationSet>")?;
        if data.matches("<Representation ").count() != 1 || !data.contains("</Representation>") {
            return None;
        }
        let url = resource(data)?;
        match attribute(tag, "mimeType")? {
            "video/mp4" if video.is_none() => video = Some(url),
            "audio/mp4" if audio.len() < 16 => audio.push(json!({"url":url,"headers":{}})),
            _ => return None,
        }
    }
    if audio.is_empty() {
        return None;
    }
    let url = video?;
    Some(json!({"progressivePair":{"url":url,"audioTracks":audio}}))
}

#[test]
fn bounded_static_pairs_only() {
    let body = r#"<MPD type="static"><Period><AdaptationSet mimeType="video/mp4"><Representation id="1"><BaseURL>https://media.example/v?a=1&amp;b=2</BaseURL><SegmentBase indexRange="5-9"/></Representation></AdaptationSet><AdaptationSet mimeType="audio/mp4"><Representation id="a"><BaseURL>https://media.example/a</BaseURL></Representation></AdaptationSet></Period></MPD>"#;
    let data = progressive(body).unwrap();
    assert_eq!(
        data["progressivePair"]["url"],
        "https://media.example/v?a=1&b=2"
    );
    assert_eq!(
        data["progressivePair"]["audioTracks"][0]["url"],
        "https://media.example/a"
    );
    for invalid in [
        body.replace("static", "dynamic"),
        body.replace("<Period>", "<Period><ContentProtection/>"),
        body.replace("https://", "http://"),
        body.replace("SegmentBase", "SegmentList"),
    ] {
        assert!(progressive(&invalid).is_none());
    }
}
