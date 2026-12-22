//! java.util.zip.Inflater host shim: accumulates `setInput` bytes and
//! decompresses eagerly (via miniz_oxide) on the first `inflate` call,
//! rather than modeling incremental streaming state.

use crate::vm::native::*;

pub(crate) fn inflater_init(vm: &mut Vm, args: &[JValue]) -> R {
    let nowrap = args.get(1).map(|v| int_of(vm, *v) != 0).unwrap_or(false);
    require_payload!(mut vm, args[0] => n);
    match n {
        Native::Inflater {
            input,
            nowrap: nw,
            output,
            out_pos,
        } => {
            input.clear();
            *nw = nowrap;
            *output = None;
            *out_pos = 0;
        }
        _ => return Err(npe(vm)),
    }
    Ok(JValue::Null)
}

pub(crate) fn inflater_set_input(vm: &mut Vm, args: &[JValue]) -> R {
    let bytes = bytes_of(vm, args[1]).ok_or_else(|| npe(vm))?;
    require_payload!(mut vm, args[0] => Native::Inflater { input, .. });
    input.extend_from_slice(&bytes);
    Ok(JValue::Null)
}

fn needs_dictionary(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm,args[0] => Native::Inflater{input,nowrap,..});
    // RFC 1950 FDICT announces the preset dictionary in a zlib wrapper.
    let preset = !*nowrap
        && input.len() >= 6
        && input[1] & 0x20 != 0
        && u16::from_be_bytes([input[0], input[1]]) % 31 == 0;
    Ok(JValue::Int(i32::from(preset)))
}

fn needs_input(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm,args[0] => Native::Inflater{input,output,out_pos,..});
    let drained = output
        .as_ref()
        .map_or_else(|| input.is_empty(), |bytes| *out_pos >= bytes.len());
    Ok(JValue::Int(i32::from(drained)))
}

pub(crate) fn inflater_inflate(vm: &mut Vm, args: &[JValue]) -> R {
    let dst_len = require_payload!(vm, args[1] => Native::Array(ArrayData::Byte(b)) => b.len());
    let (offset, length) = if args.len() == 4 {
        let start = args[2].as_int() as usize;
        let length = args[3].as_int() as usize;
        if start.saturating_add(length) > dst_len {
            return Err(guest_exception(
                vm,
                "Ljava/lang/IndexOutOfBoundsException;",
                "invalid output range",
            ));
        }
        (start, length)
    } else {
        (0, dst_len)
    };
    if length == 0
        || needs_dictionary(vm, args)?.as_int() != 0
        || needs_input(vm, args)?.as_int() != 0
    {
        return Ok(JValue::Int(0));
    }
    let (input, nowrap, has_output) = match payload(vm, args[0]) {
        Some(Native::Inflater {
            input,
            nowrap,
            output,
            ..
        }) => (input.as_slice(), *nowrap, output.is_some()),
        _ => return Err(npe(vm)),
    };
    if !has_output {
        let decompressed = if nowrap {
            miniz_oxide::inflate::decompress_to_vec_with_limit(input, 8 * 1024 * 1024)
        } else {
            miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(input, 8 * 1024 * 1024)
        }
        .map_err(|_| ioe(vm, "invalid deflate data"))?;
        require_payload!(mut vm, args[0] => Native::Inflater { output, .. });
        *output = Some(decompressed);
    }
    require_payload!(mut vm, args[0] => Native::Inflater { output, out_pos, .. });
    let out = output.as_ref().expect("output populated above");
    let remaining = out.len() - *out_pos;
    let n = remaining.min(length);
    let chunk = out[*out_pos..*out_pos + n].to_vec();
    *out_pos += n;
    if let Some(Native::Array(ArrayData::Byte(dst))) = payload_mut(vm, args[1]) {
        for (i, b) in chunk.iter().enumerate() {
            dst[offset + i] = *b as i8;
        }
    }
    Ok(JValue::Int(n as i32))
}

pub(crate) fn inflater_finished(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::Inflater {
            output: Some(out),
            out_pos,
            ..
        }) => Ok(JValue::Int(i32::from(out_pos >= &out.len()))),
        Some(Native::Inflater { .. }) => Ok(JValue::Int(0)),
        _ => Err(npe(vm)),
    }
}

pub(crate) fn inflater_end(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => n);
    match n {
        Native::Inflater {
            input,
            output,
            out_pos,
            ..
        } => {
            input.clear();
            *output = None;
            *out_pos = 0;
        }
        _ => return Err(npe(vm)),
    }
    Ok(JValue::Null)
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/util/zip/Inflater;"]
        instance "<init>" ["()V", "(Z)V"] => inflater_init;
        instance "setInput" "([B)V" => inflater_set_input;
        instance "inflate" ["([B)I", "([BII)I"] => inflater_inflate;
        instance "needsInput" "()Z" => needs_input;
        instance "needsDictionary" "()Z" => needs_dictionary;
        instance "finished" "()Z" => inflater_finished;
        instance "end" "()V" => inflater_end;
};

#[cfg(test)]
mod tests {
    #[test]
    fn raw_deflate_roundtrips_through_miniz_oxide() {
        let original =
            b"the quick brown fox jumps over the lazy dog, repeatedly, for compression".repeat(4);
        let compressed = miniz_oxide::deflate::compress_to_vec(&original, 6);
        let decompressed =
            miniz_oxide::inflate::decompress_to_vec_with_limit(&compressed, 8 * 1024 * 1024)
                .unwrap();
        assert_eq!(decompressed, original);
    }

    #[test]
    fn zlib_wrapped_deflate_roundtrips_through_miniz_oxide() {
        let original = b"zlib-wrapped payload".to_vec();
        let compressed = miniz_oxide::deflate::compress_to_vec_zlib(&original, 6);
        let decompressed =
            miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(&compressed, 8 * 1024 * 1024)
                .unwrap();
        assert_eq!(decompressed, original);
    }
}

#[test]
fn inflate_range_updates_only_requested_slice() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let class = vm.ensure_class_by_desc("Ljava/util/zip/Inflater;").unwrap();
    let inf = JValue::Obj(vm.alloc_instance(class).unwrap());
    inv_virt(&mut vm, inf, "<init>", "()V", &[]).unwrap();
    let src = byte_array(
        &mut vm,
        miniz_oxide::deflate::compress_to_vec_zlib(b"ABC", 6),
    )
    .unwrap();
    let dst = byte_array(&mut vm, vec![0; 4]).unwrap();
    let needs_input = |vm: &mut Vm| inv_virt(vm, inf, "needsInput", "()Z", &[]).unwrap();
    assert_eq!(needs_input(&mut vm), JValue::Int(1));
    inflater_set_input(&mut vm, &[inf, src]).unwrap();
    assert_eq!(needs_input(&mut vm), JValue::Int(0));
    let inflate = |vm: &mut Vm, n| {
        inv_virt(
            vm,
            inf,
            "inflate",
            "([BII)I",
            &[dst, JValue::Int(1), JValue::Int(n)],
        )
    };
    assert!(inflate(&mut vm, 4).is_err());
    assert_eq!(inflate(&mut vm, 2).unwrap(), JValue::Int(2));
    assert_eq!(bytes_of(&mut vm, dst).unwrap(), b"\0AB\0");
    assert_eq!(inflate(&mut vm, 2).unwrap(), JValue::Int(1));
    assert_eq!(needs_input(&mut vm), JValue::Int(1));
}
