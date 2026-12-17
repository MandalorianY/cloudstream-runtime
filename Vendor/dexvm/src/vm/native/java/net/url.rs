//! `java.net.URLEncoder` / `URLDecoder` form encoding shims.

use crate::vm::native::*;

const WINDOWS_1252: [char; 32] = [
    '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8D}', 'Ž', '\u{8F}',
    '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9D}', 'ž', 'Ÿ',
];

fn form_bytes(value: &str, charset: &str) -> Vec<u8> {
    match charset {
        "UTF-16" | "UTF-16BE" => {
            let mut bytes = Vec::new();
            if charset == "UTF-16" {
                bytes.extend_from_slice(&[0xFE, 0xFF]);
            }
            for unit in value.encode_utf16() {
                bytes.extend_from_slice(&unit.to_be_bytes());
            }
            bytes
        }
        "UTF-16LE" => value.encode_utf16().flat_map(u16::to_le_bytes).collect(),
        "UTF-32" => {
            let mut bytes = vec![0, 0, 0xFE, 0xFF];
            for ch in value.chars() {
                bytes.extend_from_slice(&(ch as u32).to_be_bytes());
            }
            bytes
        }
        "ISO-8859-1" | "US-ASCII" | "WINDOWS-1252" => value
            .chars()
            .map(|ch| {
                let code = ch as u32;
                if charset == "WINDOWS-1252" {
                    if let Some(index) = WINDOWS_1252.iter().position(|&entry| entry == ch) {
                        return (index + 0x80) as u8;
                    }
                }
                let max = if charset == "US-ASCII" { 0x7F } else { 0xFF };
                if code <= max && (charset != "WINDOWS-1252" || !(0x80..=0x9F).contains(&code)) {
                    code as u8
                } else {
                    b'?'
                }
            })
            .collect(),
        _ => value.as_bytes().to_vec(),
    }
}

pub(crate) fn form_text(bytes: &[u8], charset: &str) -> String {
    match charset {
        "UTF-16" | "UTF-16BE" | "UTF-16LE" => {
            let (little_endian, bytes) = match charset {
                "UTF-16" if bytes.starts_with(&[0xFF, 0xFE]) => (true, &bytes[2..]),
                "UTF-16" if bytes.starts_with(&[0xFE, 0xFF]) => (false, &bytes[2..]),
                "UTF-16LE" => (true, bytes),
                _ => (false, bytes),
            };
            let units = bytes.as_chunks::<2>().0.iter().map(|pair| {
                if little_endian {
                    u16::from_le_bytes([pair[0], pair[1]])
                } else {
                    u16::from_be_bytes([pair[0], pair[1]])
                }
            });
            String::from_utf16_lossy(&units.collect::<Vec<_>>())
        }
        "UTF-32" => {
            let bytes = bytes.strip_prefix(&[0, 0, 0xFE, 0xFF]).unwrap_or(bytes);
            bytes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|part| {
                    char::from_u32(u32::from_be_bytes([part[0], part[1], part[2], part[3]]))
                        .unwrap_or('\u{FFFD}')
                })
                .collect()
        }
        "ISO-8859-1" => bytes.iter().map(|&byte| char::from(byte)).collect(),
        "US-ASCII" => bytes
            .iter()
            .map(|&byte| {
                if byte <= 0x7F {
                    char::from(byte)
                } else {
                    '\u{FFFD}'
                }
            })
            .collect(),
        "WINDOWS-1252" => bytes
            .iter()
            .map(|&byte| {
                if (0x80..=0x9F).contains(&byte) {
                    WINDOWS_1252[(byte - 0x80) as usize]
                } else {
                    char::from(byte)
                }
            })
            .collect(),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

pub(crate) fn form_encode(value: &[u8]) -> String {
    let mut out = String::with_capacity(value.len());
    for b in value {
        match *b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'*' => {
                out.push(*b as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(percent_encoding::percent_encode_byte(*b)),
        }
    }
    out
}

pub(crate) fn form_decode(value: &str) -> Vec<u8> {
    // Only literal plus signs are spaces; %2B must remain a plus.
    let mut out = Vec::with_capacity(value.len());
    for (index, part) in value.split('+').enumerate() {
        if index != 0 {
            out.push(b' ');
        }
        out.extend(percent_encoding::percent_decode_str(part));
    }
    out
}

pub(crate) fn url_encoder_encode(vm: &mut Vm, args: &[JValue]) -> R {
    let value = jstr(vm, args[0])?;
    let charset = jstr(vm, args[1])?;
    let Some(charset) = super::super::nio::normalize_charset(&charset) else {
        return Err(iae(vm, format!("Unsupported charset: {charset}")));
    };
    let encoded = form_encode(&form_bytes(&value, &charset));
    Ok(new_str(vm, &encoded))
}

pub(crate) fn url_decoder_decode(vm: &mut Vm, args: &[JValue]) -> R {
    let value = jstr(vm, args[0])?;
    let charset = jstr(vm, args[1])?;
    let Some(charset) = super::super::nio::normalize_charset(&charset) else {
        return Err(iae(vm, format!("Unsupported charset: {charset}")));
    };
    let decoded = form_text(&form_decode(&value), &charset);
    Ok(new_str(vm, &decoded))
}

fn url_init(vm: &mut Vm, args: &[JValue]) -> R {
    let value = jstr(vm, args[1])?;
    let JValue::Obj(id) = args[0] else {
        return Err(npe(vm));
    };
    vm.arena.objects[id as usize].native = Some(Native::URI(value));
    Ok(JValue::Null)
}

fn url_open_stream(vm: &mut Vm, args: &[JValue]) -> R {
    if let Some(Native::URI(value)) = payload(vm, args[0]) {
        if value.strip_prefix("file:") == Some(crate::archive::APPLICATION_PATH) {
            let bytes = vm.application_bytes(8 * 1024 * 1024).map_err(nat_fatal)?;
            return byte_input(vm, bytes.into());
        }
    }
    let key = match payload(vm, args[0]) {
        Some(Native::URI(value)) => value.strip_prefix("resource:/").map(str::to_owned),
        _ => None,
    };
    let Some(key) = key else {
        return Err(iae(vm, "URL resource unavailable"));
    };
    let Some(bytes) = vm.read_resource(&key).map_err(nat_fatal)? else {
        return Err(iae(vm, "URL resource unavailable"));
    };
    byte_input(vm, bytes.into())
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/net/URL;"] instance "openStream" "()Ljava/io/InputStream;" => url_open_stream;
    ["Ljava/net/URLEncoder;"] static "encode" "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;" => url_encoder_encode;
    ["Ljava/net/URLDecoder;"] static "decode" "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;" => url_decoder_decode;
    ["Ljava/net/URL;"] instance "<init>" "(Ljava/lang/String;)V" => url_init;
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn form_decode_preserves_escaped_plus_raw_bytes_and_truncated_escapes() {
        assert_eq!(form_decode("+%2b++%FF%2%+"), b" +  \xff%2% ");
    }

    #[test]
    fn form_encoding_round_trips_utf8() {
        let encoded = form_encode("a b+c/你好".as_bytes());
        assert_eq!(encoded, "a+b%2Bc%2F%E4%BD%A0%E5%A5%BD");
        assert_eq!(form_text(&form_decode(&encoded), "UTF-8"), "a b+c/你好");
    }
}
