//! Bounded UTF-8 FileWriter and character-buffered Writer.
use crate::vm::native::*;
use crate::vm::object::WriterDestination;
use std::io::Write as _;

const BUFFER: usize = 8192;

fn init(vm: &mut Vm, receiver: JValue, destination: WriterDestination, capacity: usize) -> R {
    let JValue::Obj(id) = receiver else {
        return Err(npe(vm));
    };
    vm.arena.objects[id as usize].native = Some(Native::TextWriter {
        destination,
        pending: Vec::new(),
        capacity,
        closed: false,
    });
    Ok(JValue::Null)
}

fn output_init(vm: &mut Vm, a: &[JValue], print: bool) -> R {
    if a[1].is_null_ref() {
        return Err(npe(vm));
    }
    let charset = if print || a.len() == 2 {
        "UTF-8".to_owned()
    } else {
        jstr(vm, a[2])?
    };
    init(
        vm,
        a[0],
        WriterDestination::Stream {
            output: a[1],
            bom: charset == "UTF-16",
            charset,
            auto_flush: print && a.get(2).is_some_and(|v| !v.is_zero()),
        },
        BUFFER,
    )
}

fn println(vm: &mut Vm, a: &[JValue]) -> R {
    let auto = matches!(
        payload(vm, a[0]),
        Some(Native::TextWriter {
            destination: WriterDestination::Stream {
                auto_flush: true,
                ..
            },
            ..
        })
    );
    let mut text = if a[1].is_null_ref() {
        "null".into()
    } else {
        jstr(vm, a[1])?
    };
    text.push('\n');
    write_units(vm, a[0], &text.encode_utf16().collect::<Vec<_>>())?;
    if auto {
        flush(vm, a)
    } else {
        Ok(JValue::Null)
    }
}

fn encode(chars: Vec<u16>, charset: &str, bom: bool) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(chars.len());
    if bom {
        bytes.extend_from_slice(&[0xfe, 0xff]);
    }
    for c in char::decode_utf16(chars) {
        let c = c.unwrap_or(if charset.starts_with("UTF-1") || charset == "UTF-32" {
            '�'
        } else {
            '?'
        });
        match charset {
            "UTF-16" | "UTF-16BE" | "UTF-16LE" => {
                for unit in c.encode_utf16(&mut [0; 2]) {
                    bytes.extend(if charset == "UTF-16LE" {
                        unit.to_le_bytes()
                    } else {
                        unit.to_be_bytes()
                    });
                }
            }
            "UTF-32" => bytes.extend((c as u32).to_be_bytes()),
            "US-ASCII" => bytes.push(if c.is_ascii() { c as u8 } else { b'?' }),
            "ISO-8859-1" => bytes.push(u8::try_from(c as u32).unwrap_or(b'?')),
            "WINDOWS-1252" if (128..160).contains(&(c as u32)) => bytes.push(b'?'),
            "WINDOWS-1252" => bytes.push(
                "€�‚ƒ„…†‡ˆ‰Š‹Œ�Ž��‘’“”•–—˜™š›œ�žŸ"
                    .chars()
                    .position(|v| v == c && c != '�')
                    .map_or_else(|| u8::try_from(c as u32).unwrap_or(b'?'), |i| 128 + i as u8),
            ),
            _ => bytes.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes()),
        }
    }
    bytes
}

fn file_init(vm: &mut Vm, args: &[JValue]) -> R {
    let path = match payload(vm, args[1]) {
        Some(Native::File { path }) => path.clone(),
        _ => jstr(vm, args[1])?,
    };
    let append = args.get(2).is_some_and(|value| !value.is_zero());
    crate::vm::native::private_files::write(vm, &path, 0, || {
        std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(!append)
            .open(&path)
    })?
    .map_err(|error| ioe(vm, error.to_string()))?;
    init(vm, args[0], WriterDestination::File(path), BUFFER)
}

fn buffered_init(vm: &mut Vm, args: &[JValue]) -> R {
    if args[1].is_null_ref() {
        return Err(npe(vm));
    }
    let capacity = args.get(2).map_or(BUFFER as i32, |arg| arg.as_int());
    if capacity <= 0 {
        return Err(iae(vm, "buffer size must be positive"));
    }
    init(
        vm,
        args[0],
        WriterDestination::Delegate(args[1]),
        capacity as usize,
    )
}

