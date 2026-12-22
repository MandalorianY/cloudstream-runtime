//! JCA adapters for software P-256 keys and DER-encoded SHA256withECDSA.
use crate::vm::native::*;
use crate::vm::object::EcSignatureKey;
use p256::ecdsa::{
    signature::hazmat::{PrehashSigner, PrehashVerifier},
    Signature, SigningKey, VerifyingKey,
};
use p256::elliptic_curve::sec1::ToSec1Point;
use p256::elliptic_curve::zeroize::Zeroizing;
use p256::pkcs8::{DecodePrivateKey, EncodePrivateKey, EncodePublicKey};
use sha2::{Digest, Sha256};

pub(super) mod agreement;
pub(super) mod specs;

const GENERATOR: &str = "Ljava/security/KeyPairGenerator;";
const PAIR: &str = "Ljava/security/KeyPair;";
const FACTORY: &str = "Ljava/security/KeyFactory;";
const SIGNATURE: &str = "Ljava/security/Signature;";
const PRIVATE: &str = "Lorg/dexvm/security/P256PrivateKey;";
const PUBLIC: &str = "Lorg/dexvm/security/P256PublicKey;";
const POINT: &str = "Ljava/security/spec/ECPoint;";
const PARAMETERS: &str = "Ljava/security/spec/ECGenParameterSpec;";
const PRIVATE_SPEC: &str = "Ljava/security/spec/PKCS8EncodedKeySpec;";
const ALGORITHM_ERROR: &str = "Ljava/security/NoSuchAlgorithmException;";
const KEY_ERROR: &str = "Ljava/security/InvalidKeyException;";
const SIGNATURE_ERROR: &str = "Ljava/security/SignatureException;";

fn failure(vm: &mut Vm, class: &str, message: &str) -> NatErr {
    NatErr::Throw(vm.throwable_of(class, message))
}

fn instance(vm: &mut Vm, args: &[JValue], class: &str) -> R {
    #[cfg(vm_crypto)]
    if class == FACTORY && jstr(vm, args[0])?.eq_ignore_ascii_case("RSA") {
        return alloc(vm, FACTORY, Native::RsaFactory);
    }
    if !jstr(vm, args[0])?.eq_ignore_ascii_case("EC") {
        return Err(failure(vm, ALGORITHM_ERROR, "EC key algorithm required"));
    }
    alloc(vm, class, Native::Opaque)
}

fn named_provider(vm: &mut Vm, args: &[JValue]) -> R {
    let provider = jstr(vm, args[1])?;
    // Attested hardware keys are unavailable; serve the software P-256
    // backend so callers reach their ordinary failure/fallback path.
    if ["AndroidKeyStore", "DexVM-P256"]
        .iter()
        .any(|name| provider.eq_ignore_ascii_case(name))
    {
        return instance(vm, args, GENERATOR);
    }
    Err(failure(
        vm,
        "Ljava/security/NoSuchProviderException;",
        &provider,
    ))
}

fn is_android_key_spec(vm: &Vm, value: JValue) -> bool {
    match value {
        JValue::Obj(id) => vm
            .arena
            .get(id)
            .and_then(|object| vm.classes.get(object.class as usize))
            .is_some_and(|class| {
                vm.str_of(class.descriptor) == "Landroid/security/keystore/KeyGenParameterSpec;"
            }),
        _ => false,
    }
}

fn parameters_init(vm: &mut Vm, args: &[JValue]) -> R {
    jstr(vm, args[1])?;
    if !vm.instance_field_set(args[0].as_obj(), "name", args[1]) {
        return Err(npe(vm));
    }
    Ok(JValue::Null)
}

fn initialize(vm: &mut Vm, args: &[JValue]) -> R {
    if is_android_key_spec(vm, args[1]) {
        if vm
            .instance_field(args[1].as_obj(), "authenticationRequired")
            .is_some_and(|v| !v.is_zero())
        {
            return Err(failure(
                vm,
                "Ljava/security/InvalidAlgorithmParameterException;",
                "software keys cannot enforce device authentication",
            ));
        }
        return Ok(JValue::Null);
    }
    if specs::valid(vm, args[1]) {
        return Ok(JValue::Null);
    }
    let name = match args[1] {
        JValue::Obj(id) => vm
            .instance_field(id, "name")
            .and_then(|value| jstr(vm, value).ok()),
        _ => None,
    };
    if name.is_some_and(|name| {
        ["secp256r1", "prime256v1", "P-256"]
            .iter()
            .any(|supported| name.eq_ignore_ascii_case(supported))
    }) {
        return Ok(JValue::Null);
    }
    Err(failure(
        vm,
        "Ljava/security/InvalidAlgorithmParameterException;",
        "P-256 EC parameters required",
    ))
}

