use super::*;

mod file_tests {
    use super::*;
    use crate::permission::{FilesystemPermission, Permission};
    use crate::Context;

    #[test]
    fn file_sink_writes_and_enforces_permission() {
        let data = crate::test_fixture();
        let mut ctx = Context::new(&data).unwrap();
        let vm = ctx.vm();
        let root = vm.cache_root_path().to_owned();
        let path = format!("{root}/out.bin");
        let file = alloc(vm, "Ljava/io/File;", Native::File { path: path.clone() }).unwrap();
        assert!(matches!(okio_sink_file(vm, &[file]), Err(NatErr::Throw(_))));

        vm.perms
            .grant(Permission::Filesystem(FilesystemPermission::Path(
                root.clone(),
            )));
        std::fs::create_dir_all(&root).unwrap();
        let sink = okio_sink_file(vm, &[file]).unwrap();
        let bytes = vec![1_i8, 2, -1];
        let input = alloc_arr(vm, "B", bytes.len(), move || ArrayData::Byte(bytes)).unwrap();
        okio_sink_write_bytes(vm, &[sink, input]).unwrap();
        okio_flush(vm, &[sink]).unwrap();
        assert!(
            matches!(payload(vm, sink), Some(Native::OkioSink { bytes, .. }) if bytes.capacity() == 0)
        );
        okio_sink_write_bytes(vm, &[sink, input]).unwrap();
        okio_close(vm, &[sink]).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), vec![1, 2, 255, 1, 2, 255]);
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(root).unwrap();
    }
}

#[cfg(test)]
mod shared_body_tests {
    use super::*;
    use std::rc::Rc;

    #[test]
    fn buffer_growth_can_use_exact_capacity_under_pressure() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let mut bytes = Vec::with_capacity(8);
        bytes.extend_from_slice(b"first ");
        let buffer = alloc(
            &mut vm,
            "Lokio/Buffer;",
            Native::OkioBuf {
                bytes: bytes.into(),
                pos: 0,
            },
        )
        .unwrap();
        vm.execution.memory_pressure = Some(Rc::new(|bytes| bytes > 0));
        vm.execution.exact_memory_pressure = Some(Rc::new(|bytes| bytes > 9));
        append_bytes_bounded(&mut vm, buffer, b"end").unwrap();
        assert_eq!(okio_bytes_of(&vm, buffer), Some(b"first end".as_slice()));
    }

    #[test]
    fn eight_response_bodies_share_storage_with_readers_and_detach_on_write() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let mut streams = Vec::new();
        for n in 0..8 {
            let body = Rc::new(vec![b'a' + n; 1024 * 1024]);
            let response = alloc(
                &mut vm,
                "Lokhttp3/ResponseBody;",
                Native::RespBody(crate::vm::object::ResponseContent::new(body.clone(), None)),
            )
            .unwrap();
            let source = okio_source_response_body(&mut vm, &[response]).unwrap();
            let peek = okio_get_buffer(&mut vm, &[source]).unwrap();
            let stream = okio_buffer_input_stream(&mut vm, &[source]).unwrap();
            streams.push((body, source, peek, stream));
        }

        for (body, source, peek, stream) in streams {
            for reader in [source, peek, stream] {
                match payload(&vm, reader) {
                    Some(Native::OkioBuf { bytes, pos })
                    | Some(Native::ByteArrayInputStream { bytes, pos }) => {
                        assert!(Rc::ptr_eq(bytes, &body));
                        assert_eq!(*pos, 0);
                    }
                    _ => panic!("missing buffer"),
                }
            }
            assert_eq!(
                okio_buffer_read_byte(&mut vm, &[peek]).unwrap(),
                JValue::Int(i32::from(body[0]))
            );
            append_bytes_bounded(&mut vm, peek, b"!").unwrap();
            match payload(&vm, peek) {
                Some(Native::OkioBuf { bytes, pos }) => {
                    assert!(!Rc::ptr_eq(bytes, &body));
                    assert_eq!(*pos, 1);
                    assert_eq!(bytes.last(), Some(&b'!'));
                }
                _ => panic!("missing buffer"),
            }
            assert_eq!(
                okio_buffer_size(&mut vm, &[source]).unwrap(),
                JValue::Long(1024 * 1024)
            );
            assert_eq!(body.len(), 1024 * 1024);
        }
    }
}

