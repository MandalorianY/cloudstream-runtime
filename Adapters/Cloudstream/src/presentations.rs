//! An invocation sees only alternatives explicitly advertised alongside the
//! callback's exact manifest and license. Never change the guest's HTTP bytes.
use dexvm::vm::{native::http::origin, scheduler::Reply};
use extension_runtime_core::{HostCapabilities, HttpResp};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Index {
    count: usize,
    entries: HashMap<(String, String), BTreeMap<String, Value>>,
}
#[derive(Default, Clone)]
pub(crate) struct Catalog(Arc<Mutex<Index>>);

fn secure(url: &str) -> bool {
    url.len() <= 16384 && url.starts_with("https://") && origin(url).is_some()
}

impl Catalog {
    pub fn bind(&self, host: &HostCapabilities) -> HostCapabilities {
        let mut bound = host.clone();
        if let Some(http) = host.http.clone() {
            let catalog = self.clone();
            bound.http = Some(Arc::new(move |request| {
                let reply = http(request)?;
                catalog.receive(&reply);
                Ok(reply)
            }));
        }
        if let Some(submit) = host.submit.clone() {
            let catalog = self.clone();
            bound.submit = Some(Arc::new(move |input, finish| {
                let pending = catalog.clone();
                submit(
                    input,
                    Box::new(move |reply| {
                        if let Reply::Http(Ok(http)) = &reply {
                            pending.receive(http);
                        }
                        finish(reply)
                    }),
                )
            }));
        }
        if let Some(events) = host.events.clone() {
            let catalog = self.clone();
            bound.events = Some(Arc::new(move |event| {
                if event["runtimeEvent"]["links"].is_array() && catalog.has_entries() {
                    let mut enriched = event.clone();
                    catalog.enrich(&mut enriched["runtimeEvent"]);
                    events(&enriched)
                } else {
                    events(event)
                }
            }));
        }
        bound
    }

    fn has_entries(&self) -> bool {
        self.0.lock().unwrap().count != 0
    }

    fn receive(&self, response: &HttpResp) {
        if let Some(bytes) = response
            .body
            .as_deref()
            .filter(|_| (200..300).contains(&response.code))
        {
            self.observe(bytes);
        }
    }

    pub fn observe(&self, bytes: &[u8]) {
        if bytes.len() > 2 * 1024 * 1024 {
            return;
        }
        let Ok(text) = std::str::from_utf8(bytes) else {
            return;
        };
        if text.contains("drmLicenseServer") && text.contains("hostnameCdnDrm") {
            self.declared(text);
        }
        if !text.contains("mediaLocator") {
            return;
        }
        let Ok(root) = serde_json::from_str::<Value>(text) else {
            return;
        };
        let Some(formats) = root["formats"].as_array().filter(|f| f.len() <= 32) else {
            return;
        };
        for alt in formats.iter().filter(|f| f["format"] == "HLS") {
            let Some(fps) = alt["drm"]
                .get("com.apple.fps")
                .or_else(|| alt["drm"].get("com.apple.streamingkeydelivery"))
            else {
                continue;
            };
            let (Some(m), Some(l), Some(c)) = (
                alt["mediaLocator"].as_str(),
                fps["licenseServerUrl"].as_str(),
                fps["certificateUrl"].as_str(),
            ) else {
                continue;
            };
            if ![m, l, c].into_iter().all(secure) {
                continue;
            }
            let option = json!({"manifestURL":m,"licenseURL":l,"certificateURL":c,"contentIdentifier":"utf8"});
            for f in formats {
                let (Some(manifest), Some(systems)) =
                    (f["mediaLocator"].as_str(), f["drm"].as_object())
                else {
                    continue;
                };
                for system in systems.values().take(32) {
                    if let Some(license) = system["licenseServerUrl"].as_str() {
                        self.add(manifest, license, &option);
                    }
                }
            }
        }
    }

    fn add(&self, manifest: &str, license: &str, option: &Value) {
        if !secure(manifest) || !secure(license) {
            return;
        }
        let mut index = self.0.lock().unwrap();
        if index.count >= 64 {
            return;
        }
        let options = index
            .entries
            .entry((manifest.into(), license.into()))
            .or_default();
        if options.insert(option.to_string(), option.clone()).is_none() {
            index.count += 1;
        }
    }

