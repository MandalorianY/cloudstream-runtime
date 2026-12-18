//! VM error translation for Java-facing shims.

use super::*;

pub(crate) fn nat_fatal(e: JvmError) -> NatErr {
    match e {
        JvmError::Uncaught(t) => NatErr::Throw(t),
        e => NatErr::Fatal(e),
    }
}

/// Enforces a sandbox capability for a Java-facing native. Public host
/// natives use `Vm::check_permission` and receive a VM resolution error;
/// guest Java APIs must observe the JVM-compatible SecurityException.
pub(crate) fn check_native_permission(
    vm: &mut Vm,
    permission: &crate::permission::Permission,
) -> Result<(), NatErr> {
    if vm.has_permission(permission) {
        Ok(())
    } else {
        Err(NatErr::Throw(vm.throwable_of(
            "Ljava/lang/SecurityException;",
            format!("permission denied: {permission:?}"),
        )))
    }
}

#[track_caller]
pub(crate) fn npe(vm: &mut Vm) -> NatErr {
    if std::env::var("DEXVM_NATIVE_ERRORS").is_ok() {
        eprintln!(
            "Native null/type error at {}; recent methods: {:?}",
            std::panic::Location::caller(),
            vm.recent_methods()
        );
    }
    if std::env::var("DEXVM_TRACE").is_ok() {
        eprintln!("NPE@native");
    }
    NatErr::Throw(vm.err_npe())
}
pub(crate) fn iae(vm: &mut Vm, m: impl Into<String>) -> NatErr {
    NatErr::Throw(vm.err_iae(m))
}
pub(crate) fn uoe(vm: &mut Vm, m: impl Into<String>) -> NatErr {
    NatErr::Throw(vm.err_uoe(m))
}
pub(crate) fn nfe(vm: &mut Vm, m: impl Into<String>) -> NatErr {
    NatErr::Throw(vm.err_nfe(m))
}
#[cfg(any(feature = "android", feature = "okhttp"))]
pub(crate) fn fnf(vm: &mut Vm, m: impl Into<String>) -> NatErr {
    NatErr::Throw(vm.err_fnf(m))
}
pub(crate) fn ioe(vm: &mut Vm, m: impl Into<String>) -> NatErr {
    NatErr::Throw(vm.err_ioe(m))
}
pub(crate) fn aioobe(vm: &mut Vm, idx: i32, len: i32) -> NatErr {
    NatErr::Throw(vm.err_aioobe(idx, len))
}
pub(crate) fn ioobe(vm: &mut Vm, idx: i32) -> NatErr {
    NatErr::Throw(vm.err_ioobe(idx))
}
pub(crate) fn sioobe(vm: &mut Vm, m: impl Into<String>) -> NatErr {
    NatErr::Throw(vm.err_sioobe(m))
}
pub(crate) fn cce(vm: &mut Vm, m: impl Into<String>) -> NatErr {
    NatErr::Throw(vm.err_cce(m))
}
pub(super) fn guest_exception(vm: &mut Vm, class: &str, message: impl Into<String>) -> NatErr {
    NatErr::Throw(vm.throwable_of(class, message))
}

pub(crate) fn no_such_elem(vm: &mut Vm) -> NatErr {
    guest_exception(vm, "Ljava/util/NoSuchElementException;", "No value present")
}
