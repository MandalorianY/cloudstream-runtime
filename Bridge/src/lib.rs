//! C ownership and panic boundary. Ecosystem behavior is provided by composed adapters.
pub use cloudstream_adapter::{source_settings, Runtime};
pub use extension_runtime_core::status;
#[cfg(feature = "subtitles")]
pub use subtitle_sync;
mod adapters;
mod cloudstream_ffi;
pub use cloudstream_ffi::{
    cs_runtime_archive, cs_runtime_inspect_data, cs_runtime_install_sdk, cs_runtime_normalize,
    cs_runtime_update_requirements,
};
#[cfg(test)]
#[path = "../../Tests/Conformance/Runner/policy.rs"]
mod conformance;
mod failure;
mod ffi_execute;
pub mod host;
pub mod pending;
mod profile;
#[cfg(test)]
mod tool_sdk;
use dexvm::vm::value::JValue;
use host::MAX_PACKAGE_BYTES;
use serde_json::{json, Value};
use std::ffi::{c_char, CStr, CString};
use std::panic::{catch_unwind, AssertUnwindSafe};

/// ABI compatibility for independently versioned consumers.
#[no_mangle]
pub extern "C" fn er_runtime_abi_version() -> u32 {
    status::ABI
}
fn output(value: Value) -> *mut c_char {
    output_string(value.to_string())
}
fn output_string(value: String) -> *mut c_char {
    CString::new(value)
        .map(CString::into_raw)
        .unwrap_or(std::ptr::null_mut())
}
unsafe fn input<'a>(value: *const c_char) -> Result<&'a str, String> {
    if value.is_null() {
        return Err("missing input".into());
    }
    CStr::from_ptr(value)
        .to_str()
        .map_err(|_| "invalid UTF8".into())
}
#[no_mangle]
pub unsafe extern "C" fn er_runtime_string_free(value: *mut c_char) {
    if !value.is_null() {
        drop(CString::from_raw(value));
    }
}

fn read_bounded(path: &str, limit: u64) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let file = std::fs::File::open(path).map_err(|_| "runtime input unavailable".to_string())?;
    if file
        .metadata()
        .map_err(|_| "runtime input unavailable")?
        .len()
        > limit
    {
        return Err("runtime input exceeds limit".into());
    }
    let mut bytes = Vec::new();
    file.take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "runtime input unavailable")?;
    if bytes.len() as u64 > limit {
        return Err("runtime input exceeds limit".into());
    }
    Ok(bytes)
}
fn guarded_json(f: impl FnOnce() -> Result<Value, String>) -> *mut c_char {
    guarded_envelope(|| f().map(|value| json!({"value": value})))
}
fn guarded_envelope(f: impl FnOnce() -> Result<Value, String>) -> *mut c_char {
    match catch_unwind(AssertUnwindSafe(|| f().map(|value| value.to_string()))) {
        Ok(Ok(value)) => output_string(value),
        Ok(Err(error)) => {
            output(host::Failure::new(status::Status::ProviderFailure, error).envelope())
        }
        Err(_) => output(
            host::Failure::new(
                status::Status::InternalFailure,
                "unsupported bytecode or malformed input",
            )
            .envelope(),
        ),
    }
}
/// Executes a single primitive-valued entry point with all host capabilities denied.
/// Every call owns and destroys its VM on the calling thread.
#[no_mangle]
pub unsafe extern "C" fn cs_runtime_evaluate(
    package_path: *const c_char,
    request_json: *const c_char,
) -> *mut c_char {
    guarded_json(|| {
        let bytes = read_bounded(input(package_path)?, MAX_PACKAGE_BYTES as u64)?;
        let request: Value =
            serde_json::from_str(input(request_json)?).map_err(|_| "invalid invocation")?;
        let class = request
            .get("class")
            .and_then(Value::as_str)
            .ok_or("missing class")?;
        let method = request
            .get("method")
            .and_then(Value::as_str)
            .ok_or("missing method")?;
        let mut context = extension_runtime_core::prepare(
            &bytes,
            &[],
            extension_runtime_core::ExecutionPolicy::evaluation(),
        )?;
        let arguments = request
            .get("arguments")
            .and_then(Value::as_array)
            .ok_or("missing arguments")?;
        if arguments.len() > 32 {
            return Err("too many arguments".into());
        }
        let mut values = Vec::new();
        for value in arguments {
            values.push(match value {
                Value::String(text) => context.vm().alloc_string(text),
                Value::Bool(value) => JValue::Int(i32::from(*value)),
                Value::Null => JValue::Null,
                value => JValue::Int(
                    i32::try_from(value.as_i64().ok_or("unsupported argument")?)
                        .map_err(|_| "integer overflow")?,
                ),
            });
        }
        let value = context
            .call(class, method, &values)
            .map_err(|e| e.to_string())?;
        match value {
            JValue::Null => Ok(Value::Null),
            JValue::Int(value) => Ok(json!(value)),
            JValue::Long(value) => Ok(json!(value)),
            JValue::Float(value) => Ok(json!(value)),
            JValue::Double(value) => Ok(json!(value)),
            JValue::Obj(object) => context
                .string_of(object)
                .map(Value::String)
                .ok_or("unsupported object return".into()),
        }
    })
}
#[cfg(test)]
mod boundary_tests;

