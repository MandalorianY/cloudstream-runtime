//! Translate SDK representations exactly once, before the host wire boundary.
use crate::operations::Operation;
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

fn details(value: &mut Value) {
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
    normalize(operation, &mut result);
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
                cards(items);
            }
        }
        Operation::Home => {
            if let Some(rows) = value.get_mut("shelves").and_then(Value::as_array_mut) {
                for row in rows {
                    if let Some(items) = row.get_mut("items") {
                        cards(items);
                    }
                }
            }
        }
        Operation::Details | Operation::SeasonDetails => {
            score(value, 10000.0);
            if let Some(items) = value.get_mut("recommendations") {
                cards(items);
            }
            details(value);
        }
        _ => {}
    }
}

fn cards(items: &mut Value) {
    if let Some(items) = items.as_array_mut() {
        for item in items {
            recover_card_title(item);
            score(item, 10000.0);
            if let Some(media) = kind(&item["type"]) {
                item["mediaKind"] = json!(media);
            }
        }
    }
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
    let mut sources = Vec::new();
    if let Some(links) = value.get_mut("links").and_then(Value::as_array_mut) {
        for link in links.iter_mut() {
            if !link.is_object() {
                continue;
            }
            if let Some(source) = link["source"].as_str().filter(|s| !s.is_empty()) {
                sources.push(source.to_lowercase());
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
        crate::delivery::normalize_links(links);
    }
    if let Some(tracks) = value.get_mut("subtitles").and_then(Value::as_array_mut) {
        sources.sort_by_key(|s| std::cmp::Reverse(s.len()));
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
            crate::delivery::subtitle_identity(item).is_none_or(|identity| seen.insert(identity))
        });
    }
}

#[cfg(test)]
mod tests {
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
}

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
