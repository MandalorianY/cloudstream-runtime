//! javax.crypto host shims: AES-GCM/CBC/ECB/CTR/CFB plus key and IV parameter specs.

use super::*;
use crate::vm::object::MacState;
use aes::cipher::{BlockCipherDecrypt, BlockCipherEncrypt, KeyInit};
use aes::{Aes128, Aes192, Aes256};
use hmac::digest::KeyInit as HmacKeyInit;
use hmac::{Hmac, Mac as HmacMac};
use sha1::Sha1;
use sha2::{Sha256, Sha512};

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

impl Vm {
    /// The offline linker and the guest factory use the same transformation registry.
    pub fn supports_cipher_transformation(name: &str) -> bool {
        #[cfg(vm_crypto)]
        if name.eq_ignore_ascii_case("DESede/CBC/PKCS5Padding")
            || name.eq_ignore_ascii_case("RC4")
            || name.eq_ignore_ascii_case("RSA/ECB/PKCS1Padding")
        {
            return true;
        }
        matches!(
            name.to_ascii_uppercase().as_str(),
            "AES"
                | "AES/GCM/NOPADDING"
                | "AES/CTR/NOPADDING"
                | "AES/CFB/NOPADDING"
                | "AES/CBC/PKCS5PADDING"
                | "AES/CBC/PKCS7PADDING"
                | "AES/CBC/NOPADDING"
                | "AES/ECB/PKCS5PADDING"
                | "AES/ECB/PKCS7PADDING"
                | "AES/ECB/NOPADDING"
        )
    }
}

pub(crate) fn cipher_get_instance(vm: &mut Vm, args: &[JValue]) -> R {
    let name = jstr(vm, args[0])?.to_ascii_uppercase();
    let transformation = if name == "AES" {
        "AES/ECB/PKCS5PADDING".to_string()
    } else {
        name
    };
    if !Vm::supports_cipher_transformation(&transformation) {
        return Err(iae(
            vm,
            format!("unsupported Cipher transformation {transformation}"),
        ));
    }
    alloc(
        vm,
        "Ljavax/crypto/Cipher;",
        Native::CipherState(Box::new(crate::vm::object::CipherState {
            #[cfg(vm_crypto)]
            platform: None,
            transformation,
            pending: Vec::new(),
            feedback: Vec::new(),
            mode: 0,
            key: Vec::new(),
            iv: Vec::new(),
            tag_bits: 0,
            aad: Vec::new(),
        })),
    )
}

pub(crate) fn secret_key_spec_init(vm: &mut Vm, args: &[JValue]) -> R {
    let bytes = bytes_of(vm, args[1]).ok_or_else(|| iae(vm, "secret key bytes missing"))?;
    let _algo = jstr(vm, args[2])?;
    initialize_receiver!(vm, args, Native::Key(bytes))
}

pub(crate) fn gcm_parameter_spec_init(vm: &mut Vm, args: &[JValue]) -> R {
    let tag_bits = int_of(vm, args[1]);
    let iv = bytes_of(vm, args[2]).ok_or_else(|| iae(vm, "GCM IV bytes missing"))?;
    initialize_receiver!(vm, args, Native::GcmSpec { tag_bits, iv })
}

fn iv_parameter_spec_init(vm: &mut Vm, args: &[JValue]) -> R {
    let iv = bytes_of(vm, args[1]).ok_or_else(|| iae(vm, "IV bytes missing"))?;
    initialize_receiver!(vm, args, Native::GcmSpec { tag_bits: 0, iv })
}

