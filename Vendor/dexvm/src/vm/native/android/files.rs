//! Java File and file stream operations under the configured host permissions.

use super::*;
use crate::permission::{FilesystemPermission, Permission};

pub(super) fn file_path(vm: &mut Vm, arg: JValue) -> Result<String, NatErr> {
    require_payload!(vm, arg => Native::File { path });
    Ok(path.clone())
}

pub(crate) fn file_init_string(vm: &mut Vm, args: &[JValue]) -> R {
    let path = jstr(vm, args[1])?;
    require_payload!(mut vm, args[0] => Native::File { path: dst });
    *dst = path;
    Ok(JValue::Null)
}

pub(crate) fn file_init_parent_string(vm: &mut Vm, args: &[JValue]) -> R {
    let parent = file_path(vm, args[1])?;
    let child = jstr(vm, args[2])?;
    let path = std::path::PathBuf::from(parent)
        .join(child)
        .to_string_lossy()
        .into_owned();
    require_payload!(mut vm, args[0] => Native::File { path: dst });
    *dst = path;
    Ok(JValue::Null)
}

pub(crate) fn file_init_parent_strings(vm: &mut Vm, args: &[JValue]) -> R {
    let parent = jstr(vm, args[1])?;
    let child = jstr(vm, args[2])?;
    let path = std::path::PathBuf::from(parent)
        .join(child)
        .to_string_lossy()
        .into_owned();
    require_payload!(mut vm, args[0] => Native::File { path: dst });
    *dst = path;
    Ok(JValue::Null)
}

fn check_file_read(vm: &mut Vm, path: &str) -> Result<(), NatErr> {
    check_native_permission(
        vm,
        &Permission::Filesystem(FilesystemPermission::ReadPath(path.to_owned())),
    )
}

pub(super) fn check_file_write(vm: &mut Vm, path: &str) -> Result<(), NatErr> {
    check_native_permission(
        vm,
        &Permission::Filesystem(FilesystemPermission::WritePath(path.to_owned())),
    )
}

/// `FileOutputStream(File)`: permission-checked, truncates/creates the file
/// immediately (matching real semantics), then buffers writes the same way
/// okio's file sink does — reusing its `flush`/`close` natives.
pub(crate) fn file_output_stream_init(vm: &mut Vm, args: &[JValue]) -> R {
    let path = file_path(vm, args[1])?;
    let append = args.get(2).is_some_and(|flag| flag.as_int() != 0);
    private_files::write(vm, &path, 0, || {
        std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(!append)
            .open(&path)
    })?
    .map_err(|e| fnf(vm, e.to_string()))?;
    let JValue::Obj(id) = args[0] else {
        return Err(npe(vm));
    };
    vm.arena.objects[id as usize].native = Some(Native::OkioSink {
        path,
        bytes: Vec::new(),
        closed: false,
    });
    Ok(JValue::Null)
}

/// `FileOutputStream.flush()`: appends whatever hasn't been written yet.
pub(crate) fn file_output_stream_flush(vm: &mut Vm, args: &[JValue]) -> R {
    okio::flush_sink(vm, args[0], false)?;
    Ok(JValue::Null)
}

/// `FileOutputStream.close()`: flush, then mark closed.
pub(crate) fn file_output_stream_close(vm: &mut Vm, args: &[JValue]) -> R {
    file_output_stream_flush(vm, args)?;
    if let Some(Native::OkioSink { closed, .. }) = payload_mut(vm, args[0]) {
        *closed = true;
    }
    Ok(JValue::Null)
}

/// `File.listFiles() -> File[]`: real directory listing.
pub(crate) fn file_list_files(vm: &mut Vm, args: &[JValue]) -> R {
    let path = file_path(vm, args[0])?;
    if vm.resources.application_file(&path).is_some() {
        return Ok(JValue::Null);
    }
    check_file_read(vm, &path)?;
    let Ok(entries) = std::fs::read_dir(&path) else {
        return Ok(JValue::Null);
    };
    let mut items = Vec::new();
    for entry in entries.flatten() {
        let p = entry.path().to_string_lossy().into_owned();
        let file = alloc(vm, "Ljava/io/File;", Native::File { path: p })?;
        if let Some(&filter) = args.get(1).filter(|v| !v.is_null_ref()) {
            if inv_virt(vm, filter, "accept", "(Ljava/io/File;)Z", &[file])?.as_int() == 0 {
                continue;
            }
        }
        items.push(file);
    }
    object_array(vm, "Ljava/io/File;", items)
}

/// `File.mkdirs() -> boolean`: really creates the directory tree.
pub(crate) fn file_mkdirs(vm: &mut Vm, args: &[JValue]) -> R {
    let path = file_path(vm, args[0])?;
    Ok(JValue::Int(i32::from(
        private_files::write(vm, &path, 0, || std::fs::create_dir_all(&path))?.is_ok(),
    )))
}

