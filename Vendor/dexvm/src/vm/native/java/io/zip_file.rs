//! Random access to an immutable private archive. Inflate only the requested
//! entry and return an independent stream, never extract archive paths to disk.
use crate::vm::native::*;
use std::io::{Cursor, Read};
use std::rc::Rc;
const ZIP: &str = "Ljava/util/zip/ZipFile;";
const ENTRY: &str = "Ljava/util/zip/ZipEntry;";
const LIMIT: usize = 8 * 1024 * 1024;

fn archive(bytes: &[u8]) -> Option<zip::ZipArchive<Cursor<&[u8]>>> {
    let zip = zip::ZipArchive::new(Cursor::new(bytes)).ok()?;
    (zip.len() <= 4096).then_some(zip)
}
fn init(vm: &mut Vm, a: &[JValue]) -> R {
    require_payload!(vm, a[1] => Native::File { path } | Native::Str(path));
    let path = path.clone();
    if vm.resources.application_file(&path).is_some() {
        vm.arena.objects[a[0].as_obj() as usize].native = Some(Native::ApplicationZip);
        return Ok(JValue::Null);
    }
    let bytes = private_files::read(vm, &path, LIMIT)?;
    if archive(&bytes).is_none() {
        return Err(ioe(vm, "invalid or oversized ZIP directory"));
    }
    let id = a[0].as_obj();
    vm.arena.objects[id as usize].native = Some(Native::ZipFile(Rc::new(bytes)));
    vm.arena.update_payload_size(id);
    Ok(JValue::Null)
}
enum Snapshot {
    Private(Rc<Vec<u8>>),
    Application(crate::archive::PackageSnapshot),
}
impl std::ops::Deref for Snapshot {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        match self {
            Self::Private(bytes) => bytes,
            Self::Application(bytes) => bytes.as_ref(),
        }
    }
}

fn snapshot(vm: &mut Vm, v: JValue) -> Result<Snapshot, NatErr> {
    match payload(vm, v) {
        Some(Native::ZipFile(data)) => Ok(Snapshot::Private(data.clone())),
        Some(Native::ApplicationZip) => vm
            .resources
            .application
            .as_ref()
            .map(|(_, data)| Snapshot::Application(data.clone()))
            .ok_or_else(|| ioe(vm, "application archive unavailable")),
        _ => Err(ioe(vm, "ZIP file is closed")),
    }
}
fn entry(vm: &mut Vm, a: &[JValue]) -> R {
    let bytes = snapshot(vm, a[0])?;
    let mut zip = archive(&bytes).ok_or_else(|| ioe(vm, "invalid ZIP"))?;
    let mut name = jstr(vm, a[1])?;
    if zip.index_for_name(&name).is_none() {
        if name.ends_with('/') {
            return Ok(JValue::Null);
        }
        name.push('/');
        if zip.index_for_name(&name).is_none() {
            return Ok(JValue::Null);
        }
    }
    let file = zip
        .by_name(&name)
        .map_err(|_| ioe(vm, "unreadable ZIP entry"))?;
    let size = i64::try_from(file.size()).map_err(|_| ioe(vm, "invalid ZIP size"))?;
    alloc(vm, ENTRY, Native::ZipEntry { name, size })
}
fn stream(vm: &mut Vm, a: &[JValue]) -> R {
    let bytes = snapshot(vm, a[0])?;
    let mut zip = archive(&bytes).ok_or_else(|| ioe(vm, "invalid ZIP"))?;
    require_payload!(vm, a[1] => Native::ZipEntry { name, .. });
    let Some(index) = zip.index_for_name(name) else {
        return Ok(JValue::Null);
    };
    let mut file = zip
        .by_index(index)
        .map_err(|_| ioe(vm, "unreadable ZIP entry"))?;
    if file.size() > LIMIT as u64 {
        return Err(ioe(vm, "ZIP entry too large"));
    }
    let length = file.size() as usize;
    vm.execution
        .check_exact_allocation(length)
        .map_err(nat_fatal)?;
    let mut data = vec![0; length];
    for chunk in data.chunks_mut(65536) {
        vm.check_coroutine_deadlines()?;
        file.read_exact(chunk)
            .map_err(|_| ioe(vm, "truncated ZIP entry"))?;
    }
    if !matches!(file.read(&mut [0]), Ok(0)) {
        return Err(ioe(vm, "invalid ZIP entry"));
    }
    byte_input(vm, data.into())
}
fn close(vm: &mut Vm, a: &[JValue]) -> R {
    let id = a[0].as_obj();
    vm.arena.objects[id as usize].native = Some(Native::Opaque);
    vm.arena.update_payload_size(id);
    Ok(JValue::Null)
}
pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    [ZIP]
        instance "<init>" ["(Ljava/io/File;)V", "(Ljava/lang/String;)V"] => init;
        instance "getEntry" "(Ljava/lang/String;)Ljava/util/zip/ZipEntry;" => entry;
        instance "getInputStream" "(Ljava/util/zip/ZipEntry;)Ljava/io/InputStream;" => stream;
        instance "close" "()V" => close;
};