pub(crate) fn cipher_init(vm: &mut Vm, args: &[JValue]) -> R {
    let mode = int_of(vm, args[1]);
    let key = require_payload!(vm, args[2] => Native::Key(k) => k.clone());
    if matches!(payload(vm,args[0]),Some(Native::CipherState(c)) if c.transformation=="RSA/ECB/PKCS1PADDING")
    {
        return Err(iae(vm, "RSA requires a public key"));
    }
    let (tag_bits, iv) = match payload(vm, args[3]) {
        Some(Native::GcmSpec { tag_bits, iv }) => (*tag_bits, iv.clone()),
        _ => return Err(npe(vm)),
    };
    #[cfg(vm_crypto)]
    if let Some(Native::CipherState(c)) = payload_mut(vm, args[0]) {
        if c.transformation == "DESEDE/CBC/PKCS5PADDING" {
            if !matches!(mode, 1 | 2) || key.len() != 24 || iv.len() != 8 {
                return Err(iae(
                    vm,
                    "Triple DES requires a 24-byte key and an 8-byte IV",
                ));
            }
            c.platform = None;
            c.mode = mode as u8;
            c.key = key;
            c.iv = iv;
            return Ok(JValue::Null);
        }
        if c.transformation == "RC4" {
            return Err(iae(vm, "RC4 does not accept an IV"));
        }
    }
    if !matches!(key.len(), 16 | 24 | 32) {
        return Err(iae(vm, "AES key must be 16, 24 or 32 bytes"));
    }
    require_payload!(mut vm, args[0] => Native::CipherState(cipher));
    if matches!(
        cipher.transformation.as_str(),
        "AES/CTR/NOPADDING" | "AES/CFB/NOPADDING"
    ) && (iv.len() != 16 || !matches!(mode, 1 | 2))
    {
        return Err(iae(
            vm,
            "AES-CTR/CFB requires a 16-byte IV and encrypt or decrypt mode",
        ));
    }
    cipher.mode = mode as u8;
    cipher.key = key;
    cipher.feedback = iv.clone();
    cipher.iv = iv;
    cipher.tag_bits = tag_bits as usize;
    cipher.pending.clear();
    cipher.aad.clear();
    Ok(JValue::Null)
}

fn cipher_init_key(vm: &mut Vm, args: &[JValue]) -> R {
    #[cfg(vm_crypto)]
    if let Some(Native::RsaPublic(bytes)) = payload(vm, args[2]) {
        let bytes = bytes.clone();
        require_payload!(mut vm, args[0] => Native::CipherState(c));
        if c.transformation != "RSA/ECB/PKCS1PADDING" || args[1].as_int() != 1 {
            return Err(iae(vm, "RSA public keys support encryption only"));
        }
        c.key = bytes;
        c.mode = 1;
        c.pending.clear();
        return Ok(JValue::Null);
    }
    let mode = int_of(vm, args[1]);
    require_payload!(vm, args[2] => Native::Key(key));
    let key = key.clone();
    #[cfg(vm_crypto)]
    if let Some(Native::CipherState(c)) = payload_mut(vm, args[0]) {
        if c.transformation == "RC4" {
            if !matches!(mode, 1 | 2) || !(1..=512).contains(&key.len()) {
                return Err(iae(vm, "invalid RC4 key or mode"));
            }
            c.platform = None;
            c.mode = mode as u8;
            c.key = key;
            return Ok(JValue::Null);
        }
    }
    if !matches!(key.len(), 16 | 24 | 32) {
        return Err(iae(vm, "AES key must be 16, 24 or 32 bytes"));
    }
    match payload_mut(vm, args[0]) {
        Some(Native::CipherState(cipher)) if cipher.transformation.starts_with("AES/ECB/") => {
            cipher.mode = mode as u8;
            cipher.key = key;
            cipher.iv.clear();
            cipher.pending.clear();
            cipher.feedback.clear();
            cipher.aad.clear();
            Ok(JValue::Null)
        }
        Some(Native::CipherState(_)) => Err(iae(vm, "Cipher mode requires parameters")),
        _ => Err(npe(vm)),
    }
}

pub(crate) fn cipher_update_aad(vm: &mut Vm, args: &[JValue]) -> R {
    let bytes = bytes_of(vm, args[1]).ok_or_else(|| npe(vm))?;
    require_payload!(mut vm, args[0] => Native::CipherState(cipher));
    cipher.aad.extend_from_slice(&bytes);
    Ok(JValue::Null)
}

fn crypt_block(key: &[u8], block: &mut [u8; 16], encrypt: bool) -> Result<(), ()> {
    macro_rules! crypt {
        ($cipher:ty) => {{
            let cipher = <$cipher>::new_from_slice(key).map_err(|_| ())?;
            let block: &mut aes::Block = block.into();
            if encrypt {
                cipher.encrypt_block(block);
            } else {
                cipher.decrypt_block(block);
            }
        }};
    }
    match key.len() {
        16 => crypt!(Aes128),
        24 => crypt!(Aes192),
        32 => crypt!(Aes256),
        _ => return Err(()),
    }
    Ok(())
}

// JCE CTR uses a big-endian counter and accepts a partial final block.
// Expand the key once per operation and reuse the input buffer.
fn aes_ctr(key: &[u8], iv: &[u8], data: &mut [u8]) -> Result<(), &'static str> {
    let mut counter = u128::from_be_bytes(iv.try_into().map_err(|_| "invalid AES-CTR IV")?);
    macro_rules! apply {
        ($cipher:ty) => {{
            let cipher = <$cipher>::new_from_slice(key).map_err(|_| "invalid AES key")?;
            for chunk in data.chunks_mut(16) {
                let mut block = counter.to_be_bytes().into();
                cipher.encrypt_block(&mut block);
                for (byte, mask) in chunk.iter_mut().zip(block.iter()) {
                    *byte ^= mask;
                }
                counter = counter.wrapping_add(1);
            }
        }};
    }
    match key.len() {
        16 => apply!(Aes128),
        24 => apply!(Aes192),
        32 => apply!(Aes256),
        _ => return Err("invalid AES key"),
    }
    Ok(())
}

