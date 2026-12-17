//! java.util.zip.GZIPInputStream host shim: eagerly decompresses the
//! wrapped stream (this VM has no real streaming), then behaves like any
//! other in-memory `ByteArrayInputStream` from then on.

use crate::vm::native::*;

fn gzip_decompress(data: &[u8], expected: usize) -> Result<Vec<u8>, ()> {
    if data.len() < 10 || data[0] != 0x1f || data[1] != 0x8b || data[2] != 8 {
        return Err(());
    }
    let flags = data[3];
    let mut pos = 10usize;
    if flags & 0x04 != 0 {
        if pos + 2 > data.len() {
            return Err(());
        }
        let xlen = u16::from_le_bytes([data[pos], data[pos + 1]]) as usize;
        pos += 2 + xlen;
    }
    if flags & 0x08 != 0 {
        while pos < data.len() && data[pos] != 0 {
            pos += 1;
        }
        pos += 1;
    }
    if flags & 0x10 != 0 {
        while pos < data.len() && data[pos] != 0 {
            pos += 1;
        }
        pos += 1;
    }
    if flags & 0x02 != 0 {
        pos += 2;
    }
    if pos > data.len().saturating_sub(8) {
        return Err(());
    }
    let output = miniz_oxide::inflate::decompress_to_vec_with_limit(&data[pos..data.len() - 8], expected)
        .map_err(|_| ())?;
    if output.len() != expected {
        return Err(());
    }
    Ok(output)
}

fn gzip_input_stream_init(vm: &mut Vm, args: &[JValue]) -> R {
    let compressed = match payload(vm, args[1]) {
        Some(Native::ByteArrayInputStream { bytes, pos }) => bytes[*pos..].to_vec(),
        Some(Native::Str(s)) => s.as_bytes().to_vec(),
        _ => return Err(npe(vm)),
    };
    let expected = compressed.last_chunk::<4>()
        .map(|size| u32::from_le_bytes(*size) as usize)
        .filter(|&size| size <= 8 * 1024 * 1024)
        .ok_or_else(|| ioe(vm, "invalid gzip size"))?;
    // The inflator can temporarily hold the old and grown buffers.
    vm.execution.check_allocation(expected.saturating_mul(2)).map_err(nat_fatal)?;
    let decompressed = gzip_decompress(&compressed, expected).map_err(|_| ioe(vm, "not a gzip stream"))?;
    let JValue::Obj(id) = args[0] else {
        return Err(npe(vm));
    };
    vm.arena.objects[id as usize].native = Some(Native::ByteArrayInputStream {
        bytes: decompressed.into(),
        pos: 0,
    });
    vm.arena.update_payload_size(id);
    Ok(JValue::Null)
}

