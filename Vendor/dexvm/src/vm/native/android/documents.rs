//! Package-private document provider. No external authority, filesystem path,
//! system picker grant or media library may be resolved through this tree.
use super::*;
use crate::permission::{FilesystemPermission, Permission};
use std::fs;

pub(super) mod images;

const TREE: &str = "content://dexvm.private/tree/documents";
const DIR: &str = "vnd.android.document/directory";

fn denied(vm: &mut Vm) -> NatErr {
    NatErr::Throw(vm.throwable_of("Ljava/lang/SecurityException;", "No private document grant"))
}

fn name_ok(s: &str) -> bool {
    !s.is_empty() && s.len() <= 255 && !matches!(s, "." | "..") && !s.contains(['/', '\\', '\0'])
}

#[derive(Clone)]
struct Doc {
    path: String,
    id: String,
}
impl Doc {
    fn child(&self, vm: &mut Vm, name: &str) -> Result<Self, NatErr> {
        if !name_ok(name) || self.id.split('/').count() >= 16 {
            return Err(iae(vm, "Invalid document name"));
        }
        let path = format!("{}/{name}", self.path);
        let id = format!("{}/{name}", self.id);
        if fs::symlink_metadata(&path).is_ok_and(|m| m.is_symlink()) {
            return Err(denied(vm));
        }
        Ok(Self { path, id })
    }
    fn uri(&self, vm: &mut Vm) -> R {
        alloc(
            vm,
            "Landroid/net/Uri;",
            Native::URI(format!(
                "{TREE}/document/{}",
                uri::uri_encode_impl(&self.id)
            )),
        )
    }
    fn check_child(&self, vm: &mut Vm) -> Result<(), NatErr> {
        if self.id == "documents" {
            return Err(denied(vm));
        }
        Ok(())
    }
}

impl Vm {
    /// The only available folder is a package-specific, already authorized
    /// private directory. Never return the physical path to an activity.
    pub fn private_document_tree(&mut self) -> Result<JValue, NatErr> {
        let Some(root) = self.private_files_root.as_ref() else {
            return Ok(JValue::Null);
        };
        let path = format!("{root}/documents");
        if fs::symlink_metadata(&path).is_ok_and(|m| m.is_symlink()) {
            return Err(denied(self));
        }
        private_files::write(self, &path, 0, || fs::create_dir_all(&path))?
            .map_err(|_| ioe(self, "Private folder unavailable"))?;
        let uri = alloc(self, "Landroid/net/Uri;", Native::URI(TREE.into()))?;
        self.private_tree_open = true;
        Ok(uri)
    }
}

fn resolve(vm: &mut Vm, value: JValue, query: bool, mode: u8) -> Result<(Doc, bool), NatErr> {
    if !vm.private_tree_open && (persisted(vm)? & mode) != mode {
        return Err(denied(vm));
    }
    let text = uri_string_of(vm, value)?;
    let Some(root) = vm.private_files_root.as_ref() else {
        return Err(denied(vm));
    };
    let path = format!("{root}/documents");
    if fs::symlink_metadata(&path).is_ok_and(|m| m.is_symlink()) {
        return Err(denied(vm));
    }
    let mut doc = Doc {
        path,
        id: "documents".into(),
    };
    let rest = text.strip_prefix(TREE).ok_or_else(|| denied(vm))?;
    let children = query && rest.ends_with("/children");
    let rest = if children {
        &rest[..rest.len() - 9]
    } else {
        rest
    };
    if !rest.is_empty() {
        let raw = rest.strip_prefix("/document/").ok_or_else(|| denied(vm))?;
        let id = percent_decode(raw);
        if uri::uri_encode_impl(&id) != raw {
            return Err(denied(vm));
        }
        let mut parts = id.split('/');
        if parts.next() != Some("documents") {
            return Err(denied(vm));
        }
        for name in parts {
            doc = doc.child(vm, name)?
        }
    }
    check_native_permission(
        vm,
        &Permission::Filesystem(FilesystemPermission::ReadPath(doc.path.clone())),
    )?;
    Ok((doc, children))
}

