//! Package-private file operations. Never expose a host file descriptor to a guest.
use super::byte_array_input_stream as input;
use crate::permission::{resolved_path, FilesystemPermission, Permission};
use crate::vm::native::*;
use std::fs;
use std::io::Write;
use std::path::Path;

const LIMIT: usize = 8 * 1024 * 1024;
const FILE: &str = "Ljava/io/File;";
const FILES: &str = "Lkotlin/io/FilesKt;";
const INPUT: &str = "Ljava/io/FileInputStream;";
const OUTPUT: &str = "Ljava/io/FileOutputStream;";
const DESCRIPTOR: &str = "Ljava/io/FileDescriptor;";

fn path(vm: &mut Vm, value: JValue) -> Result<String, NatErr> {
    require_payload!(vm, value => Native::File { path });
    Ok(path.clone())
}

fn name_without_extension(vm: &mut Vm, args: &[JValue]) -> R {
    let path = path(vm, args[0])?;
    let name = path
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or_default();
    // Kotlin strips the final dot and suffix even for a leading dot.
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    Ok(new_str(vm, stem))
}

fn readable(vm: &mut Vm, path: &str) -> Result<(), NatErr> {
    check_native_permission(
        vm,
        &Permission::Filesystem(FilesystemPermission::ReadPath(path.into())),
    )
}

fn uri(vm: &mut Vm, a: &[JValue]) -> R {
    require_payload!(vm, a[1] => Native::URI(uri));
    let Some((scheme, raw)) = uri.split_once(':') else {
        return Err(iae(vm, "not a file URI"));
    };
    let raw = raw.strip_prefix("//").unwrap_or(raw);
    if !scheme.eq_ignore_ascii_case("file") || !raw.starts_with('/') || raw.contains(['?', '#']) {
        return Err(iae(vm, "absolute local file URI required"));
    }
    let decoded = crate::vm::native::android::percent_decode(raw);
    if decoded.contains('\0') {
        return Err(iae(vm, "invalid file path"));
    }
    vm.arena.objects[a[0].as_obj() as usize].native = Some(Native::File { path: decoded });
    Ok(JValue::Null)
}

fn canonical(vm: &mut Vm, a: &[JValue]) -> R {
    let path = path(vm, a[0])?;
    if vm.resources.application_file(&path).is_some() {
        return Ok(a[0]);
    }
    readable(vm, &path)?;
    alloc(
        vm,
        FILE,
        Native::File {
            path: resolved_path(&path).to_string_lossy().into_owned(),
        },
    )
}

fn open(vm: &mut Vm, a: &[JValue]) -> R {
    let path = path(vm, a[1])?;
    let bytes = private_files::read(vm, &path, LIMIT)?;
    let id = a[0].as_obj();
    vm.arena.objects[id as usize].native = Some(Native::ByteArrayInputStream {
        bytes: bytes.into(),
        pos: 0,
    });
    vm.arena.update_payload_size(id);
    Ok(JValue::Null)
}

fn close(vm: &mut Vm, a: &[JValue]) -> R {
    let id = a[0].as_obj();
    vm.arena.objects[id as usize].native = Some(Native::Opaque);
    vm.arena.update_payload_size(id);
    Ok(JValue::Null)
}

fn descriptor(vm: &mut Vm, a: &[JValue]) -> R {
    alloc(vm, DESCRIPTOR, Native::List(vec![a[0]]))
}

fn sync(vm: &mut Vm, a: &[JValue]) -> R {
    let Some(Native::List(values)) = payload(vm, a[0]) else {
        return Err(ioe(vm, "invalid descriptor"));
    };
    let Some(&stream) = values.first() else {
        return Err(ioe(vm, "invalid descriptor"));
    };
    let Some(Native::OkioSink {
        path,
        closed: false,
        ..
    }) = payload(vm, stream)
    else {
        return Err(ioe(vm, "closed descriptor"));
    };
    let path = path.clone();
    crate::vm::native::android::file_output_stream_flush(vm, &[stream])?;
    private_files::write(vm, &path, 0, || {
        fs::OpenOptions::new().write(true).open(&path)?.sync_all()
    })?
    .map_err(|e| ioe(vm, e.to_string()))?;
    Ok(JValue::Null)
}

