//! Validate and share host-installed SDK bytes and parsed backing programs.
use super::*;
use dexvm::dex::DexFile;
use std::sync::{Arc, OnceLock};

include!("../bundled_sdk.rs");

static HOST_SDK: OnceLock<Vec<&'static [u8]>> = OnceLock::new();
static SDK_MAIN: OnceLock<Result<Arc<DexFile>, String>> = OnceLock::new();

pub fn install_sdk(files: Vec<&'static [u8]>) -> bool {
    if files.len() != SDK_HASHES.len() || HOST_SDK.get().is_some() {
        return false;
    }
    let matches =
        |bytes: &[u8], expected: &str| dexvm::vm::execution::package_fingerprint(bytes) == expected;
    // Balance the main DEX against all support files. No bytes are published
    // until both halves pass, even when thread creation is unavailable.
    let support = || {
        files[1..]
            .iter()
            .zip(&SDK_HASHES[1..])
            .all(|(bytes, hash)| matches(bytes, hash))
    };
    let valid = std::thread::scope(|scope| {
        let worker = std::thread::Builder::new().spawn_scoped(scope, support);
        let primary = matches(files[0], SDK_HASHES[0]);
        let rest = match worker {
            Ok(worker) => worker.join().unwrap_or(false),
            Err(_) => support(),
        };
        primary && rest
    });
    valid && HOST_SDK.set(files).is_ok()
}

pub fn sdk_libraries() -> Result<&'static [&'static [u8]], &'static str> {
    #[cfg(not(test))]
    return HOST_SDK
        .get()
        .map(Vec::as_slice)
        .ok_or("SDK resources not installed");
    #[cfg(test)]
    Ok(BUNDLED_SDK)
}

fn parsed_main_sdk(bytes: &'static [u8]) -> Result<Arc<DexFile>, String> {
    SDK_MAIN
        .get_or_init(|| {
            DexFile::parse_static(bytes)
                .map(Arc::new)
                .map_err(|error| error.to_string())
        })
        .clone()
}

/// Reuse only the verified main DEX when a single-SDK consumer supplies those
/// exact bytes. Do not initialize support libraries or retain an explicit SDK.
pub fn matching_bundled_main_sdk(supplied: &[u8]) -> Option<Arc<DexFile>> {
    let main = sdk_libraries().ok()?.first().copied()?;
    if std::ptr::eq(main, supplied) || main == supplied {
        parsed_main_sdk(main).ok()
    } else {
        None
    }
}

pub(super) fn prepared_sdk_libraries(overlap: bool) -> Result<&'static [Arc<DexFile>], String> {
    static LIBRARIES: OnceLock<Result<Vec<Arc<DexFile>>, String>> = OnceLock::new();
    let sdk = sdk_libraries()?;
    LIBRARIES
        .get_or_init(|| {
            let (&main, support) = sdk.split_first().ok_or("SDK resources not installed")?;
            let parse_support = move || {
                PreparedProgram::parse_static_libraries(support).map_err(|error| error.to_string())
            };
            // When allowed, overlap both cold parses without changing lookup
            // order. If inspection warmed the main DEX, no worker is needed.
            if overlap && SDK_MAIN.get().is_none() {
                if let Ok(worker) = std::thread::Builder::new().spawn(parse_support) {
                    let primary = parsed_main_sdk(main);
                    let rest = worker.join().map_err(|_| "SDK parser stopped".to_owned())?;
                    return Ok(std::iter::once(primary?).chain(rest?).collect());
                }
            }
            Ok(std::iter::once(parsed_main_sdk(main)?)
                .chain(parse_support()?)
                .collect())
        })
        .as_ref()
        .map(Vec::as_slice)
        .map_err(String::clone)
}

pub(super) fn bundled_program(
    bytes: &[u8],
    fingerprint: String,
    host: &HostCapabilities,
) -> Result<Arc<PreparedProgram>, AdapterFailure> {
    let retain = host.memory_pressure.is_none() && host.exact_memory_pressure.is_none();
    let libraries = prepared_sdk_libraries(retain && host.suspend.is_none())
        .map_err(|error| AdapterFailure::new(Status::InternalFailure, error))?;
    host.programs.prepare(fingerprint, retain, || {
        let expanded = std::cell::Cell::new(0usize);
        let program = PreparedProgram::load_checked_with_snapshot(
            bytes,
            host.package_snapshot.clone(),
            &[],
            libraries,
            |size| {
                expanded.set(expanded.get().saturating_add(size));
                reserve_package(host, size)
            },
        )
        .map_err(package_failure)?;
        Ok((program, bytes.len().saturating_add(expanded.get())))
    })
}
