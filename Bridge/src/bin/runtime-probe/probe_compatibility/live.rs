//! Read-only HTTP is explicitly injected by the desktop screen, never the default probe.
use base64::{engine::general_purpose::STANDARD, Engine};
use dexvm::vm::native::http::{HttpResp, RedirectRequest};
use extension_runtime_core::HttpData;
use serde_json::{json, Value};
use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Mutex,
};
use std::time::Instant;

#[derive(Default)]
pub(super) struct TransportMetrics {
    workers: AtomicU64,
    fast_denied: AtomicU64,
    waited_us: AtomicU64,
    total_us: AtomicU64,
}

impl TransportMetrics {
    pub fn summary(&self, attempts: usize) -> Value {
        json!({
            "request_attempts": attempts,
            "worker_launches": self.workers.load(Ordering::Relaxed),
            "fast_policy_denials": self.fast_denied.load(Ordering::Relaxed),
            "queue_wait_ms": self.waited_us.load(Ordering::Relaxed) / 1000,
            "transport_ms": self.total_us.load(Ordering::Relaxed) / 1000,
        })
    }
}

fn plain_host(value: &str) -> bool {
    value.len() <= 253
        && value.contains('.')
        && value.split('.').all(|label| {
            let bytes = label.as_bytes();
            !bytes.is_empty()
                && bytes.len() <= 63
                && bytes[0].is_ascii_alphanumeric()
                && bytes[bytes.len() - 1].is_ascii_alphanumeric()
                && bytes
                    .iter()
                    .all(|b| b.is_ascii_alphanumeric() || *b == b'-')
        })
}

fn obvious_https_host(url: &str) -> Option<&str> {
    let authority = url
        .strip_prefix("https://")?
        .split(['/', '?', '#'])
        .next()?;
    let host = authority.strip_suffix(":443").unwrap_or(authority);
    plain_host(host).then_some(host)
}

pub(super) struct Transport {
    python: String,
    worker: String,
    active: Mutex<usize>,
    ready: std::sync::Condvar,
    hosts: Option<Vec<String>>,
}

impl Transport {
    pub fn new(python: &str, worker: &str) -> Self {
        Self {
            python: python.to_owned(),
            worker: worker.to_owned(),
            active: Mutex::new(0),
            ready: std::sync::Condvar::new(),
            hosts: std::env::var("CLOUDSTREAM_SCREEN_ALLOWED_HOSTS")
                .ok()
                .and_then(|value| serde_json::from_str::<Vec<String>>(&value).ok())
                .filter(|hosts| !hosts.is_empty() && hosts.iter().all(|host| plain_host(host))),
        }
    }

    fn fast_deny(&self, url: &str) -> bool {
        // This only denies obvious out-of-scope hosts. The worker must still
        // validate every other URL, including allowed hosts and every redirect.
        self.hosts
            .as_ref()
            .zip(obvious_https_host(url))
            .is_some_and(|(hosts, host)| {
                !hosts
                    .iter()
                    .any(|allowed| allowed.eq_ignore_ascii_case(host))
            })
    }