fn read(vm: &mut Vm, a: &[JValue]) -> R {
    let path = path(vm, a[0])?;
    let bytes = private_files::read(vm, &path, LIMIT)?;
    byte_array(vm, bytes)
}

fn write(vm: &mut Vm, a: &[JValue]) -> R {
    let path = path(vm, a[0])?;
    require_payload!(vm, a[1] => Native::Array(ArrayData::Byte(data)));
    if data.len() > LIMIT {
        return Err(ioe(vm, "file too large"));
    }
    vm.execution
        .check_exact_allocation(data.len())
        .map_err(nat_fatal)?;
    let bytes = bytes_of(vm, a[1]).ok_or_else(|| npe(vm))?;
    private_files::write(vm, &path, bytes.len() as u64, || fs::write(&path, bytes))?
        .map_err(|e| ioe(vm, e.to_string()))?;
    Ok(JValue::Null)
}

fn copy(vm: &mut Vm, a: &[JValue]) -> R {
    let source = path(vm, a[0])?;
    let target = path(vm, a[1])?;
    let mask = a[4].as_int();
    let overwrite = mask & 2 == 0 && a[2].as_int() != 0;
    let size = if mask & 4 != 0 { 8192 } else { a[3].as_int() };
    if size <= 0 {
        return Err(iae(vm, "invalid buffer size"));
    }
    readable(vm, &source)?;
    let meta = fs::metadata(&source).map_err(|e| fnf(vm, e.to_string()))?;
    let data = if meta.is_dir() {
        None
    } else {
        Some(private_files::read(vm, &source, LIMIT)?)
    };
    private_files::write(
        vm,
        &target,
        data.as_ref().map_or(0, |v| v.len() as u64),
        || {
            if resolved_path(&source) == resolved_path(&target) {
                return Err(std::io::Error::other("same file"));
            }
            if overwrite && fs::symlink_metadata(&target).is_ok() {
                fs::remove_file(&target).or_else(|_| fs::remove_dir(&target))?;
            }
            if let Some(parent) = Path::new(&target).parent() {
                fs::create_dir_all(parent)?;
            }
            if let Some(bytes) = data {
                let mut file = fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&target)?;
                for chunk in bytes.chunks(size as usize) {
                    file.write_all(chunk)?;
                }
                Ok(())
            } else {
                fs::create_dir(&target)
            }
        },
    )?
    .map_err(|e| ioe(vm, e.to_string()))?;
    Ok(a[1])
}

fn delete_tree(vm: &mut Vm, a: &[JValue]) -> R {
    let path = path(vm, a[0])?;
    readable(vm, &path)?;
    let target = resolved_path(&path);
    // Never delete the embedding host's root, follow a symlink outside it,
    // or perform recursive operations in an unrestricted host environment.
    let cache = resolved_path(vm.cache_root_path());
    if !std::iter::once(cache)
        .chain(vm.private_files_root.as_deref().map(resolved_path))
        .any(|base| target != base && target.starts_with(base))
    {
        return Ok(JValue::Int(0));
    }
    let removed = private_files::write(vm, &path, 0, || match fs::symlink_metadata(&path) {
        Ok(meta) if meta.is_dir() => fs::remove_dir_all(&path),
        Ok(_) => fs::remove_file(&path),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    })?;
    Ok(JValue::Int(removed.is_ok() as i32))
}