// As with GZIPInputStream, only consume in-memory guest streams. Grow
// the output allowance gradually so small inputs can run under helper limits.
fn inflater_input_stream_init(vm: &mut Vm, args: &[JValue]) -> R {
    use miniz_oxide::inflate::{decompress_to_vec_with_limit, decompress_to_vec_zlib_with_limit, TINFLStatus};
    let raw = match args.get(2) {
        None => false,
        Some(&inflater) => match payload(vm, inflater) {
            Some(Native::Inflater { nowrap, input, output: None, .. }) if input.is_empty() => *nowrap,
            Some(Native::Inflater { .. }) => return Err(ioe(vm, "inflater already in use")),
            _ => return Err(npe(vm)),
        },
    };
    let inflate = if raw { decompress_to_vec_with_limit } else { decompress_to_vec_zlib_with_limit };
    require_payload!(vm, args[1] => Native::ByteArrayInputStream { bytes, pos });
    let compressed = &bytes[*pos..];
    let mut limit = 32 * 1024;
    let output = loop {
        vm.execution.check().map_err(nat_fatal)?;
        vm.execution.check_allocation(limit * 2).map_err(nat_fatal)?;
        match inflate(compressed, limit) {
            Ok(data) => break data,
            Err(e) if e.status == TINFLStatus::HasMoreOutput && limit < 8 * 1024 * 1024 => {
                limit *= 2;
            }
            Err(_) => return Err(ioe(vm, "invalid or oversized zlib stream")),
        }
    };
    if let Some(&inflater) = args.get(2) {
        if let Some(Native::Inflater { output, out_pos, .. }) = payload_mut(vm, inflater) {
            // The stream owns all decoded bytes; the supplied inflater has reached EOF.
            *output = Some(Vec::new());
            *out_pos = 0;
        }
    }
    if let Some(Native::ByteArrayInputStream { bytes, pos }) = payload_mut(vm, args[1]) {
        *pos = bytes.len();
    }
    let id = args[0].as_obj();
    vm.arena.objects[id as usize].native = Some(Native::ByteArrayInputStream {
        bytes: output.into(),
        pos: 0,
    });
    vm.arena.update_payload_size(id);
    Ok(JValue::Null)
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/util/zip/InflaterInputStream;"]
        instance "<init>" "(Ljava/io/InputStream;Ljava/util/zip/Inflater;)V" => inflater_input_stream_init;
        instance "<init>" "(Ljava/io/InputStream;)V" => inflater_input_stream_init;
    ["Ljava/util/zip/GZIPInputStream;"] instance "<init>" "(Ljava/io/InputStream;)V" => gzip_input_stream_init;
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decompresses_a_real_gzip_stream() {
        let original = b"the quick brown fox jumps over the lazy dog".repeat(3);
        let mut gz = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 0xff];
        gz.extend(miniz_oxide::deflate::compress_to_vec(&original, 6));
        gz.extend(0u32.to_le_bytes());
        gz.extend((original.len() as u32).to_le_bytes());
        assert_eq!(gzip_decompress(&gz, original.len()).unwrap(), original);
    }
}

#[cfg(test)]
#[test]
fn inflater_reads_zlib_from_the_current_position_and_rejects_bad_data() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    vm.register_natives();
    let original = vec![35; 40_000];
    let mut bytes = vec![0];
    bytes.extend(miniz_oxide::deflate::compress_to_vec_zlib(&original, 6));
    let input = alloc(&mut vm, "Ljava/io/ByteArrayInputStream;",
        Native::ByteArrayInputStream { bytes: bytes.into(), pos: 1 }).unwrap();
    let target = alloc(&mut vm, "Ljava/util/zip/InflaterInputStream;",
        Native::ByteArrayInputStream { bytes: Vec::new().into(), pos: 0 }).unwrap();
    inflater_input_stream_init(&mut vm, &[target, input]).unwrap();
    assert!(matches!(payload(&vm, target), Some(Native::ByteArrayInputStream { bytes, pos: 0 })
        if bytes[..] == original));
    assert!(inflater_input_stream_init(&mut vm, &[target, input]).is_err());
    let raw = miniz_oxide::deflate::compress_to_vec(&original, 6);
    let stream = alloc(&mut vm, "Ljava/io/ByteArrayInputStream;",
        Native::ByteArrayInputStream { bytes: raw.into(), pos: 0 }).unwrap();
    let inflater = alloc(&mut vm, "Ljava/util/zip/Inflater;",
        Native::Inflater { nowrap: true, input: vec![], output: None, out_pos: 0 }).unwrap();
    vm.invoke_virtual_args(target, "<init>", "(Ljava/io/InputStream;Ljava/util/zip/Inflater;)V",
        vec![stream, inflater]).unwrap();
    assert!(matches!(payload(&vm, target), Some(Native::ByteArrayInputStream { bytes, pos: 0 })
        if bytes[..] == original));
    assert_eq!(vm.invoke_virtual_args(inflater, "finished", "()Z", vec![]).unwrap(), JValue::Int(1));
}
