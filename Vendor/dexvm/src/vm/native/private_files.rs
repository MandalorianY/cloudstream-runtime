//! Quota enforcement for the directory selected by the embedding host.
use crate::permission::{resolved_path, FilesystemPermission, Permission};
use crate::vm::native::*;
use std::io::{self, Read};
use std::path::Path;
use std::sync::Mutex;

const MAX_BYTES: u64 = 8 * 1024 * 1024;
const MAX_ENTRIES: usize = 256;
const MAX_DEPTH: usize = 16;
static WRITES: Mutex<()> = Mutex::new(());

pub(crate) fn read(vm: &mut Vm, path: &str, max_bytes: usize) -> Result<Vec<u8>, NatErr> {
    if vm.resources.application_file(path).is_some() {
        return vm.application_bytes(max_bytes).map_err(nat_fatal);
    }
    check_native_permission(
        vm,
        &Permission::Filesystem(FilesystemPermission::ReadPath(path.into())),
    )?;
    let mut file = std::fs::File::open(path).map_err(|error| fnf(vm, error.to_string()))?;
    let length = file
        .metadata()
        .map_err(|error| ioe(vm, error.to_string()))?
        .len();
    let length = usize::try_from(length)
        .ok()
        .filter(|length| *length <= max_bytes)
        .ok_or_else(|| ioe(vm, "file is too large"))?;
    vm.execution
        .check_exact_allocation(length)
        .map_err(nat_fatal)?;
    // The file length bounds the buffer strictly. A concurrent truncation can shorten it.
    let mut bytes = vec![0; length];
    let mut offset = 0;
    while offset < length {
        match file.read(&mut bytes[offset..]) {
            Ok(0) => break,
            Ok(count) => offset += count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(ioe(vm, error.to_string())),
        }
    }
    bytes.truncate(offset);
    Ok(bytes)
}

fn quota() -> io::Error {
    io::Error::other("extension private files quota exceeded")
}

fn measure(path: &Path, depth: usize, total: &mut (usize, u64)) -> io::Result<()> {
    if depth > MAX_DEPTH {
        return Err(quota());
    }
    let entries = match std::fs::read_dir(path) {
        Err(error) if depth == 0 && error.kind() == io::ErrorKind::NotFound => return Ok(()),
        entries => entries?,
    };
    for entry in entries {
        let entry = entry?;
        total.0 += 1;
        if total.0 > MAX_ENTRIES {
            return Err(quota());
        }
        let kind = entry.file_type()?;
        if kind.is_dir() {
            measure(&entry.path(), depth + 1, total)?;
        } else if kind.is_file() {
            total.1 = total.1.saturating_add(entry.metadata()?.len());
            if total.1 > MAX_BYTES {
                return Err(quota());
            }
        }
    }
    Ok(())
}

fn check_quota(root: &Path, path: &Path, additional_bytes: u64) -> io::Result<()> {
    let relative = path.strip_prefix(root).map_err(|_| quota())?;
    if relative.components().count() > MAX_DEPTH {
        return Err(quota());
    }
    let mut usage = (0, 0);
    measure(root, 0, &mut usage)?;
    let new_entries = path
        .ancestors()
        .take_while(|candidate| *candidate != root && !candidate.exists())
        .count();
    if usage.0.saturating_add(new_entries) > MAX_ENTRIES
        || usage.1.saturating_add(additional_bytes) > MAX_BYTES
    {
        return Err(quota());
    }
    Ok(())
}

pub(crate) fn write<T>(
    vm: &mut Vm,
    path: &str,
    additional_bytes: u64,
    operation: impl FnOnce() -> io::Result<T>,
) -> Result<io::Result<T>, NatErr> {
    if path == crate::archive::APPLICATION_PATH {
        return Err(ioe(vm, "read-only package"));
    }
    let permission = Permission::Filesystem(FilesystemPermission::WritePath(path.to_owned()));
    let Some(root) = vm.private_files_root.as_deref() else {
        check_native_permission(vm, &permission)?;
        return Ok(operation());
    };
    let root = resolved_path(root);
    let _guard = WRITES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    check_native_permission(vm, &permission)?;
    let target = resolved_path(path);
    if target.starts_with(&root) {
        if let Err(error) = check_quota(&root, &target, additional_bytes) {
            return Ok(Err(error));
        }
    }
    Ok(operation())
}
