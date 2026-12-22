//! Optional, read-only host fixtures. No network fallback; never log URLs or request bodies.
use dexvm::vm::{execution::package_fingerprint as sha, native::http::HttpResp};
use extension_runtime_core::HttpData;
#[cfg(test)]
use serde_json::json;
use serde_json::Value;
use std::{collections::HashMap, io::Read};

#[derive(Default)]
pub(super) struct Replay(HashMap<String, HttpResp>);

pub(super) fn key(phase: &str, provider: usize, request: &HttpData) -> String {
    let body = request.body.as_deref().map(sha);
    let bytes = serde_json::to_vec(&(
        phase,
        provider,
        &request.method,
        &request.url,
        &request.headers,
        body,
    ))
    .expect("request tuple serializes");
    if let Some(proxy) = &request.proxy {
        let scoped = serde_json::to_vec(&(sha(&bytes), proxy.kind, &proxy.host, proxy.port))
            .expect("proxy key serializes");
        return sha(&scoped);
    }
    sha(&bytes)
}

impl Replay {
    pub(super) fn load(
        path: &str,
        package: &str,
    ) -> Result<(Self, String), Box<dyn std::error::Error>> {
        const LIMIT: u64 = 8 * 1024 * 1024;
        let mut bytes = Vec::new();
        std::fs::File::open(path)?
            .take(LIMIT + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > LIMIT {
            return Err("replay exceeds 8 MiB".into());
        }
        Ok((
            Self::parse(&serde_json::from_slice(&bytes)?, package)?,
            sha(&bytes),
        ))
    }
    fn parse(value: &Value, package: &str) -> Result<Self, Box<dyn std::error::Error>> {
        if value["sha256"] != package {
            return Err("replay package mismatch".into());
        }
        let mut fixtures = Self::default();
        for row in value["responses"].as_array().ok_or("missing responses")? {
            let hash = row["key"]
                .as_str()
                .filter(|s| s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit()))
                .ok_or("invalid request hash")?;
            let code = row["code"]
                .as_i64()
                .filter(|n| (200..=599).contains(n))
                .ok_or("invalid response code")?;
            let headers: Vec<(String, String)> = serde_json::from_value(row["headers"].clone())?;
            let body = row["body"]
                .as_str()
                .ok_or("missing response body")?
                .as_bytes();
            let reply = HttpResp {
                code: code as i32,
                headers,
                body: Some(body.to_vec()),
                message: "Replay".into(),
                media_prefix: None,
                redirect: None,
            };
            if fixtures.0.insert(hash.to_owned(), reply).is_some() {
                return Err("ambiguous response key".into());
            }
        }
        Ok(fixtures)
    }
    pub(super) fn response(&self, key: &str) -> Option<HttpResp> {
        self.0.get(key).cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn replay_hashes_the_exact_bytes_it_reads() {
        let storage = super::super::ProbeStorage::new().unwrap();
        let file = std::path::Path::new(&storage.private_files()).with_extension("json");
        let raw = b"{ \"sha256\": \"abc\", \"responses\": [] }\n";
        std::fs::write(&file, raw).unwrap();
        let (_, actual) = Replay::load(file.to_str().unwrap(), "abc").unwrap();
        assert_eq!(actual, sha(raw));
    }

    #[test]
    fn replay_is_scoped_to_the_request_provider_phase_and_package() {
        let mut request = HttpData {
            method: "GET".into(),
            url: "https://example.invalid/home".into(),
            headers: vec![],
            body: None,
            connect_timeout_ms: None,
            read_timeout_ms: None,
            proxy: None,
            follow_redirects: None,
            use_caches: None,
            pool_epoch: 0,
            client_identity: Vec::new(),
        };
        let id = key("home", 1, &request);
        request.proxy = Some(dexvm::vm::native::http::HttpProxy {
            kind: "http",
            host: "proxy.example".into(),
            port: 3128,
        });
        assert_ne!(id, key("home", 1, &request));
        request.proxy = None;
        let fixture = json!({"sha256":"abc","responses":[{"key":id,"code":200,"headers":[],"body":"catalog"}]});
        assert!(Replay::parse(&fixture, "other").is_err());
        let replay = Replay::parse(&fixture, "abc").unwrap();
        assert_eq!(replay.response(&id).unwrap().body.unwrap(), b"catalog");
        assert!(replay.response(&key("search", 1, &request)).is_none());
        assert!(replay.response(&key("home", 0, &request)).is_none());
        request
            .headers
            .push(("Accept".into(), "application/json".into()));
        assert!(replay.response(&key("home", 1, &request)).is_none());
    }
}
