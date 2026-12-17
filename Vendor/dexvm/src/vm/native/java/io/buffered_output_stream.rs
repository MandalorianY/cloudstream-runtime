//! Buffered writes to host-owned guest streams. Never allocate the guest size hint up front.
use super::output_stream::output_stream_append;
use crate::vm::native::*;

fn init(vm: &mut Vm, args: &[JValue]) -> R {
    let capacity = args.get(2).map_or(8192, |v| v.as_int());
    if capacity <= 0 {
        return Err(iae(vm, "invalid buffer size"));
    }
    let (JValue::Obj(id), JValue::Obj(target)) = (args[0], args[1]) else {
        return Err(npe(vm));
    };
    if id == target
        || !matches!(
            payload(vm, args[1]),
            Some(
                Native::LimitedOutputStream { .. }
                    | Native::ByteArrayOutputStream(_)
                    | Native::OkioOutputStream(_)
                    | Native::OkioSink { .. }
            )
        )
    {
        return Err(ioe(vm, "unsupported output stream"));
    }
    let object = &mut vm.arena.objects[id as usize];
    // Ordinary fields keep the destination visible to the guest garbage collector.
    object.fields = vec![args[1], JValue::Int(capacity.min(65536))];
    object.native = Some(Native::ByteArrayOutputStream(Vec::new()));
    vm.arena.update_payload_size(id);
    Ok(JValue::Null)
}

fn state(vm: &mut Vm, receiver: JValue) -> Result<(JValue, usize), NatErr> {
    let JValue::Obj(id) = receiver else {
        return Err(npe(vm));
    };
    match vm.arena.objects[id as usize].fields.as_slice() {
        [target @ JValue::Obj(_), JValue::Int(size)] if *size > 0 => Ok((*target, *size as usize)),
        _ => Err(ioe(vm, "closed")),
    }
}

fn flush(vm: &mut Vm, args: &[JValue]) -> R {
    let (target, _) = state(vm, args[0])?;
    let Some(Native::ByteArrayOutputStream(bytes)) = payload(vm, args[0]) else {
        return Err(ioe(vm, "invalid buffer"));
    };
    if !bytes.is_empty() {
        let pending = bytes.clone();
        output_stream_append(vm, target, &pending)?;
        if let Some(Native::ByteArrayOutputStream(bytes)) = payload_mut(vm, args[0]) {
            bytes.clear();
        }
    }
    Ok(JValue::Null)
}

fn write(vm: &mut Vm, args: &[JValue]) -> R {
    let (target, capacity) = state(vm, args[0])?;
    let bytes = match args[1] {
        JValue::Int(n) => vec![n as u8],
        value => bytes_of(vm, value).ok_or_else(|| npe(vm))?,
    };
    let chunk = if args.len() == 4 {
        let offset = args[2].as_int() as usize;
        let length = args[3].as_int() as usize;
        bytes
            .get(offset..offset.saturating_add(length))
            .ok_or_else(|| iae(vm, "byte range out of bounds"))?
    } else {
        &bytes[..]
    };
    let Some(Native::ByteArrayOutputStream(buffer)) = payload(vm, args[0]) else {
        return Err(ioe(vm, "invalid buffer"));
    };
    if chunk.len() > capacity.saturating_sub(buffer.len()) {
        flush(vm, args)?;
    }
    if chunk.len() >= capacity {
        output_stream_append(vm, target, chunk)
    } else {
        append_bytes_bounded(vm, args[0], chunk)
    }
}

fn close(vm: &mut Vm, args: &[JValue]) -> R {
    if state(vm, args[0]).is_err() {
        return Ok(JValue::Null);
    }
    let result = flush(vm, args);
    let id = args[0].as_obj();
    let object = &mut vm.arena.objects[id as usize];
    object.fields.clear();
    object.native = None;
    vm.arena.update_payload_size(id);
    result
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/io/BufferedOutputStream;"]
        instance "<init>" ["(Ljava/io/OutputStream;)V", "(Ljava/io/OutputStream;I)V"] => init;
        instance "write" ["(I)V", "([B)V", "([BII)V"] => write;
        instance "flush" "()V" => flush;
        instance "close" "()V" => close;
};

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn buffered_output_preserves_order_and_response_budget() {
        let mut context =
            crate::Context::new_with(&crate::test_fixture(), Default::default()).unwrap();
        let vm = context.vm();
        let target = alloc(
            vm,
            "Ljava/io/OutputStream;",
            Native::LimitedOutputStream {
                bytes: vec![],
                limit: 4,
            },
        )
        .unwrap();
        let stream = opaque_object(vm, "Ljava/io/BufferedOutputStream;").unwrap();
        assert!(init(vm, &[stream, target, JValue::Int(0)]).is_err());
        init(vm, &[stream, target, JValue::Int(3)]).unwrap();
        vm.invoke_virtual_args(stream, "write", "(I)V", vec![JValue::Int(65)])
            .unwrap();
        assert!(
            matches!(payload(vm,target), Some(Native::LimitedOutputStream {bytes,..}) if bytes.is_empty())
        );
        let data = alloc_arr(vm, "B", 4, || ArrayData::Byte(vec![0, 66, 67, 68])).unwrap();
        write(vm, &[stream, data, JValue::Int(1), JValue::Int(3)]).unwrap();
        assert!(
            matches!(payload(vm,target), Some(Native::LimitedOutputStream {bytes,..}) if bytes==b"ABCD")
        );
        write(vm, &[stream, JValue::Int(69)]).unwrap();
        assert!(close(vm, &[stream]).is_err());
        close(vm, &[stream]).unwrap();
        assert!(write(vm, &[stream, JValue::Int(70)]).is_err());
    }
}
