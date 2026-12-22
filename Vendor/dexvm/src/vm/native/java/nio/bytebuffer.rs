//! java.nio.ByteBuffer / java.nio.Buffer host shims: a backing byte vector
//! plus a read/write cursor and endianness flag.

use crate::vm::native::*;

fn bb_alloc(vm: &mut Vm, data: Vec<u8>) -> R {
    let limit = data.len();
    alloc(
        vm,
        "Ljava/nio/ByteBuffer;",
        Native::ByteBuffer {
            data,
            pos: 0,
            limit,
            big_endian: true,
        },
    )
}

fn bb_wrap(vm: &mut Vm, args: &[JValue]) -> R {
    let bytes = bytes_of(vm, args[0]).ok_or_else(|| npe(vm))?;
    bb_alloc(vm, bytes)
}

fn bb_wrap_range(vm: &mut Vm, args: &[JValue]) -> R {
    let bytes = bytes_of(vm, args[0]).ok_or_else(|| npe(vm))?;
    let off = int_of(vm, args[1]).max(0) as usize;
    let len = int_of(vm, args[2]).max(0) as usize;
    let end = off.saturating_add(len).min(bytes.len());
    let slice = if off <= end {
        bytes[off..end].to_vec()
    } else {
        Vec::new()
    };
    bb_alloc(vm, slice)
}

fn bb_order(vm: &mut Vm, args: &[JValue]) -> R {
    let big_endian = !matches!(payload(vm, args[1]), Some(Native::Str(s)) if s == "LITTLE");
    require_payload!(mut vm, args[0] => Native::ByteBuffer { big_endian: be, .. });
    *be = big_endian;
    Ok(args[0])
}

/// Reads `n` bytes at the cursor, respecting the buffer's endianness.
fn bb_take(vm: &mut Vm, this: JValue, n: usize) -> Result<Vec<u8>, NatErr> {
    require_payload!(mut vm, this => Native::ByteBuffer { data, pos, limit, big_endian });
    if *pos + n > *limit {
        return Err(guest_exception(
            vm,
            "Ljava/nio/BufferUnderflowException;",
            "buffer underflow",
        ));
    }
    let mut chunk = data[*pos..*pos + n].to_vec();
    *pos += n;
    if !*big_endian {
        chunk.reverse();
    }
    Ok(chunk)
}

fn bb_get_short(vm: &mut Vm, args: &[JValue]) -> R {
    let b = bb_take(vm, args[0], 2)?;
    Ok(JValue::Int(i16::from_be_bytes([b[0], b[1]]) as i32))
}
fn bb_put_int_at(vm: &mut Vm, args: &[JValue]) -> R {
    let index = args[1].as_int();
    let value = args[2].as_int();
    require_payload!(mut vm,args[0] => Native::ByteBuffer{data,big_endian,limit,..});
    let start = index as usize;
    if index < 0 || start.saturating_add(4) > *limit {
        return Err(guest_exception(
            vm,
            "Ljava/lang/IndexOutOfBoundsException;",
            "invalid int index",
        ));
    }
    let bytes = if *big_endian {
        value.to_be_bytes()
    } else {
        value.to_le_bytes()
    };
    data[start..start + 4].copy_from_slice(&bytes);
    Ok(args[0])
}

fn bb_get_int_at(vm: &mut Vm, args: &[JValue]) -> R {
    let i = int_of(vm, args[1]).max(0) as usize;
    let (data, big_endian) = match payload(vm, args[0]) {
        Some(Native::ByteBuffer {
            data, big_endian, ..
        }) => (data.clone(), *big_endian),
        _ => return Err(npe(vm)),
    };
    if i + 4 > data.len() {
        return Err(iae(vm, "index out of bounds"));
    }
    let mut b: [u8; 4] = data[i..i + 4].try_into().unwrap();
    if !big_endian {
        b.reverse();
    }
    Ok(JValue::Int(i32::from_be_bytes(b)))
}
fn bb_get_long(vm: &mut Vm, args: &[JValue]) -> R {
    let b = bb_take(vm, args[0], 8)?;
    Ok(JValue::Long(i64::from_be_bytes(b.try_into().unwrap())))
}
fn bb_get_bytes(vm: &mut Vm, args: &[JValue]) -> R {
    let n = require_payload!(vm, args[1] => Native::Array(ArrayData::Byte(dst)) => dst.len());
    let bytes = bb_take(vm, args[0], n)?;
    if let Some(Native::Array(ArrayData::Byte(dst))) = payload_mut(vm, args[1]) {
        for (i, b) in bytes.iter().enumerate() {
            dst[i] = *b as i8;
        }
    }
    Ok(args[0])
}