#[test]
fn archive_stream_is_independent_and_closed_archives_reject_reads() {
    use std::io::Write;
    let mut context = crate::Context::new_with(&crate::test_fixture(), Default::default()).unwrap();
    let root = context.vm().cache_root_path().to_owned();
    std::fs::create_dir_all(&root).unwrap();
    context.set_private_files_directory(&root).unwrap();
    let vm = context.vm();
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    writer
        .start_file("nested/test", zip::write::SimpleFileOptions::default())
        .unwrap();
    writer.write_all(b"ABC").unwrap();
    let path = format!("{root}/file.zip");
    std::fs::write(&path, writer.finish().unwrap().into_inner()).unwrap();
    let zip = alloc(vm, ZIP, Native::Opaque).unwrap();
    let file = vm.alloc_string(&path);
    init(vm, &[zip, file]).unwrap();
    let missing = vm.alloc_string("no");
    assert_eq!(entry(vm, &[zip, missing]).unwrap(), JValue::Null);
    let name = vm.alloc_string("nested/test");
    let found = entry(vm, &[zip, name]).unwrap();
    let reader = stream(vm, &[zip, found]).unwrap();
    assert_eq!(
        inv_virt(vm, reader, "read", "()I", &[]).unwrap(),
        JValue::Int(65)
    );
    close(vm, &[zip]).unwrap();
    assert!(entry(vm, &[zip, name]).is_err());
    std::fs::remove_file(path).unwrap();
}

#[test]
fn application_code_source_is_read_only_scoped_and_zip_accessible() {
    use std::io::Write;
    let dex = crate::test_fixture();
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    writer.start_file("classes.dex", options).unwrap();
    writer.write_all(&dex).unwrap();
    writer.start_file("assets/book.txt", options).unwrap();
    writer.write_all(b"Book").unwrap();
    let data = writer.finish().unwrap().into_inner();
    let mut ctx = crate::Context::new(&data).unwrap();
    let vm = ctx.vm();
    let dex = &vm.dexes[0];
    let desc = dex.type_descriptor(dex.classes[0].class_idx).to_string();
    let class = vm.ensure_class_by_desc(&desc).unwrap();
    let object = vm.class_obj(class).unwrap();
    let domain = vm
        .invoke_virtual_args(
            object,
            "getProtectionDomain",
            "()Ljava/security/ProtectionDomain;",
            vec![],
        )
        .unwrap();
    let source = vm
        .invoke_virtual_args(
            domain,
            "getCodeSource",
            "()Ljava/security/CodeSource;",
            vec![],
        )
        .unwrap();
    let location = vm
        .invoke_virtual_args(source, "getLocation", "()Ljava/net/URL;", vec![])
        .unwrap();
    let path = vm
        .invoke_virtual_args(location, "getPath", "()Ljava/lang/String;", vec![])
        .unwrap();
    assert_eq!(jstr(vm, path).unwrap(), crate::archive::APPLICATION_PATH);
    let zip = alloc(vm, ZIP, Native::Opaque).unwrap();
    init(vm, &[zip, path]).unwrap();
    assert!(matches!(payload(vm, zip), Some(Native::ApplicationZip)));
    vm.gc(&[zip.as_obj()]);
    let name = vm.alloc_string("assets/book.txt");
    let found = entry(vm, &[zip, name]).unwrap();
    assert_eq!(
        inv_virt(vm, found, "getSize", "()J", &[]).unwrap(),
        JValue::Long(4)
    );
    let input = stream(vm, &[zip, found]).unwrap();
    close(vm, &[zip]).unwrap();
    assert_eq!(
        inv_virt(vm, input, "read", "()I", &[]).unwrap(),
        JValue::Int(66)
    );
    assert_eq!(vm.application_bytes(data.len()).unwrap(), data);
    assert!(vm.application_bytes(1).is_err());
    assert!(private_files::write(vm, crate::archive::APPLICATION_PATH, 0, || Ok(())).is_err());
    let builtin = vm.ensure_class_by_desc("Ljava/lang/Object;").unwrap();
    let object = vm.class_obj(builtin).unwrap();
    let domain = vm
        .invoke_virtual_args(
            object,
            "getProtectionDomain",
            "()Ljava/security/ProtectionDomain;",
            vec![],
        )
        .unwrap();
    assert!(vm
        .invoke_virtual_args(
            domain,
            "getCodeSource",
            "()Ljava/security/CodeSource;",
            vec![]
        )
        .unwrap()
        .is_null_ref());
}