pub(super) fn create(vm: &mut Vm, a: &[JValue]) -> R {
    let (parent, _) = resolve(vm, a[1], false, WRITE)?;
    let dir = jstr(vm, a[2])? == DIR;
    let name = jstr(vm, a[3])?;
    let doc = parent.child(vm, &name)?;
    private_files::write(vm, &doc.path, 0, || {
        if dir {
            fs::create_dir(&doc.path)
        } else {
            fs::File::create_new(&doc.path).map(drop)
        }
    })?
    .map_err(|_| ioe(vm, "Could not create document"))?;
    doc.uri(vm)
}
pub(super) fn rename(vm: &mut Vm, a: &[JValue]) -> R {
    let (mut parent, _) = resolve(vm, a[1], false, WRITE)?;
    parent.check_child(vm)?;
    let source = parent.path.clone();
    files::check_file_write(vm, &source)?;
    parent.path.truncate(source.rfind('/').unwrap());
    parent.id.truncate(parent.id.rfind('/').unwrap());
    let name = jstr(vm, a[2])?;
    let dest = parent.child(vm, &name)?;
    private_files::write(vm, &dest.path, 0, || {
        if fs::symlink_metadata(&dest.path).is_ok() {
            return Err(std::io::ErrorKind::AlreadyExists.into());
        }
        fs::rename(&source, &dest.path)
    })?
    .map_err(|_| ioe(vm, "Could not rename document"))?;
    dest.uri(vm)
}
pub(super) fn delete(vm: &mut Vm, a: &[JValue]) -> R {
    let (doc, _) = resolve(vm, a[1], false, WRITE)?;
    doc.check_child(vm)?;
    let deleted = private_files::write(vm, &doc.path, 0, || {
        if std::path::Path::new(&doc.path).is_dir() {
            fs::remove_dir(&doc.path)
        } else {
            fs::remove_file(&doc.path)
        }
    })?;
    Ok(JValue::Int(deleted.is_ok().into()))
}
pub(super) fn input(vm: &mut Vm, a: &[JValue]) -> R {
    let doc = images::stream_target(vm, a[1], READ)?;
    doc.check_child(vm)?;
    let bytes = private_files::read(vm, &doc.path, 8 * 1024 * 1024)?;
    alloc(
        vm,
        "Ljava/io/FileInputStream;",
        Native::ByteArrayInputStream {
            bytes: bytes.into(),
            pos: 0,
        },
    )
}
pub(super) fn output(vm: &mut Vm, a: &[JValue]) -> R {
    let doc = images::stream_target(vm, a[1], WRITE)?;
    doc.check_child(vm)?;
    let append = match a.get(2) {
        None => false,
        Some(&m) => match jstr(vm, m)?.as_str() {
            "w" | "wt" => false,
            "wa" => true,
            _ => return Err(iae(vm, "Unsupported output mode")),
        },
    };
    let file = alloc(vm, "Ljava/io/File;", Native::File { path: doc.path })?;
    vm.retain_native_values(&[file]);
    let stream = alloc(vm, "Ljava/io/FileOutputStream;", Native::Opaque)?;
    files::file_output_stream_init(vm, &[stream, file, JValue::Int(append.into())])?;
    Ok(stream)
}
mod cursor;
pub(super) use cursor::*;

// These are the guest's own remembered rights to its existing package files,
// never OS-level authorization. The embedding host's permission still applies.
const READ: u8 = 1;
const WRITE: u8 = 2;
fn grant_path(vm: &mut Vm) -> Result<String, NatErr> {
    let Some(root) = vm.private_files_root.as_ref() else {
        return Err(denied(vm));
    };
    let path = format!("{root}/.document-permission");
    if fs::symlink_metadata(&path).is_ok_and(|m| !m.is_file()) {
        return Err(denied(vm));
    }
    Ok(path)
}
fn persisted(vm: &mut Vm) -> Result<u8, NatErr> {
    let path = grant_path(vm)?;
    if !std::path::Path::new(&path).exists() {
        return Ok(0);
    }
    match private_files::read(vm, &path, 1)?.as_slice() {
        [flags @ 0..=3] => Ok(*flags),
        _ => Err(denied(vm)),
    }
}
pub(super) fn persist(vm: &mut Vm, a: &[JValue], take: bool) -> R {
    if uri_string_of(vm, a[1])? != TREE || (take && !vm.private_tree_open) {
        return Err(denied(vm));
    }
    let flags = a[2].as_int();
    if !(1..=3).contains(&flags) {
        return Err(iae(vm, "Invalid document permission"));
    }
    let path = grant_path(vm)?;
    let previous = persisted(vm)?;
    let flags = flags as u8;
    let new = if take {
        previous | flags
    } else {
        previous & !flags
    };
    private_files::write(vm, &path, 1, || fs::write(&path, [new]))?
        .map_err(|_| ioe(vm, "Could not save document permission"))?;
    Ok(JValue::Null)
}

#[cfg(test)]
mod tests;
