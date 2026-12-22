//! java.security host shims.

use crate::vm::native::*;

#[cfg(feature = "java")]
mod certificate;
mod key_store;
#[cfg(feature = "java")]
mod client;
pub(crate) use ssl_context::client_identity;
#[cfg(all(test, feature = "java"))]
pub(crate) use client::test_client_factory;
mod message_digest;
mod p256_keys;
mod secure_random;
mod ssl_context;
#[cfg(feature = "java")]
mod trust_manager_factory;

#[cfg(test)]
mod tests;

fn run_guest_action(vm: &mut Vm, args: &[JValue]) -> R {
    // The guest action retains the same sandbox grants as its caller.
    inv_virt(vm, args[0], "run", "()Ljava/lang/Object;", &[])
}

const ACCESS_TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/security/AccessController;"]
        static "doPrivileged" "(Ljava/security/PrivilegedAction;)Ljava/lang/Object;" => rooted_native!(run_guest_action);
    // The runtime enforces rights through its own sandbox, not AccessController.
    ["Ljava/security/AccessControlContext;"] instance "checkPermission" "(Ljava/security/Permission;)V" => return_void;
    ["Ljava/lang/SecurityManager;"]
        instance "getSecurityContext" "()Ljava/lang/Object;" => return_void;
        instance "checkPermission" "(Ljava/security/Permission;)V" => return_void;
};

/// All java.security native tables, grouped for `register`.
pub(crate) const SECURITY_TABLE: &[&[NativeEntry]] = &[
    ACCESS_TABLE,
    #[cfg(feature = "java")]
    certificate::TABLE,
    key_store::TABLE,
    #[cfg(feature = "java")]
    client::TABLE,
    message_digest::TABLE,
    p256_keys::agreement::TABLE,
    p256_keys::TABLE,
    p256_keys::specs::TABLE,
    secure_random::TABLE,
    ssl_context::TABLE,
    #[cfg(feature = "java")]
    trust_manager_factory::TABLE,
];
