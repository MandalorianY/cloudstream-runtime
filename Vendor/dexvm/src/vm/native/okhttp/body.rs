//! Request body, form-body and media-type conversion.

use super::*;

pub(super) fn okhttp_form_builder_init(vm: &mut Vm, _args: &[JValue]) -> R {
    alloc(
        vm,
        "Lokhttp3/FormBody$Builder;",
        Native::FormBody(Vec::new()),
    )
}

pub(super) fn okhttp_form_builder_add(vm: &mut Vm, args: &[JValue]) -> R {
    form_builder_add(vm, args, false)
}

pub(super) fn okhttp_form_builder_add_encoded(vm: &mut Vm, args: &[JValue]) -> R {
    form_builder_add(vm, args, true)
}

fn form_builder_add(vm: &mut Vm, args: &[JValue], encoded: bool) -> R {
    let (Some(name), Some(value)) = (jstr(vm, args[1]).ok(), jstr(vm, args[2]).ok()) else {
        return Err(npe(vm));
    };
    require_payload!(mut vm, args[0] => Native::FormBody(fields));
    let encode = |value: &str| {
        if !encoded {
            return form_encode(value.as_bytes());
        }
        value
            .bytes()
            .filter(|b| !matches!(b, b'\t' | b'\n' | b'\r' | 12))
            .map(|b| {
                if b == b'%' || b == b'+' {
                    char::from(b).to_string()
                } else {
                    form_encode(&[b])
                }
            })
            .collect::<String>()
    };
    fields.push((encode(&name), encode(&value)));
    Ok(args[0])
}

pub(super) fn okhttp_form_builder_build(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::FormBody(fields));
    alloc(vm, "Lokhttp3/FormBody;", Native::FormBody(fields.clone()))
}

/// Reads the media type payload (a `Native::Str`) out of a `Lokhttp3/MediaType;`
/// value; returns `None` for null or unknown payloads.
pub(super) fn media_type_of(vm: &mut Vm, v: JValue) -> Option<String> {
    match payload(vm, v) {
        Some(Native::Str(mt)) => Some(mt.clone()),
        _ => None,
    }
}

pub(super) fn declared_charset(media_type: &str) -> Option<&str> {
    media_type.split(';').skip(1).find_map(|parameter| {
        let (key, value) = parameter.split_once('=')?;
        key.trim()
            .eq_ignore_ascii_case("charset")
            .then(|| value.trim().trim_matches(['"', '\'']))
    })
}

pub(super) fn media_type_charset(vm: &mut Vm, args: &[JValue]) -> R {
    let media_type = media_type_of(vm, args[0]).ok_or_else(|| npe(vm))?;
    match declared_charset(&media_type).and_then(normalize_charset) {
        Some(name) => alloc(vm, "Ljava/nio/charset/Charset;", Native::Str(name)),
        None => Ok(args.get(1).copied().unwrap_or(JValue::Null)),
    }
}

pub(super) fn media_type_companion_parse(vm: &mut Vm, args: &[JValue]) -> R {
    match jstr(vm, args[1]) {
        Ok(mt) => alloc(vm, "Lokhttp3/MediaType;", Native::Str(mt)),
        Err(_) => Ok(JValue::Null),
    }
}

pub(super) fn form_body_name(vm: &mut Vm, args: &[JValue]) -> R {
    let index = int_of(vm, args[1]);
    require_payload!(vm, args[0] => Native::FormBody(fields));
    let Some((name, _)) = fields.get(index as usize) else {
        return Err(ioobe(vm, index));
    };
    Ok(vm.alloc_string(&String::from_utf8_lossy(&form_decode(name))))
}

pub(super) fn form_body_value(vm: &mut Vm, args: &[JValue]) -> R {
    let index = int_of(vm, args[1]);
    require_payload!(vm, args[0] => Native::FormBody(fields));
    let Some((_, value)) = fields.get(index as usize) else {
        return Err(ioobe(vm, index));
    };
    Ok(vm.alloc_string(&String::from_utf8_lossy(&form_decode(value))))
}

pub(super) fn form_body_content_length(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::FormBody(fields));
    let len = fields
        .iter()
        .map(|(k, v)| k.len() + v.len() + 1)
        .sum::<usize>()
        .saturating_add(fields.len().saturating_sub(1));
    Ok(JValue::Long(len as i64))
}

