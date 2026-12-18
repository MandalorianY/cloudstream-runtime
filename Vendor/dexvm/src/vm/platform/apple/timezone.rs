//! Core Foundation timezone lookup.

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
