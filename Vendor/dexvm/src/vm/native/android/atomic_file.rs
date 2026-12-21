//! Stage package writes beside the destination so committing is an atomic rename.
use super::*;

pub(super) fn init(vm: &mut Vm, args: &[JValue]) -> R {
    let path = file_path(vm, args[1])?;
    let JValue::Obj(id) = args[0] else {
        return Err(npe(vm));
    };
    vm.arena.objects[id as usize].native = Some(Native::AtomicFile {
        path,
        pending: None,
    });
    Ok(JValue::Null)
}

pub(super) fn read_fully(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::AtomicFile { path, .. });
    let path = path.clone();
    let data = private_files::read(vm, &path, MAX_GUEST_BYTE_BUFFER)?;
    byte_array(vm, data)
}

pub(super) fn delete(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::AtomicFile { path, .. });
    let path = path.clone();
    let file = alloc(vm, "Ljava/io/File;", Native::File { path })?;
    file_delete(vm, &[file])?;
    Ok(JValue::Null)
}

pub(super) fn start(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::AtomicFile { path, pending });
    if pending.is_some() {
        return Err(ioe(vm, "atomic write already in progress"));
    }
    let path = path.clone();
    check_file_write(vm, &path)?;
    let directory = std::path::Path::new(&path)
        .parent()
        .and_then(std::path::Path::to_str)
        .ok_or_else(|| ioe(vm, "invalid atomic file path"))?;
    let temporary = tempfile_in(vm, directory, ".atomic-", ".new")?;
    let stage = file_path(vm, temporary)?;
    let stream = alloc(
        vm,
        "Ljava/io/FileOutputStream;",
        Native::OkioSink {
            path: stage.clone(),
            bytes: Vec::new(),
            closed: false,
        },
    )?;
    if let Some(Native::AtomicFile { pending, .. }) = payload_mut(vm, args[0]) {
        *pending = Some(stage);
    }
    Ok(stream)
}

fn paths(vm: &mut Vm, args: &[JValue]) -> Result<(String, String), NatErr> {
    let Some(Native::AtomicFile {
        path,
        pending: Some(stage),
    }) = payload(vm, args[0])
    else {
        return Err(ioe(vm, "no atomic write in progress"));
    };
    match payload(vm, args[1]) {
        Some(Native::OkioSink { path: stream, .. }) if stream == stage => {
            Ok((path.clone(), stage.clone()))
        }
        _ => Err(iae(vm, "stream does not belong to this atomic file")),
    }
}

pub(super) fn finish(vm: &mut Vm, args: &[JValue]) -> R {
    let (path, stage) = paths(vm, args)?;
    file_output_stream_close(vm, &args[1..])?;
    check_file_write(vm, &stage)?;
    super::super::private_files::write(vm, &path, 0, || {
        std::fs::File::open(&stage)?.sync_all()?;
        std::fs::rename(stage, &path)
    })?
    .map_err(|error| ioe(vm, error.to_string()))?;
    if let Some(Native::AtomicFile { pending, .. }) = payload_mut(vm, args[0]) {
        *pending = None;
    }
    Ok(JValue::Null)
}

pub(super) fn abort(vm: &mut Vm, args: &[JValue]) -> R {
    let (_, stage) = paths(vm, args)?;
    check_file_write(vm, &stage)?;
    std::fs::remove_file(stage).map_err(|error| ioe(vm, error.to_string()))?;
    if let Some(Native::OkioSink { closed, bytes, .. }) = payload_mut(vm, args[1]) {
        *closed = true;
        *bytes = Vec::new();
    }
    vm.arena.update_payload_size(args[1].as_obj());
    if let Some(Native::AtomicFile { pending, .. }) = payload_mut(vm, args[0]) {
        *pending = None;
    }
    Ok(JValue::Null)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finishing_replaces_the_file_and_aborting_preserves_it() {
        let fixture = crate::test_fixture();
        let mut context = crate::Context::new_with(&fixture, Default::default()).unwrap();
        let root = context.vm().cache_root_path().to_owned();
        context.set_private_files_directory(&root).unwrap();
        let vm = context.vm();
        let path = format!("{root}/value");
        let file = alloc(vm, "Ljava/io/File;", Native::File { path: path.clone() }).unwrap();
        let atomic = opaque_object(vm, "Landroid/util/AtomicFile;").unwrap();
        init(vm, &[atomic, file]).unwrap();

        let output = start(vm, &[atomic]).unwrap();
        append_bytes_bounded(vm, output, b"accepted").unwrap();
        finish(vm, &[atomic, output]).unwrap();

        let output = start(vm, &[atomic]).unwrap();
        append_bytes_bounded(vm, output, b"discarded").unwrap();
        let current = vm.invoke_virtual(atomic, "readFully", "()[B").unwrap();
        assert_eq!(
            bytes_of(vm, current).as_deref(),
            Some(b"accepted".as_slice())
        );
        abort(vm, &[atomic, output]).unwrap();
        let text = vm
            .invoke_static(
                "Lkotlin/io/FilesKt;",
                "readText$default",
                "(Ljava/io/File;Ljava/nio/charset/Charset;ILjava/lang/Object;)Ljava/lang/String;",
                vec![file, JValue::Null, JValue::Int(1), JValue::Null],
            )
            .unwrap();
        assert_eq!(jstr(vm, text).unwrap(), "accepted");
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 1);
        vm.invoke_virtual(atomic, "delete", "()V").unwrap();
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0);
        assert!(matches!(read_fully(vm, &[atomic]), Err(NatErr::Throw(_))));
        std::fs::remove_dir_all(root).unwrap();
    }
}
