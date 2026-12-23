//! Translate SDK representations exactly once, before the host wire boundary.
use crate::{discovery_metadata::Metadata, operation::Operation};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

// Pinned ISO names and codes, independent of the host locale or installed ICU.
fn language(label: &str) -> Option<&'static str> {
    struct Tags {
        names: HashMap<&'static str, &'static str>,
        codes: HashSet<&'static str>,
    }
    static TAGS: OnceLock<Tags> = OnceLock::new();
    let tags = TAGS.get_or_init(|| {
        let names: HashMap<_, _> = include_str!("languages.tsv")
            .lines()
            .filter_map(|line| line.split_once('\t'))
            .collect();
        let codes = names.values().copied().collect();
        Tags { names, codes }
    });
    let label = label.trim();
    tags.names
        .get(label)
        .copied()
        // Check a code only against the whole label, never a provider's suffix.
        .or_else(|| tags.codes.get(label).copied())
        .or_else(|| {
            tags.names
                .get(label.split_whitespace().next_back()?)
                .copied()
        })
}

fn kind(value: &Value) -> Option<&'static str> {
    match value.as_str()? {
        "Movie" | "Video" | "AnimeMovie" => Some("movie"),
        "TvSeries" | "Cartoon" | "Anime" | "OVA" | "AsianDrama" => Some("series"),
        "Live" => Some("live"),
        _ => None,
    }
}

mod artwork;

fn details(value: &mut Value, requested: Option<&str>) {
    if !value.is_object() {
        return;
    }
    let declared = kind(&value["type"]);
    if let Some(items) = value.get_mut("episodes") {
        episodes(items);
    }
    if declared == Some("movie")
        && value["episodes"]
            .as_array()
            .is_some_and(|rows| rows.len() == 1)
        && value["episodes"][0]["data"]
            .as_str()
            .is_some_and(|data| !data.is_empty())
    {
        value["dataUrl"] = value["episodes"][0]["data"].take();
        value.as_object_mut().unwrap().remove("episodes");
    }
    artwork::resolve(value, requested);
    let media = if declared == Some("live") {
        "live"
    } else if value["episodes"].is_array() {
        "series"
    } else if value["dataUrl"].is_string() {
        "movie"
    } else {
        declared.unwrap_or("series")
    };
    value["mediaKind"] = json!(media);
    if let Some(minutes) = value
        .as_object_mut()
        .unwrap()
        .remove("duration")
        .and_then(|v| v.as_i64())
    {
        value["durationSeconds"] = json!(minutes.checked_mul(60).filter(|n| *n > 0));
    }
}

/// Offline SDK replay. Observations are successful HTTP response bodies in arrival order.
pub fn replay(mut capture: Value) -> Result<Value, String> {
    let operation = Operation::parse(&capture)?;
    let mut result = capture.get_mut("value").ok_or("missing value")?.take();
    normalize_result(operation, &mut result, capture["query"].as_str(), None);
    if operation == Operation::Streams {
        let catalog = crate::presentations::Catalog::default();
        for body in capture["observations"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            catalog.observe(body.as_bytes());
        }
        catalog.enrich(&mut result);
    }
    Ok(json!({"value":result}))
}

pub(crate) fn normalize(operation: Operation, value: &mut Value) {
    normalize_result(operation, value, None, None);
}