    pub fn fetch(
        &self,
        request: &HttpData,
        stats: &TransportMetrics,
    ) -> Result<HttpResp, &'static str> {
        let start = Instant::now();
        let reply = self.fetch_inner(request, stats);
        stats
            .total_us
            .fetch_add(start.elapsed().as_micros() as u64, Ordering::Relaxed);
        reply
    }

    fn fetch_inner(
        &self,
        request: &HttpData,
        stats: &TransportMetrics,
    ) -> Result<HttpResp, &'static str> {
        if request.proxy.is_some() {
            return Err("proxy route requires platform broker");
        }
        if !matches!(request.method.as_str(), "GET" | "HEAD")
            || request.body.as_ref().is_some_and(|b| !b.is_empty())
        {
            return Err("unsupported HTTP method or body");
        }
        if self.fast_deny(&request.url) {
            stats.fast_denied.fetch_add(1, Ordering::Relaxed);
            return Err("HTTPS policy");
        }
        let deadline = std::time::Duration::from_millis(u64::from(
            request.read_timeout_ms.unwrap_or(8000).min(8000),
        ));
        let start = Instant::now();
        let (mut count, _) = self
            .ready
            .wait_timeout_while(self.active.lock().unwrap(), deadline, |n| *n >= 4)
            .unwrap();
        stats
            .waited_us
            .fetch_add(start.elapsed().as_micros() as u64, Ordering::Relaxed);
        if *count >= 4 || start.elapsed() >= deadline {
            return Err("transport deadline");
        }
        *count += 1;
        drop(count);
        let result = self.exchange(
            request,
            deadline.saturating_sub(start.elapsed()).as_millis(),
            false,
            Some(stats),
        );
        *self.active.lock().unwrap() -= 1;
        self.ready.notify_one();
        result.map(|(reply, _)| reply)
    }

    fn exchange(
        &self,
        request: &HttpData,
        timeout: u128,
        sample: bool,
        stats: Option<&TransportMetrics>,
    ) -> Result<(HttpResp, Option<String>), &'static str> {
        let input = serde_json::to_vec(
            &json!({"sample":sample,"url":request.url,"method":request.method,"headers":request.headers,
            "follow":request.follow_redirects!=Some(false),"timeout_ms":timeout}),
        )
        .map_err(|_| "invalid request")?;
        if input.len() > 65536 {
            return Err("request limit");
        }
        let mut child = Command::new(&self.python)
            .args(["-I", &self.worker])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| "HTTP worker unavailable")?;
        if let Some(stats) = stats {
            stats.workers.fetch_add(1, Ordering::Relaxed);
        }
        let sent = child.stdin.take().unwrap().write_all(&input);
        let output = child
            .wait_with_output()
            .map_err(|_| "HTTP worker stopped")?;
        if sent.is_err() || !output.status.success() {
            return Err("transport deadline");
        }
        Self::decode_reply(&output.stdout)
    }

    fn decode_reply(bytes: &[u8]) -> Result<(HttpResp, Option<String>), &'static str> {
        let mut response: Value = serde_json::from_slice(bytes).map_err(|_| "invalid response")?;
        match response["blocked"].as_str() {
            Some("policy") => return Err("HTTPS policy"),
            Some(_) => return Err("network"),
            None => {}
        }
        let code = response["code"]
            .as_i64()
            .filter(|n| (100..=599).contains(n))
            .ok_or("invalid status")?;
        let body = STANDARD
            .decode(response["body"].as_str().ok_or("missing body")?)
            .map_err(|_| "invalid response body")?;
        let headers =
            serde_json::from_value(response["headers"].take()).map_err(|_| "invalid headers")?;
        let segment = response["segment"].as_str().map(str::to_owned);
        let redirect = response
            .get_mut("redirect")
            .map(|r| {
                let url = r["url"].as_str().ok_or("invalid redirect")?.to_owned();
                let method = r["method"]
                    .as_str()
                    .filter(|m| matches!(*m, "GET" | "HEAD"))
                    .ok_or("invalid redirect")?
                    .to_owned();
                let header_names = serde_json::from_value(r["header_names"].take())
                    .map_err(|_| "invalid redirect")?;
                Ok::<_, &'static str>(RedirectRequest {
                    url,
                    method,
                    header_names,
                })
            })
            .transpose()?;
        Ok((
            HttpResp {
                code: code as i32,
                headers,
                body: Some(body),
                message: String::new(),
                media_prefix: None,
                redirect,
            },
            segment,
        ))
    }
}

impl Transport {
    /// Check only a bounded prefix. Do not retain or export URLs, credentials or media.
    pub fn sample(&self, link: &Value) -> Value {
        let Some(url) = link["url"].as_str() else {
            return json!("missing URL");
        };
        if !url.starts_with("https://") {
            if link["guestPlaylists"].get(url).is_some() {
                return json!("guest playlist captured");
            }
            if url.starts_with("http://127.0.0.1:") || url.starts_with("http://localhost:") {
                let probe = &link["guestProbe"];
                return match (probe["segments"].as_u64(), probe["prefix"].as_str()) {
                    (Some(count), Some(prefix)) => {
                        json!(format!("guest session required; {count} local segments; after loadLinks: {prefix}"))
                    }
                    _ => json!("guest playlist unavailable"),
                };
            }
            return json!(if url.starts_with("http://") {
                "HTTP not sampled"
            } else {
                "unsupported scheme"
            });
        }
        let mut headers: Vec<_> = link["headers"]
            .as_object()
            .into_iter()
            .flatten()
            .filter(|(k, _)| !k.eq_ignore_ascii_case("range"))
            .filter_map(|(k, v)| Some((k.to_owned(), v.as_str()?.to_owned())))
            .collect();
        if let Some(referer) = link["referer"].as_str().filter(|s| !s.is_empty()) {
            if !headers
                .iter()
                .any(|(k, _)| k.eq_ignore_ascii_case("referer"))
            {
                headers.push(("Referer".into(), referer.into()));
            }
        }
        let request = HttpData {
            method: "GET".into(),
            url: url.into(),
            headers,
            body: None,
            read_timeout_ms: Some(6000),
            connect_timeout_ms: Some(4000),
            use_caches: Some(false),
            pool_epoch: 0,
            client_identity: Vec::new(),
            proxy: None,
            follow_redirects: Some(true),
        };
        match self.exchange(&request, 6000, true, None) {
            Ok((reply, segment)) if matches!(reply.code, 200 | 206) => {
                let kind = signature(reply.body.as_deref().unwrap_or_default());
                match (kind, segment) {
                    ("HLS playlist", Some(status)) => json!(format!("HLS playlist; {status}")),
                    _ => json!(kind),
                }
            }
            Ok((reply, _)) => json!(format!("HTTP {}", reply.code)),
            Err(reason) => json!(reason),
        }
    }
}

