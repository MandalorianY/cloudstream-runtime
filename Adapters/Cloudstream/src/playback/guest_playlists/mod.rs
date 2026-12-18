//! Materialize finite HLS served by a registered guest loopback listener while
//! its invocation remains active. Playback consumes the bounded result later.

mod dash;
mod media;
mod sample;
#[derive(Clone, Copy, PartialEq, Default)]
pub(crate) enum Mode {
    #[default]
    Finite,
    Probe,
    Plan,
    Serve {
        token: [u8; 16],
        count: usize,
    },
}

use dexvm::vm::Vm;
use serde_json::{Map, Value};

const MAX_PLAYLISTS: usize = 24;
const MAX_PLAYLIST_BYTES: usize = 256 * 1024;

pub(crate) fn snapshot(vm: &mut Vm, root: &str, mode: Mode, link: &Value) -> Option<Value> {
    if !vm.owns_guest_endpoint(root) {
        return None;
    }
    collect(vm, root, MAX_PLAYLIST_BYTES, mode, link)
}

fn collect(vm: &mut Vm, root: &str, budget: usize, mode: Mode, link: &Value) -> Option<Value> {
    let mut found = Map::new();
    let mut pending = vec![root.to_owned()];
    let mut bytes = 0usize;
    while let Some(url) = pending.pop() {
        if found.contains_key(&url) {
            continue;
        }
        if found.len() >= MAX_PLAYLISTS {
            return None;
        }
        let data = vm.request_guest_playlist(&url).ok()??;
        let playlist = response_playlist(&data)?;
        if playlist.trim_start().starts_with("<MPD ") {
            if url != root || playlist.len() > budget {
                return None;
            }
            return dash::progressive(playlist);
        }
        bytes = bytes.checked_add(playlist.len())?;
        if bytes > budget {
            return None;
        }
        // Media resources are not additional manifests. A listener serving
        // them must survive lookup; never publish an incomplete snapshot.
        let mut segments = media_segments(playlist)
            .filter_map(|uri| local_reference(&url, uri))
            .filter(|target| vm.owns_guest_endpoint(target));
        if let Some(first) = segments.next() {
            if mode != Mode::Probe {
                if mode == Mode::Finite || !pending.is_empty() {
                    return None;
                }
                drop(segments);
                let (layout, plan) = media::plan(vm, link, &url, playlist, mode)?;
                found.insert(url, Value::String(layout));
                return Some(serde_json::json!({"guestPlaylists":found,"guestMedia":plan}));
            }
            let count = 1 + segments.count();
            let evidence = sample::sample(vm, &first);
            return Some(serde_json::json!({"guestProbe":{"segments":count,"prefix":evidence}}));
        }
        for reference in references(playlist) {
            if let Some(target) = local_reference(&url, reference) {
                if vm.owns_guest_endpoint(&target)
                    && !found.contains_key(&target)
                    && !pending.contains(&target)
                {
                    if pending.len() + found.len() >= MAX_PLAYLISTS {
                        return None;
                    }
                    pending.push(target);
                }
            }
        }
        found.insert(url, Value::String(playlist.into()));
    }
    Some(serde_json::json!({"guestPlaylists":found}))
}

fn media_segments(playlist: &str) -> impl Iterator<Item = &str> {
    let mut pending = false;
    playlist.lines().map(str::trim).filter(move |line| {
        if line.starts_with("#EXTINF:") {
            pending = true;
        }
        !line.is_empty() && !line.starts_with('#') && std::mem::take(&mut pending)
    })
}

fn response_playlist(data: &[u8]) -> Option<&str> {
    // VM-local PrintWriter uses LF; network HTTP normally uses CRLF.
    let (end, skip) = data.windows(2).enumerate().find_map(|(i, bytes)| {
        if bytes == b"\n\n" {
            Some((i, 2))
        } else if bytes == b"\r\n" && data[i..].starts_with(b"\r\n\r\n") {
            Some((i, 4))
        } else {
            None
        }
    })?;
    let mut headers = std::str::from_utf8(&data[..end]).ok()?.lines();
    let mut status = headers.next()?.split_ascii_whitespace();
    if !matches!(status.next()?, "HTTP/1.0" | "HTTP/1.1") || status.next()? != "200" {
        return None;
    }
    let body = &data[end + skip..];
    for header in headers {
        let (key, value) = header.split_once(':')?;
        if key.eq_ignore_ascii_case("transfer-encoding")
            || (key.eq_ignore_ascii_case("content-length")
                && value.trim().parse::<usize>().ok()? != body.len())
        {
            return None;
        }
    }
    let playlist = std::str::from_utf8(body)
        .ok()?
        .trim_start_matches('\u{feff}');
    if playlist.trim_start().starts_with("<MPD ") {
        return Some(playlist);
    }
    (playlist.starts_with("#EXTM3U") && finite_playlist(playlist)).then_some(playlist)
}

