//! Native defaults and build-time feature reporting.
pub const NATIVE_TEXT: bool = cfg!(all(vm_graphics,feature="android"));
pub const JPEG_ENCODING: bool = cfg!(all(vm_graphics,feature="android"));
pub const SYSTEM_TIMEZONE: bool = cfg!(vm_timezone);

pub(super) fn fill_os(bytes: &mut [i8]) -> std::io::Result<()> {
    // Signed and unsigned byte slices have identical layout and accept every bit pattern.
    let output =
        unsafe { std::slice::from_raw_parts_mut(bytes.as_mut_ptr().cast::<u8>(), bytes.len()) };
    getrandom::fill(output)
        .map_err(|_| std::io::Error::other("OS entropy unavailable"))
}

#[cfg(vm_timezone)]
pub fn system_offset_millis(epoch_millis: i64) -> i32 {
    use std::ffi::c_void;
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFTimeZoneCopyDefault() -> *const c_void;
        fn CFTimeZoneGetSecondsFromGMT(zone: *const c_void, absolute_time: f64) -> f64;
        fn CFRelease(value: *const c_void);
    }
    // Core Foundation uses seconds from 2001-01-01. The copied zone remains
    // valid until released on this thread.
    unsafe {
        let zone = CFTimeZoneCopyDefault();
        if zone.is_null() {
            return 0;
        }
        let seconds =
            CFTimeZoneGetSecondsFromGMT(zone, epoch_millis as f64 / 1000.0 - 978_307_200.0);
        CFRelease(zone);
        (seconds * 1000.0) as i32
    }
}

#[cfg(not(vm_timezone))]
pub fn system_offset_millis(_: i64) -> i32 {
    0
}
