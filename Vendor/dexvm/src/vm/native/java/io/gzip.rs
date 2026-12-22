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
    let output =
        miniz_oxide::inflate::decompress_to_vec_with_limit(&data[pos..data.len() - 8], expected)
            .map_err(|_| ())?;
    if output.len() != expected {
        return Err(());
    }
    Ok(output)
}

fn gzip_input_stream_init(vm: &mut Vm, args: &[JValue]) -> R {
    // The guest buffer size is a hint; decompression still uses the bounded eager path.
    if args.get(2).is_some_and(|size| size.as_int() <= 0) {
        return Err(iae(vm, "non-positive gzip buffer size"));
    }
    let compressed = match payload(vm, args[1]) {
        Some(Native::ByteArrayInputStream { bytes, pos }) => bytes[*pos..].to_vec(),
        Some(Native::Str(s)) => s.as_bytes().to_vec(),
        _ => return Err(npe(vm)),
    };
    let expected = compressed
        .last_chunk::<4>()
        .map(|size| u32::from_le_bytes(*size) as usize)
        .filter(|&size| size <= 8 * 1024 * 1024)
        .ok_or_else(|| ioe(vm, "invalid gzip size"))?;
    // The inflator can temporarily hold the old and grown buffers.
    vm.execution
        .check_allocation(expected.saturating_mul(2))
        .map_err(nat_fatal)?;
    let decompressed =
        gzip_decompress(&compressed, expected).map_err(|_| ioe(vm, "not a gzip stream"))?;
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
    use miniz_oxide::inflate::{
        decompress_to_vec_with_limit, decompress_to_vec_zlib_with_limit, TINFLStatus,
    };
    let raw = match args.get(2) {
        None => false,
        Some(&inflater) => match payload(vm, inflater) {
            Some(Native::Inflater {
                nowrap,
                input,
                output: None,
                ..
            }) if input.is_empty() => *nowrap,
            Some(Native::Inflater { .. }) => return Err(ioe(vm, "inflater already in use")),
            _ => return Err(npe(vm)),
        },
    };
    let inflate = if raw {
        decompress_to_vec_with_limit
    } else {
        decompress_to_vec_zlib_with_limit
    };
    require_payload!(vm, args[1] => Native::ByteArrayInputStream { bytes, pos });
    let compressed = &bytes[*pos..];
    let mut limit = 32 * 1024;
    let output = loop {
        vm.execution.check().map_err(nat_fatal)?;
        vm.execution
            .check_allocation(limit * 2)
            .map_err(nat_fatal)?;
        match inflate(compressed, limit) {
            Ok(data) => break data,
            Err(e) if e.status == TINFLStatus::HasMoreOutput && limit < 8 * 1024 * 1024 => {
                limit *= 2;
            }
            Err(_) => return Err(ioe(vm, "invalid or oversized zlib stream")),
        }
    };
    if let Some(&inflater) = args.get(2) {
        if let Some(Native::Inflater {
            output, out_pos, ..
        }) = payload_mut(vm, inflater)
        {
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

const GZIP_HEADER: [u8; 10] = [0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 0xff];

fn crc32(previous: u32, bytes: &[u8]) -> u32 {
    const TABLE: [u32; 256] = {
        let mut table = [0; 256];
        let mut index = 0;
        while index < 256 {
            let mut crc = index as u32;
            let mut bits = 0;
            while bits < 8 {
                crc = (crc >> 1) ^ (0xedb88320 & (0u32.wrapping_sub(crc & 1)));
                bits += 1;
            }
            table[index] = crc;
            index += 1;
        }
        table
    };
    !bytes.iter().fold(!previous, |crc, &b| {
        (crc >> 8) ^ TABLE[(crc as u8 ^ b) as usize]
    })
}

fn checksum(vm: &Vm, receiver: JValue) -> u32 {
    vm.instance_field(receiver.as_obj(), "crc")
        .unwrap_or(JValue::Int(0))
        .as_int() as u32
}

fn crc_update(vm: &mut Vm, args: &[JValue]) -> R {
    let previous = checksum(vm, args[0]);
    let value = if let [_, JValue::Int(byte)] = args {
        crc32(previous, &[*byte as u8])
    } else {
        let data = bytes_of(vm, args[1]).ok_or_else(|| npe(vm))?;
        let bytes = if let [_, _, offset, len] = args {
            let start = offset.as_int();
            let end = start
                .checked_add(len.as_int())
                .ok_or_else(|| aioobe(vm, start, data.len() as i32))?;
            data.get(start as usize..end as usize)
                .ok_or_else(|| aioobe(vm, end, data.len() as i32))?
        } else {
            &data[..]
        };
        crc32(previous, bytes)
    };
    vm.instance_field_set(args[0].as_obj(), "crc", JValue::Int(value as i32));
    Ok(JValue::Null)
}

fn gzip_write_target(vm: &mut Vm, target: JValue, bytes: Vec<u8>) -> R {
    let len = bytes.len() as i32;
    let data = byte_array(vm, bytes)?;
    vm.invoke_virtual_args(
        target,
        "write",
        "([BII)V",
        vec![data, JValue::Int(0), JValue::Int(len)],
    )
    .map_err(nat_fatal)
}

fn gzip_output_init(vm: &mut Vm, args: &[JValue]) -> R {
    let [_, target] = *args else {
        return Err(npe(vm));
    };
    if target.is_null_ref() {
        return Err(npe(vm));
    }
    gzip_write_target(vm, target, GZIP_HEADER.to_vec())?;
    initialize_receiver!(
        vm,
        args,
        Native::GzipOutputStream {
            target,
            bytes: Vec::new(),
            finished: false,
            closed: false,
        }
    )
}

fn gzip_output_finish(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::GzipOutputStream { target, bytes, finished, closed });
    if *finished || *closed {
        return Ok(JValue::Null);
    }
    let target = *target;
    // The common bounded byte buffer accounts for input. Charge the worst-case
    // deflate output, checksum trailer and compressor working space separately.
    vm.execution.check().map_err(nat_fatal)?;
    vm.execution
        .check_allocation(bytes.len().saturating_mul(2).saturating_add(384 * 1024))
        .map_err(nat_fatal)?;
    let mut compressed = miniz_oxide::deflate::compress_to_vec(bytes, 6);
    compressed.extend(crc32(0, bytes).to_le_bytes());
    compressed.extend((bytes.len() as u32).to_le_bytes());
    vm.execution.check().map_err(nat_fatal)?;
    // Mark before dispatch to avoid duplicate deflate data if a guest sink reenters.
    let Some(Native::GzipOutputStream {
        bytes, finished, ..
    }) = payload_mut(vm, args[0])
    else {
        return Err(npe(vm));
    };
    *bytes = Vec::new();
    *finished = true;
    vm.arena.update_payload_size(args[0].as_obj());
    gzip_write_target(vm, target, compressed)
}

fn gzip_output_flush(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::GzipOutputStream { target, closed, .. });
    if *closed {
        return Err(ioe(vm, "gzip stream closed"));
    }
    vm.invoke_virtual_args(*target, "flush", "()V", vec![])
        .map_err(nat_fatal)
}

fn gzip_output_close(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::GzipOutputStream { target, closed, .. });
    if *closed {
        return Ok(JValue::Null);
    }
    let target = *target;
    let completed = gzip_output_finish(vm, args);
    let Some(Native::GzipOutputStream { closed, .. }) = payload_mut(vm, args[0]) else {
        return Err(npe(vm));
    };
    *closed = true;
    let close = vm
        .invoke_virtual_args(target, "close", "()V", vec![])
        .map_err(nat_fatal);
    completed.and(close)
}

