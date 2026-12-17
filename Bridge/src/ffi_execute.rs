//! Validate native borrows and transfer owned inputs to the invocation driver.
use super::*;

use dexvm::vm::native::http::HttpResp;

use std::ffi::c_void;
#[path = "scheduled.rs"]
mod scheduled;

use crate::status::HTTP_TOTAL_BYTES as MAX_HTTP_CALLBACK_BYTES;
type CancellationCallback = unsafe extern "C" fn(*mut c_void) -> i32;
type MemoryPressureCallback = unsafe extern "C" fn(usize, *mut c_void) -> i32;
#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct RuntimeBuffer {
    pub data: *const u8,
    pub length: usize,
}

#[repr(C)]
#[derive(Default)]
pub struct RuntimePackage {
    pub data: *const u8,
    pub length: usize,
    pub owner: *mut c_void,
    pub release: Option<unsafe extern "C" fn(*mut c_void)>,
}

struct PackageOwner(RuntimePackage);

impl Drop for PackageOwner {
    fn drop(&mut self) {
        if let Some(release) = self.0.release {
            unsafe { release(self.0.owner) };
        }
    }
}

// The validated ownership contract guarantees immutable bytes and thread-safe release.
unsafe impl Send for PackageOwner {}
unsafe impl Sync for PackageOwner {}

impl AsRef<[u8]> for PackageOwner {
    fn as_ref(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.0.data, self.0.length) }
    }
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct DeviceProfile {
    pub television: u8,
    pub touchscreen: u8,
}

use extension_runtime_core::ProgramCache;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

#[no_mangle]
pub extern "C" fn er_program_cache_new() -> *const ProgramCache {
    Arc::into_raw(Arc::new(ProgramCache::default()))
}

#[no_mangle]
pub unsafe extern "C" fn er_program_cache_free(cache: *const ProgramCache) {
    if !cache.is_null() {
        drop(Arc::from_raw(cache));
    }
}

include!("records.rs");
use host::{Failure, Status};

impl ERResult {
    fn reply(text: String, code: Status, missing: u32, changed: bool) -> Self {
        let length = text.len();
        Self {
            data: output_string(text),
            length,
            code: code as u32,
            missing,
            changed: changed.into(),
        }
    }
}

#[path = "execution.rs"]
mod execution;
pub use execution::*;

enum PackageCheck {
    Immediate,
    OnWorker,
}

#[cfg(test)]
thread_local! {
    static COPIED_LIBRARY_BYTES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn integrity_mismatch() -> Failure {
    Failure::new(Status::IntegrityMismatch, "package integrity mismatch")
}

fn verified_package(
    snapshot: dexvm::PackageSnapshot,
    expected: Option<&str>,
) -> Result<dexvm::PackageSnapshot, Failure> {
    match expected {
        Some(expected) => snapshot.verified(expected).ok_or_else(integrity_mismatch),
        None => Ok(snapshot),
    }
}

struct Captured<'a> {
    identifier: &'a str,
    text: &'a str,
    slices: Vec<&'a [u8]>,
    host: host::HostCapabilities,
    snapshot: dexvm::PackageSnapshot,
    deferred_expected: Option<String>,
    submit: Option<scheduled::Start>,
    user_address: usize,
    enabled: u32,
    changed: Arc<AtomicBool>,
}