fn string_init(vm: &mut Vm, args: &[JValue]) -> R {
    if args.get(1).is_some_and(|capacity| capacity.as_int() < 0) {
        return Err(iae(vm, "negative initial size"));
    }
    init(vm, args[0], WriterDestination::Memory, usize::MAX)
}

fn string_contents(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::TextWriter { pending, .. });
    vm.execution
        .check_allocation(pending.len().saturating_mul(3))
        .map_err(nat_fatal)?;
    let text = String::from_utf16_lossy(pending);
    Ok(vm.alloc_owned_string(text))
}

fn drain(vm: &mut Vm, writer: JValue, finishing: bool) -> R {
    require_payload!(mut vm, writer => Native::TextWriter { destination, pending, .. });
    let destination = destination.clone();
    if matches!(destination, WriterDestination::Memory) {
        return Ok(JValue::Null);
    }
    let mut chars = std::mem::take(pending);
    if !finishing
        && matches!(
            &destination,
            WriterDestination::File(_) | WriterDestination::Stream { .. }
        )
        && chars
            .last()
            .is_some_and(|unit| (0xD800..=0xDBFF).contains(unit))
    {
        pending.extend(chars.pop());
    }
    vm.arena.update_payload_size(writer.as_obj());
    if chars.is_empty() {
        return Ok(JValue::Null);
    }
    match destination {
        WriterDestination::Memory => Ok(JValue::Null),
        WriterDestination::Stream {
            output,
            charset,
            bom,
            ..
        } => {
            vm.execution
                .check_allocation(chars.len().saturating_mul(8))
                .map_err(nat_fatal)?;
            let bytes = encode(chars, &charset, bom);
            let array = byte_array(vm, bytes)?;
            inv_virt(vm, output, "write", "([B)V", &[array])?;
            if let Some(Native::TextWriter {
                destination: WriterDestination::Stream { bom, .. },
                ..
            }) = payload_mut(vm, writer)
            {
                *bom = false;
            }
            Ok(JValue::Null)
        }
        WriterDestination::File(path) => {
            vm.execution
                .check_allocation(chars.len().saturating_mul(3))
                .map_err(nat_fatal)?;
            let text: String = char::decode_utf16(chars)
                .map(|code| code.unwrap_or('?'))
                .collect();
            crate::vm::native::private_files::write(vm, &path, text.len() as u64, || {
                std::fs::OpenOptions::new()
                    .append(true)
                    .open(&path)?
                    .write_all(text.as_bytes())
            })?
            .map_err(|error| ioe(vm, error.to_string()))?;
            Ok(JValue::Null)
        }
        WriterDestination::Delegate(delegate) => {
            let length = chars.len();
            let array = alloc_arr(vm, "C", length, move || ArrayData::Char(chars))?;
            inv_virt(
                vm,
                delegate,
                "write",
                "([CII)V",
                &[array, JValue::Int(0), JValue::Int(length as i32)],
            )
        }
    }
}

fn write_units(vm: &mut Vm, writer: JValue, units: &[u16]) -> R {
    require_payload!(vm, writer => Native::TextWriter { pending, capacity, closed, .. });
    if *closed {
        return Err(ioe(vm, "writer is closed"));
    }
    let flush_needed = pending.len().saturating_add(units.len()) >= *capacity;
    let previous_capacity = pending.capacity();
    let needed = pending.len().saturating_add(units.len());
    if needed > previous_capacity {
        vm.execution
            .check_allocation(needed.saturating_mul(4))
            .map_err(nat_fatal)?;
    }
    require_payload!(mut vm, writer => Native::TextWriter { pending, .. });
    pending.extend_from_slice(units);
    vm.arena.update_payload_size(writer.as_obj());
    if flush_needed {
        drain(vm, writer, false)?;
    }
    Ok(JValue::Null)
}