fn bb_put_bytes(vm: &mut Vm, this: JValue, mut bytes: Vec<u8>) -> R {
    require_payload!(mut vm, this => Native::ByteBuffer { data, pos, big_endian, limit });
    if !*big_endian {
        bytes.reverse();
    }
    if bytes.len() > limit.saturating_sub(*pos) {
        return Err(guest_exception(
            vm,
            "Ljava/nio/BufferOverflowException;",
            "buffer overflow",
        ));
    }
    let end = *pos + bytes.len();
    data[*pos..end].copy_from_slice(&bytes);
    *pos = end;
    Ok(this)
}
fn bb_put_short(vm: &mut Vm, args: &[JValue]) -> R {
    bb_put_bytes(
        vm,
        args[0],
        (int_of(vm, args[1]) as i16).to_be_bytes().to_vec(),
    )
}
fn bb_put_long(vm: &mut Vm, args: &[JValue]) -> R {
    bb_put_bytes(vm, args[0], long_of(vm, args[1]).to_be_bytes().to_vec())
}
fn bb_array(vm: &mut Vm, args: &[JValue]) -> R {
    let data = require_payload!(vm, args[0] => Native::ByteBuffer { data, .. } => data.clone());
    let out: Vec<i8> = data.iter().map(|&b| b as i8).collect();
    alloc_arr(vm, "B", out.len(), move || ArrayData::Byte(out))
}

