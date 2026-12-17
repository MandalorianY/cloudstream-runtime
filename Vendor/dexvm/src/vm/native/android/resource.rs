//! Bounded Android resource responses for host renderers that support deferred requests.
use super::*;
use serde_json::{json, Value};

pub(super) fn resource_init(vm: &mut Vm, args: &[JValue]) -> R {
    let reason = new_str(vm, "OK");
    install(
        vm,
        args[0],
        args[1],
        args[2],
        200,
        reason,
        JValue::Null,
        args[3],
    )
}
pub(super) fn resource_init_full(vm: &mut Vm, args: &[JValue]) -> R {
    let status = args[3].as_int();
    let reason = jstr(vm, args[4])?;
    if !(100..=599).contains(&status)
        || (300..=399).contains(&status)
        || reason.is_empty()
        || !reason.is_ascii()
    {
        return Err(iae(vm, "invalid resource response status"));
    }
    install(
        vm, args[0], args[1], args[2], status, args[4], args[5], args[6],
    )
}
fn install(
    vm: &mut Vm,
    receiver: JValue,
    mime: JValue,
    encoding: JValue,
    status: i32,
    reason: JValue,
    headers: JValue,
    data: JValue,
) -> R {
    let JValue::Obj(id) = receiver else {
        return Err(npe(vm));
    };
    vm.arena.objects[id as usize].native = Some(Native::BrowserResponse {
        mime,
        encoding,
        status,
        reason,
        headers,
        data,
    });
    Ok(JValue::Null)
}
pub(super) fn resource_status(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::BrowserResponse { status, .. });
    Ok(JValue::Int(*status))
}

pub(super) fn response_value(vm: &mut Vm, response: JValue) -> Result<Value, NatErr> {
    if response.is_null_ref() {
        return Ok(Value::Null);
    }
    let (mime, encoding, status, reason, headers, stream) = match payload(vm, response) {
        Some(Native::BrowserResponse {
            mime,
            encoding,
            status,
            reason,
            headers,
            data,
        }) => (*mime, *encoding, *status, *reason, *headers, *data),
        _ => return Err(iae(vm, "invalid resource response")),
    };
    let mime = if mime.is_null_ref() {
        String::new()
    } else {
        jstr(vm, mime)?
    };
    let encoding = if encoding.is_null_ref() {
        String::new()
    } else {
        jstr(vm, encoding)?
    };
    let reason = jstr(vm, reason)?;
    let entries = if headers.is_null_ref() {
        vec![]
    } else {
        match payload(vm, headers) {
            Some(Native::Map(entries)) if entries.len() <= 128 => entries.clone(),
            _ => return Err(iae(vm, "resource header limit or unsupported map")),
        }
    };
    let pairs = entries
        .into_iter()
        .map(|(key, value)| Ok((jstr(vm, key)?, jstr(vm, value)?)))
        .collect::<Result<Vec<_>, NatErr>>()?;
    if mime.len()
        + encoding.len()
        + reason.len()
        + pairs.iter().map(|(k, v)| k.len() + v.len()).sum::<usize>()
        > 16384
    {
        return Err(iae(vm, "resource header limit"));
    }
    let body = if stream.is_null_ref() {
        vec![]
    } else {
        let result = read_body(vm, stream);
        let closed = inv_virt(vm, stream, "close", "()V", &[]);
        let body = result?;
        closed?;
        body
    };
    Ok(
        json!({"mime":mime,"encoding":encoding,"status":status,"reason":reason,"headers":pairs,"body":STANDARD.encode(body)}),
    )
}

fn read_body(vm: &mut Vm, stream: JValue) -> Result<Vec<u8>, NatErr> {
    let mut body = vec![];
    let buffer = alloc_arr(vm, "B", 4096, || ArrayData::Byte(vec![0; 4096]))?;
    loop {
        let count = inv_virt(vm, stream, "read", "([B)I", &[buffer])?.as_int();
        if count == -1 {
            break;
        }
        if !(1..=4096).contains(&count) || body.len() + count as usize > 256 * 1024 {
            return Err(iae(vm, "resource body limit or stalled stream"));
        }
        let Some(Native::Array(ArrayData::Byte(bytes))) = payload(vm, buffer) else {
            return Err(iae(vm, "invalid resource buffer"));
        };
        body.extend(bytes[..count as usize].iter().map(|byte| *byte as u8));
    }
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn response_reads_remaining_stream_bytes_and_roots_its_fields() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let response = alloc(
            &mut vm,
            "Landroid/webkit/WebResourceResponse;",
            Native::Opaque,
        )
        .unwrap();
        let mime = new_str(&mut vm, "application/json");
        let encoding = new_str(&mut vm, "UTF-8");
        let reason = new_str(&mut vm, "Fixture");
        let stream = alloc(
            &mut vm,
            "Ljava/io/ByteArrayInputStream;",
            Native::ByteArrayInputStream {
                bytes: b"x{}".to_vec().into(),
                pos: 1,
            },
        )
        .unwrap();
        resource_init_full(
            &mut vm,
            &[
                response,
                mime,
                encoding,
                JValue::Int(201),
                reason,
                JValue::Null,
                stream,
            ],
        )
        .unwrap();
        vm.gc(&[response.as_obj()]);
        assert_eq!(
            resource_status(&mut vm, &[response]).unwrap(),
            JValue::Int(201)
        );
        let value = response_value(&mut vm, response).unwrap();
        assert_eq!(value["body"], STANDARD.encode(b"{}"));
        assert_eq!(value["mime"], "application/json");
        assert_eq!(response_value(&mut vm, response).unwrap()["body"], "");
        assert!(resource_init_full(
            &mut vm,
            &[
                response,
                mime,
                encoding,
                JValue::Int(302),
                reason,
                JValue::Null,
                stream
            ]
        )
        .is_err());
    }
    #[test]
    fn oversized_resource_body_is_rejected() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let response = alloc(
            &mut vm,
            "Landroid/webkit/WebResourceResponse;",
            Native::Opaque,
        )
        .unwrap();
        let stream = alloc(
            &mut vm,
            "Ljava/io/ByteArrayInputStream;",
            Native::ByteArrayInputStream {
                bytes: vec![0; 256 * 1024 + 1].into(),
                pos: 0,
            },
        )
        .unwrap();
        resource_init(&mut vm, &[response, JValue::Null, JValue::Null, stream]).unwrap();
        assert!(response_value(&mut vm, response).is_err());
    }
}