#[test]
fn guest_buffer_collects_and_consumes_request_body() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let buffer = alloc(&mut vm, "Lokio/Buffer;", Native::Opaque).unwrap();
    inv_virt(&mut vm, buffer, "<init>", "()V", &[]).unwrap();
    let body = alloc(
        &mut vm,
        "Lokhttp3/RequestBody;",
        Native::RequestBody {
            data: vec![0, 255, 1],
            content_type: None,
        },
    )
    .unwrap();
    inv_virt(
        &mut vm,
        body,
        "writeTo",
        "(Lokio/BufferedSink;)V",
        &[buffer],
    )
    .unwrap();
    for bytes in [vec![0, 255, 1], vec![]] {
        let value = inv_virt(&mut vm, buffer, "readByteArray", "()[B", &[]).unwrap();
        assert_eq!(bytes_of(&vm, value), Some(bytes));
    }
}

#[test]
fn response_body_snapshots_only_the_unread_buffer() {
    use std::rc::Rc;
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    for pos in [0, 1, 3] {
        let bytes = Rc::new(vec![1, 2, 3]);
        let source = alloc(
            &mut vm,
            "Lokio/Buffer;",
            Native::OkioBuf {
                bytes: bytes.clone(),
                pos,
            },
        )
        .unwrap();
        let body = crate::vm::native::okhttp::response_body_companion_create_source(
            &mut vm,
            &[JValue::Null, source, JValue::Null],
        )
        .unwrap();
        let snapshot = resp_body_bytes(&mut vm, body).unwrap();
        assert_eq!(Rc::ptr_eq(&bytes, &snapshot), pos == 0);
        append_bytes_bounded(&mut vm, source, &[4]).unwrap();
        assert_eq!(snapshot.as_slice(), &bytes[pos..]);
        assert_eq!(unread_bytes(&vm, source), Some(&[1, 2, 3, 4][pos..]));
    }
}

#[test]
fn buffer_transfers_drain_the_source_only_after_accepting_the_unread_prefix() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let source = buffered_source(&mut vm, "Lokio/Buffer;", b"abcdef".to_vec()).unwrap();
    let sink = buffered_source(&mut vm, "Lokio/Buffer;", b"0".to_vec()).unwrap();
    okio_buffer_read_byte(&mut vm, &[source]).unwrap();
    let write = "(Lokio/Buffer;J)V";
    let read = "(Lokio/Buffer;J)J";
    for (from, n) in [(sink, 1), (source, -1), (source, 6), (source, i64::MAX)] {
        assert!(vm
            .invoke_virtual_args(sink, "write", write, vec![from, JValue::Long(n)])
            .is_err());
    }
    assert_eq!(unread_bytes(&vm, source), Some(b"bcdef".as_slice()));
    assert_eq!(unread_bytes(&vm, sink), Some(b"0".as_slice()));
    vm.invoke_virtual_args(sink, "write", write, vec![source, JValue::Long(2)])
        .unwrap();
    assert_eq!(unread_bytes(&vm, source), Some(b"def".as_slice()));
    assert_eq!(unread_bytes(&vm, sink), Some(b"0bc".as_slice()));
    for (count, expected) in [(0, 0), (7, 3), (1, -1)] {
        assert_eq!(
            vm.invoke_virtual_args(source, "read", read, vec![sink, JValue::Long(count)])
                .unwrap(),
            JValue::Long(expected)
        );
    }
    assert_eq!(unread_bytes(&vm, source), Some(b"".as_slice()));
    assert_eq!(unread_bytes(&vm, sink), Some(b"0bcdef".as_slice()));
}
