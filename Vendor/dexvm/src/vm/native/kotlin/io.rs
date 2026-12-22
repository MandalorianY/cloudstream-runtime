//! Kotlin I/O extension bridges.
use crate::vm::native::*;

#[cfg(feature = "android")]
fn file_extension(vm: &mut Vm, args: &[JValue]) -> R {
    let name = inv_virt(vm, args[0], "getName", "()Ljava/lang/String;", &[])?;
    let name = jstr(vm, name)?;
    Ok(new_str(
        vm,
        name.rsplit_once('.').map_or("", |(_, ext)| ext),
    ))
}

fn buffered_reader(vm: &mut Vm, source: JValue) -> R {
    if matches!(payload(vm, source), Some(Native::BufferedReader { .. })) {
        return Ok(source);
    }
    let class = vm
        .ensure_class_by_desc("Ljava/io/BufferedReader;")
        .map_err(nat_fatal)?;
    let reader = JValue::Obj(vm.alloc_instance(class).map_err(nat_fatal)?);
    inv_virt(vm, reader, "<init>", "(Ljava/io/Reader;)V", &[source])?;
    Ok(reader)
}

// A reader sequence is lazy, single-use, and never owns/automatically closes its reader.
// Map-backed iterator state is traced by the ordinary guest collector.
fn reader_line_sequence(vm: &mut Vm, args: &[JValue]) -> R {
    if args[0].is_null_ref() {
        return Err(npe(vm));
    }
    let iterator = alloc(
        vm,
        "Lkotlin/io/LinesSequence$iterator$1;",
        Native::Map(vec![
            (JValue::Int(0), args[0]),
            (JValue::Int(1), JValue::Null),
            (JValue::Int(2), JValue::Int(0)),
        ]),
    )?;
    alloc(
        vm,
        "Lkotlin/sequences/Sequence;",
        Native::IteratorSequence {
            iterator: Some(iterator),
        },
    )
}
fn reader_has_next(vm: &mut Vm, args: &[JValue]) -> R {
    let (reader, pending, done) = match payload(vm, args[0]) {
        Some(Native::Map(fields)) if fields.len() == 3 => (fields[0].1, fields[1].1, fields[2].1),
        _ => return Err(npe(vm)),
    };
    if !pending.is_null_ref() {
        return Ok(JValue::Int(1));
    }
    if done == JValue::Int(1) {
        return Ok(JValue::Int(0));
    }
    let line = inv_virt(vm, reader, "readLine", "()Ljava/lang/String;", &[])?;
    if let Some(Native::Map(fields)) = payload_mut(vm, args[0]) {
        fields[1].1 = line;
        fields[2].1 = JValue::Int(i32::from(line.is_null_ref()));
    }
    Ok(JValue::Int(i32::from(!line.is_null_ref())))
}
fn reader_next_line(vm: &mut Vm, args: &[JValue]) -> R {
    if reader_has_next(vm, args)?.is_zero() {
        return Err(guest_exception(
            vm,
            "Ljava/util/NoSuchElementException;",
            "No more lines",
        ));
    }
    if let Some(Native::Map(fields)) = payload_mut(vm, args[0]) {
        let line = fields[1].1;
        fields[1].1 = JValue::Null;
        return Ok(line);
    }
    Err(npe(vm))
}

/// Close once, giving the original read or callback error priority over close errors.
fn visit_lines(
    vm: &mut Vm,
    source: JValue,
    mut visit: impl FnMut(&mut Vm, JValue) -> Result<(), NatErr>,
    collect_transients: bool,
) -> R {
    let floor = vm.arena.generation;
    let reader = buffered_reader(vm, source)?;
    let result = (|| {
        let mut lines = 0usize;
        loop {
            // Only callbacks release each line. readLines retains the entire result.
            if collect_transients && lines.is_multiple_of(128) {
                vm.collect_since(floor, &[reader.as_obj()]);
            }
            let line = inv_virt(vm, reader, "readLine", "()Ljava/lang/String;", &[])?;
            if line.is_null() {
                break;
            }
            visit(vm, line)?;
            lines += 1;
        }
        Ok(())
    })();
    result.and(inv_virt(vm, reader, "close", "()V", &[]))
}