pub(crate) fn normalize_result(
    operation: Operation,
    value: &mut Value,
    requested: Option<&str>,
    metadata: Option<&Metadata>,
) {
    match operation {
        Operation::Discover | Operation::Describe => {
            for provider in value
                .as_array_mut()
                .into_iter()
                .flatten()
                .filter(|v| v.is_object())
            {
                let kinds: std::collections::BTreeSet<_> = provider["supportedTypes"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(kind)
                    .collect();
                provider["supportedKinds"] = json!(kinds);
            }
        }
        Operation::Streams => streams(value),
        Operation::Search => {
            if value.is_array() {
                let items = value.take();
                *value = json!({"hasNext":false});
                value["items"] = items;
            }
            if value["hasNext"].is_null() && value["items"].is_array() {
                value["hasNext"] = json!(!value["items"].as_array().unwrap().is_empty());
            }
            if let Some(items) = value.get_mut("items") {
                cards(items, metadata);
            }
        }
        Operation::Home => {
            if let Some(shelves) = value.get_mut("shelves").and_then(Value::as_array_mut) {
                home_shelves(shelves, None);
            }
        }
        Operation::Details | Operation::SeasonDetails => {
            if let Some(metadata) = metadata {
                metadata.apply(value);
            }
            score(value, 10000.0);
            if let Some(items) = value.get_mut("recommendations") {
                cards(items, metadata);
            }
            details(value, requested);
        }
        _ => {}
    }
}

pub(crate) fn home_shelves(shelves: &mut [Value], discovery: Option<(&Metadata, &str)>) {
    let role = discovery.and_then(|(metadata, key)| metadata.shelf_role(key));
    for shelf in shelves {
        if let Some(fields) = shelf.as_object_mut() {
            if let Some(role) = role {
                fields.insert("discoveryRole".into(), json!(role));
            }
            if let Some(items) = fields.get_mut("items") {
                cards(items, discovery.map(|(metadata, _)| metadata));
            }
        }
    }
}

fn cards(items: &mut Value, metadata: Option<&Metadata>) {
    if let Some(items) = items.as_array_mut() {
        for item in items {
            if let Some(metadata) = metadata {
                metadata.apply(item);
            }
            artwork::resolve(item, None);
            recover_card_title(item);
            normalize_listing(item);
            score(item, 10000.0);
            if let Some(media) = kind(&item["type"]) {
                item["mediaKind"] = json!(media);
            }
        }
    }
}

// A search card may have an episode number, counts by version, or no episodes.
fn normalize_listing(item: &mut Value) {
    let Some(fields) = item.as_object_mut() else {
        return;
    };
    for key in ["quality", "logoUrl"] {
        if fields.get(key).is_some_and(|v| !v.is_string()) {
            fields.remove(key);
        }
    }
    if let Some(Value::Array(status)) = fields.remove("dubStatus") {
        fields.insert(
            "dubStatus".into(),
            Value::Array(status.into_iter().filter(Value::is_string).collect()),
        );
    }
    fields.remove("episodeCounts");
    if let Some(counts) = fields.get("episodes").and_then(Value::as_object) {
        let counts: serde_json::Map<_, _> = counts
            .iter()
            .filter(|(key, value)| {
                matches!(key.as_str(), "Subbed" | "Dubbed") && value.as_i64().is_some_and(|n| n > 0)
            })
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        fields.insert("episodeCounts".into(), Value::Object(counts));
    }
}

#[test]
fn listing_versions_are_separate_from_episode_rows() {
    let mut items = json!([
        {"url":"https://example.org/a","logoUrl":"/logo","quality":"FourK","episodes":{"Subbed":12,"Dubbed":9}},
        {"quality":1080,"episodes":22,"dubStatus":false}
    ]);
    cards(&mut items, None);
    assert_eq!(items[0]["logoUrl"], "https://example.org/logo");
    assert_eq!(items[0]["episodeCounts"], json!({"Subbed":12,"Dubbed":9}));
    assert!(items[1]["quality"].is_null() && items[1]["episodeCounts"].is_null());
}

fn recover_card_title(item: &mut Value) {
    #[derive(serde::Deserialize)]
    struct Locator {
        title: String,
    }

    let blank = |text: &str| text.chars().all(|c| c.is_whitespace() || c == '\u{200b}');
    if !item["name"].as_str().is_some_and(blank) {
        return;
    }
    let Some(locator) = item["url"].as_str() else {
        return;
    };
    if locator.len() > 64 * 1024 || !locator.starts_with('{') {
        return;
    }
    // A typed field rejects ambiguous duplicate titles and skips unrelated locator data.
    if let Ok(Locator { title }) = serde_json::from_str(locator) {
        if !blank(&title) {
            item["name"] = Value::String(title);
        }
    }
}

fn score(item: &mut Value, maximum: f64) {
    if !item.is_object() || (item["score"].is_null() && item["rating"].is_null()) {
        return;
    }
    let rating = item["score"]["data"]
        .as_f64()
        .map(|n| n / 100_000_000.0)
        .or_else(|| item["rating"].as_f64().map(|n| n * 10.0 / maximum))
        .filter(|n| (0.0..=10.0).contains(n));
    item.as_object_mut().unwrap().remove("score");
    item.as_object_mut().unwrap().remove("rating");
    item["normalizedRating"] = json!(rating);
}

fn episodes(value: &mut Value) {
    if let Some(groups) = value.as_object_mut() {
        if groups.values().any(|rows| !rows.is_array()) {
            return;
        }
        let mut flat = vec![];
        for (variant, group) in std::mem::take(groups) {
            let Value::Array(items) = group else { continue };
            for mut item in items {
                if item.is_object() {
                    item["variant"] = if variant == "None" {
                        Value::Null
                    } else {
                        json!(variant)
                    };
                }
                flat.push(item);
            }
        }
        *value = Value::Array(flat);
    }
    let Some(rows) = value.as_array_mut() else {
        return;
    };
    let mut seen = HashSet::new();
    rows.retain_mut(|item| {
        score(item, 100.0);
        let Some(data) = item["data"].as_str() else {
            return true;
        };
        seen.insert((
            data.to_owned(),
            item["season"].as_i64(),
            item["episode"].as_i64(),
            item["variant"].as_str().map(str::to_owned),
        ))
    });
    let mut positions = HashMap::new();
    for row in rows {
        let Some(fields) = row.as_object_mut() else {
            continue;
        };
        if let Some(date) = fields.get("date") {
            let seconds = date
                .as_f64()
                .filter(|value| value.is_finite() && *value >= 0.0)
                .map(|milliseconds| milliseconds / 1000.0);
            fields.insert("airDateSeconds".into(), json!(seconds));
        } else {
            fields.remove("airDateSeconds");
        }
        let group = (
            row["season"].as_i64().unwrap_or(1),
            row["variant"].as_str().map(str::to_owned),
        );
        let position = positions.entry(group).or_insert(0);
        *position += 1;
        if row["episode"].is_null() {
            row["displayNumber"] = json!(*position);
        }
    }
}

fn streams(value: &mut Value) {
    if value.is_array() {
        let links = value.take();
        *value = json!({"subtitles":[]});
        value["links"] = links;
    }
    let has_tracks = value["subtitles"]
        .as_array()
        .is_some_and(|tracks| !tracks.is_empty());
    let mut sources = Vec::new();
    if let Some(links) = value.get_mut("links").and_then(Value::as_array_mut) {
        for link in links.iter_mut() {
            if !link.is_object() {
                continue;
            }
            if has_tracks {
                if let Some(source) = link["source"].as_str().filter(|s| !s.is_empty()) {
                    sources.push(source.to_lowercase());
                }
            }
            if link["type"].is_null() {
                if link["isDash"] == true {
                    link["type"] = json!("DASH");
                } else if link["isM3u8"] == true {
                    link["type"] = json!("M3U8");
                }
            }
            if link["quality"] == 400 || link["quality"].as_i64().is_some_and(|q| q <= 0) {
                link["quality"] = Value::Null;
            }
            let uuid = &link["uuid"];
            for (hi, lo) in [
                ("mostSignificantBits", "leastSignificantBits"),
                ("mostSigBits", "leastSigBits"),
            ] {
                if let (Some(a), Some(b)) = (uuid[hi].as_i64(), uuid[lo].as_i64()) {
                    let hex = format!("{:016x}{:016x}", a as u64, b as u64);
                    link["uuid"] = json!(format!(
                        "{}-{}-{}-{}-{}",
                        &hex[..8],
                        &hex[8..12],
                        &hex[12..16],
                        &hex[16..20],
                        &hex[20..]
                    ));
                    break;
                }
            }
            if let Some(referer) = link["referer"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
            {
                if link["headers"].is_null() {
                    link["headers"] = json!({});
                }
                if let Some(headers) = link["headers"].as_object_mut() {
                    if !headers
                        .keys()
                        .any(|key| key.eq_ignore_ascii_case("referer"))
                    {
                        headers.insert("Referer".into(), Value::String(referer));
                    }
                }
            }
            if let Some(fields) = link.as_object_mut() {
                for key in ["isM3u8", "isDash", "referer", "presentations"] {
                    fields.remove(key);
                }
            }
        }
        crate::playback::delivery::normalize_links(links);
    }
    if let Some(tracks) = value.get_mut("subtitles").and_then(Value::as_array_mut) {
        sources.sort_unstable_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
        sources.dedup();
        let mut seen = HashSet::new();
        tracks.retain_mut(|item| {
            let Some(lang) = item["lang"].as_str().filter(|_| item["url"].is_string()) else {
                return true;
            };
            let label = lang.trim().to_lowercase();
            if ["upload captions", "upload subtitles"].iter().any(|end| {
                label == *end
                    || label
                        .strip_suffix(end)
                        .is_some_and(|prefix| prefix.ends_with(' '))
            }) {
                return false;
            }
            let source = sources.iter().find(|source| {
                label
                    .strip_prefix(source.as_str())
                    .is_some_and(|s| s.starts_with(' '))
            });
            if !item["langTag"].as_str().is_some_and(|tag| !tag.is_empty()) {
                let name = source.map_or(label.as_str(), |s| &label[s.len() + 1..]);
                if let Some(tag) = language(name) {
                    item["langTag"] = json!(tag);
                }
            }
            item["resolvedSource"] = json!(source);
            crate::playback::delivery::subtitle_identity(item)
                .is_none_or(|identity| seen.insert(identity))
        });
    }
}

#[cfg(test)]
mod tests;

#[test]
fn host_vectors() {
    let input: Value = serde_json::from_str(include_str!(
        "../../../Tests/Conformance/Fixtures/host.json"
    ))
    .unwrap();
    let expected: Value = serde_json::from_str(include_str!(
        "../../../Tests/Conformance/Expected/host.json"
    ))
    .unwrap();
    for key in ["catalog", "episodes", "streams", "drm"] {
        let case = &input[key];
        let mut result = case["value"].clone();
        normalize(Operation::parse(case).unwrap(), &mut result);
        let observed = match key {
            "episodes" => result["episodes"].take(),
            "streams" => result["subtitles"].take(),
            "drm" => json!({"type":result["links"][0]["type"],"uuid":result["links"][0]["uuid"]}),
            _ => result,
        };
        assert_eq!(observed, expected[key], "{key}");
    }
}

#[test]
fn artwork_is_resolved_for_every_catalog_shape() {
    let card = json!({"url":"https://provider.example:8443/path?q=x","posterUrl":"/a?sig=one%2Btwo","backgroundPosterUrl":"//other.example/x"});
    let expected = "https://provider.example:8443/a?sig=one%2Btwo";
    for (operation, mut value, path) in [
        (
            Operation::Home,
            json!({"shelves":[{"items":[card]}]}),
            "/shelves/0/items/0",
        ),
        (Operation::Search, json!({"items":[card]}), "/items/0"),
        (
            Operation::Details,
            json!({"recommendations":[card]}),
            "/recommendations/0",
        ),
    ] {
        normalize(operation, &mut value);
        let item = value.pointer(path).unwrap();
        assert_eq!(item["posterUrl"], expected);
        assert!(item["backgroundPosterUrl"].is_null());
    }
    for op in [Operation::Details, Operation::SeasonDetails] {
        let mut detail = card.clone();
        detail["episodes"] = json!([{"data":"opaque", "posterUrl":"/a?sig=one%2Btwo"}]);
        normalize(op, &mut detail);
        assert_eq!(detail["posterUrl"], expected);
        assert_eq!(detail["episodes"][0]["posterUrl"], expected);
    }
}