unsafe fn prepare<'a>(
    i: &'a ERInvocation,
    package: PackageOwner,
    s: &ERHostServices,
    p: &ERExecutionPolicy,
    package_check: PackageCheck,
) -> Result<Captured<'a>, Failure> {
    let (adapter, libraries, count, request_json, expected) =
        (i.adapter, i.libraries, i.count, i.request, i.expected);
    let (device, submit, user, cancelled, memory_pressure, exact_memory_pressure) = (
        s.device,
        s.submit,
        s.user,
        s.cancelled,
        s.memory_pressure,
        s.exact_memory_pressure,
    );
    let private_files = p.private_files;
    if device.television > 1 || device.touchscreen > 1 {
        return Err("invalid device profile".into());
    }
    if package.0.data.is_null()
        || package.0.owner.is_null()
        || package.0.release.is_none()
        || package.0.length > host::MAX_PACKAGE_BYTES
    {
        return Err(Failure::new(
            Status::InvalidPackage,
            "invalid package owner",
        ));
    }
    let expected = if expected.is_null() || *expected == 0 {
        None
    } else {
        Some(input(expected)?)
    };
    // Only the hexadecimal SHA-256 can match. Bound the digest copied for a queued job.
    if expected.is_some_and(|value| value.len() != 64) {
        return Err(integrity_mismatch());
    }
    let snapshot = dexvm::PackageSnapshot::new(package);
    let (snapshot, deferred_expected) = match package_check {
        PackageCheck::Immediate => (verified_package(snapshot, expected)?, None),
        PackageCheck::OnWorker => (snapshot, expected.map(str::to_owned)),
    };
    let identifier = input(adapter)?;
    let slices =
        library_buffers(libraries, count).map_err(|e| Failure::new(Status::ResourceLimit, e))?;
    if request_json.length > host::MAX_REQUEST_BYTES {
        return Err(Failure::new(Status::ResourceLimit, "runtime request limit"));
    }
    let text = std::str::from_utf8(buffer(
        request_json.data,
        request_json.length,
        host::MAX_REQUEST_BYTES,
    )?)
    .map_err(|_| "invalid request encoding")?;
    let programs = if s.cache.is_null() {
        Arc::default()
    } else {
        Arc::increment_strong_count(s.cache);
        Arc::from_raw(s.cache)
    };
    let required_operation = if i.required_operation.is_null() {
        None
    } else {
        let operation = input(i.required_operation)?;
        (!operation.is_empty()).then(|| operation.to_owned())
    };
    let changed = Arc::new(AtomicBool::new(false));
    let storage = if private_files.is_null() {
        None
    } else {
        let path = input(private_files)?;
        if path.len() > host::MAX_PATH_BYTES {
            return Err(Failure::new(
                Status::ResourceLimit,
                "extension private files path limit",
            ));
        }
        (!path.is_empty()).then(|| path.to_owned())
    };
    let user_address = user as usize;
    let mut host = host::HostCapabilities {
        device: host::DeviceProfile {
            television: device.television != 0,
            touchscreen: device.touchscreen != 0,
        },
        programs,
        transport_deadline: Some(Arc::default()),
        required_operation,
        state_changed: Some(changed.clone()),
        private_files: storage,
        ..Default::default()
    };
    host.cancelled = cancelled.map(|callback| {
        std::sync::Arc::new(move || callback(user_address as *mut c_void) != 0)
            as extension_runtime_core::Cancellation
    });
    host.memory_pressure = memory_pressure.map(|callback| {
        std::sync::Arc::new(move |bytes| callback(bytes, user_address as *mut c_void) != 0)
            as extension_runtime_core::MemoryPressure
    });
    host.exact_memory_pressure = exact_memory_pressure.map(|callback| {
        std::sync::Arc::new(move |bytes| callback(bytes, user_address as *mut c_void) != 0)
            as extension_runtime_core::MemoryPressure
    });
    match (p.timezone_mode, s.timezone_offset) {
        (crate::status::TIMEZONE_UTC, None) => {}
        (crate::status::TIMEZONE_SYSTEM, None) => {
            host.timezone_offset = Some(host::system_timezone().ok_or_else(|| {
                Failure::new(Status::UnsupportedCapability, "system timezone unavailable")
            })?)
        }
        (crate::status::TIMEZONE_CALLBACK, Some(offset)) => {
            host.timezone_offset = Some(Arc::new(move |epoch| {
                offset(epoch, user_address as *mut c_void)
            }))
        }
        _ => return Err("invalid timezone configuration".into()),
    }
    if !s.user_agent.is_null() {
        let agent = input(s.user_agent)?;
        if agent.is_empty() || agent.len() > 4096 || agent.chars().any(char::is_control) {
            return Err("invalid user agent".into());
        }
        host.user_agent = Some(agent.to_owned());
    }
    let enabled = crate::profile::negotiate(s.available, p.granted, p.required)?;
    if s.available != 0 && submit.is_none() {
        return Err("invalid broker services".into());
    }
    if let Some(start) = submit.filter(|_| enabled & crate::status::HTTP != 0) {
        host.cancel_http = Some(Arc::new(move || unsafe {
            start(
                std::ptr::null(),
                &RuntimeBuffer {
                    data: b"".as_ptr(),
                    length: 0,
                },
                std::ptr::null_mut(),
                user_address as *mut _,
            )
        }));
    }
    host.submit = Some(scheduled::transport(submit, user_address, enabled));
    Ok(Captured {
        identifier,
        text,
        slices,
        host,
        snapshot,
        deferred_expected,
        submit,
        user_address,
        enabled,
        changed,
    })
}

impl Captured<'_> {
    fn into_prepared(self) -> Prepared {
        let Self {
            identifier,
            text,
            slices,
            mut host,
            snapshot,
            deferred_expected,
            submit,
            user_address,
            enabled,
            changed,
        } = self;
        // The FFI caller's borrows never cross to the worker. Take the SDK
        // copies only once the queue has a slot to hold them.
        let identifier = identifier.to_owned();
        let text = text.to_owned();
        #[cfg(test)]
        COPIED_LIBRARY_BYTES.with(|copied| {
            copied.set(copied.get() + slices.iter().map(|bytes| bytes.len()).sum::<usize>())
        });
        let libraries: Vec<Vec<u8>> = slices.into_iter().map(<[u8]>::to_vec).collect();
        Prepared {
            cancelled: host.cancelled.clone(),
            changed,
            snapshot,
            start: Box::new(move |snapshot| {
                // Verify before allocating the guest stack or installing callbacks.
                let snapshot = verified_package(snapshot, deferred_expected.as_deref())?;
                host.package_snapshot = Some(snapshot.clone());
                crate::pending::Execution::build(host, move |mut host| {
                    if let Some(start) = submit {
                        scheduled::install(&mut host, start, user_address, enabled);
                    }
                    let slices: Vec<_> = libraries.iter().map(Vec::as_slice).collect();
                    host::Invocation {
                        adapter: &identifier,
                        package: snapshot.as_ref(),
                        libraries: &slices,
                        request: &text,
                    }
                    .execute(&host)
                })
            }),
        }
    }
}