fn read_lines(vm: &mut Vm, args: &[JValue]) -> R {
    let mut lines = Vec::new();
    visit_lines(
        vm,
        args[0],
        |vm, line| {
            if lines.len() == lines.capacity() {
                let additional = lines.capacity().max(4);
                vm.check_array_allocation("Ljava/lang/String;", lines.len() + additional)
                    .map_err(nat_fatal)?;
                lines
                    .try_reserve_exact(additional)
                    .map_err(|_| ioe(vm, "Reader has too many lines"))?;
            }
            lines.push(line);
            Ok(())
        },
        false,
    )?;
    list_alloc(vm, lines)
}

fn read_text(vm: &mut Vm, args: &[JValue]) -> R {
    let reader = args[0];
    if reader.is_null() {
        return Err(guest_exception(
            vm,
            "Ljava/lang/IllegalStateException;",
            "null Reader in readText",
        ));
    }
    if let Some(Native::Reader(text)) = payload(vm, reader) {
        return alloc(vm, "Ljava/lang/String;", Native::Str(text.clone()));
    }
    const CAP: i32 = 4096;
    let buffer = alloc_arr(vm, "C", CAP as usize, || {
        ArrayData::Char(vec![0; CAP as usize])
    })?;
    let mut output = Vec::new();
    loop {
        let count = inv_virt(
            vm,
            reader,
            "read",
            "([CII)I",
            &[buffer, JValue::Int(0), JValue::Int(CAP)],
        )?;
        let count = int_of(vm, count);
        if count <= 0 {
            break;
        }
        if let Some(Native::Array(ArrayData::Char(chars))) = payload(vm, buffer) {
            output.extend_from_slice(&chars[..count as usize]);
        }
    }
    alloc(
        vm,
        "Ljava/lang/String;",
        Native::Str(String::from_utf16_lossy(&output)),
    )
}

#[cfg(feature = "android")]
fn read_private_file_text(vm: &mut Vm, args: &[JValue]) -> Result<String, NatErr> {
    require_payload!(vm, args[0] => Native::File { path });
    let path = path.clone();
    let charset = if args.get(2).is_some_and(|mask| mask.as_int() & 1 != 0) {
        "UTF-8".into()
    } else {
        jstr(vm, args[1])?
    };
    let data = crate::vm::native::private_files::read(vm, &path, 8 * 1024 * 1024)?;
    decode_owned_octets(vm, data, &charset)
}

#[cfg(feature = "android")]
fn file_write_text(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::File { path });
    let path = path.clone();
    let charset = if args.get(3).is_some_and(|mask| mask.as_int() & 2 != 0) {
        "UTF-8".to_owned()
    } else {
        normalize_charset(&jstr(vm, args[2])?).ok_or_else(|| ioe(vm, "unsupported charset"))?
    };
    let length = peek_str(vm, args[1]).map(str::len).ok_or_else(|| npe(vm))?;
    let bound = if charset.starts_with("UTF-16") {
        length.saturating_mul(2).saturating_add(2)
    } else {
        length
    };
    vm.execution
        .check_exact_allocation(bound)
        .map_err(nat_fatal)?;
    let value = jstr(vm, args[1])?;
    let data = match charset.as_str() {
        "UTF-8" => value.into_bytes(),
        "US-ASCII" | "ISO-8859-1" => {
            let max = if charset == "US-ASCII" { 127 } else { 255 };
            value
                .chars()
                .map(|ch| if ch as u32 <= max { ch as u8 } else { b'?' })
                .collect()
        }
        "UTF-16" | "UTF-16LE" | "UTF-16BE" => {
            let mut data = Vec::with_capacity(bound);
            if charset == "UTF-16" && !value.is_empty() {
                data.extend_from_slice(&[0xfe, 0xff]);
            }
            for unit in value.encode_utf16() {
                let bytes = if charset == "UTF-16LE" {
                    unit.to_le_bytes()
                } else {
                    unit.to_be_bytes()
                };
                data.extend_from_slice(&bytes);
            }
            data
        }
        _ => return Err(ioe(vm, "unsupported charset")),
    };
    crate::vm::native::private_files::write(vm, &path, data.len() as u64, || {
        std::fs::write(&path, data)
    })?
    .map_err(|error| ioe(vm, error.to_string()))?;
    Ok(JValue::Null)
}