fn generate_pair(vm: &mut Vm, _args: &[JValue]) -> R {
    let mut random = Zeroizing::new([0u8; 32]);
    let secret = loop {
        vm.execution.check().map_err(nat_fatal)?;
        getrandom::fill(random.as_mut())
            .map_err(|_| NatErr::Fatal(JvmError::Fatal("OS entropy unavailable".into())))?;
        if let Ok(key) = p256::SecretKey::from_slice(random.as_ref()) {
            break key;
        }
    };
    let public = secret.public_key();
    let pair = alloc(vm, PAIR, Native::Opaque)?;
    vm.with_native_roots(&[pair], |vm, _| {
        let private = alloc(vm, PRIVATE, Native::EcPrivate(Box::new(secret)))?;
        vm.instance_field_set(pair.as_obj(), "privateKey", private);
        let public = alloc(vm, PUBLIC, Native::EcPublic(Box::new(public)))?;
        vm.instance_field_set(pair.as_obj(), "publicKey", public);
        Ok(pair)
    })
}

fn encoded_key(vm: &mut Vm, args: &[JValue]) -> R {
    let encoded = match payload(vm, args[0]) {
        #[cfg(feature = "java")]
        Some(Native::RsaPrivate(bytes)) => return byte_array(vm, bytes.to_vec()),
        Some(Native::RsaPublic(bytes)) => return byte_array(vm, bytes.clone()),
        Some(Native::EcPrivate(key)) => key.to_pkcs8_der().map(|der| der.as_bytes().to_vec()),
        Some(Native::EcPublic(key)) => key
            .to_public_key_der()
            .map(|der| der.as_bytes().to_vec())
            .map_err(p256::pkcs8::Error::PublicKey),
        _ => return Ok(JValue::Null),
    };
    let encoded = encoded.map_err(|_| failure(vm, KEY_ERROR, "EC key encoding failed"))?;
    byte_array(vm, encoded)
}

fn private_spec_init(vm: &mut Vm, args: &[JValue]) -> R {
    let data = bytes_of(vm, args[1]).ok_or_else(|| npe(vm))?;
    let data = byte_array(vm, data)?;
    if !vm.instance_field_set(args[0].as_obj(), "encodedKey", data) {
        return Err(npe(vm));
    }
    Ok(JValue::Null)
}

fn decode_public(vm: &mut Vm, args: &[JValue]) -> R {
    if let Some(result) = specs::decode(vm, args, false) {
        return result;
    }
    let JValue::Obj(spec) = args[1] else {
        return Err(npe(vm));
    };
    let bytes = vm
        .instance_field(spec, "encodedKey")
        .and_then(|v| bytes_of(vm, v))
        .ok_or_else(|| npe(vm))?;
    let error = "Ljava/security/spec/InvalidKeySpecException;";
    #[cfg(vm_crypto)]
    if matches!(payload(vm, args[0]), Some(Native::RsaFactory)) {
        crate::vm::platform::RsaPublicKey::parse(&bytes).map_err(|e| failure(vm, error, e))?;
        return alloc(
            vm,
            "Lorg/dexvm/security/RsaPublicKey;",
            Native::RsaPublic(bytes),
        );
    }
    use p256::pkcs8::DecodePublicKey;
    let key = p256::PublicKey::from_public_key_der(&bytes)
        .map_err(|_| failure(vm, error, "Invalid P-256 public key"))?;
    alloc(vm, PUBLIC, Native::EcPublic(Box::new(key)))
}