/// `File.exists() -> boolean`: real filesystem check.
pub(crate) fn file_exists(vm: &mut Vm, args: &[JValue]) -> R {
    let path = file_path(vm, args[0])?;
    if vm.resources.application_file(&path).is_some() {
        return Ok(JValue::Int(1));
    }
    check_file_read(vm, &path)?;
    Ok(JValue::Int(i32::from(std::fs::metadata(&path).is_ok())))
}

pub(crate) fn file_set_last_modified(vm: &mut Vm, args: &[JValue]) -> R {
    let path = file_path(vm, args[0])?;
    let millis =
        u64::try_from(args[1].as_long()).map_err(|_| iae(vm, "negative modification time"))?;
    if vm.resources.application_file(&path).is_some() {
        return Ok(JValue::Int(0));
    }
    let Some(time) = std::time::UNIX_EPOCH.checked_add(std::time::Duration::from_millis(millis))
    else {
        return Ok(JValue::Int(0));
    };
    let result = private_files::write(vm, &path, 0, || {
        std::fs::File::open(&path)?.set_modified(time)
    })?;
    Ok(JValue::Int(i32::from(result.is_ok())))
}

/// `File.lastModified() -> long`: real mtime in epoch millis (0 when the
/// file is missing, exactly like the JVM).
pub(crate) fn file_last_modified(vm: &mut Vm, args: &[JValue]) -> R {
    let path = file_path(vm, args[0])?;
    if vm.resources.application_file(&path).is_some() {
        return Ok(JValue::Long(0));
    }
    check_file_read(vm, &path)?;
    let millis = std::fs::metadata(&path)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| {
            t.duration_since(std::time::UNIX_EPOCH)
                .ok()
                .map(|d| i64::try_from(d.as_millis()).unwrap_or(0))
        })
        .unwrap_or(0);
    Ok(JValue::Long(millis))
}

/// `File.length() -> long`: real size in bytes (0 when missing).
pub(crate) fn file_length(vm: &mut Vm, args: &[JValue]) -> R {
    let path = file_path(vm, args[0])?;
    if let Some(file) = vm.resources.application_file(&path) {
        return Ok(JValue::Long(file.as_ref().len() as i64));
    }
    check_file_read(vm, &path)?;
    let len = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    Ok(JValue::Long(len as i64))
}

/// `File.isDirectory() -> boolean`: real check.
pub(crate) fn file_is_directory(vm: &mut Vm, args: &[JValue]) -> R {
    let path = file_path(vm, args[0])?;
    if vm.resources.application_file(&path).is_some() {
        return Ok(JValue::Int(0));
    }
    check_file_read(vm, &path)?;
    Ok(JValue::Int(i32::from(
        std::fs::metadata(&path)
            .map(|m| m.is_dir())
            .unwrap_or(false),
    )))
}

pub(crate) fn file_is_file(vm: &mut Vm, args: &[JValue]) -> R {
    let path = file_path(vm, args[0])?;
    if vm.resources.application_file(&path).is_some() {
        return Ok(JValue::Int(1));
    }
    check_file_read(vm, &path)?;
    Ok(JValue::Int(i32::from(
        std::fs::metadata(path).is_ok_and(|m| m.is_file()),
    )))
}

pub(crate) fn file_create_new_file(vm: &mut Vm, args: &[JValue]) -> R {
    let path = file_path(vm, args[0])?;
    if vm.resources.application_file(&path).is_some() {
        return Ok(JValue::Int(0));
    }
    match private_files::write(vm, &path, 0, || {
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
    })? {
        Ok(_) => Ok(JValue::Int(1)),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(JValue::Int(0)),
        Err(e) => Err(fnf(vm, e.to_string())),
    }
}

/// `File.delete() -> boolean`: really removes the file or empty directory.
pub(crate) fn file_delete(vm: &mut Vm, args: &[JValue]) -> R {
    let path = file_path(vm, args[0])?;
    if vm.resources.application_file(&path).is_some() {
        return Ok(JValue::Int(0));
    }
    check_file_write(vm, &path)?;
    Ok(JValue::Int(i32::from(
        std::fs::remove_file(&path)
            .or_else(|_| std::fs::remove_dir(&path))
            .is_ok(),
    )))
}

/// `File.getAbsolutePath() -> String` / `File.getPath()`: the real path.
pub(crate) fn file_get_path(vm: &mut Vm, args: &[JValue]) -> R {
    let path = file_path(vm, args[0])?;
    Ok(new_str(vm, &path))
}