fn write(vm: &mut Vm, args: &[JValue]) -> R {
    let source = match args[1] {
        JValue::Int(unit) => vec![unit as u16],
        value => match payload(vm, value) {
            Some(Native::Array(ArrayData::Char(chars))) => chars.clone(),
            Some(Native::Str(text)) => text.encode_utf16().collect(),
            _ => return Err(npe(vm)),
        },
    };
    let units = if args.len() == 4 {
        let offset = usize::try_from(args[2].as_int()).unwrap_or(usize::MAX);
        let length = usize::try_from(args[3].as_int()).unwrap_or(usize::MAX);
        let end = offset
            .checked_add(length)
            .filter(|end| *end <= source.len())
            .ok_or_else(|| iae(vm, "writer range out of bounds"))?;
        &source[offset..end]
    } else {
        &source
    };
    write_units(vm, args[0], units)
}

fn new_line(vm: &mut Vm, args: &[JValue]) -> R {
    write_units(vm, args[0], &[u16::from(b'\n')])
}

fn append(vm: &mut Vm, args: &[JValue]) -> R {
    let text = if args[1].is_null_ref() {
        "null".to_owned()
    } else {
        to_string_of(vm, args[1])?
    };
    let text = vm.alloc_owned_string(text);
    if args.len() == 4 {
        let length = args[3]
            .as_int()
            .checked_sub(args[2].as_int())
            .ok_or_else(|| iae(vm, "writer range out of bounds"))?;
        write(vm, &[args[0], text, args[2], JValue::Int(length)])?;
    } else {
        write(vm, &[args[0], text])?;
    }
    Ok(args[0])
}

fn append_char(vm: &mut Vm, args: &[JValue]) -> R {
    write_units(vm, args[0], &[args[1].as_int() as u16])?;
    Ok(args[0])
}

fn flush(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::TextWriter { destination, closed, .. });
    if *closed {
        return Err(ioe(vm, "writer is closed"));
    }
    let destination = destination.clone();
    drain(vm, args[0], false)?;
    if let WriterDestination::Delegate(delegate)
    | WriterDestination::Stream {
        output: delegate, ..
    } = destination
    {
        inv_virt(vm, delegate, "flush", "()V", &[])?;
    }
    Ok(JValue::Null)
}

