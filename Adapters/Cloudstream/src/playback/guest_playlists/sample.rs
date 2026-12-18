//! Verify one bounded, VM-local media prefix. A prefix is never playback evidence.
use dexvm::vm::Vm;

pub(super) fn sample(vm: &mut Vm, route: &str) -> &'static str {
    match vm.request_guest_range(route, 0, 4095) {
        Ok(Some(data)) => classify(&data).unwrap_or("invalid range response"),
        _ => "no response",
    }
}

fn classify(data: &[u8]) -> Option<&'static str> {
    let end = data.windows(4).position(|w| w == b"\r\n\r\n")?;
    if end > 8192 {
        return None;
    }
    let body = &data[end + 4..];
    let mut headers = std::str::from_utf8(&data[..end]).ok()?.split("\r\n");
    let mut status = headers.next()?.split_ascii_whitespace();
    if !matches!(status.next()?, "HTTP/1.0" | "HTTP/1.1") {
        return None;
    }
    let partial = match status.next()? {
        "206" => true,
        "200" => false,
        _ => return Some("request rejected"),
    };
    let mut length = None;
    let mut range = None;
    for header in headers {
        let (key, value) = header.split_once(':')?;
        match key.to_ascii_lowercase().as_str() {
            "content-length" if length.is_none() => {
                length = Some(value.trim().parse::<usize>().ok()?)
            }
            "content-range" if range.is_none() => range = Some(value.trim()),
            "content-length" | "content-range" | "transfer-encoding" | "content-encoding" => {
                return None
            }
            _ => {}
        }
    }
    if length? != body.len() || body.is_empty() || partial != range.is_some() {
        return None;
    }
    if let Some(range) = range {
        let (last, total) = range.strip_prefix("bytes 0-")?.split_once('/')?;
        let total = total.parse::<u64>().ok()?;
        if last.parse::<usize>().ok()? != body.len() - 1 || total.min(4096) != body.len() as u64 {
            return None;
        }
    }
    let prefix = &body[..body.len().min(4096)];
    Some(
        if prefix.len() >= 3 * 188 && [0, 188, 376].iter().all(|&i| prefix[i] == 0x47) {
            "MPEG-TS segment"
        } else if matches!(
            prefix.get(4..8),
            Some(b"ftyp" | b"styp" | b"moof" | b"sidx")
        ) {
            "ISO BMFF segment"
        } else {
            "unverified segment"
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn checks_response_framing_before_classifying_media() {
        let body = [0x47u8; 564];
        let response = |headers: &str| {
            let mut bytes =
                format!("HTTP/1.1 206 Partial Content\r\nContent-Length: 564\r\n{headers}\r\n\r\n")
                    .into_bytes();
            bytes.extend(body);
            bytes
        };
        let valid = "Content-Range: bytes 0-563/564";
        assert_eq!(classify(&response(valid)), Some("MPEG-TS segment"));
        for bad in [
            "Content-Range: bytes 1-564/565",
            "Content-Range: bytes 0-563/5000",
            "Content-Range: bytes 0-563/564\r\nContent-Length: 564",
            "Content-Range: bytes 0-563/564\r\nTransfer-Encoding: chunked",
        ] {
            assert_eq!(classify(&response(bad)), None);
        }
        let mut truncated = response(valid);
        truncated.pop();
        assert_eq!(classify(&truncated), None);
        assert_eq!(
            classify(b"HTTP/1.1 404 Not Found\r\n\r\n"),
            Some("request rejected")
        );
        assert_eq!(
            classify(b"HTTP/1.1 200 OK\r\nContent-Length: 8\r\n\r\n....moof"),
            Some("ISO BMFF segment")
        );
    }
}
