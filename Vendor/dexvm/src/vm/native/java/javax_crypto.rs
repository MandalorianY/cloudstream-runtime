//! javax.crypto host shims: AES-GCM/CBC/ECB/CTR/CFB plus key and IV parameter specs.

use super::*;
use crate::vm::object::MacState;
use aes::cipher::{BlockCipherDecrypt, BlockCipherEncrypt, KeyInit};
use aes::{Aes128, Aes192, Aes256};
use hmac::digest::KeyInit as HmacKeyInit;
use hmac::{Hmac, Mac as HmacMac};
use sha1::Sha1;
use sha2::{Sha256, Sha512};

mod key_derivation;
use key_derivation::{pbe_key_spec_init, secret_key_factory_generate_secret};

mod cipher;
#[cfg(test)]
use cipher::{aes_block_mode, aes_ctr, transform};
use cipher::{cipher_data, cipher_do_final_all, cipher_init_key, iv_parameter_spec_init};
pub(crate) use cipher::{
    cipher_do_final, cipher_get_instance, cipher_init, cipher_update_aad, gcm_parameter_spec_init,
    secret_key_spec_init,
};

mod mac;
use mac::{mac_do_final, mac_get_instance, mac_init, mac_reset, mac_update};

pub(crate) const JAVAX_CRYPTO_TABLE: &[NativeEntry] = binding_table! {
    ["Ljavax/crypto/Cipher;"]
        instance "update" ["([B)[B", "([BII)[B"] => |vm, a| cipher_data(vm, a, false);
        instance "doFinal" "()[B" => cipher_do_final;
        static "getInstance" "(Ljava/lang/String;)Ljavax/crypto/Cipher;" => cipher_get_instance;
        instance "init" "(ILjava/security/Key;Ljava/security/spec/AlgorithmParameterSpec;)V" => cipher_init;
        instance "init" "(ILjava/security/Key;)V" => cipher_init_key;
        instance "updateAAD" "([B)V" => cipher_update_aad;
        instance "doFinal" "([BII)[B" => cipher_do_final;
        instance "doFinal" "([B)[B" => cipher_do_final_all;
    ["Ljavax/crypto/spec/SecretKeySpec;"] instance "<init>" ["([BLjava/lang/String;)V", "([BIILjava/lang/String;)V"] => secret_key_spec_init;
    ["Ljavax/crypto/spec/GCMParameterSpec;"] instance "<init>" ["(I[B)V", "(I[BII)V"] => gcm_parameter_spec_init;
    ["Ljavax/crypto/spec/IvParameterSpec;"] instance "<init>" "([B)V" => iv_parameter_spec_init;
    ["Ljavax/crypto/spec/PBEKeySpec;"] instance "<init>" "([C[BII)V" => pbe_key_spec_init;
    ["Ljavax/crypto/SecretKeyFactory;"]
        static "getInstance" "(Ljava/lang/String;)Ljavax/crypto/SecretKeyFactory;" => |vm, args| {
            let algo = jstr(vm, args[0])?;
            alloc(vm, "Ljavax/crypto/SecretKeyFactory;", Native::Str(algo))
        };
        instance "generateSecret" "(Ljava/security/spec/KeySpec;)Ljavax/crypto/SecretKey;" => secret_key_factory_generate_secret;
    ["Ljavax/crypto/Mac;"]
        static "getInstance" "(Ljava/lang/String;)Ljavax/crypto/Mac;" => mac_get_instance;
        instance "init" "(Ljava/security/Key;)V" => mac_init;
        instance "getAlgorithm" "()Ljava/lang/String;" => |vm, args| {
            let algorithm = require_payload!(vm, args[0] => Native::Mac { algorithm, .. } => algorithm.clone());
            Ok(new_str(vm, &algorithm))
        };
        instance "update" ["([B)V", "([BII)V"] => mac_update;
        instance "reset" "()V" => mac_reset;
        instance "doFinal" ["()[B", "([BI)V", "([B)[B"] => mac_do_final;
};

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(vm_crypto)]
    #[test]
    fn guest_imports_public_key_and_encrypts_with_pkcs1_padding() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let data = byte_array(&mut vm, crate::vm::platform::test_rsa_key()).unwrap();
        let class = vm
            .ensure_class_by_desc("Ljava/security/spec/X509EncodedKeySpec;")
            .unwrap();
        let spec = JValue::Obj(vm.alloc_instance(class).unwrap());
        vm.invoke_virtual_args(spec, "<init>", "([B)V", vec![data])
            .unwrap();
        let rsa = vm.alloc_string("RSA");
        let factory = vm
            .invoke_static(
                "Ljava/security/KeyFactory;",
                "getInstance",
                "(Ljava/lang/String;)Ljava/security/KeyFactory;",
                vec![rsa],
            )
            .unwrap();
        let key = vm
            .invoke_virtual_args(
                factory,
                "generatePublic",
                "(Ljava/security/spec/KeySpec;)Ljava/security/PublicKey;",
                vec![spec],
            )
            .unwrap();
        let name = vm.alloc_string("RSA/ECB/PKCS1Padding");
        let cipher = vm
            .invoke_static(
                "Ljavax/crypto/Cipher;",
                "getInstance",
                "(Ljava/lang/String;)Ljavax/crypto/Cipher;",
                vec![name],
            )
            .unwrap();
        vm.invoke_virtual_args(
            cipher,
            "init",
            "(ILjava/security/Key;)V",
            vec![JValue::Int(1), key],
        )
        .unwrap();
        let input = byte_array(&mut vm, vec![7; 245]).unwrap();
        let out = vm
            .invoke_virtual_args(cipher, "doFinal", "([B)[B", vec![input])
            .unwrap();
        assert!(
            matches!(payload(&vm,out),Some(Native::Array(ArrayData::Byte(bytes))) if bytes.len()==256)
        );
    }

    #[cfg(vm_crypto)]
    #[test]
    fn guest_rc4_resets_after_do_final() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let name = vm.alloc_string("RC4");
        let cipher = vm
            .invoke_static(
                "Ljavax/crypto/Cipher;",
                "getInstance",
                "(Ljava/lang/String;)Ljavax/crypto/Cipher;",
                vec![name],
            )
            .unwrap();
        let key = alloc(
            &mut vm,
            "Ljavax/crypto/spec/SecretKeySpec;",
            Native::Key(vec![1, 2, 3, 4, 5]),
        )
        .unwrap();
        vm.invoke_virtual_args(
            cipher,
            "init",
            "(ILjava/security/Key;)V",
            vec![JValue::Int(1), key],
        )
        .unwrap();
        let input = byte_array(&mut vm, vec![0; 4]).unwrap();
        for _ in 0..2 {
            let out = vm
                .invoke_virtual_args(cipher, "doFinal", "([B)[B", vec![input])
                .unwrap();
            assert!(
                matches!(payload(&vm,out), Some(Native::Array(ArrayData::Byte(bytes))) if bytes==&[-78,57,99,5])
            );
        }
    }

    #[test]
    fn preflight_matches_cipher_factory() {
        for name in [
            "AES",
            "aes/ctr/NoPadding",
            "aes/cbc/PKCS7Padding",
            "AES/CTR/PKCS5Padding",
            "RC4",
            "DESede/CBC/PKCS5Padding",
            "RSA/ECB/PKCS1Padding",
            "unknown",
        ] {
            let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
            let input = vm.alloc_string(name);
            assert_eq!(
                Vm::supports_cipher_transformation(name),
                cipher_get_instance(&mut vm, &[input]).is_ok()
            );
        }
        assert!(!Vm::supports_cipher_transformation("AES/CTR/PKCS5Padding"));
    }

    #[test]
    fn split_updates_match_cfb128_vector_and_padded_block_roundtrip() {
        let mut c = crate::vm::object::CipherState {
            #[cfg(vm_crypto)]
            platform: None,
            transformation: "AES/CFB/NOPADDING".into(),
            mode: 1,
            key: 0x2b7e151628aed2a6abf7158809cf4f3cu128
                .to_be_bytes()
                .to_vec(),
            iv: (0..16).collect(),
            feedback: (0..16).collect(),
            tag_bits: 0,
            pending: vec![],
            aad: vec![],
        };
        let mut input = 0x6bc1bee22e409f96e93d7e117393172au128
            .to_be_bytes()
            .to_vec();
        input.extend([0xae, 0x2d, 0x8a]);
        for name in [
            "AES/CFB/NOPADDING",
            "AES/CBC/PKCS5PADDING",
            "AES/CTR/NOPADDING",
        ] {
            c.transformation = name.into();
            c.mode = 1;
            c.feedback.clone_from(&c.iv);
            assert!(transform(&mut c, &input[..8], false).unwrap().is_empty());
            let mut out = transform(&mut c, &input[8..17], false).unwrap();
            out.extend(transform(&mut c, &input[17..], true).unwrap());
            if name.contains("CFB") {
                assert_eq!(
                    &out[..16],
                    &0x3b3fd92eb72dad20333449f8e83cfb4au128.to_be_bytes()
                );
                assert_eq!(&out[16..], &[0xc8, 0xa6, 0x45]);
            }
            c.mode = 2;
            c.feedback.clone_from(&c.iv);
            let mut decoded = transform(&mut c, &out, false).unwrap();
            decoded.extend(transform(&mut c, &[], true).unwrap());
            assert_eq!(decoded, input);
        }
    }

    #[test]
    fn ctr_matches_nist_sp800_38a_f5_with_partial_second_block() {
        let key = 0x2b7e151628aed2a6abf7158809cf4f3cu128.to_be_bytes();
        let iv = 0xf0f1f2f3f4f5f6f7f8f9fafbfcfdfeffu128.to_be_bytes();
        let mut data = 0x6bc1bee22e409f96e93d7e117393172au128
            .to_be_bytes()
            .to_vec();
        data.extend([0xae, 0x2d, 0x8a]);
        let original = data.clone();
        aes_ctr(&key, &iv, &mut data).unwrap();
        assert_eq!(
            &data[..16],
            &0x874d6191b620e3261bef6864990db6ceu128.to_be_bytes()
        );
        assert_eq!(&data[16..], &[0x98, 0x06, 0xf6]);
        aes_ctr(&key, &iv, &mut data).unwrap();
        assert_eq!(data, original);
        assert!(aes_ctr(&key, &iv[..15], &mut data).is_err());
        assert!(aes_ctr(&key[..15], &iv, &mut data).is_err());
    }

    #[test]
    fn aes_128_cbc_matches_nist_vector_and_pkcs_roundtrips() {
        let key = [
            0x2b, 0x7e, 0x15, 0x16, 0x28, 0xae, 0xd2, 0xa6, 0xab, 0xf7, 0x15, 0x88, 0x09, 0xcf,
            0x4f, 0x3c,
        ];
        let iv = [
            0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0d,
            0x0e, 0x0f,
        ];
        let plaintext = [
            0x6b, 0xc1, 0xbe, 0xe2, 0x2e, 0x40, 0x9f, 0x96, 0xe9, 0x3d, 0x7e, 0x11, 0x73, 0x93,
            0x17, 0x2a,
        ];
        let expected = [
            0x76, 0x49, 0xab, 0xac, 0x81, 0x19, 0xb2, 0x46, 0xce, 0xe9, 0x8e, 0x9b, 0x12, 0xe9,
            0x19, 0x7d,
        ];
        assert_eq!(
            aes_block_mode("AES/CBC/NOPADDING", 1, &key, &iv, &plaintext).unwrap(),
            expected
        );

        let message = b"extension image payload";
        let encrypted = aes_block_mode("AES/CBC/PKCS5PADDING", 1, &key, &iv, message).unwrap();
        assert_eq!(
            aes_block_mode("AES/CBC/PKCS5PADDING", 2, &key, &iv, &encrypted).unwrap(),
            message
        );
    }

    /// RFC 6070 PBKDF2-HMAC-SHA1 test vector 1.
    #[test]
    fn pbkdf2_hmac_sha1_matches_rfc6070_vector() {
        let mut out = [0u8; 20];
        pbkdf2::pbkdf2_hmac::<Sha1>(b"password", b"salt", 1, &mut out);
        assert_eq!(
            out,
            [
                0x0c, 0x60, 0xc8, 0x0f, 0x96, 0x1f, 0x0e, 0x71, 0xf3, 0xa9, 0xb5, 0x24, 0xaf, 0x60,
                0x12, 0x06, 0x2f, 0xe0, 0x37, 0xa6,
            ]
        );
    }

    #[test]
    fn streaming_mac_resets_and_writes_only_the_output_range() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let name = vm.alloc_string("HmacSHA256");
        let mac = mac_get_instance(&mut vm, &[name]).unwrap();
        let key = alloc(
            &mut vm,
            "Ljavax/crypto/spec/SecretKeySpec;",
            Native::Key(vec![11; 20]),
        )
        .unwrap();
        let first = byte_array(&mut vm, b"_Hi _".to_vec()).unwrap();
        let second = byte_array(&mut vm, b"There".to_vec()).unwrap();
        let message = byte_array(&mut vm, b"Hi There".to_vec()).unwrap();
        let output = byte_array(&mut vm, vec![42; 34]).unwrap();
        assert!(mac_update(&mut vm, &[mac, first]).is_err());
        mac_init(&mut vm, &[mac, key]).unwrap();
        mac_update(&mut vm, &[mac, second]).unwrap();
        mac_reset(&mut vm, &[mac]).unwrap();
        mac_update(&mut vm, &[mac, first, JValue::Int(1), JValue::Int(3)]).unwrap();
        mac_update(&mut vm, &[mac, second]).unwrap();
        assert!(mac_do_final(&mut vm, &[mac, output, JValue::Int(3)]).is_err());
        mac_do_final(&mut vm, &[mac, output, JValue::Int(1)]).unwrap();
        let actual = bytes_of(&vm, output).unwrap();
        assert_eq!((actual[0], actual[33]), (42, 42));
        let one_shot = mac_do_final(&mut vm, &[mac, message]).unwrap();
        assert_eq!(&actual[1..33], bytes_of(&vm, one_shot).unwrap());
        assert_eq!(&actual[1..5], &[0xb0, 0x34, 0x4c, 0x61]);
        mac_update(&mut vm, &[mac, message]).unwrap();
        let no_args = mac_do_final(&mut vm, &[mac]).unwrap();
        assert_eq!(bytes_of(&vm, no_args), bytes_of(&vm, one_shot));
    }

    /// RFC 4231 HMAC-SHA256 test case 1.
    #[test]
    fn hmac_sha256_matches_rfc4231_vector() {
        let key = [0x0bu8; 20];
        let mut mac = <Hmac<Sha256> as HmacKeyInit>::new_from_slice(&key).unwrap();
        mac.update(b"Hi There");
        let result = mac.finalize().into_bytes();
        assert_eq!(
            result.as_slice(),
            [
                0xb0, 0x34, 0x4c, 0x61, 0xd8, 0xdb, 0x38, 0x53, 0x5c, 0xa8, 0xaf, 0xce, 0xaf, 0x0b,
                0xf1, 0x2b, 0x88, 0x1d, 0xc2, 0x00, 0xc9, 0x83, 0x3d, 0xa7, 0x26, 0xe9, 0x37, 0x6c,
                0x2e, 0x32, 0xcf, 0xf7,
            ]
        );
    }
}