fn close(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::TextWriter { destination, closed, .. });
    if *closed || matches!(destination, WriterDestination::Memory) {
        return Ok(JValue::Null);
    }
    *closed = true;
    let destination = destination.clone();
    let pending = drain(vm, args[0], true);
    if let WriterDestination::Delegate(delegate)
    | WriterDestination::Stream {
        output: delegate, ..
    } = destination
    {
        let closed = inv_virt(vm, delegate, "close", "()V", &[]);
        pending.and(closed)
    } else {
        pending
    }
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/io/OutputStreamWriter;"]
        instance "<init>" "(Ljava/io/OutputStream;)V" => |vm, a| output_init(vm, a, false);
        instance "<init>" "(Ljava/io/OutputStream;Ljava/nio/charset/Charset;)V" => |vm, a| output_init(vm, a, false);
    ["Ljava/io/PrintWriter;"]
        instance "<init>" ["(Ljava/io/OutputStream;Z)V", "(Ljava/io/OutputStream;)V"] => |vm, a| output_init(vm, a, true);
        instance "println" "(Ljava/lang/String;)V" => rooted_native!(println);
    ["Ljava/io/StringWriter;"]
        instance "<init>" ["()V", "(I)V"] => string_init;
        instance "toString" "()Ljava/lang/String;" => string_contents;
        instance "append" "(C)Ljava/io/StringWriter;" => rooted_native!(append_char);
        instance "append" "(Ljava/lang/CharSequence;)Ljava/io/StringWriter;" => rooted_native!(append);
        instance "append" "(Ljava/lang/CharSequence;II)Ljava/io/StringWriter;" => rooted_native!(append);
    ["Ljava/io/FileWriter;"]
        instance "<init>" ["(Ljava/io/File;)V", "(Ljava/io/File;Z)V", "(Ljava/lang/String;)V", "(Ljava/lang/String;Z)V"] => file_init;
    ["Ljava/io/BufferedWriter;"]
        instance "<init>" ["(Ljava/io/Writer;)V", "(Ljava/io/Writer;I)V"] => buffered_init;
        instance "newLine" "()V" => rooted_native!(new_line);
    ["Ljava/io/Writer;"]
        instance "write" ["(I)V", "([C)V", "([CII)V", "(Ljava/lang/String;)V", "(Ljava/lang/String;II)V"] => rooted_native!(write);
        instance "flush" "()V" => rooted_native!(flush);
        instance "close" "()V" => rooted_native!(close);
        instance "append" "(Ljava/lang/CharSequence;)Ljava/io/Writer;" => rooted_native!(append);
        instance "append" "(Ljava/lang/CharSequence;II)Ljava/io/Writer;" => rooted_native!(append);
        instance "append" "(C)Ljava/io/Writer;" => rooted_native!(append_char);
        instance "append" "(Ljava/lang/CharSequence;)Ljava/lang/Appendable;" => rooted_native!(append);
        instance "append" "(Ljava/lang/CharSequence;II)Ljava/lang/Appendable;" => rooted_native!(append);
        instance "append" "(C)Ljava/lang/Appendable;" => rooted_native!(append_char);
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buffered_file_writer_preserves_utf16_pairs_across_flushes() {
        let mut context =
            crate::Context::new_with(&crate::test_fixture(), Default::default()).unwrap();
        let temp = context.vm().cache_root_path().to_owned();
        context.set_private_files_directory(&temp).unwrap();
        std::fs::create_dir_all(&temp).unwrap();
        let path = format!("{temp}/text");
        let vm = context.vm();
        let file = opaque_object(vm, "Ljava/io/FileWriter;").unwrap();
        let name = vm.alloc_owned_string(path.clone());
        file_init(vm, &[file, name]).unwrap();
        let buffered = opaque_object(vm, "Ljava/io/BufferedWriter;").unwrap();
        buffered_init(vm, &[buffered, file, JValue::Int(1)]).unwrap();
        let write_unit = |vm: &mut Vm, code| {
            vm.invoke_virtual_args(buffered, "write", "(I)V", vec![JValue::Int(code)])
        };
        write_unit(vm, 0xD83D).unwrap();
        flush(vm, &[buffered]).unwrap();
        assert!(std::fs::read(&path).unwrap().is_empty());
        write_unit(vm, 0xDE80).unwrap();
        new_line(vm, &[buffered]).unwrap();
        close(vm, &[buffered]).unwrap();
        assert_eq!(std::fs::read_to_string(path).unwrap(), "🚀\n");
        assert!(write_unit(vm, 'a' as i32).is_err());
        std::fs::remove_dir_all(temp).unwrap();
    }
}

#[test]
fn print_writer_flushes_utf8_and_stream_writer_keeps_surrogate_pairs() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    for print in [true, false] {
        let output = alloc(
            &mut vm,
            "Ljava/io/ByteArrayOutputStream;",
            Native::ByteArrayOutputStream(Vec::new()),
        )
        .unwrap();
        let writer = alloc(
            &mut vm,
            if print {
                "Ljava/io/PrintWriter;"
            } else {
                "Ljava/io/OutputStreamWriter;"
            },
            Native::Opaque,
        )
        .unwrap();
        let text = vm.alloc_string("café");
        if print {
            inv_virt(
                &mut vm,
                writer,
                "<init>",
                "(Ljava/io/OutputStream;Z)V",
                &[output, JValue::Int(1)],
            )
            .unwrap();
            inv_virt(&mut vm, writer, "println", "(Ljava/lang/String;)V", &[text]).unwrap();
        } else {
            let charset = alloc(
                &mut vm,
                "Ljava/nio/charset/Charset;",
                Native::Str("UTF-16".into()),
            )
            .unwrap();
            inv_virt(
                &mut vm,
                writer,
                "<init>",
                "(Ljava/io/OutputStream;Ljava/nio/charset/Charset;)V",
                &[output, charset],
            )
            .unwrap();
            for unit in "a🎵".encode_utf16() {
                write_units(&mut vm, writer, &[unit]).unwrap();
                flush(&mut vm, &[writer]).unwrap();
            }
        }
        let Some(Native::ByteArrayOutputStream(bytes)) = payload(&vm, output) else {
            panic!("output")
        };
        if print {
            assert_eq!(bytes, "café\n".as_bytes())
        } else {
            assert_eq!(bytes, &[254, 255, 0, 97, 0xd8, 0x3c, 0xdf, 0xb5]);
        }
    }
}