fn aes_block_mode(
    transformation: &str,
    mode: u8,
    key: &[u8],
    iv: &[u8],
    input: &[u8],
) -> Result<Vec<u8>, &'static str> {
    let cbc = transformation.contains("/CBC/");
    let padded =
        transformation.ends_with("PKCS5PADDING") || transformation.ends_with("PKCS7PADDING");
    let mut data = input.to_vec();
    if mode == 1 && padded {
        let padding = 16 - data.len() % 16;
        data.extend(std::iter::repeat_n(padding as u8, padding));
    }
    if !data.len().is_multiple_of(16) {
        return Err("AES input is not block-aligned");
    }
    if cbc && iv.len() != 16 {
        return Err("AES-CBC IV must be 16 bytes");
    }

    let mut out = Vec::with_capacity(data.len());
    let mut chain = if cbc { iv.to_vec() } else { vec![0; 16] };
    for chunk in data.as_chunks::<16>().0 {
        let mut block = *chunk;
        if mode == 1 {
            if cbc {
                for (byte, previous) in block.iter_mut().zip(&chain) {
                    *byte ^= previous;
                }
            }
            crypt_block(key, &mut block, true).map_err(|_| "invalid AES key")?;
            if cbc {
                chain.copy_from_slice(&block);
            }
        } else if mode == 2 {
            let ciphertext = block;
            crypt_block(key, &mut block, false).map_err(|_| "invalid AES key")?;
            if cbc {
                for (byte, previous) in block.iter_mut().zip(&chain) {
                    *byte ^= previous;
                }
                chain.copy_from_slice(&ciphertext);
            }
        } else {
            return Err("unsupported Cipher mode");
        }
        out.extend_from_slice(&block);
    }
    if mode == 2 && padded {
        let padding = out.last().copied().ok_or("invalid PKCS padding")? as usize;
        if padding == 0
            || padding > 16
            || padding > out.len()
            || !out[out.len() - padding..]
                .iter()
                .all(|byte| usize::from(*byte) == padding)
        {
            return Err("invalid PKCS padding");
        }
        out.truncate(out.len() - padding);
    }
    Ok(out)
}

