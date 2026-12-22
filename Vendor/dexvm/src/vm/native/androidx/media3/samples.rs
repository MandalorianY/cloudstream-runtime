//! Metadata-only extraction consumes sample bytes without decoding or retaining them.
use super::*;

const SCRATCH: i32 = 4096;

fn capacity(vm: &mut Vm, data: JValue) -> Result<i32, NatErr> {
    require_payload!(vm, data => Native::Array(ArrayData::Byte(bytes)));
    Ok(bytes.len() as i32)
}

pub(super) fn reset(vm: &mut Vm, args: &[JValue]) -> R {
    let (data, limit) = match args.get(1).copied().unwrap_or(Int(0)) {
        Int(size) => {
            if size < 0 {
                return Err(iae(vm, "negative buffer size"));
            }
            let current = field(vm, args[0], "data")?;
            let data = if !current.is_null_ref() && capacity(vm, current)? >= size {
                current
            } else {
                // Allocation must pass the guest budget before constructing storage.
                alloc_arr(vm, "B", size as usize, || {
                    ArrayData::Byte(vec![0; size as usize])
                })?
            };
            (data, size)
        }
        data => {
            let max = capacity(vm, data)?;
            let limit = args.get(2).map_or(max, JValue::as_int);
            if !(0..=max).contains(&limit) {
                return Err(iae(vm, "invalid byte array limit"));
            }
            (data, limit)
        }
    };
    set(vm, args[0], "data", data)?;
    set(vm, args[0], "limit", Int(limit))?;
    set(vm, args[0], "position", Int(0))
}

pub(super) fn bytes_left(vm: &mut Vm, args: &[JValue]) -> R {
    let pos = field(vm, args[0], "position")?.as_int();
    let limit = field(vm, args[0], "limit")?.as_int();
    Ok(Int(limit.saturating_sub(pos)))
}

pub(super) fn position(vm: &mut Vm, args: &[JValue]) -> R {
    let limit = field(vm, args[0], "limit")?.as_int();
    if !(0..=limit).contains(&args[1].as_int()) {
        return Err(iae(vm, "invalid buffer position"));
    }
    set(vm, args[0], "position", args[1])
}

pub(super) fn skip(vm: &mut Vm, args: &[JValue]) -> R {
    let pos = field(vm, args[0], "position")?.as_int();
    let next = pos
        .checked_add(args[1].as_int())
        .ok_or_else(|| iae(vm, "buffer position overflow"))?;
    position(vm, &[args[0], Int(next)])
}

pub(super) fn discard_init(vm: &mut Vm, args: &[JValue]) -> R {
    let buffer = byte_array(vm, vec![0; SCRATCH as usize])?;
    set(vm, args[0], "readBuffer", buffer)
}

fn check_range(vm: &mut Vm, buffer: JValue, offset: i32, len: i32) -> Result<(), NatErr> {
    if len < 0 || offset < 0 || offset > capacity(vm, buffer)? - len {
        return Err(ioobe(vm, offset));
    }
    Ok(())
}

pub(super) fn read_once(
    vm: &mut Vm,
    reader: JValue,
    buffer: JValue,
    offset: i32,
    len: i32,
) -> Result<i32, NatErr> {
    if len == 0 {
        return Ok(0);
    }
    vm.check_coroutine_deadlines()?;
    match inv_virt(
        vm,
        reader,
        "read",
        "([BII)I",
        &[buffer, Int(offset), Int(len)],
    )? {
        Int(n) if n == -1 || (1..=len).contains(&n) => Ok(n),
        _ => Err(ioe(vm, "invalid Media3 DataReader count")),
    }
}

pub(super) fn discard_reader(vm: &mut Vm, args: &[JValue]) -> R {
    let buffer = field(vm, args[0], "readBuffer")?;
    let len = args[2].as_int().min(SCRATCH);
    check_range(vm, buffer, 0, len)?;
    let count = read_once(vm, args[1], buffer, 0, len)?;
    if count == -1 && args[3].as_int() == 0 {
        return Err(guest_exception(
            vm,
            "Ljava/io/EOFException;",
            "truncated sample",
        ));
    }
    Ok(Int(count))
}

pub(super) fn discard_bytes(vm: &mut Vm, args: &[JValue]) -> R {
    inv_virt(vm, args[1], "skipBytes", "(I)V", &args[2..3])
}

// Media3's convenience overloads must call the actual guest track, not a hardcoded discard sink.
pub(super) fn default_reader(vm: &mut Vm, args: &[JValue]) -> R {
    inv_virt(
        vm,
        args[0],
        "sampleData",
        "(Landroidx/media3/common/DataReader;IZI)I",
        &[args[1], args[2], args[3], Int(0)],
    )
}

pub(super) fn default_bytes(vm: &mut Vm, args: &[JValue]) -> R {
    inv_virt(
        vm,
        args[0],
        "sampleData",
        "(Landroidx/media3/common/util/ParsableByteArray;II)V",
        &[args[1], args[2], Int(0)],
    )
}

pub(super) fn read_input(vm: &mut Vm, args: &[JValue]) -> R {
    let (input, buffer, offset, len) = (args[0], args[1], args[2].as_int(), args[3].as_int());
    check_range(vm, buffer, offset, len)?;
    if len == 0 {
        return Ok(Int(0));
    }
    let pos = field(vm, input, "position")?.as_long();
    let n = if let Some(peek) = peek_bytes(vm, input)?.filter(|b| !b.is_empty()) {
        let count = peek.len().min(len as usize);
        require_payload!(mut vm, buffer => Native::Array(ArrayData::Byte(dst)));
        let start = offset as usize;
        for (byte, source) in dst[start..start + count].iter_mut().zip(&peek) {
            *byte = *source as i8;
        }
        let remaining = if count == peek.len() {
            Null
        } else {
            byte_array(vm, peek[count..].to_vec())?
        };
        set(vm, input, "peek", remaining)?;
        count as i32
    } else {
        let reader = field(vm, input, "reader")?;
        read_once(vm, reader, buffer, offset, len)?
    };
    if n > 0 {
        set(
            vm,
            input,
            "position",
            Long(pos.saturating_add(i64::from(n))),
        )?;
    }
    Ok(Int(n))
}
