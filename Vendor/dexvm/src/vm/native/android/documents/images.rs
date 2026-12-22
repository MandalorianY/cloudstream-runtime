//! Package-private Pictures collection. A URI names the same image before
//! and after publication; no system photo library or external mount is used.
use super::*;
use crate::vm::class::PRIVATE_IMAGES;
use std::io::Read;
use std::path::Path;

fn pictures(vm: &mut Vm) -> Result<Doc, NatErr> {
    let Some(path) = vm.private_files_root.clone() else {
        return Err(denied(vm));
    };
    Doc {
        path,
        id: String::new(),
    }
    .child(vm, "Pictures")
}

pub(in super::super) fn directory(vm: &mut Vm, a: &[JValue]) -> R {
    if jstr(vm, a[0])? != "Pictures" {
        return Err(denied(vm));
    }
    let path = pictures(vm)?.path;
    private_files::write(vm, &path, 0, || fs::create_dir_all(&path))?
        .map_err(|_| ioe(vm, "Pictures unavailable"))?;
    alloc(vm, "Ljava/io/File;", Native::File { path })
}

fn image(vm: &mut Vm, id: &str) -> Result<Doc, NatErr> {
    let mut parts = id.split('/');
    if id.len() > 1024
        || parts.next() != Some("Pictures")
        || !id.to_ascii_lowercase().ends_with(".png")
    {
        return Err(denied(vm));
    }
    let mut doc = pictures(vm)?;
    for name in parts {
        if name.starts_with('.') || name.len() > 240 {
            return Err(denied(vm));
        }
        doc = doc.child(vm, name)?;
    }
    Ok(doc)
}

fn row(vm: &mut Vm, v: JValue) -> Result<Doc, NatErr> {
    let s = uri_string_of(vm, v)?;
    let raw = s
        .strip_prefix(PRIVATE_IMAGES)
        .and_then(|s| s.strip_prefix('/'))
        .ok_or_else(|| denied(vm))?;
    if raw.len() > 3072 {
        return Err(denied(vm));
    }
    let id = percent_decode(raw);
    if uri::uri_encode_impl(&id) != raw {
        return Err(denied(vm));
    }
    image(vm, &id)
}

fn image_uri(vm: &mut Vm, doc: &Doc) -> R {
    let encoded = uri::uri_encode_impl(doc.id.trim_start_matches('/'));
    alloc(
        vm,
        "Landroid/net/Uri;",
        Native::URI(format!("{PRIVATE_IMAGES}/{encoded}")),
    )
}

fn pending(vm: &mut Vm, doc: &Doc) -> Result<String, NatErr> {
    let path = format!("{}.pending", doc.path);
    if fs::symlink_metadata(&path).is_ok_and(|m| !m.is_file()) {
        return Err(denied(vm));
    }
    Ok(path)
}

pub(super) fn stream_target(vm: &mut Vm, v: JValue, mode: u8) -> Result<Doc, NatErr> {
    if !uri_string_of(vm, v)?.starts_with(PRIVATE_IMAGES) {
        return resolve(vm, v, false, mode).map(|p| p.0);
    }
    let mut doc = row(vm, v)?;
    if mode == WRITE {
        doc.path = pending(vm, &doc)?;
    }
    if !Path::new(&doc.path).is_file() {
        return Err(denied(vm));
    }
    Ok(doc)
}

fn value(vm: &mut Vm, values: JValue, k: &str) -> R {
    let key = vm.alloc_string(k);
    map_get(vm, &[values, key])
}

fn text(vm: &mut Vm, values: JValue, k: &str) -> Result<String, NatErr> {
    let v = value(vm, values, k)?;
    jstr(vm, v)
}

fn check_values(vm: &mut Vm, values: JValue, flag: i32, count: i32) -> Result<(), NatErr> {
    let pending = value(vm, values, "is_pending")?;
    if unbox_exact(vm, "I", pending) != Some(JValue::Int(flag))
        || map_size(vm, &[values])?.as_int() != count
    {
        return Err(iae(vm, "Unexpected image columns"));
    }
    Ok(())
}

