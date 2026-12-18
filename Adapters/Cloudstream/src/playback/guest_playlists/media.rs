//! A renewable VOD source. The host can select only an ordinal from the
//! currently resolved playlist; no socket address crosses the request channel.
use super::{local_reference, media_segments};

use dexvm::vm::Vm;
use serde_json::{json, Value};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::{Duration, Instant};

const MAX_SEGMENTS: usize = 4096;
const MAX_REQUESTS: usize = 32;

pub(super) fn plan(
    vm: &mut Vm,
    link: &Value,
    base: &str,
    body: &str,
    mode: super::Mode,
) -> Option<(String, Value)> {
    let (playlist, token, routes) = prepare(link, base, body, |url| vm.owns_guest_endpoint(url))?;
    if let super::Mode::Serve {
        token: expected,
        count,
    } = mode
    {
        // A renewed lookup may change URLs, never the player's timeline.
        if token.as_bytes() != expected || routes.len() != count {
            return None;
        }
        pump(vm, &token, &routes);
    }
    Some((playlist, json!({"token":token, "count":routes.len()})))
}

fn prepare(
    link: &Value,
    base: &str,
    body: &str,
    owns: impl Fn(&str) -> bool,
) -> Option<(String, String, Vec<String>)> {
    if !body.lines().any(|line| line.trim() == "#EXT-X-ENDLIST")
        || body.contains("#EXT-X-BYTERANGE")
        || body.contains("#EXT-X-KEY:")
        || body.contains("#EXT-X-MAP:")
        || body.contains("URI=\"")
    {
        return None;
    }
    let mut routes = Vec::new();
    let mut layout = String::new();
    let mut segments = media_segments(body).peekable();
    for line in body.lines().map(str::trim) {
        if line.starts_with('#') || line.is_empty() {
            layout.push_str(line);
        } else {
            if routes.len() == MAX_SEGMENTS || segments.next()? != line {
                return None;
            }
            let route = local_reference(base, line)?;
            if !owns(&route) {
                return None;
            }
            layout.push_str(&format!("http://127.0.0.1:49152/media/{}.ts", routes.len()));
            routes.push(route);
        }
        layout.push('\n');
    }
    if routes.is_empty() {
        return None;
    }
    // Non-secret timeline identity. Authority comes from the invocation, not this hash.
    let mut hash = DefaultHasher::new();
    for k in ["name", "quality", "source"] {
        link[k].hash(&mut hash);
    }
    layout.hash(&mut hash);
    Some((layout, format!("{:016x}", hash.finish()), routes))
}

fn pump(vm: &mut Vm, token: &str, routes: &[String]) -> Option<()> {
    let exchange = vm.guest_media.clone()?;
    let start = Instant::now();
    for _ in 0..MAX_REQUESTS {
        if start.elapsed() > Duration::from_secs(90) || vm.execution.check().is_err() {
            break;
        }
        // Zero marks a binary command; the fixed-width timeline token scopes it.
        let mut frame = vec![0];
        frame.extend_from_slice(token.as_bytes());
        let index = exchange(&frame)?;
        let url = routes.get(usize::from(index))?;
        let bytes = vm.request_guest_media(url).ok()??;
        let payload = media_body(&bytes)?;
        if payload.is_empty() || payload.len() > 2 * 1024 * 1024 {
            return None;
        }
        frame.extend_from_slice(&index.to_be_bytes());
        frame.extend_from_slice(payload);
        if exchange(&frame)? != index {
            return None;
        }
    }
    Some(())
}

fn media_body(bytes: &[u8]) -> Option<&[u8]> {
    let end = bytes.windows(4).position(|w| w == b"\r\n\r\n")?;
    if end > 8192 {
        return None;
    }
    let mut headers = std::str::from_utf8(&bytes[..end]).ok()?.split("\r\n");
    let mut status = headers.next()?.split_ascii_whitespace();
    if !matches!(status.next()?, "HTTP/1.1" | "HTTP/1.0") || status.next()? != "200" {
        return None;
    }
    let mut size = None;
    let mut range = None;
    for line in headers {
        let (key, value) = line.split_once(':')?;
        match key.trim().to_ascii_lowercase().as_str() {
            "content-length" if size.is_none() => size = Some(value.trim().parse::<usize>().ok()?),
            "content-range" if range.is_none() => range = Some(value.trim()),
            "content-length" | "transfer-encoding" | "content-encoding" | "content-range" => {
                return None
            }
            _ => {}
        }
    }
    let body = &bytes[end + 4..];
    // Some guest servers include Content-Range even for an unrequested
    // full representation. Accept only the exact complete interval.
    if let Some(span) = range {
        let last = body.len().checked_sub(1)?;
        if span != format!("bytes 0-{last}/{}", body.len()) {
            return None;
        }
    }
    (size? == body.len() && body.len() >= 377 && [0, 188, 376].iter().all(|&i| body[i] == 0x47))
        .then_some(body)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn renewal_rebinds_only_matching_timelines() {
        let root = "http://localhost:5000/p";
        let vod = "#EXTM3U\n#EXTINF:5,\nsecret\n#EXT-X-ENDLIST\n";
        let make = |body: &str| {
            prepare(&json!({"name":"test"}), root, body, |s| {
                s.starts_with("http://localhost:5000/")
            })
        };
        let (layout, token, routes) = make(vod).unwrap();
        assert!(!layout.contains("secret"));
        assert_eq!(routes, ["http://localhost:5000/secret"]);
        assert_eq!(token, make(&vod.replace("secret", "fresh")).unwrap().1);
        assert_ne!(token, make(&vod.replace("5,", "4,")).unwrap().1);
        assert!(make(&vod.replace("secret", "http://localhost:1/other")).is_none());
        assert!(make(&vod.replace("#EXT-X-ENDLIST", "")).is_none());
    }
    #[test]
    fn rejects_partial_and_ambiguous_responses() {
        let mut data = b"HTTP/1.1 200 OK\r\nContent-Length: 564\r\n\r\n".to_vec();
        data.extend([0x47; 564]);
        assert_eq!(media_body(&data).unwrap().len(), 564);
        let mut complete =
            b"HTTP/1.1 200 OK\r\nContent-Length: 564\r\nContent-Range: bytes 0-563/564\r\n\r\n"
                .to_vec();
        complete.extend([0x47; 564]);
        assert_eq!(media_body(&complete).unwrap().len(), 564);
        let last = complete.windows(4).position(|w| w == b"/564").unwrap() + 3;
        complete[last] = b'5';
        assert!(media_body(&complete).is_none());
        data.pop();
        assert!(media_body(&data).is_none());
        assert!(media_body(b"HTTP/1.1 404 Error\r\n\r\n").is_none());
    }
}