fn decode_private(vm: &mut Vm, args: &[JValue]) -> R {
    if let Some(result) = specs::decode(vm, args, true) {
        return result;
    }
    if matches!(payload(vm, args[0]), Some(Native::RsaFactory)) {
        #[cfg(feature = "java")]
        return super::client::import_rsa(vm, args[1]);
        #[cfg(not(feature = "java"))]
        return Err(failure(
            vm,
            KEY_ERROR,
            "RSA private key import is unavailable",
        ));
    }
    let JValue::Obj(spec) = args[1] else {
        return Err(npe(vm));
    };
    let encoded = vm
        .instance_field(spec, "encodedKey")
        .and_then(|value| bytes_of(vm, value).map(Zeroizing::new));
    let key = encoded
        .and_then(|data| p256::SecretKey::from_pkcs8_der(&data).ok())
        .ok_or_else(|| {
            failure(
                vm,
                "Ljava/security/spec/InvalidKeySpecException;",
                "Invalid PKCS#8 P-256 key",
            )
        })?;
    alloc(vm, PRIVATE, Native::EcPrivate(Box::new(key)))
}

fn affine(vm: &mut Vm, args: &[JValue], x: bool) -> R {
    let Some(Native::EcPublic(key)) = payload(vm, args[0]) else {
        let v = specs::coordinate(vm, args[0], x);
        if !matches!(v, JValue::Null) {
            return Ok(v);
        }
        return Err(npe(vm));
    };
    let point = key.to_sec1_point(false);
    let coordinate = (if x { point.x() } else { point.y() }).ok_or_else(|| npe(vm))?;
    alloc(
        vm,
        "Ljava/math/BigInteger;",
        Native::BigInt(num_bigint::BigInt::from_bytes_be(
            num_bigint::Sign::Plus,
            coordinate,
        )),
    )
}

fn signature_instance(vm: &mut Vm, args: &[JValue]) -> R {
    if !jstr(vm, args[0])?.eq_ignore_ascii_case("SHA256withECDSA") {
        return Err(failure(vm, ALGORITHM_ERROR, "SHA256withECDSA required"));
    }
    alloc(
        vm,
        SIGNATURE,
        Native::EcSignature(Box::new((Sha256::new(), None))),
    )
}

fn signature_init(vm: &mut Vm, args: &[JValue], signing: bool) -> R {
    let key = match (signing, payload(vm, args[1])) {
        (true, Some(Native::EcPrivate(key))) => EcSignatureKey::Private(key.clone()),
        (false, Some(Native::EcPublic(key))) => EcSignatureKey::Public(key.clone()),
        _ => return Err(failure(vm, KEY_ERROR, "P-256 key required")),
    };
    require_payload!(mut vm, args[0] => Native::EcSignature(state));
    **state = (Sha256::new(), Some(key));
    Ok(JValue::Null)
}

fn signature_update(vm: &mut Vm, args: &[JValue]) -> R {
    let data = bytes_of(vm, args[1]).ok_or_else(|| npe(vm))?;
    match payload_mut(vm, args[0]) {
        Some(Native::EcSignature(state)) if state.1.is_some() => state.0.update(data),
        _ => {
            return Err(failure(
                vm,
                SIGNATURE_ERROR,
                "Signature must be initialized",
            ))
        }
    }
    Ok(JValue::Null)
}

fn sign(vm: &mut Vm, args: &[JValue]) -> R {
    let signature: Signature = match payload_mut(vm, args[0]) {
        Some(Native::EcSignature(state)) if matches!(state.1, Some(EcSignatureKey::Private(_))) => {
            let Some(EcSignatureKey::Private(key)) = &state.1 else {
                unreachable!()
            };
            SigningKey::from(key.as_ref()).sign_prehash(&state.0.finalize_reset())
        }
        _ => {
            return Err(failure(
                vm,
                SIGNATURE_ERROR,
                "Signature must be initialized for signing",
            ))
        }
    }
    .map_err(|_| failure(vm, SIGNATURE_ERROR, "ECDSA signing failed"))?;
    byte_array(vm, signature.to_der().as_bytes().to_vec())
}

fn verify(vm: &mut Vm, args: &[JValue]) -> R {
    let signature = bytes_of(vm, args[1]).ok_or_else(|| npe(vm))?;
    let valid = match payload_mut(vm, args[0]) {
        Some(Native::EcSignature(state)) if matches!(state.1, Some(EcSignatureKey::Public(_))) => {
            let Some(EcSignatureKey::Public(key)) = &state.1 else {
                unreachable!()
            };
            let hash = state.0.finalize_reset();
            Signature::from_der(&signature).is_ok_and(|signature| {
                VerifyingKey::from(key.as_ref())
                    .verify_prehash(&hash, &signature)
                    .is_ok()
            })
        }
        _ => {
            return Err(failure(
                vm,
                SIGNATURE_ERROR,
                "Signature must be initialized for verification",
            ))
        }
    };
    Ok(JValue::Int(i32::from(valid)))
}

