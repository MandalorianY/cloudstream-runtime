//! An extension may supply a ResponseBody subclass. Keep its identity and
//! dispatch source() lazily instead of guessing its content from byte fields.
use super::*;
use JValue::{Int, Long, Null, Obj};

const STATE: &str = "guestBodyState";
const OPEN: JValue = Int(1);
const CLOSED: JValue = Int(2);

pub(super) fn init(vm: &mut Vm, a: &[JValue]) -> R {
    if !vm.instance_field_set(a[0].as_obj(), STATE, OPEN) {
        return Err(iae(vm, "invalid ResponseBody receiver"));
    }
    Ok(Null)
}

pub(super) fn is_guest(vm: &Vm, body: JValue) -> bool {
    matches!(body, Obj(id) if matches!(vm.instance_field(id, STATE), Some(Int(1 | 2))))
}

pub(super) fn from_response(vm: &Vm, response: JValue) -> Option<JValue> {
    let Obj(id) = response else { return None };
    if !matches!(payload(vm, response), Some(Native::Response { .. })) {
        return None;
    }
    vm.instance_field(id, "guestBody")
        .filter(|&v| is_guest(vm, v))
}

fn source(vm: &mut Vm, body: JValue) -> R {
    if vm.instance_field(body.as_obj(), STATE) == Some(CLOSED) {
        return Err(ioe(vm, "closed response body"));
    }
    let source = inv_virt(vm, body, "source", "()Lokio/BufferedSource;", &[])?;
    if source.is_null_ref() {
        return Err(npe(vm));
    }
    vm.retain_native_values(&[source]);
    Ok(source)
}

fn close_source(vm: &mut Vm, body: JValue, source: JValue) -> R {
    vm.instance_field_set(body.as_obj(), STATE, CLOSED);
    inv_virt(vm, source, "close", "()V", &[])
}

pub(super) fn close(vm: &mut Vm, body: JValue) -> R {
    if vm.instance_field(body.as_obj(), STATE) == Some(CLOSED) {
        return Ok(Null);
    }
    let source = source(vm, body)?;
    close_source(vm, body, source)
}

fn consume(vm: &mut Vm, body: JValue) -> R {
    let source = source(vm, body)?;
    let result = inv_virt(vm, source, "readByteArray", "()[B", &[]);
    // Closing a user-supplied source can re-enter the VM and trigger GC.
    // Preserve the first guest failure but stop immediately on a VM abort.
    match &result {
        Ok(value) => vm.retain_native_values(&[*value]),
        Err(NatErr::Throw(id)) => vm.retain_native_values(&[Obj(*id)]),
        Err(NatErr::Fatal(_)) => return result,
    }
    let closed = close_source(vm, body, source);
    let bytes = result?;
    closed?;
    Ok(bytes)
}

pub(super) fn bytes(vm: &mut Vm, body: JValue) -> R {
    let Long(length) = inv_virt(vm, body, "contentLength", "()J", &[])? else {
        return Err(ioe(vm, "invalid response length"));
    };
    if length > i64::from(i32::MAX) {
        return Err(ioe(vm, "response body too large"));
    }
    let bytes = consume(vm, body)?;
    require_payload!(vm, bytes => Native::Array(ArrayData::Byte(data)));
    if length != -1 && length != data.len() as i64 {
        return Err(ioe(vm, "response content-length mismatch"));
    }
    Ok(bytes)
}

pub(super) fn stream(vm: &mut Vm, body: JValue) -> R {
    let source = source(vm, body)?;
    // The VM's immutable source facade exposes its cursor through getBuffer.
    // A concrete guest source owns its own stream implementation.
    let stream_owner = if matches!(payload(vm, source), Some(Native::OkioBuf { .. })) {
        inv_virt(vm, source, "getBuffer", "()Lokio/Buffer;", &[])?
    } else {
        source
    };
    inv_virt(
        vm,
        stream_owner,
        "inputStream",
        "()Ljava/io/InputStream;",
        &[],
    )
}

fn content_type(vm: &mut Vm, body: JValue) -> Result<Option<String>, NatErr> {
    let media = inv_virt(vm, body, "contentType", "()Lokhttp3/MediaType;", &[])?;
    Ok(media_type_of(vm, media))
}

pub(super) fn string(vm: &mut Vm, body: JValue) -> R {
    let media = content_type(vm, body)?;
    let charset = media
        .as_deref()
        .and_then(declared_charset)
        .unwrap_or("UTF-8");
    let bytes = consume(vm, body)?;
    let bytes = bytes_of(vm, bytes).ok_or_else(|| ioe(vm, "invalid response data"))?;
    let text = super::http::decode_text(bytes, charset);
    Ok(vm.alloc_text(text.into()))
}

pub(super) fn peek(vm: &mut Vm, body: JValue, limit: usize) -> R {
    let media = content_type(vm, body)?;
    let source = source(vm, body)?;
    inv_virt(vm, source, "request", "(J)Z", &[Long(limit as i64)])?;
    let buffer = inv_virt(vm, source, "getBuffer", "()Lokio/Buffer;", &[])?;
    require_payload!(vm, buffer => Native::OkioBuf { bytes, pos });
    let end = pos.saturating_add(limit).min(bytes.len());
    let prefix = bytes[*pos..end].to_vec();
    alloc(
        vm,
        "Lokhttp3/ResponseBody;",
        Native::RespBody(ResponseContent::new(prefix.into(), media)),
    )
}