fn crc_reset(vm: &mut Vm, args: &[JValue]) -> R {
    vm.instance_field_set(args[0].as_obj(), "crc", JValue::Int(0));
    Ok(JValue::Null)
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/util/zip/CRC32;"]
        instance "<init>" "()V" => crc_reset;
        instance "reset" "()V" => crc_reset;
        instance "update" ["([BII)V", "([B)V", "(I)V"] => crc_update;
        instance "getValue" "()J" => |vm,args| Ok(JValue::Long(i64::from(checksum(vm,args[0]))));
    ["Ljava/util/zip/InflaterInputStream;"]
        instance "<init>" "(Ljava/io/InputStream;Ljava/util/zip/Inflater;)V" => inflater_input_stream_init;
        instance "<init>" "(Ljava/io/InputStream;)V" => inflater_input_stream_init;
    ["Ljava/util/zip/GZIPInputStream;"] instance "<init>" ["(Ljava/io/InputStream;)V", "(Ljava/io/InputStream;I)V"] => gzip_input_stream_init;
    ["Ljava/util/zip/GZIPOutputStream;"]
        instance "<init>" "(Ljava/io/OutputStream;)V" => rooted_native!(gzip_output_init);
        instance "finish" "()V" => rooted_native!(gzip_output_finish);
        instance "flush" "()V" => rooted_native!(gzip_output_flush);
        instance "close" "()V" => rooted_native!(gzip_output_close);
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc32_incremental_windows_are_unsigned_and_reject_invalid_updates() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let class = vm.ensure_class_by_desc("Ljava/util/zip/CRC32;").unwrap();
        let crc = JValue::Obj(vm.alloc_instance(class).unwrap());
        inv_virt(&mut vm, crc, "<init>", "()V", &[]).unwrap();
        let data = byte_array(&mut vm, b"x123456789y".to_vec()).unwrap();
        let update = |vm: &mut Vm, off, len| {
            inv_virt(
                vm,
                crc,
                "update",
                "([BII)V",
                &[data, JValue::Int(off), JValue::Int(len)],
            )
        };
        update(&mut vm, 1, 3).unwrap();
        update(&mut vm, 4, 6).unwrap();
        assert!(update(&mut vm, 10, 2).is_err());
        assert_eq!(
            inv_virt(&mut vm, crc, "getValue", "()J", &[]).unwrap(),
            JValue::Long(0xcbf43926)
        );
        inv_virt(&mut vm, crc, "reset", "()V", &[]).unwrap();
        assert_eq!(
            inv_virt(&mut vm, crc, "getValue", "()J", &[]).unwrap(),
            JValue::Long(0)
        );
    }

    #[test]
    fn gzip_output_round_trip_finishes_once_and_rejects_late_writes() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        vm.register_natives();
        let create = |vm: &mut Vm, desc| {
            let class = vm.ensure_class_by_desc(desc).unwrap();
            JValue::Obj(vm.alloc_instance(class).unwrap())
        };
        let sink = create(&mut vm, "Ljava/io/ByteArrayOutputStream;");
        vm.invoke_virtual_args(sink, "<init>", "()V", vec![])
            .unwrap();
        let stream = create(&mut vm, "Ljava/util/zip/GZIPOutputStream;");
        vm.invoke_virtual_args(stream, "<init>", "(Ljava/io/OutputStream;)V", vec![sink])
            .unwrap();
        let input = byte_array(&mut vm, b"0123456789".to_vec()).unwrap();
        vm.invoke_virtual_args(
            stream,
            "write",
            "([BII)V",
            vec![input, JValue::Int(1), JValue::Int(9)],
        )
        .unwrap();
        vm.invoke_virtual_args(stream, "finish", "()V", vec![])
            .unwrap();
        vm.invoke_virtual_args(stream, "close", "()V", vec![])
            .unwrap();
        vm.invoke_virtual_args(stream, "close", "()V", vec![])
            .unwrap();
        assert!(vm
            .invoke_virtual_args(stream, "write", "(I)V", vec![JValue::Int(42)])
            .is_err());
        let Some(Native::ByteArrayOutputStream(bytes)) = payload(&vm, sink) else {
            panic!("missing sink");
        };
        assert_eq!(
            &bytes[bytes.len() - 8..bytes.len() - 4],
            &0xcbf43926u32.to_le_bytes()
        );
        assert_eq!(gzip_decompress(bytes, 9).unwrap(), b"123456789");
    }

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
    let input = alloc(
        &mut vm,
        "Ljava/io/ByteArrayInputStream;",
        Native::ByteArrayInputStream {
            bytes: bytes.into(),
            pos: 1,
        },
    )
    .unwrap();
    let target = alloc(
        &mut vm,
        "Ljava/util/zip/InflaterInputStream;",
        Native::ByteArrayInputStream {
            bytes: Vec::new().into(),
            pos: 0,
        },
    )
    .unwrap();
    inflater_input_stream_init(&mut vm, &[target, input]).unwrap();
    assert!(
        matches!(payload(&vm, target), Some(Native::ByteArrayInputStream { bytes, pos: 0 })
        if bytes[..] == original)
    );
    assert!(inflater_input_stream_init(&mut vm, &[target, input]).is_err());
    let raw = miniz_oxide::deflate::compress_to_vec(&original, 6);
    let stream = alloc(
        &mut vm,
        "Ljava/io/ByteArrayInputStream;",
        Native::ByteArrayInputStream {
            bytes: raw.into(),
            pos: 0,
        },
    )
    .unwrap();
    let inflater = alloc(
        &mut vm,
        "Ljava/util/zip/Inflater;",
        Native::Inflater {
            nowrap: true,
            input: vec![],
            output: None,
            out_pos: 0,
        },
    )
    .unwrap();
    vm.invoke_virtual_args(
        target,
        "<init>",
        "(Ljava/io/InputStream;Ljava/util/zip/Inflater;)V",
        vec![stream, inflater],
    )
    .unwrap();
    assert!(
        matches!(payload(&vm, target), Some(Native::ByteArrayInputStream { bytes, pos: 0 })
        if bytes[..] == original)
    );
    assert_eq!(
        vm.invoke_virtual_args(inflater, "finished", "()Z", vec![])
            .unwrap(),
        JValue::Int(1)
    );
}
