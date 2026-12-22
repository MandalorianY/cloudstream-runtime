//! Unit tests for the java.security host shims.

use super::message_digest::*;
use super::secure_random::*;
use crate::vm::native::*;

#[test]
fn secure_random_uses_secure_overrides_when_passed_as_random() {
    with_vm(|vm| {
        let secure = vm
            .ensure_class_by_desc("Ljava/security/SecureRandom;")
            .unwrap();
        let random = vm.ensure_class_by_desc("Ljava/util/Random;").unwrap();
        assert!(vm.is_assignable(secure, random).unwrap());
        let value = alloc(vm, "Ljava/security/SecureRandom;", Native::SecureRandom(0)).unwrap();
        assert!(matches!(
            vm.invoke_virtual_args(value, "nextLong", "()J", vec![])
                .unwrap(),
            JValue::Long(_)
        ));
        assert!(
            matches!(vm.invoke_virtual_args(value, "nextDouble", "()D", vec![]).unwrap(), JValue::Double(n) if (0.0..1.0).contains(&n))
        );
    });
}

#[test]
fn secure_random_integer_bounds_and_invalid_arguments() {
    with_vm(|vm| {
        let random = alloc(vm, "Ljava/security/SecureRandom;", Native::SecureRandom(0)).unwrap();
        for bound in [1, 2, 10, 257, i32::MAX] {
            for _ in 0..64 {
                let result = sr_next_int_bound(vm, &[random, JValue::Int(bound)]).unwrap();
                let JValue::Int(value) = result else {
                    panic!("integer");
                };
                assert!((0..bound).contains(&value));
            }
        }
        for bound in [0, -1, i32::MIN] {
            assert!(matches!(
                sr_next_int_bound(vm, &[random, JValue::Int(bound)]),
                Err(NatErr::Throw(_))
            ));
        }
    });
}

fn jbytes(vm: &mut Vm, v: JValue) -> Vec<u8> {
    bytes_of(vm, v).unwrap()
}

/// The test fixture dex has no `[B` type, so alloc_arr falls back to a
/// zero-filled array; fill the payload after allocation instead.
fn filled_bytes(vm: &mut Vm, data: &[u8]) -> JValue {
    let arr = alloc_empty_arr(vm, "B").unwrap();
    if let Some(Native::Array(ArrayData::Byte(bs))) = payload_mut(vm, arr) {
        bs.extend(data.iter().map(|&b| b as i8));
    }
    arr
}

fn digest_bytes(vm: &mut Vm, algo: &str, data: &[u8]) -> Vec<u8> {
    let name = vm.alloc_string(algo);
    let md = md_get_instance(vm, &[name]).unwrap();
    let input = filled_bytes(vm, data);
    md_update(vm, &[md, input]).unwrap();
    let out = md_digest(vm, &[md]).unwrap();
    jbytes(vm, out)
}

#[test]
fn array_roundtrip() {
    with_vm(|vm| {
        let v = filled_bytes(vm, b"hello");
        assert_eq!(bytes_of(vm, v).unwrap(), b"hello");
    });
}

