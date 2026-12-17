//! Multipart request bodies use the same permissioned file and HTTP paths as other requests.
use super::{media_type_of, *};
use std::fmt::Write;

const BUILDER: &str = "Lokhttp3/MultipartBody$Builder;";
const MIXED: &str = "multipart/mixed";

pub(crate) fn multipart_form_type(vm: &mut Vm) -> JValue {
    alloc(
        vm,
        "Lokhttp3/MediaType;",
        Native::Str("multipart/form-data".into()),
    )
    .unwrap_or(JValue::Null)
}

fn init(vm: &mut Vm, args: &[JValue]) -> R {
    let JValue::Obj(this) = args[0] else {
        return Err(npe(vm));
    };
    let boundary = if args.len() == 1 || args.get(2).is_some_and(|mask| mask.as_int() & 1 != 0) {
        let mut random = [0u8; 16];
        getrandom::fill(&mut random)
            .map_err(|_| NatErr::Fatal(JvmError::Fatal("OS entropy unavailable".into())))?;
        let mut boundary = String::with_capacity(32);
        for byte in random {
            write!(boundary, "{byte:02x}").unwrap();
        }
        boundary
    } else {
        jstr(vm, args[1])?
    };
    if boundary.is_empty()
        || boundary.len() > 70
        || boundary.ends_with(' ')
        || !boundary
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"'()+_,-./:=? ".contains(&byte))
    {
        return Err(iae(vm, "invalid multipart boundary"));
    }
    vm.arena.objects[this as usize].native = Some(Native::MultipartBuilder {
        boundary,
        media_type: MIXED.into(),
        bytes: Vec::new(),
    });
    vm.arena.update_payload_size(this);
    Ok(JValue::Null)
}

fn set_type(vm: &mut Vm, args: &[JValue]) -> R {
    let kind = media_type_of(vm, args[1]).ok_or_else(|| npe(vm))?;
    if !kind.to_ascii_lowercase().starts_with("multipart/") || kind.contains(['\r', '\n']) {
        return Err(iae(vm, "multipart media type required"));
    }
    require_payload!(mut vm, args[0] => Native::MultipartBuilder { media_type, .. });
    *media_type = kind;
    vm.arena.update_payload_size(args[0].as_obj());
    Ok(args[0])
}

fn quote(value: &str) -> String {
    value
        .replace('"', "%22")
        .replace('\r', "%0D")
        .replace('\n', "%0A")
}

fn add_part(vm: &mut Vm, args: &[JValue]) -> R {
    let name = jstr(vm, args[1])?;
    let (filename, kind, data) = if let Some(&body) = args.get(3) {
        let filename = if args[2].is_null_ref() {
            None
        } else {
            Some(jstr(vm, args[2])?)
        };
        let kind = match payload(vm, body) {
            Some(Native::RequestBody { content_type, .. }) => content_type.clone(),
            Some(Native::FormBody(_)) => Some("application/x-www-form-urlencoded".into()),
            _ => None,
        };
        let data = request_body_bytes(vm, &Some(body))
            .ok_or_else(|| ioe(vm, "multipart body is unavailable"))?;
        (filename, kind, data)
    } else {
        (None, None, jstr(vm, args[2])?.into_bytes())
    };
    require_payload!(vm, args[0] => Native::MultipartBuilder { boundary, .. });
    let mut header = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"{}\"",
        quote(&name)
    );
    if let Some(file) = filename {
        write!(header, "; filename=\"{}\"", quote(&file)).unwrap();
    }
    header.push_str("\r\n");
    if let Some(kind) = kind {
        if kind.contains(['\r', '\n']) {
            return Err(iae(vm, "invalid part content type"));
        }
        write!(header, "Content-Type: {kind}\r\n").unwrap();
    }
    header.push_str("\r\n");
    let size = header.len().saturating_add(data.len()).saturating_add(2);
    vm.execution
        .check_exact_allocation(size)
        .map_err(nat_fatal)?;
    let mut encoded = Vec::with_capacity(size);
    encoded.extend_from_slice(header.as_bytes());
    encoded.extend_from_slice(&data);
    encoded.extend_from_slice(b"\r\n");
    append_bytes_bounded(vm, args[0], &encoded)?;
    Ok(args[0])
}