pub(super) fn form_body_content_type(vm: &mut Vm, _args: &[JValue]) -> R {
    alloc(
        vm,
        "Lokhttp3/MediaType;",
        Native::Str("application/x-www-form-urlencoded".into()),
    )
}

pub(super) fn request_body_content_length(vm: &mut Vm, args: &[JValue]) -> R {
    let len = match payload(vm, args[0]) {
        Some(Native::Str(s)) => s.len(),
        Some(Native::RespBody(b)) => b.content_length(),
        Some(Native::RequestBody { data, .. }) => data.len(),
        _ => 0,
    };
    Ok(JValue::Long(len as i64))
}

pub(super) fn request_body_content_type(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(Native::RequestBody { content_type, .. }) = payload(vm, args[0]) else {
        return Ok(JValue::Null);
    };
    match content_type {
        Some(mt) => alloc(vm, "Lokhttp3/MediaType;", Native::Str(mt.clone())),
        None => Ok(JValue::Null),
    }
}

pub(super) fn request_body_write_to(vm: &mut Vm, args: &[JValue]) -> R {
    let data = match payload(vm, args[0]) {
        Some(Native::Str(s)) => s.as_bytes().to_vec(),
        Some(Native::RespBody(b)) => b
            .bytes()
            .ok_or_else(|| ioe(vm, "closed response body"))?
            .to_vec(),
        Some(Native::RequestBody { data, .. }) => data.clone(),
        _ => return Err(npe(vm)),
    };
    append_bytes_bounded(vm, args[1], &data)?;
    Ok(JValue::Null)
}

pub(super) fn request_body_companion_create_bytes(vm: &mut Vm, args: &[JValue]) -> R {
    let bytes = bytes_of(vm, args[1]).ok_or_else(|| npe(vm))?;
    let content_type = media_type_of(vm, args[2]);
    alloc(
        vm,
        "Lokhttp3/RequestBody;",
        Native::RequestBody {
            data: bytes,
            content_type,
        },
    )
}

pub(super) fn request_body_companion_create_string_default(vm: &mut Vm, args: &[JValue]) -> R {
    let content = jstr(vm, args[1])?;
    let mask = int_of(vm, args[3]);
    let content_type = if mask & 1 != 0 {
        None
    } else {
        media_type_of(vm, args[2])
    };
    string_request_body(vm, content, content_type)
}

pub(super) fn request_body_companion_create_bytes_default(vm: &mut Vm, args: &[JValue]) -> R {
    let mut data = bytes_of(vm, args[1]).ok_or_else(|| npe(vm))?;
    let length = data.len();
    let mask = int_of(vm, args[5]);
    let offset = if mask & 2 != 0 {
        0
    } else {
        int_of(vm, args[3])
    };
    let byte_count = if mask & 4 != 0 {
        length as i32
    } else {
        int_of(vm, args[4])
    };
    let Some(end) = offset
        .checked_add(byte_count)
        .filter(|end| offset >= 0 && byte_count >= 0 && *end as usize <= length)
    else {
        return Err(aioobe(vm, offset, length as i32));
    };
    data.truncate(end as usize);
    data.drain(..offset as usize);
    let content_type = if mask & 1 != 0 {
        None
    } else {
        media_type_of(vm, args[2])
    };
    alloc(
        vm,
        "Lokhttp3/RequestBody;",
        Native::RequestBody { data, content_type },
    )
}

pub(super) fn request_body_create_string(vm: &mut Vm, args: &[JValue]) -> R {
    let content = jstr(vm, args[1])?;
    let content_type = media_type_of(vm, args[2]);
    string_request_body(vm, content, content_type)
}

fn string_request_body(vm: &mut Vm, content: String, mut content_type: Option<String>) -> R {
    let charset = content_type
        .as_deref()
        .and_then(declared_charset)
        .and_then(normalize_charset);
    if charset.is_none() {
        if let Some(media_type) = content_type.as_mut() {
            media_type.push_str("; charset=utf-8");
        }
    }
    let data =
        crate::vm::native::java::encode_bytes(&content, charset.as_deref().unwrap_or("UTF-8"))
            .into_iter()
            .map(|byte| byte as u8)
            .collect();
    alloc(
        vm,
        "Lokhttp3/RequestBody;",
        Native::RequestBody { data, content_type },
    )
}
