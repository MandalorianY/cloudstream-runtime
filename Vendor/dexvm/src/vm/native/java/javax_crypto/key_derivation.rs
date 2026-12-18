//! Password-based key specs and key derivation.

use super::*;

/// `char[]` -> UTF-8 bytes, matching how JCE password-based key derivation
/// treats a `PBEKeySpec` password.
fn chars_to_utf8(vm: &Vm, v: JValue) -> Option<Vec<u8>> {
    match payload(vm, v) {
        Some(Native::Array(ArrayData::Char(units))) => {
            Some(String::from_utf16_lossy(units).into_bytes())
        }
        _ => None,
    }
}

pub(super) fn pbe_key_spec_init(vm: &mut Vm, args: &[JValue]) -> R {
    let password = chars_to_utf8(vm, args[1]).unwrap_or_default();
    let salt = bytes_of(vm, args[2]).unwrap_or_default();
    let iterations = int_of(vm, args[3]);
    let key_len_bits = int_of(vm, args[4]);
    initialize_receiver!(
        vm,
        args,
        Native::PbeKeySpec {
            password,
            salt,
            iterations,
            key_len_bits,
        }
    )
}

pub(super) fn secret_key_factory_generate_secret(vm: &mut Vm, args: &[JValue]) -> R {
    let algo = jstr(vm, args[0])?;
    let (password, salt, iterations, key_len_bits) = match payload(vm, args[1]) {
        Some(Native::PbeKeySpec {
            password,
            salt,
            iterations,
            key_len_bits,
        }) => (password.clone(), salt.clone(), *iterations, *key_len_bits),
        _ => return Err(iae(vm, "not a PBEKeySpec")),
    };
    let rounds = iterations.max(1) as u32;
    let out_len = (key_len_bits.max(8) as usize).div_ceil(8);
    let mut out = vec![0u8; out_len];
    let algo_upper = algo.to_ascii_uppercase();
    if algo_upper.contains("SHA256") {
        pbkdf2::pbkdf2_hmac::<Sha256>(&password, &salt, rounds, &mut out);
    } else if algo_upper.contains("SHA512") {
        pbkdf2::pbkdf2_hmac::<Sha512>(&password, &salt, rounds, &mut out);
    } else {
        pbkdf2::pbkdf2_hmac::<Sha1>(&password, &salt, rounds, &mut out);
    }
    alloc(vm, "Ljavax/crypto/spec/SecretKeySpec;", Native::Key(out))
}

// ---- javax.crypto.Mac ----