#[test]
fn digest_of_direct() {
    assert_eq!(
        digest_of(ALGO_SHA256, b"abc")
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>(),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

#[test]
fn sha256_matches_known_vector() {
    with_vm(|vm| {
        let hexd = digest_bytes(vm, "SHA-256", b"abc")
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        assert_eq!(
            hexd,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    });
}

#[test]
fn md5_and_sha1_vectors() {
    with_vm(|vm| {
        let mut hexd = |algo: &str, data: &[u8]| {
            digest_bytes(vm, algo, data)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        };
        assert_eq!(hexd("MD5", b"abc"), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(
            hexd("SHA-1", b"abc"),
            "a9993e364706816aba3e25717850c26c9cd0d89d"
        );
    });
}

#[test]
fn digest_with_input_and_reset_semantics() {
    with_vm(|vm| {
        let name = vm.alloc_string("SHA-256");
        let md = md_get_instance(vm, &[name]).unwrap();
        let input = filled_bytes(vm, b"abc");
        let out = md_digest_input(vm, &[md, input]).unwrap();
        let hexd = jbytes(vm, out)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        assert!(hexd.starts_with("ba7816bf"));
        // digest() reset the state: a fresh digest of "" differs
        let out = md_digest(vm, &[md]).unwrap();
        let empty = jbytes(vm, out);
        assert!(!empty.is_empty());
    });
}

#[test]
fn secure_random_fills_bytes_and_advances() {
    with_vm(|vm| {
        let a = alloc(vm, "Ljava/security/SecureRandom;", Native::SecureRandom(0)).unwrap();
        let b1 = byte_array(vm, vec![0; 16]).unwrap();
        let b2 = byte_array(vm, vec![0; 16]).unwrap();
        sr_next_bytes(vm, &[a, b1]).unwrap();
        sr_next_bytes(vm, &[a, b2]).unwrap();
        let v1 = bytes_of(vm, b1).unwrap();
        let v2 = bytes_of(vm, b2).unwrap();
        assert!(v1.iter().any(|&b| b != 0));
        assert!(v2.iter().any(|&b| b != 0));
        assert_ne!(v1, v2);
    });
}

#[test]
fn secure_random_constructor_initializes_receiver_and_seed_does_not_replay() {
    with_vm(|vm| {
        let cid = vm
            .ensure_class_by_desc("Ljava/security/SecureRandom;")
            .unwrap();
        let receiver = JValue::Obj(vm.alloc_instance(cid).unwrap());
        assert_eq!(
            vm.invoke_virtual_args(receiver, "<init>", "()V", vec![])
                .unwrap(),
            JValue::Null
        );
        let seed = byte_array(vm, vec![1; 32]).unwrap();
        let first = byte_array(vm, vec![0; 32]).unwrap();
        let second = byte_array(vm, vec![0; 32]).unwrap();
        sr_set_seed(vm, &[receiver, seed]).unwrap();
        sr_next_bytes(vm, &[receiver, first]).unwrap();
        sr_set_seed(vm, &[receiver, seed]).unwrap();
        sr_next_bytes(vm, &[receiver, second]).unwrap();
        assert_ne!(bytes_of(vm, first).unwrap(), bytes_of(vm, second).unwrap());
    });
}

#[cfg(feature = "java")]
mod software_certificates {
    use super::*;
    use crate::vm::object::TrustStoreIntent;
    use sha2::{Digest, Sha256};
    use std::io;

    const STORE: &str = "Ljava/security/KeyStore;";
    const FACTORY: &str = "Ljavax/net/ssl/TrustManagerFactory;";
    const LOAD: &str = "(Ljava/io/InputStream;[C)V";
    const SET: &str = "(Ljava/lang/String;Ljava/security/cert/Certificate;)V";
    const GET: &str = "(Ljava/lang/String;)Ljava/security/cert/Certificate;";
    const KEYSTORE_EXCEPTION: &str = "java.security.KeyStoreException";

    fn invoke(vm: &mut Vm, receiver: JValue, name: &str, sig: &str, args: &[JValue]) -> R {
        inv_virt(vm, receiver, name, sig, args)
    }

    fn assert_throws(vm: &Vm, result: R, class: &str) -> String {
        let Err(NatErr::Throw(id)) = result else {
            panic!("expected {class}, got {result:?}");
        };
        assert_eq!(
            vm.class_desc_str(vm.arena.objects[id as usize].class),
            class
        );
        match payload(vm, JValue::Obj(id)) {
            Some(Native::Throwable { message, .. }) => message.clone().unwrap_or_default(),
            _ => panic!("missing throwable payload"),
        }
    }

    fn keystore(vm: &mut Vm, name: &str) -> JValue {
        let kind = new_str(vm, name);
        vm.invoke_static(
            STORE,
            "getInstance",
            "(Ljava/lang/String;)Ljava/security/KeyStore;",
            vec![kind],
        )
        .unwrap()
    }

    fn load(vm: &mut Vm, store: JValue) -> R {
        invoke(vm, store, "load", LOAD, &[JValue::Null, JValue::Null])
    }

    fn certificate(vm: &mut Vm) -> JValue {
        let algorithm = new_str(vm, "X.509");
        let parser = vm
            .invoke_static(
                "Ljava/security/cert/CertificateFactory;",
                "getInstance",
                "(Ljava/lang/String;)Ljava/security/cert/CertificateFactory;",
                vec![algorithm],
            )
            .unwrap();
        let pem = include_bytes!("../../../../../../../Tests/Fixtures/x509-certificate.pem");
        let input = byte_input(vm, pem.to_vec().into()).unwrap();
        invoke(
            vm,
            parser,
            "generateCertificate",
            "(Ljava/io/InputStream;)Ljava/security/cert/Certificate;",
            &[input],
        )
        .unwrap()
    }

    fn encoded(vm: &mut Vm, cert: JValue) -> Vec<u8> {
        let bytes = invoke(vm, cert, "getEncoded", "()[B", &[]).unwrap();
        bytes_of(vm, bytes).unwrap()
    }

    #[test]
    fn certificate_store_loads_isolated_entries_and_returns_immutable_copies() {
        let mut vm = Vm::new(vec![], Box::new(io::sink())).unwrap();
        let default = vm
            .invoke_static(STORE, "getDefaultType", "()Ljava/lang/String;", vec![])
            .unwrap();
        assert_eq!(peek_str(&vm, default), Some("PKCS12"));
        let store = keystore(&mut vm, "PKCS12");
        let other_store = keystore(&mut vm, "PKCS12");
        let alias = new_str(&mut vm, "Fixture");
        let case_variant = new_str(&mut vm, "FIXTURE");
        let empty = new_str(&mut vm, "");
        let cert = certificate(&mut vm);
        let der = encoded(&mut vm, cert);

        let unloaded = invoke(&mut vm, store, "setCertificateEntry", SET, &[alias, cert]);
        assert_throws(&vm, unloaded, KEYSTORE_EXCEPTION);
        load(&mut vm, store).unwrap();
        load(&mut vm, other_store).unwrap();
        invoke(&mut vm, store, "setCertificateEntry", SET, &[alias, cert]).unwrap();
        invoke(&mut vm, store, "setCertificateEntry", SET, &[empty, cert]).unwrap();
        let found = invoke(&mut vm, store, "getCertificate", GET, &[case_variant]).unwrap();
        assert_eq!(encoded(&mut vm, found), der);
        let empty_found = invoke(&mut vm, store, "getCertificate", GET, &[empty]).unwrap();
        assert_eq!(encoded(&mut vm, empty_found), der);
        assert!(
            invoke(&mut vm, other_store, "getCertificate", GET, &[alias])
                .unwrap()
                .is_null_ref()
        );
        assert_eq!(
            invoke(
                &mut vm,
                store,
                "containsAlias",
                "(Ljava/lang/String;)Z",
                &[case_variant]
            )
            .unwrap(),
            JValue::Int(1)
        );

        // The guest-writable encoded fields and getEncoded() results must not mutate
        // the certificate snapshot held by the software store.
        let bogus = byte_array(&mut vm, vec![1, 2, 3]).unwrap();
        assert!(vm.instance_field_set(cert.as_obj(), "encoded", bogus));
        assert!(vm.instance_field_set(found.as_obj(), "encoded", bogus));
        let stable = invoke(&mut vm, store, "getCertificate", GET, &[alias]).unwrap();
        assert_eq!(encoded(&mut vm, stable), der);
        invoke(
            &mut vm,
            store,
            "deleteEntry",
            "(Ljava/lang/String;)V",
            &[case_variant],
        )
        .unwrap();
        assert!(invoke(&mut vm, store, "getCertificate", GET, &[alias])
            .unwrap()
            .is_null_ref());
        load(&mut vm, store).unwrap();
        assert!(invoke(&mut vm, store, "getCertificate", GET, &[empty])
            .unwrap()
            .is_null_ref());
    }

    #[test]
    fn certificate_store_rejects_malformed_and_oversized_input_without_changing_entries() {
        let mut vm = Vm::new(vec![], Box::new(io::sink())).unwrap();
        let store = keystore(&mut vm, "pkcs12");
        load(&mut vm, store).unwrap();
        let alias = new_str(&mut vm, "fixture");
        let cert = certificate(&mut vm);
        invoke(&mut vm, store, "setCertificateEntry", SET, &[alias, cert]).unwrap();
        let null_alias = invoke(
            &mut vm,
            store,
            "setCertificateEntry",
            SET,
            &[JValue::Null, cert],
        );
        assert_throws(&vm, null_alias, "java.lang.NullPointerException");
        let null_cert = invoke(
            &mut vm,
            store,
            "setCertificateEntry",
            SET,
            &[alias, JValue::Null],
        );
        assert_throws(&vm, null_cert, KEYSTORE_EXCEPTION);
        let loaded_input = byte_input(&mut vm, vec![1, 2, 3].into()).unwrap();
        let unsupported_load = invoke(&mut vm, store, "load", LOAD, &[loaded_input, JValue::Null]);
        assert_throws(&vm, unsupported_load, "java.io.IOException");
        let overlong = new_str(&mut vm, &"a".repeat(513));
        let alias_limit = invoke(
            &mut vm,
            store,
            "setCertificateEntry",
            SET,
            &[overlong, cert],
        );
        assert_throws(&vm, alias_limit, KEYSTORE_EXCEPTION);

        let original = encoded(&mut vm, cert);
        for malformed in [vec![1, 2, 3], vec![0; 65_537]] {
            let bytes = byte_array(&mut vm, malformed).unwrap();
            assert!(vm.instance_field_set(cert.as_obj(), "encoded", bytes));
            let bad = invoke(&mut vm, store, "setCertificateEntry", SET, &[alias, cert]);
            assert_throws(&vm, bad, KEYSTORE_EXCEPTION);
        }
        let stable = invoke(&mut vm, store, "getCertificate", GET, &[alias]).unwrap();
        assert_eq!(encoded(&mut vm, stable), original);

        for index in 1..16 {
            let additional_alias = new_str(&mut vm, &format!("entry-{index}"));
            invoke(
                &mut vm,
                store,
                "setCertificateEntry",
                SET,
                &[additional_alias, stable],
            )
            .unwrap();
        }
        let extra = new_str(&mut vm, "extra");
        let overflow = invoke(&mut vm, store, "setCertificateEntry", SET, &[extra, stable]);
        assert_throws(&vm, overflow, KEYSTORE_EXCEPTION);
        invoke(&mut vm, store, "setCertificateEntry", SET, &[alias, stable]).unwrap();
    }

    #[test]
    fn client_identity_is_password_checked_and_frozen_into_socket_factory() {
        let mut vm = Vm::new(vec![], Box::new(io::sink())).unwrap();
        let kind = vm.alloc_string("EC");
        let generator = vm
            .invoke_static(
                "Ljava/security/KeyPairGenerator;",
                "getInstance",
                "(Ljava/lang/String;)Ljava/security/KeyPairGenerator;",
                vec![kind],
            )
            .unwrap();
        let pair = invoke(
            &mut vm,
            generator,
            "generateKeyPair",
            "()Ljava/security/KeyPair;",
            &[],
        )
        .unwrap();
        let key = invoke(
            &mut vm,
            pair,
            "getPrivate",
            "()Ljava/security/PrivateKey;",
            &[],
        )
        .unwrap();
        let der = encoded(&mut vm, key);
        let store = keystore(&mut vm, "PKCS12");
        load(&mut vm, store).unwrap();
        let cert = certificate(&mut vm);
        let leaf = encoded(&mut vm, cert);
        let alias = new_str(&mut vm, "client");
        let password = alloc_arr(&mut vm, "C", 1, || ArrayData::Char(vec![65])).unwrap();
        let chain = object_array(&mut vm, "Ljava/security/cert/Certificate;", vec![cert]).unwrap();
        let set_key = "(Ljava/lang/String;Ljava/security/Key;[C[Ljava/security/cert/Certificate;)V";
        assert!(invoke(
            &mut vm,
            store,
            "setKeyEntry",
            set_key,
            &[alias, key, password, JValue::Null]
        )
        .is_err());
        invoke(
            &mut vm,
            store,
            "setKeyEntry",
            set_key,
            &[alias, key, password, chain],
        )
        .unwrap();
        assert_eq!(
            invoke(
                &mut vm,
                store,
                "isKeyEntry",
                "(Ljava/lang/String;)Z",
                &[alias]
            )
            .unwrap(),
            JValue::Int(1)
        );
        assert!(invoke(&mut vm, store, "setCertificateEntry", SET, &[alias, cert]).is_err());
        let name = "Ljavax/net/ssl/KeyManagerFactory;";
        let algorithm = vm
            .invoke_static(name, "getDefaultAlgorithm", "()Ljava/lang/String;", vec![])
            .unwrap();
        let manager = vm
            .invoke_static(
                name,
                "getInstance",
                "(Ljava/lang/String;)Ljavax/net/ssl/KeyManagerFactory;",
                vec![algorithm],
            )
            .unwrap();
        let init = "(Ljava/security/KeyStore;[C)V";
        let managers = "()[Ljavax/net/ssl/KeyManager;";
        assert!(invoke(&mut vm, manager, "init", init, &[store, JValue::Null]).is_err());
        assert!(invoke(&mut vm, manager, "getKeyManagers", managers, &[]).is_err());
        invoke(&mut vm, manager, "init", init, &[store, password]).unwrap();
        load(&mut vm, store).unwrap();
        let keys = invoke(&mut vm, manager, "getKeyManagers", managers, &[]).unwrap();
        let tls = new_str(&mut vm, "TLS");
        let ctx = vm
            .invoke_static(
                "Ljavax/net/ssl/SSLContext;",
                "getInstance",
                "(Ljava/lang/String;)Ljavax/net/ssl/SSLContext;",
                vec![tls],
            )
            .unwrap();
        let init="([Ljavax/net/ssl/KeyManager;[Ljavax/net/ssl/TrustManager;Ljava/security/SecureRandom;)V";
        invoke(
            &mut vm,
            ctx,
            "init",
            init,
            &[keys, JValue::Null, JValue::Null],
        )
        .unwrap();
        let factory = invoke(
            &mut vm,
            ctx,
            "getSocketFactory",
            "()Ljavax/net/ssl/SSLSocketFactory;",
            &[],
        )
        .unwrap();
        invoke(&mut vm, ctx, "init", init, &[JValue::Null; 3]).unwrap();
        vm.gc(&[factory.as_obj()]);
        let snapshot = crate::vm::native::java::client_identity(&vm, factory).unwrap();
        assert!(snapshot == vec![der, leaf]);
    }

    #[test]
    fn pkix_distinguishes_system_trust_from_unsupported_custom_anchors() {
        let mut vm = Vm::new(vec![], Box::new(io::sink())).unwrap();
        let algorithm = vm
            .invoke_static(
                FACTORY,
                "getDefaultAlgorithm",
                "()Ljava/lang/String;",
                vec![],
            )
            .unwrap();
        assert_eq!(peek_str(&vm, algorithm), Some("PKIX"));
        let manager = vm
            .invoke_static(
                FACTORY,
                "getInstance",
                "(Ljava/lang/String;)Ljavax/net/ssl/TrustManagerFactory;",
                vec![algorithm],
            )
            .unwrap();
        let before = invoke(
            &mut vm,
            manager,
            "getTrustManagers",
            "()[Ljavax/net/ssl/TrustManager;",
            &[],
        );
        assert_throws(&vm, before, "java.lang.IllegalStateException");
        let store = keystore(&mut vm, "PKCS12");
        let uninitialized = invoke(
            &mut vm,
            manager,
            "init",
            "(Ljava/security/KeyStore;)V",
            &[store],
        );
        assert_throws(&vm, uninitialized, KEYSTORE_EXCEPTION);
        load(&mut vm, store).unwrap();
        let cert = certificate(&mut vm);
        let alias = new_str(&mut vm, "fixture");
        invoke(&mut vm, store, "setCertificateEntry", SET, &[alias, cert]).unwrap();
        for input in [JValue::Null, store] {
            invoke(
                &mut vm,
                manager,
                "init",
                "(Ljava/security/KeyStore;)V",
                &[input],
            )
            .unwrap();
            let pending = invoke(
                &mut vm,
                manager,
                "getTrustManagers",
                "()[Ljavax/net/ssl/TrustManager;",
                &[],
            );
            if input.is_null_ref() {
                assert!(
                    matches!(payload(&vm, pending.unwrap()),Some(Native::Array(ArrayData::Obj(items))) if items.len()==1)
                );
                continue;
            }
            assert!(
                assert_throws(&vm, pending, "java.lang.UnsupportedOperationException")
                    .contains("Scoped TLS trust policy")
            );
        }
        let expected = vec![<[u8; 32]>::from(Sha256::digest(encoded(&mut vm, cert)))];
        load(&mut vm, store).unwrap();
        assert!(matches!(
            payload(&vm, manager),
            Some(Native::TrustManagerFactory(Some(TrustStoreIntent::CertificateFingerprints(ids))))
                if ids == &expected
        ));
        let unknown = new_str(&mut vm, "not-a-trust-algorithm");
        let rejected = vm
            .invoke_static(
                FACTORY,
                "getInstance",
                "(Ljava/lang/String;)Ljavax/net/ssl/TrustManagerFactory;",
                vec![unknown],
            )
            .map_err(nat_fatal);
        assert_throws(&vm, rejected, "java.security.NoSuchAlgorithmException");
    }

    #[test]
    fn certificate_store_and_trust_intent_export_only_the_required_new_jvm_signatures() {
        let entries = native_tables();
        let audited = entries
            .into_iter()
            .flatten()
            .filter(|entry| {
                entry.class == FACTORY
                    || entry.class == STORE && entry.name == "setCertificateEntry"
            })
            .map(|entry| (entry.class, entry.name, entry.sig, entry.instance))
            .collect::<Vec<_>>();
        assert_eq!(
            audited,
            [
                (STORE, "setCertificateEntry", SET, true),
                (
                    FACTORY,
                    "getDefaultAlgorithm",
                    "()Ljava/lang/String;",
                    false
                ),
                (
                    FACTORY,
                    "getInstance",
                    "(Ljava/lang/String;)Ljavax/net/ssl/TrustManagerFactory;",
                    false
                ),
                (FACTORY, "init", "(Ljava/security/KeyStore;)V", true),
                (
                    FACTORY,
                    "getTrustManagers",
                    "()[Ljavax/net/ssl/TrustManager;",
                    true
                ),
            ]
        );
    }

    #[test]
    fn explicit_android_signing_store_remains_an_empty_fallback() {
        let mut vm = Vm::new(vec![], Box::new(io::sink())).unwrap();
        let store = keystore(&mut vm, "AndroidKeyStore");
        load(&mut vm, store).unwrap();
        let alias = new_str(&mut vm, "fixture");
        assert!(invoke(&mut vm, store, "getCertificate", GET, &[alias])
            .unwrap()
            .is_null_ref());
        assert_eq!(
            invoke(
                &mut vm,
                store,
                "isKeyEntry",
                "(Ljava/lang/String;)Z",
                &[alias]
            )
            .unwrap(),
            JValue::Int(0)
        );
        let cert = certificate(&mut vm);
        let direct = invoke(&mut vm, store, "setCertificateEntry", SET, &[alias, cert]);
        assert_throws(&vm, direct, KEYSTORE_EXCEPTION);
    }
}