// CBC/ECB retain at most one block between updates. Never release GCM
// plaintext before authentication. Bound that mode's deferred input.
fn transform(
    c: &mut crate::vm::object::CipherState,
    bytes: &[u8],
    finish: bool,
) -> Result<Vec<u8>, &'static str> {
    if !matches!(c.mode, 1 | 2) {
        return Err("Cipher not initialized");
    }
    #[cfg(vm_crypto)]
    if matches!(c.transformation.as_str(), "RC4" | "DESEDE/CBC/PKCS5PADDING") {
        let mut state = match c.platform.take() {
            Some(state) => state,
            None => {
                crate::vm::apple_cipher::Cryptor::new(&c.transformation, c.mode, &c.key, &c.iv)?
            }
        };
        let output = state.process(bytes, finish)?;
        if !finish {
            c.platform = Some(state);
        }
        return Ok(output);
    }
    #[cfg(vm_crypto)]
    if c.transformation == "RSA/ECB/PKCS1PADDING" {
        if c.pending.len().saturating_add(bytes.len()) > 1024 {
            return Err("RSA input too long");
        }
        c.pending.extend_from_slice(bytes);
        if !finish {
            return Ok(Vec::new());
        }
        let input = std::mem::take(&mut c.pending);
        return crate::vm::apple_rsa::PublicKey::parse(&c.key)?.encrypt(&input);
    }
    let name = c.transformation.as_str();
    if name == "AES/GCM/NOPADDING"
        && !finish
        && c.pending.len().saturating_add(bytes.len()) > 512 * 1024
    {
        return Err("GCM pending data limit");
    }
    let mut input = std::mem::take(&mut c.pending);
    input.extend_from_slice(bytes);
    if name == "AES/GCM/NOPADDING" {
        if !finish {
            c.pending = input;
            return Ok(Vec::new());
        }
        let secret: &[u8; 32] = c
            .key
            .as_slice()
            .try_into()
            .map_err(|_| "AES-GCM currently requires a 32-byte key")?;
        let gcm = crate::vm::crypto::Gcm::new(secret);
        return if c.mode == 1 {
            Ok(gcm.seal(&c.iv, &c.aad, &input))
        } else {
            gcm.open(&c.iv, &c.aad, &input)
                .map_err(|_| "GCM operation failed (bad key, tag or AAD)")
        };
    }
    if !finish {
        let retained = usize::from(c.mode == 2 && name.contains("PKCS"));
        let used = input.len().saturating_sub(retained) / 16 * 16;
        c.pending = input.split_off(used);
        if input.is_empty() {
            return Ok(input);
        }
    }
    if name == "AES/CTR/NOPADDING" {
        aes_ctr(&c.key, &c.feedback, &mut input)?;
        let ctr = u128::from_be_bytes(
            c.feedback
                .as_slice()
                .try_into()
                .map_err(|_| "bad counter")?,
        );
        c.feedback
            .copy_from_slice(&ctr.wrapping_add((input.len() / 16) as u128).to_be_bytes());
        return Ok(input);
    }
    if name == "AES/CFB/NOPADDING" {
        for chunk in input.chunks_mut(16) {
            let mut mask: [u8; 16] = c.feedback.as_slice().try_into().map_err(|_| "bad CFB IV")?;
            crypt_block(&c.key, &mut mask, true).map_err(|_| "invalid AES key")?;
            if c.mode == 2 {
                c.feedback[..chunk.len()].copy_from_slice(chunk);
            }
            for (byte, m) in chunk.iter_mut().zip(mask) {
                *byte ^= m;
            }
            if c.mode == 1 {
                c.feedback[..chunk.len()].copy_from_slice(chunk);
            }
        }
        return Ok(input);
    }
    let block_mode = if finish {
        name
    } else if name.contains("/CBC/") {
        "AES/CBC/NOPADDING"
    } else {
        "AES/ECB/NOPADDING"
    };
    let out = aes_block_mode(block_mode, c.mode, &c.key, &c.feedback, &input)?;
    if !finish && name.contains("/CBC/") {
        let chain = if c.mode == 2 { &input } else { &out };
        c.feedback.copy_from_slice(&chain[chain.len() - 16..]);
    }
    Ok(out)
}

fn cipher_data(vm: &mut Vm, a: &[JValue], finish: bool) -> R {
    let bytes = if a.len() == 1 {
        Vec::new()
    } else {
        bytes_of(vm, a[1]).ok_or_else(|| npe(vm))?
    };
    let (off, len) = if a.len() == 4 {
        (a[2].as_int() as usize, a[3].as_int() as usize)
    } else {
        (0, bytes.len())
    };
    let data = bytes
        .get(off..off.saturating_add(len))
        .ok_or_else(|| iae(vm, "invalid cipher input range"))?;
    require_payload!(mut vm, a[0] => Native::CipherState(c));
    let result = transform(c, data, finish);
    if finish || result.is_err() {
        c.feedback.clone_from(&c.iv);
        c.pending.clear();
        c.aad.clear();
    }
    let out = result.map_err(|message| iae(vm, message))?;
    if !finish && out.is_empty() {
        return Ok(JValue::Null);
    }
    byte_array(vm, out)
}

pub(crate) fn cipher_do_final(vm: &mut Vm, args: &[JValue]) -> R {
    cipher_data(vm, args, true)
}

fn cipher_do_final_all(vm: &mut Vm, args: &[JValue]) -> R {
    let len = require_payload!(vm, args[1] => Native::Array(ArrayData::Byte(bytes)) => bytes.len() as i32);
    cipher_do_final(vm, &[args[0], args[1], JValue::Int(0), JValue::Int(len)])
}

// ---- javax.crypto.spec.PBEKeySpec / SecretKeyFactory ----