fn build(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::MultipartBuilder { boundary, media_type, bytes });
    if bytes.is_empty() {
        return Err(NatErr::Throw(vm.err_ise("multipart body is empty")));
    }
    let closing = format!("--{boundary}--\r\n");
    let size = bytes.len().saturating_add(closing.len());
    if size > MAX_GUEST_BYTE_BUFFER {
        return Err(ioe(vm, "multipart body is too large"));
    }
    vm.execution
        .check_exact_allocation(size)
        .map_err(nat_fatal)?;
    let mut data = Vec::with_capacity(size);
    data.extend_from_slice(bytes);
    data.extend_from_slice(closing.as_bytes());
    let content_type = format!("{media_type}; boundary=\"{boundary}\"");
    alloc(
        vm,
        "Lokhttp3/MultipartBody;",
        Native::RequestBody {
            data,
            content_type: Some(content_type),
        },
    )
}

fn file_body(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[1] => Native::File { path });
    let path = path.clone();
    let content_type = media_type_of(vm, args[2]);
    let data = crate::vm::native::private_files::read(vm, &path, MAX_GUEST_BYTE_BUFFER)?;
    alloc(
        vm,
        "Lokhttp3/RequestBody;",
        Native::RequestBody { data, content_type },
    )
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    [BUILDER]
        instance "<init>" "()V" => init;
        instance "<init>" "(Ljava/lang/String;)V" => init;
        instance "<init>" "(Ljava/lang/String;ILkotlin/jvm/internal/DefaultConstructorMarker;)V" => init;
        instance "addFormDataPart" "(Ljava/lang/String;Ljava/lang/String;)Lokhttp3/MultipartBody$Builder;" => rooted_native!(add_part);
        instance "addFormDataPart" "(Ljava/lang/String;Ljava/lang/String;Lokhttp3/RequestBody;)Lokhttp3/MultipartBody$Builder;" => rooted_native!(add_part);
        instance "setType" "(Lokhttp3/MediaType;)Lokhttp3/MultipartBody$Builder;" => set_type;
        instance "build" "()Lokhttp3/MultipartBody;" => rooted_native!(build);
    ["Lokhttp3/RequestBody$Companion;"]
        instance "create" "(Ljava/io/File;Lokhttp3/MediaType;)Lokhttp3/RequestBody;" => rooted_native!(file_body);
};

#[cfg(test)]
#[test]
fn body_preserves_binary_parts_and_escapes_disposition() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let class = vm.ensure_class_by_desc(BUILDER).unwrap();
    let builder = JValue::Obj(vm.alloc_instance(class).unwrap());
    let boundary = vm.alloc_string("fixture-boundary");
    init(&mut vm, &[builder, boundary]).unwrap();
    let media = multipart_form_type(&mut vm);
    set_type(&mut vm, &[builder, media]).unwrap();
    let name = vm.alloc_string("file");
    let filename = vm.alloc_string("name\r\n\".bin");
    let data = vec![0, 0xff, 0x80];
    let part = alloc(
        &mut vm,
        "Lokhttp3/RequestBody;",
        Native::RequestBody {
            data: data.clone(),
            content_type: Some("application/octet-stream".into()),
        },
    )
    .unwrap();
    add_part(&mut vm, &[builder, name, filename, part]).unwrap();
    let result = build(&mut vm, &[builder]).unwrap();
    let Some(Native::RequestBody {
        data: encoded,
        content_type,
    }) = payload(&vm, result)
    else {
        panic!("expected a multipart body")
    };
    assert_eq!(
        content_type.as_deref(),
        Some("multipart/form-data; boundary=\"fixture-boundary\"")
    );
    assert_eq!(encoded, [b"--fixture-boundary\r\nContent-Disposition: form-data; name=\"file\"; filename=\"name%0D%0A%22.bin\"\r\nContent-Type: application/octet-stream\r\n\r\n".as_slice(), &data, b"\r\n--fixture-boundary--\r\n"].concat().as_slice());
}
