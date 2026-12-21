//! Portable request policy. A host may impose tighter resource or destination limits.

include!("../../Contracts/v1/transport.rs");

pub fn admits(concurrent: bool, total: usize, origin: usize) -> bool {
    let maximum = if concurrent {
        CONCURRENT_REQUESTS
    } else {
        REQUESTS
    };
    total < maximum && origin < PER_ORIGIN
}

pub fn retry(
    read_only: bool,
    transient: bool,
    status: i32,
    redirected: bool,
    retry_after: bool,
) -> bool {
    read_only
        && !redirected
        && !retry_after
        && (transient || matches!(status, BAD_GATEWAY | GATEWAY_TIMEOUT))
}

#[test]
fn bounded_and_replay_safe() {
    assert!(admits(true, 255, 63));
    assert!(!admits(true, 256, 1));
    assert!(!admits(false, 64, 1));
    assert!(!admits(true, 65, 64));
    assert!(retry(true, false, 502, false, false));
    assert!(!retry(false, true, 0, false, false));
    assert!(!retry(true, false, 504, false, true));
    assert!(!retry(true, true, 0, true, false));
}
