//! java.io.ByteArrayInputStream host shims.

use crate::vm::native::*;

pub(crate) fn bais_init_range(vm: &mut Vm, args: &[JValue]) -> R {
    let bytes = bytes_of(vm, args[1]).ok_or_else(|| npe(vm))?;
    let off = usize::try_from(int_of(vm, args[2]))
        .unwrap_or(0)
        .min(bytes.len());
    let len = usize::try_from(int_of(vm, args[3]))
        .unwrap_or(0)
        .min(bytes.len() - off);
    byte_input(vm, bytes[off..off + len].to_vec().into())
}

pub(crate) fn bais_read(vm: &mut Vm, args: &[JValue]) -> R {
    if let Some(Native::InterruptedStream { bytes, pos }) = payload_mut(vm, args[0]) {
        return ByteWindow::read_byte(bytes, pos)
            .map(|byte| JValue::Int(i32::from(byte)))
            .ok_or_else(|| ioe(vm, "interrupted response"));
    }
    require_payload!(mut vm, args[0] => Native::ByteArrayInputStream { bytes, pos });
    Ok(JValue::Int(
        ByteWindow::read_byte(bytes, pos).map_or(-1, i32::from),
    ))
}

pub(crate) fn bais_read_buf(vm: &mut Vm, args: &[JValue]) -> R {
    let off = usize::try_from(int_of(vm, args[2])).unwrap_or(0);
    let len = usize::try_from(int_of(vm, args[3])).unwrap_or(0);
    let (src, dst) = payload_mut_two(vm, args[0], args[1]);
    let (bytes, pos) = match src {
        Some(Native::InterruptedStream { bytes, pos }) if *pos == bytes.len() && len > 0 => {
            return Err(ioe(vm, "interrupted response"))
        }
        Some(
            Native::InterruptedStream { bytes, pos } | Native::ByteArrayInputStream { bytes, pos },
        ) => (bytes, pos),
        _ => return Err(npe(vm)),
    };
    let Some(Native::Array(ArrayData::Byte(dst))) = dst else {
        return Err(npe(vm));
    };
    let off = off.min(dst.len());
    let len = len.min(dst.len() - off);
    if len == 0 {
        return Ok(JValue::Int(0));
    }
    let window = ByteWindow::take(bytes, pos, len);
    let n = window.range.len();
    for (out, &byte) in dst[off..off + n].iter_mut().zip(window.slice()) {
        *out = byte as i8;
    }
    let n = n as i32;
    Ok(JValue::Int(if n == 0 && *pos >= bytes.len() {
        -1
    } else {
        n
    }))
}

/// `InputStream.read(byte[])` — fills the whole buffer starting at 0.
pub(crate) fn bais_read_all_buf(vm: &mut Vm, args: &[JValue]) -> R {
    let len =
        require_payload!(vm, args[1] => Native::Array(ArrayData::Byte(dst)) => dst.len() as i32);
    bais_read_buf(vm, &[args[0], args[1], JValue::Int(0), JValue::Int(len)])
}

pub(crate) fn bais_available(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::ByteArrayInputStream { bytes, pos } | Native::InterruptedStream { bytes, pos });
    Ok(JValue::Int((bytes.len() - *pos) as i32))
}

pub(crate) fn bais_close(_vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(JValue::Null)
}

pub(crate) fn bais_read_n_bytes(vm: &mut Vm, args: &[JValue]) -> R {
    let n = int_of(vm, args[1]).max(0) as usize;
    if let Some(Native::InterruptedStream { bytes, pos }) = payload_mut(vm, args[0]) {
        if n > bytes.len() - *pos {
            return Err(ioe(vm, "interrupted response"));
        }
        return ByteWindow::take(bytes, pos, n).guest_array(vm);
    }
    require_payload!(mut vm, args[0] => Native::ByteArrayInputStream { bytes, pos });
    ByteWindow::take(bytes, pos, n).guest_array(vm)
}

pub(crate) fn bais_skip(vm: &mut Vm, args: &[JValue]) -> R {
    let n = long_of(vm, args[1]).max(0) as usize;
    require_payload!(mut vm, args[0] => Native::ByteArrayInputStream { bytes, pos } | Native::InterruptedStream { bytes, pos });
    let skipped = n.min(bytes.len() - *pos);
    *pos += skipped;
    Ok(JValue::Long(skipped as i64))
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/io/ByteArrayInputStream;"]
        instance "<init>" "([B)V" => |vm, args| {
            let bytes = bytes_of(vm, args[1]).ok_or_else(|| npe(vm))?;
            byte_input(vm, bytes.into())
        };
        instance "<init>" "([BII)V" => bais_init_range;
        instance "read" "()I" => bais_read;
        instance "read" "([BII)I" => bais_read_buf;
        instance "available" "()I" => bais_available;
        instance "close" "()V" => bais_close;
        instance "read" "([B)I" => bais_read_all_buf;
    ["Ljava/io/InputStream;"]
        instance "read" "()I" => bais_read;
        instance "read" "([B)I" => bais_read_all_buf;
        instance "read" "([BII)I" => bais_read_buf;
        instance "close" "()V" => bais_close;
        instance "available" "()I" => bais_available;
        instance "skip" "(J)J" => bais_skip;
        instance "readNBytes" "(I)[B" => bais_read_n_bytes;
};

#[test]
fn interrupted_media_raises_after_real_bytes() {
    with_vm(|vm| {
        let stream = alloc(
            vm,
            "Ljava/io/InputStream;",
            Native::InterruptedStream {
                bytes: vec![0x47].into(),
                pos: 0,
            },
        )
        .unwrap();
        let dst = alloc_arr(vm, "B", 2, || ArrayData::Byte(vec![0, 0])).unwrap();
        assert_eq!(
            bais_read_all_buf(vm, &[stream, dst]).unwrap(),
            JValue::Int(1)
        );
        assert_eq!(bytes_of(vm, dst).unwrap().as_slice(), &[0x47, 0]);
        assert!(bais_read_all_buf(vm, &[stream, dst]).is_err());
        assert!(bais_read(vm, &[stream]).is_err());
    });
}