// The private directory is the only mutable mount. Never change permissions
// on the package, host directories, symlinks, or files with other hard links.
#[cfg(unix)]
fn set_access<const MASK: u32>(vm: &mut Vm, a: &[JValue]) -> R {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let name = path(vm, a[0])?;
    if name == crate::archive::APPLICATION_PATH {
        return Ok(JValue::Int(0));
    }
    let Some(root) = vm.private_files_root.as_deref().map(resolved_path) else {
        return Ok(JValue::Int(0));
    };
    let grant = a[1].as_int() != 0;
    let owner_only = a.get(2).is_none_or(|value| value.as_int() != 0);
    let result = private_files::write(vm, &name, 0, || {
        let expected = fs::symlink_metadata(&name)?;
        if !expected.is_file() || expected.nlink() != 1 || !resolved_path(&name).starts_with(&root)
        {
            return Ok(false);
        }
        let file =
            fs::File::open(&name).or_else(|_| fs::OpenOptions::new().write(true).open(&name))?;
        let actual = file.metadata()?;
        if expected.dev() != actual.dev() || expected.ino() != actual.ino() || actual.nlink() != 1 {
            return Ok(false);
        }
        let original = actual.permissions().mode() & 0o777;
        // A guest cannot grant access to other host principals. Clearing
        // access for everyone is safe and honours the two-argument overload.
        let mask = if owner_only || grant {
            MASK
        } else {
            MASK | (MASK >> 3) | (MASK >> 6)
        };
        let mode = if grant {
            original | mask
        } else {
            original & !mask
        };
        file.set_permissions(fs::Permissions::from_mode(mode))?;
        Ok(true)
    })?;
    Ok(JValue::Int(result.unwrap_or(false).into()))
}

#[cfg(unix)]
fn can_access<const MASK: u32>(vm: &mut Vm, a: &[JValue]) -> R {
    use std::os::unix::fs::PermissionsExt;
    let name = path(vm, a[0])?;
    if vm.resources.application_file(&name).is_some() {
        return Ok(JValue::Int((MASK == 0o400).into()));
    }
    let grant = if MASK == 0o200 {
        FilesystemPermission::WritePath(name.clone())
    } else {
        FilesystemPermission::ReadPath(name.clone())
    };
    check_native_permission(vm, &Permission::Filesystem(grant))?;
    let allowed = fs::metadata(&name).is_ok_and(|info| info.permissions().mode() & MASK != 0);
    Ok(JValue::Int(allowed.into()))
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    [FILE]
        #[cfg(unix)]
        instance "canRead" "()Z" => can_access::<0o400>;
        #[cfg(unix)]
        instance "setReadable" "(Z)Z" => set_access::<0o400>;
        #[cfg(unix)]
        instance "setReadable" "(ZZ)Z" => set_access::<0o400>;
        #[cfg(unix)]
        instance "canWrite" "()Z" => can_access::<0o200>;
        #[cfg(unix)]
        instance "setReadOnly" "()Z" => |vm, a| {
            set_access::<0o200>(vm, &[a[0], JValue::Int(0), JValue::Int(0)])
        };
        #[cfg(unix)]
        instance "setWritable" "(Z)Z" => set_access::<0o200>;
        #[cfg(unix)]
        instance "setWritable" "(ZZ)Z" => set_access::<0o200>;
        #[cfg(unix)]
        instance "canExecute" "()Z" => can_access::<0o100>;
        #[cfg(unix)]
        instance "setExecutable" "(Z)Z" => set_access::<0o100>;
        #[cfg(unix)]
        instance "setExecutable" "(ZZ)Z" => set_access::<0o100>;
        instance "<init>" "(Ljava/net/URI;)V" => uri;
        instance "getCanonicalFile" "()Ljava/io/File;" => canonical;
        instance "isAbsolute" "()Z" => |vm, a| Ok(JValue::Int(
            Path::new(&path(vm, a[0])?).is_absolute() as i32
        ));
    [INPUT]
        instance "<init>" "(Ljava/io/File;)V" => open;
        instance "read" "()I" => input::bais_read;
        instance "read" "([B)I" => input::bais_read_all_buf;
        instance "read" "([BII)I" => input::bais_read_buf;
        instance "available" "()I" => input::bais_available;
        instance "skip" "(J)J" => input::bais_skip;
        instance "close" "()V" => close;
    [OUTPUT]
        instance "<init>" "(Ljava/io/File;Z)V" => crate::vm::native::android::file_output_stream_init;
        instance "getFD" "()Ljava/io/FileDescriptor;" => descriptor;
    [DESCRIPTOR] instance "sync" "()V" => sync;
    [FILES]
        static "getNameWithoutExtension" "(Ljava/io/File;)Ljava/lang/String;" => name_without_extension;
        static "writeBytes" "(Ljava/io/File;[B)V" => write;
        static "readBytes" "(Ljava/io/File;)[B" => read;
        static "copyTo$default" "(Ljava/io/File;Ljava/io/File;ZIILjava/lang/Object;)Ljava/io/File;" => copy;
        static "deleteRecursively" "(Ljava/io/File;)Z" => delete_tree;
};