fn bb_position_get(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::ByteBuffer { pos, .. });
    Ok(JValue::Int(*pos as i32))
}
fn bb_position_set(vm: &mut Vm, args: &[JValue]) -> R {
    let p = int_of(vm, args[1]).max(0) as usize;
    require_payload!(mut vm, args[0] => Native::ByteBuffer { pos, limit, .. });
    *pos = p.min(*limit);
    Ok(args[0])
}
pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/nio/ByteBuffer;"]
        instance "putLong" "(J)Ljava/nio/ByteBuffer;" => bb_put_long;
        static "allocate" "(I)Ljava/nio/ByteBuffer;" => |vm, args| {
            let n = int_of(vm, args[0]).max(0) as usize;
            vm.check_array_allocation("B", n).map_err(nat_fatal)?;
            bb_alloc(vm, vec![0u8; n])
        };
        static "wrap" "([B)Ljava/nio/ByteBuffer;" => bb_wrap;
        static "wrap" "([BII)Ljava/nio/ByteBuffer;" => bb_wrap_range;
        instance "order" "(Ljava/nio/ByteOrder;)Ljava/nio/ByteBuffer;" => bb_order;
        instance "get" "()B" => |vm, args| {
            let b = bb_take(vm, args[0], 1)?;
            Ok(JValue::Int(b[0] as i8 as i32))
        };
        instance "get" "([B)Ljava/nio/ByteBuffer;" => bb_get_bytes;
        instance "getShort" "()S" => bb_get_short;
        instance "getInt" "()I" => |vm, args| {
            let b = bb_take(vm, args[0], 4)?;
            Ok(JValue::Int(i32::from_be_bytes([b[0], b[1], b[2], b[3]])))
        };
        instance "getInt" "(I)I" => bb_get_int_at;
        instance "getLong" "()J" => bb_get_long;
        instance "put" "(B)Ljava/nio/ByteBuffer;" => |vm, args| bb_put_bytes(vm, args[0], vec![int_of(vm, args[1]) as u8]);
        instance "put" "([B)Ljava/nio/ByteBuffer;" => |vm, args| {
            let bytes = bytes_of(vm, args[1]).ok_or_else(|| npe(vm))?;
            bb_put_bytes(vm, args[0], bytes)
        };
        instance "putShort" "(S)Ljava/nio/ByteBuffer;" => bb_put_short;
        instance "putInt" "(II)Ljava/nio/ByteBuffer;" => bb_put_int_at;
        instance "putInt" "(I)Ljava/nio/ByteBuffer;" => |vm, args| bb_put_bytes(vm, args[0], int_of(vm, args[1]).to_be_bytes().to_vec());
        instance "array" "()[B" => bb_array;
    ["Ljava/nio/Buffer;"]
        instance "remaining" "()I" => getter!(ByteBuffer { pos, limit, .. } => JValue::Int((*limit - *pos) as i32));
        instance "position" "()I" => bb_position_get;
        instance "position" "(I)Ljava/nio/Buffer;" => bb_position_set;
        instance "limit" "()I" => getter!(ByteBuffer { limit, .. } => JValue::Int(*limit as i32));
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::Context;
    use crate::SandboxOptions;

    #[test]
    fn big_endian_get_short_matches_java_default() {
        let data = crate::test_fixture();
        let mut context = Context::new_with(&data, SandboxOptions::allow_all()).unwrap();
        let vm = context.vm();
        let arr = bytes_arr(vm, &[0x01, 0x02, 0x03, 0x04]);
        let buf = bb_wrap(vm, &[arr]).unwrap();
        assert_eq!(bb_get_short(vm, &[buf]).unwrap(), JValue::Int(0x0102));
        assert_eq!(bb_get_short(vm, &[buf]).unwrap(), JValue::Int(0x0304));
    }

    fn bytes_arr(vm: &mut Vm, bytes: &[u8]) -> JValue {
        let data: Vec<i8> = bytes.iter().map(|&b| b as i8).collect();
        alloc_arr(vm, "B", data.len(), move || ArrayData::Byte(data)).unwrap()
    }
}

#[test]
fn put_long_obeys_byte_order_and_does_not_partially_write_on_overflow() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    vm.register_natives();
    for little in [false, true] {
        let buffer = bb_alloc(&mut vm, vec![0; 8]).unwrap();
        if little {
            let order = new_str(&mut vm, "LITTLE");
            bb_order(&mut vm, &[buffer, order]).unwrap();
        }
        let value = JValue::Long(0x0123456789abcdef);
        bb_put_long(&mut vm, &[buffer, value]).unwrap();
        bb_position_set(&mut vm, &[buffer, JValue::Int(1)]).unwrap();
        assert!(bb_put_long(&mut vm, &[buffer, JValue::Long(0)]).is_err());
        assert_eq!(bb_position_get(&mut vm, &[buffer]).unwrap(), JValue::Int(1));
        bb_position_set(&mut vm, &[buffer, JValue::Int(0)]).unwrap();
        assert_eq!(bb_get_long(&mut vm, &[buffer]).unwrap(), value);
    }
}

#[test]
fn indexed_put_preserves_position_and_checks_limit() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let b = bb_alloc(&mut vm, vec![0; 5]).unwrap();
    let order = lazy_little_endian(&mut vm);
    bb_order(&mut vm, &[b, order]).unwrap();
    let put = |vm: &mut Vm, i| {
        inv_virt(
            vm,
            b,
            "putInt",
            "(II)Ljava/nio/ByteBuffer;",
            &[JValue::Int(i), JValue::Int(0x1020304)],
        )
    };
    assert!(put(&mut vm, -1).is_err());
    assert!(put(&mut vm, 2).is_err());
    assert_eq!(put(&mut vm, 1).unwrap(), b);
    assert!(matches!(payload(&vm,b),Some(Native::ByteBuffer{pos:0,data,..}) if data==&[0,4,3,2,1]));
}
