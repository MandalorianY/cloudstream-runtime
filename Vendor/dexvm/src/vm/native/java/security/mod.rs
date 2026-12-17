//! java.security host shims.

use crate::vm::native::*;

#[cfg(feature = "java")]
mod certificate;
mod message_digest;
mod p256_keys;
mod secure_random;
mod ssl_context;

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

fn android_key_store(vm: &mut Vm, provider: &str) -> R {
    if !provider.eq_ignore_ascii_case("AndroidKeyStore") {
        return Err(NatErr::Throw(vm.throwable_of(
            "Ljava/security/KeyStoreException;",
            format!("KeyStore provider unavailable: {provider}"),
        )));
    }
    opaque_object(vm, "Ljava/security/KeyStore;")
}

fn key_store_instance(vm: &mut Vm, args: &[JValue]) -> R {
    // The runtime has no hardware keystore: serve an empty software store for
    // AndroidKeyStore so attested-signing helpers take their documented
    // fallback path. Other providers keep failing loudly rather than silently
    // losing key material.
    let provider = jstr(vm, args[0])?;
    android_key_store(vm, &provider)
}

const KEY_STORE_TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/security/KeyStore;"]
        static "getInstance" "(Ljava/lang/String;)Ljava/security/KeyStore;" => key_store_instance;
        static "getInstance" "(Ljava/lang/String;Ljava/lang/String;)Ljava/security/KeyStore;" => |vm, args| {
            let provider = jstr(vm, args[1])?;
            android_key_store(vm, &provider)
        };
        static "getDefaultType" "()Ljava/lang/String;" => |vm, _| Ok(vm.alloc_string("AndroidKeyStore"));
        instance "load" ["(Ljava/security/KeyStore$LoadStoreParameter;)V", "(Ljava/io/InputStream;[C)V"] => return_void;
        instance "store" "(Ljava/security/KeyStore$LoadStoreParameter;)V" => return_void;
        instance "containsAlias" "(Ljava/lang/String;)Z" => return_int::<0>;
        instance "isKeyEntry" "(Ljava/lang/String;)Z" => return_int::<0>;
        instance "getKey" "(Ljava/lang/String;[C)Ljava/security/Key;" => return_void;
        instance "getCertificate" "(Ljava/lang/String;)Ljava/security/cert/Certificate;" => return_void;
        instance "getCertificateChain" "(Ljava/lang/String;)[Ljava/security/cert/Certificate;" => return_void;
        instance "deleteEntry" "(Ljava/lang/String;)V" => return_void;
        instance "setKeyEntry" "(Ljava/lang/String;Ljava/security/Key;[C[Ljava/security/cert/Certificate;)V" => return_void;
};

/// All java.security native tables, grouped for `register`.
pub(crate) const SECURITY_TABLE: &[&[NativeEntry]] = &[
    ACCESS_TABLE,
    #[cfg(feature = "java")]
    certificate::TABLE,
    KEY_STORE_TABLE,
    message_digest::TABLE,
    p256_keys::TABLE,
    p256_keys::specs::TABLE,
    secure_random::TABLE,
    ssl_context::TABLE,
];
