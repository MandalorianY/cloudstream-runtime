//! An HLS prefix may start between packets. Require five consecutive sync bytes.
const PACKET: usize = 188;
pub(super) const SNIFF: usize = 5 * PACKET;

pub(super) fn sync(bytes: &[u8]) -> Option<usize> {
    (0..PACKET).find(|offset| (0..5).all(|n| bytes.get(offset + n * PACKET) == Some(&0x47)))
}

// Keep a single contiguous video PES stream. Never search arbitrary payloads
// (audio, PSI, adaptation fields, or scrambled data) for apparent SPS bytes.
pub(super) fn video(bytes: &[u8]) -> Option<(i32, i32, i32)> {
    let mut selected = None;
    let mut counter = None;
    let mut data = Vec::new();
    for p in bytes[sync(bytes)?..].chunks_exact(PACKET) {
        if p[0] != 0x47 {
            break;
        }
        let pid = u16::from_be_bytes([p[1] & 31, p[2]]);
        if selected.is_some_and(|id| id != pid) || pid == 0 || pid == 8191 {
            continue;
        }
        if p[1] & 128 != 0 || p[3] & 0xc0 != 0 {
            continue;
        }
        if p[3] & 0x10 == 0 {
            continue;
        }
        let offset = if p[3] & 0x20 != 0 {
            5 + usize::from(p[4])
        } else {
            4
        };
        let Some(payload) = p.get(offset..) else {
            continue;
        };
        let cc = p[3] & 15;
        if let Some(last) = counter {
            if cc == last {
                continue;
            }
            if cc != (last + 1) & 15 {
                break;
            }
        }
        if p[1] & 0x40 != 0 {
            if !matches!(payload, [0, 0, 1, 0xe0..=0xef, ..]) {
                if selected.is_some() {
                    break;
                }
                continue;
            }
            let start = 9 + usize::from(*payload.get(8)?);
            let video = payload.get(start..)?;
            selected = Some(pid);
            data.extend_from_slice(video);
        } else if selected.is_some() {
            data.extend_from_slice(payload);
        } else {
            continue;
        }
        counter = Some(cc);
    }
    let (width, height) = super::sps::dimensions(&data)?;
    Some((i32::from(selected?), width, height))
}