#[test]
fn kotlin_file_stem_is_lexical_and_strips_only_the_last_suffix() {
    let mut context = crate::Context::new(&crate::test_fixture()).unwrap();
    let vm = context.vm();
    for (name, expected) in [
        ("dir.v2/plugin.en.cs3", "plugin.en"),
        ("dir.v2/日本語", "日本語"),
        (".hidden", ""),
        ("file.", "file"),
        ("/", ""),
    ] {
        let file = alloc(vm, FILE, Native::File { path: name.into() }).unwrap();
        let stem = vm
            .invoke_static(
                FILES,
                "getNameWithoutExtension",
                "(Ljava/io/File;)Ljava/lang/String;",
                vec![file],
            )
            .unwrap();
        assert_eq!(peek_str(vm, stem), Some(expected));
    }
}

#[test]
fn copy_append_sync_and_delete_respect_package_boundary() {
    let mut context = crate::Context::new_with(&crate::test_fixture(), Default::default()).unwrap();
    let root = context.vm().cache_root_path().to_owned();
    std::fs::create_dir_all(&root).unwrap();
    context.set_private_files_directory(&root).unwrap();
    let vm = context.vm();
    let file = |vm: &mut Vm, name: &str| {
        alloc(
            vm,
            FILE,
            Native::File {
                path: format!("{root}/{name}"),
            },
        )
        .unwrap()
    };
    let source = file(vm, "original");
    let dest = file(vm, "nested/target");
    let bytes = alloc_arr(vm, "B", 3, || ArrayData::Byte(vec![0, -1, 1])).unwrap();
    write(vm, &[source, bytes]).unwrap();
    let args = [
        source,
        dest,
        JValue::Int(0),
        JValue::Int(0),
        JValue::Int(6),
        JValue::Null,
    ];
    let copied = vm
        .invoke_static(
            FILES,
            "copyTo$default",
            "(Ljava/io/File;Ljava/io/File;ZIILjava/lang/Object;)Ljava/io/File;",
            args.to_vec(),
        )
        .unwrap();
    assert_eq!(dest, copied);
    assert!(copy(vm, &args).is_err());
    let out = alloc(vm, OUTPUT, Native::Opaque).unwrap();
    inv_virt(
        vm,
        out,
        "<init>",
        "(Ljava/io/File;Z)V",
        &[dest, JValue::Int(1)],
    )
    .unwrap();
    inv_virt(vm, out, "write", "([B)V", &[bytes]).unwrap();
    let fd = inv_virt(vm, out, "getFD", "()Ljava/io/FileDescriptor;", &[]).unwrap();
    inv_virt(vm, fd, "sync", "()V", &[]).unwrap();
    assert_eq!(
        fs::read(format!("{root}/nested/target")).unwrap(),
        [0, 255, 1, 0, 255, 1]
    );
    inv_virt(vm, out, "close", "()V", &[]).unwrap();
    assert!(sync(vm, &[fd]).is_err());
    let input = alloc(vm, INPUT, Native::Opaque).unwrap();
    inv_virt(vm, input, "<init>", "(Ljava/io/File;)V", &[dest]).unwrap();
    assert_eq!(
        inv_virt(vm, input, "available", "()I", &[]).unwrap(),
        JValue::Int(6)
    );
    let dir = file(vm, "nested");
    let base = file(vm, "");
    assert_eq!(delete_tree(vm, &[base]).unwrap(), JValue::Int(0));
    assert_eq!(delete_tree(vm, &[dir]).unwrap(), JValue::Int(1));
    assert!(!Path::new(&format!("{root}/nested")).exists());
    let original = read(vm, &[source]).unwrap();
    assert_eq!(bytes_of(vm, original).unwrap(), [0, 255, 1]);
    fs::remove_file(format!("{root}/original")).unwrap();
}

