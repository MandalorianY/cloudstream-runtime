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

pub(crate) fn inflater_inflate(vm: &mut Vm, args: &[JValue]) -> R {
    let dst_len = require_payload!(vm, args[1] => Native::Array(ArrayData::Byte(b)) => b.len());
    let (input, nowrap, has_output) = match payload(vm, args[0]) {
        Some(Native::Inflater {
            input,
            nowrap,
            output,
            ..
        }) => (input.clone(), *nowrap, output.is_some()),
        _ => return Err(npe(vm)),
    };
    if !has_output {
        let decompressed = if nowrap {
            miniz_oxide::inflate::decompress_to_vec_with_limit(&input, 8 * 1024 * 1024)
        } else {
            miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(&input, 8 * 1024 * 1024)
        }
        .map_err(|_| ioe(vm, "invalid deflate data"))?;
        require_payload!(mut vm, args[0] => Native::Inflater { output, .. });
        *output = Some(decompressed);
    }
    require_payload!(mut vm, args[0] => Native::Inflater { output, out_pos, .. });
    let out = output.as_ref().expect("output populated above");
    let remaining = out.len() - *out_pos;
    let n = remaining.min(dst_len);
    let chunk = out[*out_pos..*out_pos + n].to_vec();
    *out_pos += n;
    if let Some(Native::Array(ArrayData::Byte(dst))) = payload_mut(vm, args[1]) {
        for (i, b) in chunk.iter().enumerate() {
            dst[i] = *b as i8;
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
        instance "inflate" "([B)I" => inflater_inflate;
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
