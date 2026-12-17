//! java.io.InputStreamReader host shims.

use crate::vm::native::*;

fn string_reader_init(vm: &mut Vm, args: &[JValue]) -> R {
    let text = jstr(vm, args[1])?;
    let JValue::Obj(this) = args[0] else {
        return Err(npe(vm));
    };
    vm.arena.objects[this as usize].native = Some(Native::CharacterReader {
        units: text.encode_utf16().collect(),
        position: 0,
        closed: false,
    });
    Ok(JValue::Null)
}

pub(super) fn string_reader_read(vm: &mut Vm, args: &[JValue]) -> R {
    if let Some(Native::Reader(text)) = payload(vm, args[0]) {
        let units = text.encode_utf16().collect();
        vm.arena.objects[args[0].as_obj() as usize].native = Some(Native::CharacterReader {
            units,
            position: 0,
            closed: false,
        });
    }
    let offset = int_of(vm, args[2]);
    let length = int_of(vm, args[3]);
    let buffer_len =
        require_payload!(vm, args[1] => Native::Array(ArrayData::Char(chars)) => chars.len());
    let (units, position, closed) = match payload(vm, args[0]) {
        Some(Native::CharacterReader {
            units,
            position,
            closed,
        }) => (units, *position, *closed),
        _ => return Err(npe(vm)),
    };
    if closed {
        return Err(ioe(vm, "Reader closed"));
    }
    if offset < 0
        || length < 0
        || offset as usize > buffer_len
        || length as usize > buffer_len - offset as usize
    {
        return Err(ioobe(vm, offset));
    }
    if length == 0 {
        return Ok(JValue::Int(0));
    }
    if position == units.len() {
        return Ok(JValue::Int(-1));
    }
    let count = (length as usize).min(units.len() - position);
    let copy = units[position..position + count].to_vec();
    if let Some(Native::Array(ArrayData::Char(chars))) = payload_mut(vm, args[1]) {
        chars[offset as usize..offset as usize + count].copy_from_slice(&copy);
    }
    if let Some(Native::CharacterReader { position, .. }) = payload_mut(vm, args[0]) {
        *position += count;
    }
    Ok(JValue::Int(count as i32))
}

pub(super) fn string_reader_close(vm: &mut Vm, args: &[JValue]) -> R {
    if matches!(payload(vm, args[0]), Some(Native::Reader(_))) {
        vm.arena.objects[args[0].as_obj() as usize].native = Some(Native::CharacterReader {
            units: vec![],
            position: 0,
            closed: true,
        });
    }
    require_payload!(mut vm, args[0] => Native::CharacterReader { closed, .. });
    *closed = true;
    Ok(JValue::Null)
}

fn input_stream_reader_init(vm: &mut Vm, args: &[JValue]) -> R {
    let charset = args.get(2).map(|arg| jstr(vm, *arg)).transpose()?;
    let charset = charset.as_deref().unwrap_or("UTF-8");
    require_payload!(mut vm, args[1] => Native::ByteArrayInputStream { bytes, pos });
    let window = ByteWindow::take(bytes, pos, usize::MAX);
    let bytes = window.slice();
    let text = if charset.eq_ignore_ascii_case("UTF-8") || charset.eq_ignore_ascii_case("UTF8") {
        String::from_utf8_lossy(bytes).into_owned()
    } else {
        bytes.iter().copied().map(char::from).collect()
    };
    initialize_receiver!(vm, args, Native::Reader(text))
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/io/InputStreamReader;"]
        instance "<init>" "(Ljava/io/InputStream;)V" => input_stream_reader_init;
        instance "read" "([CII)I" => string_reader_read;
        instance "close" "()V" => string_reader_close;
    ["Ljava/io/StringReader;"] instance "<init>" "(Ljava/lang/String;)V" => string_reader_init;
    ["Ljava/io/Reader;"]
        instance "read" "([CII)I" => string_reader_read;
        instance "close" "()V" => string_reader_close;
    ["Ljava/io/StringReader;"]
        instance "read" "([CII)I" => string_reader_read;
        instance "close" "()V" => string_reader_close;
    ["Ljava/io/InputStreamReader;"]
        instance "<init>" "(Ljava/io/InputStream;Ljava/lang/String;)V" => input_stream_reader_init;
        instance "<init>" "(Ljava/io/InputStream;Ljava/nio/charset/Charset;)V" => input_stream_reader_init;
};

#[cfg(test)]
mod playback_tests {
    use super::*;
    #[test]
    fn default_reader_decodes_remaining_utf8() {
        let dex = crate::test_fixture();
        let mut ctx = crate::Context::new_with(&dex, crate::SandboxOptions::allow_all()).unwrap();
        let vm = ctx.vm();
        let cid = vm
            .ensure_class_by_desc("Ljava/io/InputStreamReader;")
            .unwrap();
        let reader = JValue::Obj(vm.alloc_instance(cid).unwrap());
        let input = alloc(
            vm,
            "Ljava/io/ByteArrayInputStream;",
            Native::ByteArrayInputStream {
                bytes: "xé".as_bytes().to_vec().into(),
                pos: 1,
            },
        )
        .unwrap();
        input_stream_reader_init(vm, &[reader, input]).unwrap();
        assert!(matches!(payload(vm, reader), Some(Native::Reader(text)) if text == "é"));
    }

    #[test]
    fn reader_advances_utf16_and_honors_eof_and_close() {
        let dex = crate::test_fixture();
        let mut ctx = crate::Context::new_with(&dex, crate::SandboxOptions::allow_all()).unwrap();
        let vm = ctx.vm();
        let cid = vm.ensure_class_by_desc("Ljava/io/StringReader;").unwrap();
        let reader = JValue::Obj(vm.alloc_instance(cid).unwrap());
        let text = new_str(vm, "a😀é");
        string_reader_init(vm, &[reader, text]).unwrap();
        let buffer = alloc_arr(vm, "C", 4, || ArrayData::Char(vec![0; 4])).unwrap();
        assert_eq!(
            string_reader_read(vm, &[reader, buffer, JValue::Int(1), JValue::Int(2)]).unwrap(),
            JValue::Int(2)
        );
        assert_eq!(
            string_reader_read(vm, &[reader, buffer, JValue::Int(0), JValue::Int(4)]).unwrap(),
            JValue::Int(2)
        );
        assert_eq!(
            string_reader_read(vm, &[reader, buffer, JValue::Int(0), JValue::Int(4)]).unwrap(),
            JValue::Int(-1)
        );
        assert_eq!(
            string_reader_read(vm, &[reader, buffer, JValue::Int(0), JValue::Int(0)]).unwrap(),
            JValue::Int(0)
        );
        assert!(string_reader_read(vm, &[reader, buffer, JValue::Int(3), JValue::Int(2)]).is_err());
        string_reader_close(vm, &[reader]).unwrap();
        assert!(string_reader_read(vm, &[reader, buffer, JValue::Int(0), JValue::Int(1)]).is_err());
    }
}