unsafe fn library_buffers<'a>(
    libraries: *const RuntimeBuffer,
    count: usize,
) -> Result<Vec<&'a [u8]>, String> {
    let limit_error = "runtime library limit";
    if count == 0 {
        return Ok(Vec::new());
    }
    if count > host::MAX_LIBRARIES || libraries.is_null() {
        return Err(limit_error.into());
    }
    let mut remaining = host::MAX_LIBRARIES_BYTES;
    std::slice::from_raw_parts(libraries, count)
        .iter()
        .map(|library| {
            remaining = remaining.checked_sub(library.length).ok_or(limit_error)?;
            buffer(library.data, library.length, host::MAX_LIBRARY_BYTES)
        })
        .collect()
}

pub(super) unsafe fn buffer<'a>(
    pointer: *const u8,
    length: usize,
    maximum: usize,
) -> Result<&'a [u8], String> {
    if length > maximum || (length != 0 && pointer.is_null()) {
        return Err("runtime buffer limit".into());
    }
    Ok(if length == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(pointer, length)
    })
}

// Big-endian u16 fields; lengths count bytes, not Unicode scalars.
fn http_reply(mut data: &[u8], body: Option<&[u8]>) -> Option<HttpResp> {
    fn number(data: &mut &[u8]) -> Option<usize> {
        Some(u16::from_be_bytes(data.split_off(..2)?.try_into().ok()?) as usize)
    }
    fn text(data: &mut &[u8]) -> Option<String> {
        let n = number(data)?;
        Some(std::str::from_utf8(data.split_off(..n)?).ok()?.to_owned())
    }
    let code = number(&mut data)? as i32;
    let count = number(&mut data)?;
    if !(100..=599).contains(&code) || count > crate::status::HTTP_HEADER_PAIRS {
        return None;
    }
    let headers = (0..count)
        .map(|_| Some((text(&mut data)?, text(&mut data)?)))
        .collect::<Option<Vec<_>>>()?;
    let redirect = match number(&mut data)? {
        0 => None,
        1 => {
            let url = text(&mut data)?;
            let method = text(&mut data)?;
            let n = number(&mut data)?;
            if n > crate::status::HTTP_HEADER_PAIRS {
                return None;
            }
            let header_names = (0..n)
                .map(|_| text(&mut data))
                .collect::<Option<Vec<_>>>()?;
            Some(dexvm::vm::native::http::RedirectRequest {
                url,
                method,
                header_names,
            })
        }
        _ => return None,
    };
    let length = number(&mut data)?;
    if data.len() != length || length > crate::status::HTTP_MEDIA_PREFIX_BYTES {
        return None;
    }
    let media_prefix =
        (length > 0 && matches!(code, 200 | 206) && body.is_none()).then(|| data.to_vec());
    Some(HttpResp {
        media_prefix,
        redirect,
        code,
        message: "Host response".into(),
        headers,
        body: body.map(<[u8]>::to_vec),
    })
}

pub(crate) fn unavailable() -> HttpResp {
    HttpResp {
        media_prefix: None,
        redirect: None,
        code: 599,
        message: "Network unavailable".into(),
        headers: vec![],
        body: None,
    }
}

#[test]
fn interrupted_media_is_not_a_complete_body() {
    let fields = [0, 206, 0, 0, 0, 0, 0, 1, 71];
    let reply = http_reply(&fields, None).unwrap();
    assert_eq!(reply.media_prefix, Some(vec![71]));
    assert_eq!(reply.body, None);
    assert!(http_reply(&fields, Some(b"complete"))
        .unwrap()
        .media_prefix
        .is_none());
    for end in 0..fields.len() {
        assert!(http_reply(&fields[..end], None).is_none());
    }
}

#[test]
fn response_keeps_header_order_and_redirect_fields() {
    let fields = [
        0, 206, 0, 2, 0, 1, 88, 0, 1, 49, 0, 1, 88, 0, 1, 50, 0, 1, 0, 1, 117, 0, 1, 77, 0, 1, 0,
        1, 88, 0, 1, 255,
    ];
    let reply = http_reply(&fields, None).unwrap();
    assert_eq!(
        reply.headers,
        [("X".into(), "1".into()), ("X".into(), "2".into())]
    );
    assert_eq!(reply.redirect.unwrap().header_names, ["X"]);
    assert_eq!(reply.media_prefix, Some(vec![255]));
}
