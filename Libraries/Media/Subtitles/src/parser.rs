use super::Cue;
use std::collections::HashSet;

fn timestamp(s: &str) -> Option<f64> {
    let raw = s.split_whitespace().next()?.replace(',', ".");
    let mut fields = raw.rsplit(':');
    let seconds = fields.next()?.parse::<f64>().ok()?;
    let minutes = fields.next()?.parse::<f64>().ok()?;
    let hours = fields.next().unwrap_or("0").parse::<f64>().ok()?;
    let time = hours * 3600.0 + minutes * 60.0 + seconds;
    (fields.next().is_none()
        && hours >= 0.0
        && (0.0..60.0).contains(&minutes)
        && (0.0..60.0).contains(&seconds)
        && time.is_finite())
    .then_some(time)
}
fn strip(mut input: &str, open: &str, close: char) -> String {
    let mut out = String::new();
    while let Some((before, rest)) = input.split_once(open) {
        let Some((_, tail)) = rest.split_once(close) else {
            break;
        };
        out.push_str(before);
        input = tail;
    }
    out.push_str(input);
    out
}
fn dialogue(mut input: &str) -> String {
    let mut out = String::new();
    let mut drawing = false;
    while let Some((text, rest)) = input.split_once('{') {
        let Some((commands, tail)) = rest.split_once('}') else {
            break;
        };
        if !drawing {
            out.push_str(text)
        }
        for cmd in commands.split('\\').skip(1) {
            if cmd.starts_with('r') {
                drawing = false
            }
            if let Some(v) = cmd.strip_prefix('p') {
                if let Ok(n) = v
                    .trim_start()
                    .chars()
                    .take_while(char::is_ascii_digit)
                    .collect::<String>()
                    .parse::<usize>()
                {
                    drawing = n > 0
                }
            }
        }
        input = tail;
    }
    if !drawing {
        out.push_str(input)
    }
    out.trim()
        .replace("\\N", "\n")
        .replace("\\n", " ")
        .replace("\\h", "\u{a0}")
}
fn ass(input: &str) -> Vec<Cue> {
    let mut events = false;
    let mut format = None;
    let mut seen = HashSet::new();
    let mut cues = vec![];
    for line in input.lines().map(str::trim) {
        if line.starts_with('[') {
            events = line.eq_ignore_ascii_case("[events]");
            format = None;
            continue;
        }
        if !events {
            continue;
        }
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        if key.eq_ignore_ascii_case("format") {
            let names: Vec<_> = value
                .split(',')
                .take(65)
                .map(|s| s.trim().to_ascii_lowercase())
                .collect();
            format = names
                .iter()
                .position(|s| s == "start")
                .zip(names.iter().position(|s| s == "end"))
                .filter(|_| names.len() <= 64 && names.last().is_some_and(|s| s == "text"))
                .map(|(a, b)| (a, b, names.len()));
        } else if key.eq_ignore_ascii_case("dialogue") {
            let Some((a, b, n)) = format else { continue };
            let fields: Vec<_> = value.splitn(n, ',').collect();
            if fields.len() != n {
                continue;
            }
            let (Some(start), Some(end)) = (timestamp(fields[a]), timestamp(fields[b])) else {
                continue;
            };
            let text = dialogue(fields[n - 1]);
            if end > start
                && !text.is_empty()
                && seen.insert((start.to_bits(), end.to_bits(), text.clone()))
            {
                cues.push(Cue { start, end, text })
            }
        }
    }
    cues
}
// Styled tracks can contain megabytes of drawing commands that never
// become cue text. Other formats retain the smaller input budget.
pub(super) const MAX_STYLED_BYTES: usize = 4 * 1024 * 1024;
const MAX_PLAIN_BYTES: usize = 2 * 1024 * 1024;

fn windows_1252(input: &[u8]) -> String {
    // WHATWG Windows-1252 index for the bytes that differ from Latin-1.
    const EXTENDED: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž',
        '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}',
        'ž', 'Ÿ',
    ];
    input
        .iter()
        .map(|&byte| match byte {
            0x80..=0x9f => EXTENDED[usize::from(byte - 0x80)],
            _ => char::from(byte),
        })
        .collect()
}

pub fn parse(input: &[u8]) -> Option<Vec<Cue>> {
    if input.len() > MAX_STYLED_BYTES {
        return None;
    }
    let raw = if input.starts_with(&[255, 254]) || input.starts_with(&[254, 255]) {
        let (words, tail) = input.as_chunks::<2>();
        if !tail.is_empty() {
            return None;
        }
        let word = if input[0] == 255 {
            u16::from_le_bytes
        } else {
            u16::from_be_bytes
        };
        char::decode_utf16(words.iter().copied().map(word))
            .collect::<Result<String, _>>()
            .ok()?
    } else {
        match std::str::from_utf8(input) {
            Ok(text) => text.to_owned(),
            Err(_) if !input.starts_with(b"\xef\xbb\xbf") && !input.contains(&0) => {
                windows_1252(input)
            }
            Err(_) => return None,
        }
    };
    let text = raw
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace('\u{feff}', "");
    let mut cues = ass(&text);
    if cues.is_empty() {
        if input.len() > MAX_PLAIN_BYTES {
            return None;
        }
        for block in text.split("\n\n") {
            let mut lines = block.lines();
            let Some(line) = lines.find(|l| l.contains("-->")) else {
                continue;
            };
            let Some((a, b)) = line.split_once("-->") else {
                continue;
            };
            if b.contains("-->") {
                continue;
            }
            let (Some(start), Some(end)) = (timestamp(a), timestamp(b)) else {
                continue;
            };
            if end <= start {
                continue;
            }
            let body = lines.collect::<Vec<_>>().join("\n");
            let text = strip(&strip(&body, "<", '>'), "{\\", '}')
                .replace("&lt;", "<")
                .replace("&gt;", ">")
                .replace("&quot;", "\"")
                .replace("&#39;", "'")
                .replace("&nbsp;", " ")
                .replace("&amp;", "&");
            let text = text.trim();
            if !text.is_empty() {
                cues.push(Cue {
                    start,
                    end,
                    text: text.into(),
                })
            }
        }
    }
    cues.sort_by(|a, b| a.start.total_cmp(&b.start));
    (!cues.is_empty()).then_some(cues)
}