    fn declared(&self, text: &str) {
        let text = text.replace("\\\"", "\"");
        let field = |key: &str| {
            let tail = text.split_once(&format!("\"{key}\":\""))?.1;
            Some(tail.split_once('"')?.0.replace("\\u0026", "&"))
        };
        let (Some(base), Some(remote), Some(declaration)) = (
            field("hostnameCdnDrm"),
            field("cf_remote_url"),
            field("drmLicenseServer"),
        ) else {
            return;
        };
        let name = remote.rsplit('/').next().unwrap_or_default();
        if !secure(&base)
            || declaration.len() > 32768
            || !remote.starts_with('/')
            || remote.split('/').any(|p| p == "..")
            || name.is_empty()
            || name.len() > 256
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        {
            return;
        }
        let mut systems = HashMap::new();
        for pair in declaration.split(';').take(16) {
            if let Some((key, url)) = pair.split_once('|') {
                if secure(url.trim())
                    && systems
                        .insert(key.trim().to_ascii_lowercase(), url.trim())
                        .is_some()
                {
                    return;
                }
            }
        }
        let (Some(license), Some(cert)) = (
            systems.get("fairplay"),
            systems.get("fairplaycertificateuri"),
        ) else {
            return;
        };
        let path = format!("{}/{name}", base.trim_end_matches('/'));
        let manifest = format!("{path}/HLS/{name}.m3u8");
        if !secure(&manifest) {
            return;
        }
        let option = json!({"manifestURL":manifest,"licenseURL":license,"certificateURL":cert,"contentIdentifier":"base64"});
        for key in ["com.widevine.alpha", "com.microsoft.playready"] {
            if let Some(endpoint) = systems.get(key) {
                self.add(&format!("{path}/DASH/{name}.mpd"), endpoint, &option);
            }
        }
    }

    pub fn enrich(&self, value: &mut Value) {
        let Some(links) = value.get_mut("links").and_then(Value::as_array_mut) else {
            return;
        };
        let index = self.0.lock().unwrap();
        // Bound fan-out when many links share a large alternative set.
        let mut remaining = 1024 * 1024;
        for link in links.iter_mut().take(512) {
            let (Some(url), Some(license)) = (link["url"].as_str(), link["licenseUrl"].as_str())
            else {
                continue;
            };
            if let Some(options) = index.entries.get(&(url.into(), license.into())) {
                let mut selected = Vec::new();
                for (encoded, option) in options.iter().take(16) {
                    if encoded.len() > remaining {
                        break;
                    }
                    remaining -= encoded.len();
                    selected.push(option.clone());
                }
                if !selected.is_empty() {
                    link["presentations"] = Value::Array(selected);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const FORMATS: &str = r#"{"formats":[
        {"format":"DASH","mediaLocator":"https://media.example/asset.mpd","drm":{"wv":{"licenseServerUrl":"https://keys.example/wv?session=one"}}},
        {"format":"HLS","mediaLocator":"https://media.example/asset.m3u8","drm":{"com.apple.fps":{"licenseServerUrl":"https://keys.example/fps","certificateUrl":"https://keys.example/cert"}}}]}"#;

    #[test]
    fn exact_match_across_concurrent_observations() {
        let catalog = Catalog::default();
        std::thread::scope(|s| {
            for _ in 0..16 {
                s.spawn(|| catalog.observe(FORMATS.as_bytes()));
            }
        });
        let mut result = json!({"links":[
            {"url":"https://media.example/asset.mpd","licenseUrl":"https://keys.example/wv?session=one"},
            {"url":"https://media.example/asset.mpd","licenseUrl":"https://keys.example/wv?session=two"},
            {"url":"https://media.example/other.mpd","licenseUrl":"https://keys.example/wv?session=one"}]});
        Catalog::default().enrich(&mut result);
        assert!(result["links"][0]["presentations"].is_null());
        catalog.enrich(&mut result);
        assert_eq!(
            result["links"][0]["presentations"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        assert!(result["links"][1]["presentations"].is_null());
        assert!(result["links"][2]["presentations"].is_null());
        for address in [
            "http://private.example/cert",
            "https://user:pass@public.example/cert",
            "file:///cert",
        ] {
            let empty = Catalog::default();
            empty.observe(
                FORMATS
                    .replace("https://keys.example/cert", address)
                    .as_bytes(),
            );
            assert!(!empty.has_entries());
        }
    }

    #[test]
    fn declared_replicas_require_a_safe_asset() {
        let html = r#"<script>{"drmLicenseServer":"com.widevine.alpha|https://keys.example/wv;fairplay|https://keys.example/fps;fairplayCertificateUri|https://keys.example/cert","hostnameCdnDrm":"https://cdn.example","cf_remote_url":"/asset_123"}</script>"#;
        let catalog = Catalog::default();
        catalog.observe(html.replace("/asset_123", "/../private").as_bytes());
        catalog.observe(html.replace("https://cdn", "http://cdn").as_bytes());
        catalog.observe(format!("{}{html}", " ".repeat(2 * 1024 * 1024)).as_bytes());
        assert!(!catalog.has_entries());
        catalog.observe(html.as_bytes());
        let mut result = json!({"links":[{"url":"https://cdn.example/asset_123/DASH/asset_123.mpd","licenseUrl":"https://keys.example/wv"}]});
        catalog.enrich(&mut result);
        let option = &result["links"][0]["presentations"][0];
        assert_eq!(
            option["manifestURL"],
            "https://cdn.example/asset_123/HLS/asset_123.m3u8"
        );
        assert_eq!(option["contentIdentifier"], "base64");
    }
}
