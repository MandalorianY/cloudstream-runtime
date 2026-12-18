//! Native defaults and build-time feature reporting.
pub const NATIVE_TEXT: bool = cfg!(all(vm_graphics, feature = "android"));
pub const JPEG_ENCODING: bool = cfg!(all(vm_graphics, feature = "android"));
pub const SYSTEM_TIMEZONE: bool = cfg!(vm_timezone);

pub(super) fn fill_os(bytes: &mut [i8]) -> std::io::Result<()> {
    // Signed and unsigned byte slices have identical layout and accept every bit pattern.
    let output =
        unsafe { std::slice::from_raw_parts_mut(bytes.as_mut_ptr().cast::<u8>(), bytes.len()) };
    getrandom::fill(output).map_err(|_| std::io::Error::other("OS entropy unavailable"))
}

#[cfg(any(vm_crypto, vm_timezone))]
mod apple;

#[cfg(all(test, vm_crypto))]
pub(super) use apple::rsa::tests::fixture as test_rsa_key;
#[cfg(vm_timezone)]
pub use apple::timezone::system_offset_millis;
#[cfg(vm_crypto)]
pub(super) use apple::{cipher::Cryptor as LegacyCipher, rsa::PublicKey as RsaPublicKey};

#[cfg(not(vm_timezone))]
pub fn system_offset_millis(_: i64) -> i32 {
    0
}
