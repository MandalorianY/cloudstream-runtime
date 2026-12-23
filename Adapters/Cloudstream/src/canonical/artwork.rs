//! Resolve only root-relative artwork. Destination authorization remains with the host.
use dexvm::vm::native::http::origin;
use serde_json::Value;

fn web_base(text: &str) -> Option<&str> {
    if text.len() > 8192 || !matches!(origin(text)?.scheme.as_str(), "http" | "https") {
        return None;
    }
    let (_, rest) = text.split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    Some(&text[..text.len() - rest.len() + authority.len()])
}

pub(super) fn resolve(item: &mut Value, requested: Option<&str>) {
    let relative = |v: &Value| v.as_str().is_some_and(|s| s.starts_with('/'));
    let rows = item["episodes"].as_array();
    if !relative(&item["logoUrl"])
        && !relative(&item["posterUrl"])
        && !relative(&item["backgroundPosterUrl"])
        && !rows.is_some_and(|items| items.iter().any(|row| relative(&row["posterUrl"])))
    {
        return;
    }
    let base = item["url"]
        .as_str()
        .and_then(web_base)
        .or_else(|| requested.and_then(web_base))
        .filter(|url| url.starts_with("https://"))
        .map(str::to_owned);
    // A long title origin must not multiply unchecked across thousands of episodes.
    let mut remaining = 1024 * 1024;
    let mut resolve = |row: &mut Value, key: &str| {
        let Some(field) = row.get_mut(key) else {
            return;
        };
        let Some(path) = field.as_str().filter(|s| s.starts_with('/')) else {
            return;
        };
        *field = match base.as_deref() {
            Some(prefix)
                if !path.starts_with("//")
                    && !path.contains('\\')
                    && !path.chars().any(char::is_control)
                    && prefix.len() + path.len() <= 8192
                    && prefix.len() <= remaining =>
            {
                remaining -= prefix.len();
                Value::String(format!("{prefix}{path}"))
            }
            _ => Value::Null,
        };
    };
    resolve(item, "logoUrl");
    resolve(item, "posterUrl");
    resolve(item, "backgroundPosterUrl");
    if let Some(rows) = item.get_mut("episodes").and_then(Value::as_array_mut) {
        for row in rows {
            resolve(row, "posterUrl");
        }
    }
}

#[test]
fn fallback_and_untrusted_paths() {
    use serde_json::json;
    let mut item =
        json!({"url":"opaque","posterUrl":"/a","backgroundPosterUrl":"https://cdn.example/a"});
    resolve(&mut item, Some("https://provider.example/title"));
    assert_eq!(item["posterUrl"], "https://provider.example/a");
    assert_eq!(item["backgroundPosterUrl"], "https://cdn.example/a");
    for (url, path) in [
        ("opaque", "/a"),
        ("https://user@a.example/", "/a"),
        ("http://a.example", "/a"),
        ("https://a.example", "/\\b.example/x"),
    ] {
        let mut item = json!({"url":url,"posterUrl":path});
        resolve(&mut item, None);
        assert!(item["posterUrl"].is_null());
    }
}