pub(super) const TABLE: &[NativeEntry] = binding_table! {
    [GENERATOR]
        instance "initialize" "(I)V" => |vm, a| {
            if a[1].as_int() != 256 {
                return Err(failure(
                    vm,
                    "Ljava/security/InvalidParameterException;",
                    "Only P-256 is available",
                ));
            }
            Ok(JValue::Null)
        };
        static "getInstance" "(Ljava/lang/String;)Ljava/security/KeyPairGenerator;" => |vm, args| instance(vm, args, GENERATOR);
        static "getInstance" "(Ljava/lang/String;Ljava/lang/String;)Ljava/security/KeyPairGenerator;" => named_provider;
        instance "initialize" "(Ljava/security/spec/AlgorithmParameterSpec;)V" => initialize;
        instance "initialize" "(Ljava/security/spec/AlgorithmParameterSpec;Ljava/security/SecureRandom;)V" => initialize;
        instance "generateKeyPair" "()Ljava/security/KeyPair;" => rooted_native!(generate_pair);
    [PAIR]
        instance "<init>" "(Ljava/security/PublicKey;Ljava/security/PrivateKey;)V" => |vm,a| {
            if !vm.instance_field_set(a[0].as_obj(), "publicKey",a[1])
                || !vm.instance_field_set(a[0].as_obj(), "privateKey", a[2]) {
                return Err(iae(vm, "invalid KeyPair receiver"));
            }
            Ok(JValue::Null)
        };
        instance "getPrivate" "()Ljava/security/PrivateKey;" => |vm, args| Ok(vm
        .instance_field(args[0].as_obj(), "privateKey")
        .unwrap_or(JValue::Null));
        instance "getPublic" "()Ljava/security/PublicKey;" => |vm, args| Ok(vm
        .instance_field(args[0].as_obj(), "publicKey")
        .unwrap_or(JValue::Null));
    ["Ljava/security/Key;"] instance "getEncoded" "()[B" => encoded_key;
    ["Ljava/security/interfaces/ECPublicKey;"]
        instance "getW" "()Ljava/security/spec/ECPoint;" => |vm, args| {
            let Some(Native::EcPublic(key)) = payload(vm, args[0]).cloned() else {
                return Err(npe(vm));
            };
            alloc(vm, POINT, Native::EcPublic(key))
        };
    [POINT]
        instance "getAffineX" "()Ljava/math/BigInteger;" => |vm, args| affine(vm, args, true);
        instance "getAffineY" "()Ljava/math/BigInteger;" => |vm, args| affine(vm, args, false);
    [PARAMETERS] instance "<init>" "(Ljava/lang/String;)V" => parameters_init;
    [FACTORY] static "getInstance" "(Ljava/lang/String;)Ljava/security/KeyFactory;" => |vm, args| instance(vm, args, FACTORY);
    ["Ljava/security/spec/X509EncodedKeySpec;"] instance "<init>" "([B)V" => private_spec_init;
    [FACTORY]
        instance "generatePublic" "(Ljava/security/spec/KeySpec;)Ljava/security/PublicKey;" => decode_public;
        instance "generatePrivate" "(Ljava/security/spec/KeySpec;)Ljava/security/PrivateKey;" => decode_private;
    [PRIVATE_SPEC] instance "<init>" "([B)V" => rooted_native!(private_spec_init);
    [SIGNATURE]
        static "getInstance" "(Ljava/lang/String;)Ljava/security/Signature;" => signature_instance;
        instance "initSign" "(Ljava/security/PrivateKey;)V" => |vm, args| signature_init(vm, args, true);
        instance "initVerify" "(Ljava/security/PublicKey;)V" => |vm, args| signature_init(vm, args, false);
        instance "update" "([B)V" => signature_update;
        instance "sign" "()[B" => sign;
        instance "verify" "([B)Z" => verify;
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jca_p256_round_trip_through_guest_dispatch() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let ec = vm.alloc_string("EC");
        let generator = vm
            .invoke_static(
                GENERATOR,
                "getInstance",
                "(Ljava/lang/String;)Ljava/security/KeyPairGenerator;",
                vec![ec],
            )
            .unwrap();
        let parameters_class = vm.ensure_class_by_desc(PARAMETERS).unwrap();
        let parameters = JValue::Obj(vm.alloc_instance(parameters_class).unwrap());
        let curve = vm.alloc_string("secp256r1");
        vm.invoke_virtual_args(parameters, "<init>", "(Ljava/lang/String;)V", vec![curve])
            .unwrap();
        vm.invoke_virtual_args(
            generator,
            "initialize",
            "(Ljava/security/spec/AlgorithmParameterSpec;)V",
            vec![parameters],
        )
        .unwrap();
        assert!(vm
            .invoke_virtual_args(
                generator,
                "initialize",
                "(Ljava/security/spec/AlgorithmParameterSpec;)V",
                vec![JValue::Null]
            )
            .is_err());
        let pair = vm
            .invoke_virtual_args(
                generator,
                "generateKeyPair",
                "()Ljava/security/KeyPair;",
                vec![],
            )
            .unwrap();
        let private = vm
            .invoke_virtual_args(pair, "getPrivate", "()Ljava/security/PrivateKey;", vec![])
            .unwrap();
        let public = vm
            .invoke_virtual_args(pair, "getPublic", "()Ljava/security/PublicKey;", vec![])
            .unwrap();
        let der = vm
            .invoke_virtual_args(private, "getEncoded", "()[B", vec![])
            .unwrap();
        let spec_class = vm.ensure_class_by_desc(PRIVATE_SPEC).unwrap();
        let spec = JValue::Obj(vm.alloc_instance(spec_class).unwrap());
        vm.invoke_virtual_args(spec, "<init>", "([B)V", vec![der])
            .unwrap();
        let factory = vm
            .invoke_static(
                FACTORY,
                "getInstance",
                "(Ljava/lang/String;)Ljava/security/KeyFactory;",
                vec![ec],
            )
            .unwrap();
        let restored = vm
            .invoke_virtual_args(
                factory,
                "generatePrivate",
                "(Ljava/security/spec/KeySpec;)Ljava/security/PrivateKey;",
                vec![spec],
            )
            .unwrap();
        let algorithm = vm.alloc_string("SHA256withECDSA");
        let signature = vm
            .invoke_static(
                SIGNATURE,
                "getInstance",
                "(Ljava/lang/String;)Ljava/security/Signature;",
                vec![algorithm],
            )
            .unwrap();
        let data = byte_array(&mut vm, b"Cloudstream verification".to_vec()).unwrap();
        vm.invoke_virtual_args(
            signature,
            "initSign",
            "(Ljava/security/PrivateKey;)V",
            vec![restored],
        )
        .unwrap();
        vm.invoke_virtual_args(signature, "update", "([B)V", vec![data])
            .unwrap();
        let signed = vm
            .invoke_virtual_args(signature, "sign", "()[B", vec![])
            .unwrap();
        vm.invoke_virtual_args(
            signature,
            "initVerify",
            "(Ljava/security/PublicKey;)V",
            vec![public],
        )
        .unwrap();
        vm.invoke_virtual_args(signature, "update", "([B)V", vec![data])
            .unwrap();
        assert!(matches!(
            vm.invoke_virtual_args(signature, "verify", "([B)Z", vec![signed])
                .unwrap(),
            JValue::Int(1)
        ));
        assert!(matches!(
            vm.invoke_virtual_args(signature, "verify", "([B)Z", vec![signed])
                .unwrap(),
            JValue::Int(0)
        ));
    }
}

#[test]
fn shared_api_pair_preserves_supplied_key_objects() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let pair = opaque_object(&mut vm, PAIR).unwrap();
    let public = opaque_object(&mut vm, PUBLIC).unwrap();
    let private = opaque_object(&mut vm, PRIVATE).unwrap();
    inv_virt(
        &mut vm,
        pair,
        "<init>",
        "(Ljava/security/PublicKey;Ljava/security/PrivateKey;)V",
        &[public, private],
    )
    .unwrap();
    vm.gc(&[pair.as_obj()]);
    assert_eq!(
        inv_virt(
            &mut vm,
            pair,
            "getPrivate",
            "()Ljava/security/PrivateKey;",
            &[]
        )
        .unwrap(),
        private
    );
    assert_eq!(
        inv_virt(
            &mut vm,
            pair,
            "getPublic",
            "()Ljava/security/PublicKey;",
            &[]
        )
        .unwrap(),
        public
    );
}
