//! JSSE trust descriptions. These are not usable trust managers without a host evaluator.

use super::key_store;
use crate::vm::native::*;
use crate::vm::object::TrustStoreIntent;
use sha2::{Digest, Sha256};

const FACTORY: &str = "Ljavax/net/ssl/TrustManagerFactory;";

fn get_instance(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(algorithm) = peek_str(vm, args[0]) else {
        return Err(npe(vm));
    };
    if !algorithm.eq_ignore_ascii_case("PKIX") {
        return Err(guest_exception(
            vm,
            "Ljava/security/NoSuchAlgorithmException;",
            "Only the PKIX trust policy can be represented",
        ));
    }
    alloc(vm, FACTORY, Native::TrustManagerFactory(None))
}

fn init(vm: &mut Vm, args: &[JValue]) -> R {
    let factory = args[0];
    let store = args[1];
    let intent = if store.is_null_ref() {
        TrustStoreIntent::System
    } else {
        let entries = match key_store::entries(vm, store) {
            Ok(entries) => entries,
            Err(reason) => return Err(key_store::error(vm, reason)),
        };
        vm.execution
            .check_exact_allocation(entries.len() * std::mem::size_of::<[u8; 32]>())
            .map_err(nat_fatal)?;
        let mut ids: Vec<[u8; 32]> = entries
            .iter()
            .map(|(_, der, _)| Sha256::digest(der).into())
            .collect();
        ids.sort_unstable();
        ids.dedup();
        TrustStoreIntent::CertificateFingerprints(ids)
    };
    require_payload!(mut vm, factory => Native::TrustManagerFactory(state));
    *state = Some(intent);
    vm.arena.update_payload_size(factory.as_obj());
    Ok(JValue::Null)
}

fn managers(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::TrustManagerFactory(intent));
    if intent.is_none() {
        return Err(guest_exception(
            vm,
            "Ljava/lang/IllegalStateException;",
            "TrustManagerFactory not initialized",
        ));
    }
    if matches!(intent, Some(TrustStoreIntent::System)) {
        let marker = opaque_object(vm, "Lorg/dexvm/security/SystemTrustManager;")?;
        return object_array(vm, "Ljavax/net/ssl/TrustManager;", vec![marker]);
    }
    // Neither SSLContext nor the current HTTP wire can enforce this intent.
    // Never return an opaque or permissive manager that lets a request proceed.
    Err(guest_exception(
        vm,
        "Ljava/lang/UnsupportedOperationException;",
        "Scoped TLS trust policy is unsupported without a host evaluator",
    ))
}

pub(super) const TABLE: &[NativeEntry] = binding_table! {
    [FACTORY]
        static "getDefaultAlgorithm" "()Ljava/lang/String;" => |vm, _| Ok(vm.alloc_string("PKIX"));
        static "getInstance" "(Ljava/lang/String;)Ljavax/net/ssl/TrustManagerFactory;" => get_instance;
        instance "init" "(Ljava/security/KeyStore;)V" => init;
        instance "getTrustManagers" "()[Ljavax/net/ssl/TrustManager;" => managers;
};