/// Returns an owned UTF-8 contract document; release with er_runtime_string_free.
#[no_mangle]
pub extern "C" fn er_runtime_contract_json() -> *mut c_char {
    guarded_envelope(|| Ok(host::contract()))
}

/// Returns an owned lowercase SHA-256 string, or null for an invalid buffer.
/// # Safety
/// The caller must supply a readable slice for the duration of this call.
#[no_mangle]
pub unsafe extern "C" fn er_runtime_fingerprint(data: *const u8, length: usize) -> *mut c_char {
    catch_unwind(|| {
        let bytes = ffi_execute::buffer(data, length, MAX_PACKAGE_BYTES).ok()?;
        Some(output_string(host::package_fingerprint(bytes)))
    })
    .ok()
    .flatten()
    .unwrap_or(std::ptr::null_mut())
}

#[no_mangle]
pub extern "C" fn er_runtime_admits_request(concurrent: u8, total: usize, origin: usize) -> u8 {
    extension_runtime_core::transport_policy::admits(concurrent != 0, total, origin).into()
}

#[no_mangle]
pub extern "C" fn er_runtime_retry_read(
    read_only: u8,
    transient: u8,
    status: i32,
    redirected: u8,
    retry_after: u8,
) -> u8 {
    extension_runtime_core::transport_policy::retry(
        read_only != 0,
        transient != 0,
        status,
        redirected != 0,
        retry_after != 0,
    )
    .into()
}

#[no_mangle]
pub extern "C" fn er_runtime_sync_cookies(active: u8, explicit: u8) -> u8 {
    dexvm::vm::native::http::sync_cookies(active != 0, explicit != 0).into()
}

/// # Safety
/// Both strings must remain readable and NUL terminated through return.
#[no_mangle]
pub unsafe extern "C" fn er_runtime_forward_credentials(
    from: *const c_char,
    to: *const c_char,
) -> u8 {
    match (input(from), input(to)) {
        (Ok(a), Ok(b)) => dexvm::vm::native::http::forward_credentials(a, b).into(),
        _ => 0,
    }
}

/// # Safety
/// All arguments must be readable NUL-terminated strings until return.
#[no_mangle]
pub unsafe extern "C" fn er_runtime_cookie_eligible(
    url: *const c_char,
    domain: *const c_char,
    path: *const c_char,
    secure: u8,
) -> u8 {
    match (input(url), input(domain), input(path)) {
        (Ok(url), Ok(domain), Ok(path)) => dexvm::vm::native::http::cookie_eligible(
            url,
            domain,
            path,
            secure != 0,
            domain.starts_with('.'),
        )
        .into(),
        _ => 0,
    }
}