#[cfg(feature = "android")]
fn file_read_text(vm: &mut Vm, args: &[JValue]) -> R {
    let text = read_private_file_text(vm, args)?;
    Ok(vm.alloc_owned_string(text))
}

#[cfg(feature = "android")]
fn file_lines(text: &str) -> impl Iterator<Item = &str> {
    let mut previous_cr = false;
    text.split_inclusive(['\r', '\n']).filter_map(move |line| {
        let skip = previous_cr && line == "\n";
        previous_cr = line.ends_with('\r');
        (!skip).then(|| line.trim_end_matches(['\r', '\n']))
    })
}

#[cfg(feature = "android")]
fn file_read_lines(vm: &mut Vm, args: &[JValue]) -> R {
    let text = read_private_file_text(vm, args)?;
    let mut lines = Vec::new();
    for line in file_lines(&text) {
        if lines.len() == 20_000 {
            return Err(ioe(vm, "file exceeds the line limit"));
        }
        lines.push(vm.alloc_string(line));
    }
    list_alloc(vm, lines)
}

#[cfg(feature = "android")]
fn file_for_each_line(vm: &mut Vm, args: &[JValue]) -> R {
    let callback = args[2];
    if callback.is_null_ref() {
        return Err(npe(vm));
    }
    // The mask follows the lambda, unlike readLines$default.
    let mask = args.get(3).copied().unwrap_or(JValue::Int(0));
    let text = read_private_file_text(vm, &[args[0], args[1], mask])?;
    let floor = vm.arena.generation;
    for (count, line) in file_lines(&text).enumerate() {
        if count % 128 == 0 {
            vm.collect_since(floor, &[callback.as_obj()]);
        }
        let value = vm.alloc_string(line);
        invoke_one(vm, callback, value)?;
    }
    Ok(JValue::Null)
}

#[cfg(all(test, feature = "android"))]
#[test]
fn private_file_lines_preserve_empty_lines_without_a_trailing_phantom() {
    assert_eq!(
        file_lines("a\r\n\nb\rc\r\n").collect::<Vec<_>>(),
        ["a", "", "b", "c"]
    );
    assert_eq!(file_lines("").count(), 0);
    assert_eq!(file_lines("\r\r\n").collect::<Vec<_>>(), ["", ""]);
}

/// Reads every remaining byte from any of our eager, in-memory
/// `InputStream`-shaped payloads (no real streaming — everything is
/// already buffered).
fn stream_bytes_of(vm: &Vm, v: JValue) -> Option<Vec<u8>> {
    match payload(vm, v) {
        Some(Native::ByteArrayInputStream { bytes, pos }) => Some(bytes[*pos..].to_vec()),
        Some(Native::Str(s)) => Some(s.as_bytes().to_vec()),
        _ => None,
    }
}

fn read_bytes(vm: &mut Vm, args: &[JValue]) -> R {
    let remaining = match payload(vm, args[0]) {
        Some(Native::ByteArrayInputStream { bytes, pos }) => bytes.len() - *pos,
        Some(Native::Str(text)) => text.len(),
        _ => return Err(npe(vm)),
    };
    vm.execution.check().map_err(nat_fatal)?;
    if vm.check_array_allocation("B", remaining).is_err() {
        return Err(ioe(vm, "input stream exceeds available guest memory"));
    }
    let data = match payload_mut(vm, args[0]) {
        Some(Native::ByteArrayInputStream { bytes, pos }) => {
            let window = ByteWindow::take(bytes, pos, remaining);
            window.slice().iter().map(|&byte| byte as i8).collect()
        }
        Some(Native::Str(text)) => text.bytes().map(|byte| byte as i8).collect(),
        _ => return Err(npe(vm)),
    };
    let class = vm.ensure_class_by_desc("[B").map_err(nat_fatal)?;
    Ok(JValue::Obj(vm.arena.alloc(
        class,
        vec![],
        Some(Native::Array(ArrayData::Byte(data))),
    )))
}