pub(in super::super) fn insert(vm: &mut Vm, a: &[JValue]) -> R {
    if uri_string_of(vm, a[1])? != PRIVATE_IMAGES {
        return Err(denied(vm));
    }
    check_values(vm, a[2], 1, 4)?;
    let dir = text(vm, a[2], "relative_path")?;
    let name = text(vm, a[2], "_display_name")?;
    if dir.len() > 1024 || !name_ok(&name) || text(vm, a[2], "mime_type")? != "image/png" {
        return Err(iae(vm, "Expected a PNG image"));
    }
    let doc = image(vm, &format!("{}/{name}", dir.trim_end_matches('/')))?;
    let staging = pending(vm, &doc)?;
    let result = image_uri(vm, &doc)?;
    private_files::write(vm, &staging, 0, || {
        if Path::new(&doc.path).exists() {
            return Err(std::io::ErrorKind::AlreadyExists.into());
        }
        fs::create_dir_all(
            Path::new(&staging)
                .parent()
                .ok_or(std::io::ErrorKind::InvalidInput)?,
        )?;
        fs::File::create_new(&staging).map(drop)
    })?
    .map_err(|_| ioe(vm, "Could not reserve private image"))?;
    Ok(result)
}

fn check_png(vm: &mut Vm, path: &str) -> Result<(), NatErr> {
    check_native_permission(
        vm,
        &Permission::Filesystem(FilesystemPermission::ReadPath(path.to_owned())),
    )?;
    let mut signature = [0u8; 8];
    fs::File::open(path)
        .and_then(|mut file| file.read_exact(&mut signature))
        .map_err(|_| ioe(vm, "Unreadable private image"))?;
    if &signature != b"\x89PNG\r\n\x1a\n" {
        return Err(ioe(vm, "Invalid PNG signature"));
    }
    Ok(())
}

pub(in super::super) fn publish(vm: &mut Vm, a: &[JValue]) -> R {
    if !a[3].is_null_ref() || !a[4].is_null_ref() {
        return Err(denied(vm));
    }
    check_values(vm, a[2], 0, 1)?;
    let doc = row(vm, a[1])?;
    let staging = pending(vm, &doc)?;
    files::check_file_write(vm, &staging)?;
    check_png(vm, &staging)?;
    private_files::write(vm, &doc.path, 0, || {
        if Path::new(&doc.path).exists() {
            return Err(std::io::ErrorKind::AlreadyExists.into());
        }
        fs::rename(&staging, &doc.path)
    })?
    .map_err(|_| ioe(vm, "Could not publish private image"))?;
    Ok(JValue::Int(1))
}

pub(in super::super) fn delete(vm: &mut Vm, a: &[JValue]) -> R {
    if !a[2].is_null_ref() || !a[3].is_null_ref() {
        return Err(denied(vm));
    }
    let doc = row(vm, a[1])?;
    let staging = pending(vm, &doc)?;
    let path = if Path::new(&staging).exists() {
        staging
    } else {
        doc.path
    };
    match private_files::write(vm, &path, 0, || fs::remove_file(&path))? {
        Ok(()) => Ok(JValue::Int(1)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(JValue::Int(0)),
        _ => Err(ioe(vm, "Could not remove private image")),
    }
}

pub(in super::super) fn scan(vm: &mut Vm, a: &[JValue]) -> R {
    require_payload!(vm,a[1]=>Native::Array(ArrayData::Obj(paths)));
    if paths.len() > 64 {
        return Err(iae(vm, "Too many images"));
    }
    let paths = paths.clone();
    vm.retain_native_values(&paths);
    if !a[2].is_null_ref() {
        require_payload!(vm,a[2]=>Native::Array(ArrayData::Obj(types)));
        if types.len() != paths.len()
            || types
                .iter()
                .any(|&v| !v.is_null_ref() && peek_str(vm, v) != Some("image/png"))
        {
            return Err(iae(vm, "Expected PNG types"));
        }
    }
    let Some(root) = vm.private_files_root.clone() else {
        return Err(denied(vm));
    };
    for path in paths {
        vm.check_coroutine_deadlines()?;
        let raw = jstr(vm, path)?;
        let id = raw
            .strip_prefix(&root)
            .and_then(|p| p.strip_prefix('/'))
            .ok_or_else(|| denied(vm))?;
        let doc = image(vm, id)?;
        check_png(vm, &doc.path)?;
        if !a[3].is_null_ref() {
            let uri = image_uri(vm, &doc)?;
            inv_virt(
                vm,
                a[3],
                "onScanCompleted",
                "(Ljava/lang/String;Landroid/net/Uri;)V",
                &[path, uri],
            )?;
        }
    }
    Ok(JValue::Null)
}