#[test]
#[cfg(unix)]
fn private_mode_changes_are_reversible_and_never_cross_mounts() {
    use std::os::unix::fs::{symlink, PermissionsExt};
    let mut context = crate::Context::new(&crate::test_fixture()).unwrap();
    let root = context.vm().cache_root_path().to_owned();
    fs::create_dir_all(&root).unwrap();
    context.set_private_files_directory(&root).unwrap();
    let vm = context.vm();
    let name = format!("{root}/mode-test");
    fs::write(&name, b"private").unwrap();
    fs::set_permissions(&name, fs::Permissions::from_mode(0o600)).unwrap();
    let file = alloc(vm, FILE, Native::File { path: name.clone() }).unwrap();
    for (setter, getter, bit, grant) in [
        ("setExecutable", "canExecute", 0o100, true),
        ("setWritable", "canWrite", 0o200, false),
        ("setReadable", "canRead", 0o400, false),
    ] {
        for flag in [grant, !grant] {
            let yes = vm
                .invoke_virtual_args(
                    file,
                    setter,
                    "(ZZ)Z",
                    vec![JValue::Int(flag.into()), JValue::Int(1)],
                )
                .unwrap();
            assert_eq!(yes, JValue::Int(1));
            assert_eq!(
                vm.invoke_virtual_args(file, getter, "()Z", vec![]).unwrap(),
                JValue::Int(flag.into())
            );
            assert_eq!(
                fs::metadata(&name).unwrap().permissions().mode() & bit != 0,
                flag
            );
        }
    }
    fs::set_permissions(&name, fs::Permissions::from_mode(0o622)).unwrap();
    let read_only = |vm: &mut Vm, target| {
        vm.invoke_virtual_args(target, "setReadOnly", "()Z", vec![])
            .unwrap()
    };
    assert_eq!(read_only(vm, file), JValue::Int(1));
    assert_eq!(
        fs::metadata(&name).unwrap().permissions().mode() & 0o777,
        0o400
    );
    assert_eq!(
        vm.invoke_virtual_args(file, "canWrite", "()Z", vec![])
            .unwrap(),
        JValue::Int(0)
    );
    assert_eq!(
        vm.invoke_virtual_args(file, "setWritable", "(Z)Z", vec![JValue::Int(1)])
            .unwrap(),
        JValue::Int(1)
    );
    let link = format!("{name}.link");
    symlink(&name, &link).unwrap();
    let alias = alloc(vm, FILE, Native::File { path: link.clone() }).unwrap();
    assert_eq!(
        set_access::<0o100>(vm, &[alias, JValue::Int(1)]).unwrap(),
        JValue::Int(0)
    );
    assert_eq!(read_only(vm, alias), JValue::Int(0));
    fs::remove_file(&link).unwrap();
    fs::hard_link(&name, &link).unwrap();
    assert_eq!(
        set_access::<0o100>(vm, &[file, JValue::Int(1)]).unwrap(),
        JValue::Int(0)
    );
    assert_eq!(
        fs::metadata(&name).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let package = alloc(
        vm,
        FILE,
        Native::File {
            path: crate::archive::APPLICATION_PATH.into(),
        },
    )
    .unwrap();
    assert_eq!(
        set_access::<0o200>(vm, &[package, JValue::Int(1)]).unwrap(),
        JValue::Int(0)
    );
    assert_eq!(read_only(vm, package), JValue::Int(0));
    assert_eq!(read_only(vm, file), JValue::Int(0));
    fs::remove_file(link).unwrap();
    fs::remove_file(name).unwrap();
}
