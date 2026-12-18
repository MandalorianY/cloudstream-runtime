//! Apple implementations selected by the platform boundary.

#[cfg(vm_crypto)]
pub(super) mod cipher;
#[cfg(vm_crypto)]
pub(super) mod rsa;
#[cfg(vm_timezone)]
pub(super) mod timezone;