fn pbe_key_spec_init(vm: &mut Vm, args: &[JValue]) -> R {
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

fn secret_key_factory_generate_secret(vm: &mut Vm, args: &[JValue]) -> R {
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

fn mac_get_instance(vm: &mut Vm, args: &[JValue]) -> R {
    let algorithm = jstr(vm, args[0])?;
    alloc(
        vm,
        "Ljavax/crypto/Mac;",
        Native::Mac {
            algorithm,
            states: None,
        },
    )
}

fn mac_init(vm: &mut Vm, args: &[JValue]) -> R {
    let key = require_payload!(vm, args[1] => Native::Key(k) => k.clone());
    require_payload!(vm, args[0] => Native::Mac { algorithm, .. });
    let algorithm = algorithm.to_ascii_uppercase().replace('-', "");
    let state = match algorithm.as_str() {
        "HMACSHA1" => <Hmac<Sha1> as HmacKeyInit>::new_from_slice(&key).map(MacState::Sha1),
        "HMACSHA256" => <Hmac<Sha256> as HmacKeyInit>::new_from_slice(&key).map(MacState::Sha256),
        "HMACSHA512" => <Hmac<Sha512> as HmacKeyInit>::new_from_slice(&key).map(MacState::Sha512),
        "HMACMD5" => <Hmac<md5::Md5> as HmacKeyInit>::new_from_slice(&key).map(MacState::Md5),
        _ => return Err(iae(vm, "unsupported Mac algorithm")),
    }
    .map_err(|_| iae(vm, "invalid HMAC key"))?;
    require_payload!(mut vm, args[0] => Native::Mac { states, .. });
    *states = Some(Box::new((state.clone(), state)));
    Ok(JValue::Null)
}

fn mac_reset(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::Mac { states, .. });
    if let Some((initial, current)) = states.as_deref_mut() {
        current.clone_from(initial);
    }
    Ok(JValue::Null)
}

fn mac_not_initialized(vm: &mut Vm) -> NatErr {
    guest_exception(
        vm,
        "Ljava/lang/IllegalStateException;",
        "Mac not initialized",
    )
}

fn mac_update(vm: &mut Vm, args: &[JValue]) -> R {
    let input = match payload(vm, args[1]) {
        Some(Native::Array(ArrayData::Byte(bytes))) => bytes.as_slice(),
        _ if args[1].is_null_ref() => &[],
        _ => return Err(npe(vm)),
    };
    let input = if args.len() == 4 {
        let start = args[2].as_int() as usize;
        let end = start.saturating_add(args[3].as_int() as usize);
        let Some(slice) = input.get(start..end) else {
            return Err(iae(vm, "invalid input range"));
        };
        slice
    } else {
        input
    };
    // Only copy the fixed-size digest state, never the input array.
    let Some(Native::Mac {
        states: Some(states),
        ..
    }) = payload(vm, args[0])
    else {
        return Err(mac_not_initialized(vm));
    };
    let mut next = states.1.clone();
    let mut buffer = [0u8; 1024];
    for chunk in input.chunks(buffer.len()) {
        for (byte, value) in buffer.iter_mut().zip(chunk) {
            *byte = *value as u8;
        }
        let bytes = &buffer[..chunk.len()];
        match &mut next {
            MacState::Sha1(mac) => mac.update(bytes),
            MacState::Sha256(mac) => mac.update(bytes),
            MacState::Sha512(mac) => mac.update(bytes),
            MacState::Md5(mac) => mac.update(bytes),
        }
    }
    let Some(Native::Mac {
        states: Some(states),
        ..
    }) = payload_mut(vm, args[0])
    else {
        return Err(mac_not_initialized(vm));
    };
    states.1 = next;
    Ok(JValue::Null)
}

fn mac_do_final(vm: &mut Vm, args: &[JValue]) -> R {
    if args.len() == 2 {
        mac_update(vm, args)?;
    }
    let Some(Native::Mac {
        states: Some(states),
        ..
    }) = payload(vm, args[0])
    else {
        return Err(mac_not_initialized(vm));
    };
    let out = match states.1.clone() {
        MacState::Sha1(mac) => mac.finalize().into_bytes().to_vec(),
        MacState::Sha256(mac) => mac.finalize().into_bytes().to_vec(),
        MacState::Sha512(mac) => mac.finalize().into_bytes().to_vec(),
        MacState::Md5(mac) => mac.finalize().into_bytes().to_vec(),
    };
    if args.len() == 3 {
        let start = args[2].as_int() as usize;
        require_payload!(mut vm, args[1] => Native::Array(ArrayData::Byte(bytes)));
        let Some(dst) = bytes.get_mut(start..start.saturating_add(out.len())) else {
            return Err(guest_exception(
                vm,
                "Ljavax/crypto/ShortBufferException;",
                "output buffer too small",
            ));
        };
        for (byte, value) in dst.iter_mut().zip(out) {
            *byte = value as i8;
        }
        mac_reset(vm, args)
    } else {
        mac_reset(vm, args)?;
        byte_array(vm, out)
    }
}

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
    ["Ljavax/crypto/spec/SecretKeySpec;"] instance "<init>" "([BLjava/lang/String;)V" => secret_key_spec_init;
    ["Ljavax/crypto/spec/GCMParameterSpec;"] instance "<init>" "(I[B)V" => gcm_parameter_spec_init;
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
        let data = byte_array(&mut vm, crate::vm::apple_rsa::tests::fixture()).unwrap();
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