pub(crate) fn file_get_absolute_path(vm: &mut Vm, args: &[JValue]) -> R {
    let path = std::path::PathBuf::from(file_path(vm, args[0])?);
    let absolute = if path.is_absolute() {
        path
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| std::path::PathBuf::from("/"))
            .join(path)
    };
    Ok(new_str(vm, &absolute.to_string_lossy()))
}

pub(crate) fn file_get_canonical_path(vm: &mut Vm, args: &[JValue]) -> R {
    let path = file_path(vm, args[0])?;
    if vm.resources.application_file(&path).is_some() {
        return Ok(new_str(vm, &path));
    }
    check_file_read(vm, &path)?;
    let canonical = std::fs::canonicalize(&path).map_err(|e| ioe(vm, e.to_string()))?;
    Ok(new_str(vm, &canonical.to_string_lossy()))
}

pub(crate) fn file_get_name(vm: &mut Vm, args: &[JValue]) -> R {
    let path = file_path(vm, args[0])?;
    let name = std::path::Path::new(&path)
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    Ok(new_str(vm, &name))
}

pub(crate) fn file_get_parent(vm: &mut Vm, args: &[JValue]) -> R {
    let path = file_path(vm, args[0])?;
    let Some(parent) = std::path::Path::new(&path).parent() else {
        return Ok(JValue::Null);
    };
    Ok(new_str(vm, &parent.to_string_lossy()))
}

pub(crate) fn file_get_parent_file(vm: &mut Vm, args: &[JValue]) -> R {
    let path = file_path(vm, args[0])?;
    let Some(parent) = std::path::Path::new(&path).parent() else {
        return Ok(JValue::Null);
    };
    alloc(
        vm,
        "Ljava/io/File;",
        Native::File {
            path: parent.to_string_lossy().into_owned(),
        },
    )
}

/// `File.createTempFile(prefix, suffix, directory) -> File`: creates a
/// unique real file next to the given directory.
pub(crate) fn file_create_temp_file(vm: &mut Vm, args: &[JValue]) -> R {
    let prefix = jstr(vm, args[0]).unwrap_or_default();
    let suffix = jstr(vm, args[1]).unwrap_or_default();
    let dir = file_path(vm, args[2])?;
    tempfile_in(vm, &dir, &prefix, &suffix)
}

/// `File.createTempFile(prefix, suffix) -> File`: 2-arg overload, using the
/// process's system temp directory.
pub(crate) fn file_create_temp_file_default_dir(vm: &mut Vm, args: &[JValue]) -> R {
    let prefix = jstr(vm, args[0]).unwrap_or_default();
    let suffix = jstr(vm, args[1]).unwrap_or_default();
    let dir = vm
        .private_files_root
        .clone()
        .unwrap_or_else(|| std::env::temp_dir().to_string_lossy().into_owned());
    tempfile_in(vm, &dir, &prefix, &suffix)
}

/// `File.renameTo(File) -> boolean`: real rename across the same filesystem.
pub(crate) fn file_rename_to(vm: &mut Vm, args: &[JValue]) -> R {
    let from = file_path(vm, args[0])?;
    let to = file_path(vm, args[1])?;
    if vm.resources.application_file(&from).is_some()
        || vm.resources.application_file(&to).is_some()
    {
        return Ok(JValue::Int(0));
    }
    check_file_write(vm, &from)?;
    Ok(JValue::Int(i32::from(
        private_files::write(vm, &to, 0, || std::fs::rename(&from, &to))?.is_ok(),
    )))
}

pub(super) fn tempfile_in(vm: &mut Vm, dir: &str, prefix: &str, suffix: &str) -> R {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static SEQ: AtomicUsize = AtomicUsize::new(0);
    if prefix.contains('/') || suffix.contains('/') {
        return Err(iae(vm, "temporary file name contains a path separator"));
    }
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let base = dir.trim_end_matches('/');
    let path = format!("{base}/{prefix}dexvm{}-{}{}", std::process::id(), n, suffix);
    private_files::write(vm, &path, 0, || {
        std::fs::create_dir_all(dir)?;
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
    })?
    .map_err(|error| fnf(vm, error.to_string()))?;
    alloc(vm, "Ljava/io/File;", Native::File { path })
}

/// `kotlin.io.FilesKt.resolve(File, String) -> File`: real path join.
pub(crate) fn fileskt_resolve(vm: &mut Vm, args: &[JValue]) -> R {
    let base = file_path(vm, args[0])?;
    let child = jstr(vm, args[1]).unwrap_or_default();
    let joined = {
        let mut p = std::path::PathBuf::from(&base);
        p.push(child);
        p.to_string_lossy().into_owned()
    };
    alloc(vm, "Ljava/io/File;", Native::File { path: joined })
}