fn signature(data: &[u8]) -> &'static str {
    let data = data.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(data);
    let prefix = data.trim_ascii_start();
    if prefix.starts_with(b"#EXTM3U") && prefix.windows(7).any(|s| s == b"#EXT-X-") {
        "HLS playlist"
    } else if data.get(4..8) == Some(b"ftyp") {
        "ISO BMFF"
    } else if data.starts_with(&[0x1a, 0x45, 0xdf, 0xa3]) {
        "Matroska/WebM"
    } else if data.first() == Some(&0x47) && data.get(188) == Some(&0x47) {
        "MPEG-TS"
    } else if data.starts_with(b"OggS") {
        "Ogg"
    } else if prefix.starts_with(b"<MPD")
        || (prefix.starts_with(b"<?xml") && prefix.windows(4).any(|s| s == b"<MPD"))
    {
        "DASH manifest"
    } else if prefix.starts_with(b"<") {
        "markup, not verified media"
    } else if data.is_empty() {
        "empty"
    } else {
        "unknown"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn guest_reply_preserves_final_request_only_on_redirect() {
        let mut reply = json!({"code":200,"body":"","headers":[]});
        let decode = |reply: &Value| Transport::decode_reply(&serde_json::to_vec(reply).unwrap());
        assert!(decode(&reply).unwrap().0.redirect.is_none());
        reply["redirect"] = json!({"url":"https://catalog.example/en/find","method":"GET","header_names":["accept"]});
        let redirect = decode(&reply).unwrap().0.redirect.unwrap();
        assert_eq!(redirect.url, "https://catalog.example/en/find");
        assert_eq!(redirect.method, "GET");
        assert_eq!(redirect.header_names, ["accept"]);
        reply["redirect"]
            .as_object_mut()
            .unwrap()
            .remove("header_names");
        assert!(decode(&reply).is_err());
    }

    #[test]
    fn obvious_unapproved_host_never_launches_the_worker() {
        let mut transport = Transport::new("/no-such-http-worker", "unused");
        transport.hosts = Some(vec!["approved.example".into()]);
        let mut request = HttpData {
            method: "GET".into(),
            url: "https://ignored.EXAMPLE:443/path".into(),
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
        let metrics = TransportMetrics::default();
        assert_eq!(
            transport.fetch(&request, &metrics).err(),
            Some("HTTPS policy")
        );
        assert_eq!(metrics.summary(1)["worker_launches"], 0);
        assert_eq!(metrics.summary(1)["fast_policy_denials"], 1);

        // Approved, ambiguous and disabled-allowlist legacy cases must still
        // attempt to dispatch to the real checker (here deliberately absent).
        for url in [
            "https://APPROVED.example:443/a",
            "https://ignored.example@approved.example/a",
            "https://ignored.example:0443/a",
            "https://ignored.example\\@approved.example/a",
            "HTTPS://ignored.example/a",
        ] {
            request.url = url.into();
            assert_eq!(
                transport.fetch(&request, &metrics).err(),
                Some("HTTP worker unavailable")
            );
        }
        transport.hosts = None;
        request.url = "https://ignored.example/a".into();
        assert_eq!(
            transport.fetch(&request, &metrics).err(),
            Some("HTTP worker unavailable")
        );
        assert_eq!(metrics.summary(7)["fast_policy_denials"], 1);
    }

    #[test]
    fn signatures_do_not_treat_html_or_arbitrary_bytes_as_media() {
        assert_eq!(
            signature(b"\xef\xbb\xbf#EXTM3U\n#EXT-X-VERSION:4"),
            "HLS playlist"
        );
        assert_eq!(
            signature(b"<html>#EXTM3U\n#EXT-X-VERSION:4"),
            "markup, not verified media"
        );
        assert_eq!(signature(b"\0\0\0\x18ftypisom"), "ISO BMFF");
        assert_eq!(signature(b"arbitrary"), "unknown");
    }
}
