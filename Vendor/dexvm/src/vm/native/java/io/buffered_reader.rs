//! Buffered character reads over any guest Reader, including interpreted subclasses.
use crate::vm::native::*;

fn init(vm: &mut Vm, args: &[JValue]) -> R {
    if args[1].is_null() {
        return Err(npe(vm));
    }
    let size = args.get(2).map(|v| int_of(vm, *v)).unwrap_or(8192);
    if size <= 0 {
        return Err(iae(vm, "Buffer size must be positive"));
    }
    let size = (size as usize).min(8192);
    let buffer = alloc_arr(vm, "C", size, || ArrayData::Char(vec![0; size]))?;
    vm.arena.objects[args[0].as_obj() as usize].native = Some(Native::BufferedReader {
        reader: args[1],
        buffer,
        position: 0,
        end: 0,
        skip_lf: false,
        closed: false,
    });
    Ok(JValue::Null)
}

fn unit(vm: &mut Vm, reader: JValue) -> Result<Option<u16>, NatErr> {
    loop {
        let (source, buffer, position, end, skip_lf, closed) = match payload(vm, reader) {
            Some(Native::BufferedReader {
                reader,
                buffer,
                position,
                end,
                skip_lf,
                closed,
            }) => (*reader, *buffer, *position, *end, *skip_lf, *closed),
            _ => return Err(npe(vm)),
        };
        if closed {
            return Err(ioe(vm, "Reader closed"));
        }
        if position == end {
            vm.execution.check().map_err(nat_fatal)?;
            let size = require_payload!(vm, buffer => Native::Array(ArrayData::Char(chars)) => chars.len());
            let count = vm
                .invoke_virtual_args(
                    source,
                    "read",
                    "([CII)I",
                    vec![buffer, JValue::Int(0), JValue::Int(size as i32)],
                )
                .map_err(nat_fatal)?
                .as_int();
            if count < 0 {
                return Ok(None);
            }
            if count as usize > size {
                return Err(ioe(vm, "Invalid Reader count"));
            }
            if let Some(Native::BufferedReader { position, end, .. }) = payload_mut(vm, reader) {
                *position = 0;
                *end = count as usize;
            }
            continue;
        }
        let value = require_payload!(vm, buffer => Native::Array(ArrayData::Char(chars)) => chars[position]);
        if let Some(Native::BufferedReader {
            position, skip_lf, ..
        }) = payload_mut(vm, reader)
        {
            *position += 1;
            *skip_lf = false;
        }
        if skip_lf && value == 10 {
            continue;
        }
        return Ok(Some(value));
    }
}

fn read_line(vm: &mut Vm, args: &[JValue]) -> R {
    const MAX_LINE_UNITS: usize = 8 * 1024 * 1024 / std::mem::size_of::<u16>();
    let mut line = Vec::new();
    loop {
        match unit(vm, args[0])? {
            None if line.is_empty() => return Ok(JValue::Null),
            None | Some(10) => break,
            Some(13) => {
                if let Some(Native::BufferedReader { skip_lf, .. }) = payload_mut(vm, args[0]) {
                    *skip_lf = true;
                }
                break;
            }
            Some(value) => {
                if line.len() == MAX_LINE_UNITS {
                    return Err(ioe(vm, "Reader line exceeds the allocation limit"));
                }
                if line.len() == line.capacity() {
                    let capacity = (line.capacity() * 2).max(4).min(MAX_LINE_UNITS);
                    vm.execution
                        .check_allocation(capacity * std::mem::size_of::<u16>())
                        .map_err(nat_fatal)?;
                    line.reserve_exact(capacity - line.len());
                }
                line.push(value);
            }
        }
    }
    vm.execution
        .check_allocation(line.len() * 3)
        .map_err(nat_fatal)?;
    Ok(vm.alloc_owned_string(String::from_utf16_lossy(&line)))
}

fn read(vm: &mut Vm, args: &[JValue]) -> R {
    let offset = int_of(vm, args[2]);
    let length = int_of(vm, args[3]);
    let size =
        require_payload!(vm, args[1] => Native::Array(ArrayData::Char(chars)) => chars.len());
    if offset < 0
        || length < 0
        || offset as usize > size
        || length as usize > size - offset as usize
    {
        return Err(ioobe(vm, offset));
    }
    if matches!(
        payload(vm, args[0]),
        Some(Native::BufferedReader { closed: true, .. })
    ) {
        return Err(ioe(vm, "Reader closed"));
    }
    let mut count = 0;
    while count < length {
        let Some(value) = unit(vm, args[0])? else {
            break;
        };
        if let Some(Native::Array(ArrayData::Char(chars))) = payload_mut(vm, args[1]) {
            chars[(offset + count) as usize] = value;
        }
        count += 1;
    }
    Ok(JValue::Int(if count == 0 && length != 0 {
        -1
    } else {
        count
    }))
}

fn close(vm: &mut Vm, args: &[JValue]) -> R {
    let source = match payload_mut(vm, args[0]) {
        Some(Native::BufferedReader {
            reader,
            closed,
            buffer,
            ..
        }) => {
            if *closed {
                return Ok(JValue::Null);
            }
            *closed = true;
            *buffer = JValue::Null;
            *reader
        }
        _ => return Err(npe(vm)),
    };
    vm.invoke_virtual_args(source, "close", "()V", vec![])
        .map_err(nat_fatal)
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/io/BufferedReader;"]
        instance "<init>" ["(Ljava/io/Reader;)V", "(Ljava/io/Reader;I)V"] => init;
        instance "readLine" "()Ljava/lang/String;" => read_line;
        instance "read" "([CII)I" => read;
        instance "close" "()V" => close;
};

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lines_cross_buffer_boundaries_preserve_unicode_and_close_underlying_reader() {
        let mut ctx =
            crate::Context::new_with(&crate::test_fixture(), crate::SandboxOptions::allow_all())
                .unwrap();
        let vm = ctx.vm();
        let cid = vm.ensure_class_by_desc("Ljava/io/StringReader;").unwrap();
        let source = JValue::Obj(vm.alloc_instance(cid).unwrap());
        let text = new_str(vm, "a\r\n\r😀é\nlast");
        vm.invoke_virtual_args(source, "<init>", "(Ljava/lang/String;)V", vec![text])
            .unwrap();
        let cid = vm.ensure_class_by_desc("Ljava/io/BufferedReader;").unwrap();
        let reader = JValue::Obj(vm.alloc_instance(cid).unwrap());
        init(vm, &[reader, source, JValue::Int(2)]).unwrap();
        for expected in ["a", "", "😀é", "last"] {
            let line = read_line(vm, &[reader]).unwrap();
            assert_eq!(jstr(vm, line).unwrap(), expected);
        }
        assert_eq!(read_line(vm, &[reader]).unwrap(), JValue::Null);
        close(vm, &[reader]).unwrap();
        assert!(read_line(vm, &[reader]).is_err());
        assert!(matches!(
            payload(vm, source),
            Some(Native::CharacterReader { closed: true, .. })
        ));
    }
}