fn copy_to_default(vm: &mut Vm, args: &[JValue]) -> R {
    let bytes = stream_bytes_of(vm, args[0]).ok_or_else(|| npe(vm))?;
    let n = bytes.len() as i64;
    let arr = byte_array(vm, bytes)?;
    inv_virt(vm, args[1], "write", "([B)V", &[arr])?;
    Ok(JValue::Long(n))
}

pub(super) fn close_finally(vm: &mut Vm, args: &[JValue]) -> R {
    if args[0].is_null() {
        return Ok(JValue::Null);
    }
    let result = inv_virt(vm, args[0], "close", "()V", &[]);
    if args[1].is_null() {
        result
    } else {
        Ok(JValue::Null)
    }
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Lkotlin/io/FilesKt;"]
        #[cfg(feature = "android")]
        static "getExtension" "(Ljava/io/File;)Ljava/lang/String;" => rooted_native!(file_extension);
        #[cfg(feature = "android")]
        static "writeText$default" "(Ljava/io/File;Ljava/lang/String;Ljava/nio/charset/Charset;ILjava/lang/Object;)V" => file_write_text;
        #[cfg(feature = "android")]
        static "writeText" "(Ljava/io/File;Ljava/lang/String;Ljava/nio/charset/Charset;)V" => file_write_text;
        #[cfg(feature = "android")]
        static "forEachLine" "(Ljava/io/File;Ljava/nio/charset/Charset;Lkotlin/jvm/functions/Function1;)V" => rooted_native!(file_for_each_line);
        #[cfg(feature = "android")]
        static "forEachLine$default" "(Ljava/io/File;Ljava/nio/charset/Charset;Lkotlin/jvm/functions/Function1;ILjava/lang/Object;)V" => rooted_native!(file_for_each_line);
        #[cfg(feature = "android")]
        static "readText" "(Ljava/io/File;Ljava/nio/charset/Charset;)Ljava/lang/String;" => file_read_text;
        #[cfg(feature = "android")]
        static "readText$default" "(Ljava/io/File;Ljava/nio/charset/Charset;ILjava/lang/Object;)Ljava/lang/String;" => file_read_text;
        #[cfg(feature = "android")]
        static "readLines" "(Ljava/io/File;Ljava/nio/charset/Charset;)Ljava/util/List;" => file_read_lines;
        #[cfg(feature = "android")]
        static "readLines$default" "(Ljava/io/File;Ljava/nio/charset/Charset;ILjava/lang/Object;)Ljava/util/List;" => file_read_lines;
    ["Lkotlin/io/TextStreamsKt;"] static "lineSequence" "(Ljava/io/BufferedReader;)Lkotlin/sequences/Sequence;" => reader_line_sequence;
    ["Lkotlin/io/LinesSequence$iterator$1;"]
        instance "hasNext" "()Z" => reader_has_next;
        instance "next" "()Ljava/lang/Object;" => reader_next_line;
    ["Lkotlin/io/TextStreamsKt;"]
        static "forEachLine" "(Ljava/io/Reader;Lkotlin/jvm/functions/Function1;)V" =>
            |vm, args| visit_lines(vm, args[0], |vm, line| invoke_one(vm, args[1], line).map(drop), true);
    ["Lkotlin/io/CloseableKt;"] static "closeFinally" "(Ljava/io/Closeable;Ljava/lang/Throwable;)V" => close_finally;
    ["Lkotlin/io/TextStreamsKt;"]
        static "readLines" "(Ljava/io/Reader;)Ljava/util/List;" => read_lines;
        static "readText" "(Ljava/io/Reader;)Ljava/lang/String;" => read_text;
    ["Lkotlin/io/ByteStreamsKt;"] static "readBytes" "(Ljava/io/InputStream;)[B" => read_bytes;
    ["Lkotlin/io/TextStreamsKt;"]
        static "readBytes" "(Ljava/net/URL;)[B" => |vm, args| {
            let stream = inv_virt(vm, args[0], "openStream", "()Ljava/io/InputStream;", &[])?;
            read_bytes(vm, &[stream])
        };
    ["Lkotlin/io/ByteStreamsKt;"]
        static "copyTo$default" "(Ljava/io/InputStream;Ljava/io/OutputStream;IILjava/lang/Object;)J" => copy_to_default;
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reader_sequence_is_lazy_single_use_and_leaves_reader_open() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let class = vm.ensure_class_by_desc("Ljava/io/StringReader;").unwrap();
        let source = JValue::Obj(vm.alloc_instance(class).unwrap());
        let text = new_str(&mut vm, "header\r\n\r😀é\nlast\n");
        vm.invoke_virtual_args(source, "<init>", "(Ljava/lang/String;)V", vec![text])
            .unwrap();
        let reader = buffered_reader(&mut vm, source).unwrap();
        let sequence = vm
            .invoke_static(
                "Lkotlin/io/TextStreamsKt;",
                "lineSequence",
                "(Ljava/io/BufferedReader;)Lkotlin/sequences/Sequence;",
                vec![reader],
            )
            .unwrap();
        // Constructing a sequence does not consume the header.
        let header = vm
            .invoke_virtual_args(reader, "readLine", "()Ljava/lang/String;", vec![])
            .unwrap();
        assert_eq!(jstr(&mut vm, header).unwrap(), "header");
        let iterator = vm
            .invoke_virtual_args(sequence, "iterator", "()Ljava/util/Iterator;", vec![])
            .unwrap();
        assert!(vm
            .invoke_virtual_args(sequence, "iterator", "()Ljava/util/Iterator;", vec![])
            .is_err());
        vm.collect_since(0, &[sequence.as_obj(), iterator.as_obj()]);
        for expected in ["", "😀é", "last"] {
            for _ in 0..2 {
                assert_eq!(
                    vm.invoke_virtual_args(iterator, "hasNext", "()Z", vec![])
                        .unwrap()
                        .as_int(),
                    1
                );
            }
            let line = vm
                .invoke_virtual_args(iterator, "next", "()Ljava/lang/Object;", vec![])
                .unwrap();
            assert_eq!(jstr(&mut vm, line).unwrap(), expected);
        }
        assert_eq!(
            vm.invoke_virtual_args(iterator, "hasNext", "()Z", vec![])
                .unwrap()
                .as_int(),
            0
        );
        assert!(vm
            .invoke_virtual_args(iterator, "next", "()Ljava/lang/Object;", vec![])
            .is_err());
        // A new one-shot sequence over the same still-open reader observes EOF.
        let again = reader_line_sequence(&mut vm, &[reader]).unwrap();
        let empty = vm
            .invoke_static(
                "Lkotlin/sequences/SequencesKt;",
                "toList",
                "(Lkotlin/sequences/Sequence;)Ljava/util/List;",
                vec![again],
            )
            .unwrap();
        assert_eq!(
            vm.invoke_virtual_args(empty, "size", "()I", vec![])
                .unwrap()
                .as_int(),
            0
        );
        assert!(reader_line_sequence(&mut vm, &[JValue::Null]).is_err());
    }
    #[test]
    fn read_lines_preserves_empty_lines_and_closes_the_reader() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let class = vm.ensure_class_by_desc("Ljava/io/StringReader;").unwrap();
        let reader = JValue::Obj(vm.alloc_instance(class).unwrap());
        let text = new_str(&mut vm, "a\r\n\r😀é\nlast\n");
        vm.invoke_virtual_args(reader, "<init>", "(Ljava/lang/String;)V", vec![text])
            .unwrap();
        let lines = vm
            .invoke_static(
                "Lkotlin/io/TextStreamsKt;",
                "readLines",
                "(Ljava/io/Reader;)Ljava/util/List;",
                vec![reader],
            )
            .unwrap();
        let size = vm
            .invoke_virtual_args(lines, "size", "()I", vec![])
            .unwrap();
        assert_eq!(size.as_int(), 4);
        for (index, expected) in ["a", "", "😀é", "last"].iter().enumerate() {
            let value = vm
                .invoke_virtual_args(
                    lines,
                    "get",
                    "(I)Ljava/lang/Object;",
                    vec![JValue::Int(index as i32)],
                )
                .unwrap();
            assert_eq!(jstr(&mut vm, value).unwrap(), *expected);
        }
        assert!(matches!(
            payload(&vm, reader),
            Some(Native::CharacterReader { closed: true, .. })
        ));
    }
}
