//! Cloudstream-specific C extensions to the generic runtime ABI.

use crate::{ffi_execute, guarded_envelope, guarded_json, host, input, Runtime};
use host::{MAX_LIBRARY_BYTES, MAX_PACKAGE_BYTES};
use serde_json::json;
use std::{ffi::c_char, panic::catch_unwind};

/// # Safety
/// The table must be readable during this call. On success its immutable byte
/// ranges must remain readable for the process lifetime, including cache evictions.
#[no_mangle]
pub unsafe extern "C" fn cs_runtime_install_sdk(
    files: *const ffi_execute::RuntimeBuffer,
    count: usize,
) -> u8 {
    use cloudstream_adapter::operations::{install_sdk, SDK_HASHES};
    if files.is_null() || count != SDK_HASHES.len() {
        return 0;
    }
    catch_unwind(|| {
        let buffers = unsafe { std::slice::from_raw_parts(files, count) };
        let files = buffers
            .iter()
            .map(|file| unsafe { ffi_execute::buffer(file.data, file.length, MAX_LIBRARY_BYTES) })
            .collect::<Result<Vec<_>, _>>();
        u8::from(files.is_ok_and(install_sdk))
    })
    .unwrap_or(0)
}

/// # Safety
/// Input is a borrowed JSON object {operation,value}, valid for this call.
/// Replays captured SDK results without executing guest code.
#[no_mangle]
pub unsafe extern "C" fn cs_runtime_normalize(data: *const u8, length: usize) -> *mut c_char {
    guarded_envelope(|| {
        let bytes = ffi_execute::buffer(data, length, 16 * 1024 * 1024)?;
        let envelope = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        cloudstream_adapter::canonical::replay(envelope)
    })
}

/// # Safety
/// The package span must be readable for the duration of this call.
#[no_mangle]
pub unsafe extern "C" fn cs_runtime_archive(package: *const u8, length: usize) -> *mut c_char {
    guarded_envelope(|| {
        let bytes = ffi_execute::buffer(package, length, MAX_PACKAGE_BYTES)?;
        let manifest = cloudstream_adapter::package::manifest(bytes)?;
        let descriptor = cloudstream_adapter::package::descriptor(&manifest)?;
        Ok(
            json!({"manifest":manifest,"descriptor":descriptor,"fingerprint":host::package_fingerprint(bytes)}),
        )
    })
}

/// # Safety
/// The package span must be readable for this call. Uses the installed SDK;
/// scans instructions only, without invoking the guest or host I/O.
#[no_mangle]
pub unsafe extern "C" fn cs_runtime_update_requirements(
    package: *const u8,
    length: usize,
) -> *mut c_char {
    guarded_json(|| {
        let bytes = ffi_execute::buffer(package, length, MAX_PACKAGE_BYTES)?;
        let risks = cloudstream_adapter::dependency_preflight::update_requirements(bytes)?;
        Ok(json!(risks))
    })
}

/// Helper-only inspection entry point: package and SDK are immutable bounded snapshots.
#[no_mangle]
pub unsafe extern "C" fn cs_runtime_inspect_data(
    package: *const u8,
    length: usize,
    sdk: *const u8,
    sdk_length: usize,
    plugin_class: *const c_char,
) -> *mut c_char {
    guarded_json(|| {
        let package = ffi_execute::buffer(package, length, MAX_PACKAGE_BYTES)?;
        let sdk = ffi_execute::buffer(sdk, sdk_length, MAX_LIBRARY_BYTES)?;
        let plugin_class = input(plugin_class)?;
        if let Some(sdk) = cloudstream_adapter::operations::matching_bundled_main_sdk(sdk) {
            let program = extension_runtime_core::PreparedProgram::load_with_shared_libraries(
                package,
                &[],
                std::slice::from_ref(&sdk),
            )
            .map_err(|error| error.to_string())?;
            let mut runtime = Runtime::prepare_program(&program)?;
            runtime.initialize_plugin(plugin_class)?;
            runtime.descriptors()
        } else {
            Runtime::open(package, sdk, plugin_class)?.descriptors()
        }
    })
}