fn finite_playlist(playlist: &str) -> bool {
    playlist.lines().any(|line| {
        matches!(line.trim(), "#EXT-X-ENDLIST")
            || line.starts_with("#EXT-X-STREAM-INF:")
            || line.starts_with("#EXT-X-I-FRAME-STREAM-INF:")
    })
}

fn references(playlist: &str) -> impl Iterator<Item = &str> {
    playlist.lines().flat_map(|line| {
        let line = line.trim();
        let uri = (!line.is_empty() && !line.starts_with('#')).then_some(line);
        uri.into_iter()
            .chain(line.match_indices("URI=\"").filter_map(|(offset, prefix)| {
                line[offset + prefix.len()..]
                    .split_once('"')
                    .map(|(value, _)| value)
            }))
    })
}

fn local_reference(base: &str, reference: &str) -> Option<String> {
    if reference.starts_with("http://") {
        return Some(reference.into());
    }
    if reference.starts_with("//") {
        return Some(format!("http:{reference}"));
    }
    if reference.contains(':') || reference.starts_with('#') {
        return None;
    }
    let authority_end = 7 + base.get(7..)?.find('/')?;
    let authority = &base[..authority_end];
    let base_path = base[authority_end..].split('?').next()?;
    let path = if reference.starts_with('/') {
        reference.to_owned()
    } else if reference.starts_with('?') {
        format!("{base_path}{reference}")
    } else {
        let parent = base_path.rsplit_once('/')?.0;
        format!("{parent}/{reference}")
    };
    let (path, query) = path.split_once('?').unwrap_or((&path, ""));
    let mut segments = Vec::new();
    for segment in path[1..].split('/') {
        match segment {
            "." => {}
            ".." => {
                segments.pop();
            }
            _ => segments.push(segment),
        }
    }
    let path = segments.join("/");
    Some(if query.is_empty() {
        format!("{authority}/{path}")
    } else {
        format!("{authority}/{path}?{query}")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distinguishes_segments_from_keys_and_variants() {
        let data = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=400\nother\n#EXTINF:4,\n#EXT-X-KEY:METHOD=AES-128,URI=\"key\"\n first \n#EXTINF:4,\n#EXT-X-BYTERANGE:32@16\nsecond";
        assert_eq!(
            media_segments(data).collect::<Vec<_>>(),
            ["first", "second"]
        );
    }

    #[test]
    fn captures_complete_hls_responses_only() {
        assert_eq!(
            response_playlist(b"HTTP/1.1 200 OK\nConnection: close\n\n#EXTM3U\n#EXT-X-ENDLIST"),
            Some("#EXTM3U\n#EXT-X-ENDLIST")
        );
        let body = "#EXTM3U\n#EXT-X-ENDLIST\n";
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        assert_eq!(response_playlist(response.as_bytes()), Some(body));
        assert_eq!(
            response_playlist(response[..response.len() - 3].as_bytes()),
            None
        );
        assert_eq!(
            response_playlist(b"HTTP/1.1 200 OK\r\n\r\n#EXTM3U\n#EXT-X-TARGETDURATION:5"),
            None
        );
    }

    #[test]
    fn discovers_relative_and_absolute_guest_playlist_references() {
        let base = "http://127.0.0.1:49152/a/master.m3u8";
        let playlist = "#EXTM3U\n#EXT-X-MEDIA:URI=\"sub.m3u8\"\n#EXT-X-STREAM-INF:BANDWIDTH=400\n../media.m3u8";
        let links = references(playlist)
            .filter_map(|uri| local_reference(base, uri))
            .collect::<Vec<_>>();
        assert_eq!(
            links,
            [
                "http://127.0.0.1:49152/a/sub.m3u8",
                "http://127.0.0.1:49152/media.m3u8"
            ]
        );
    }
}
