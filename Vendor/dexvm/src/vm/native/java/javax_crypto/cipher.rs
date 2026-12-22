//! JCE cipher construction and streaming AES state.

use super::*;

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
    let (offset, length, algorithm) = match args {
        [_, _, algorithm] => (0, None, *algorithm),
        [_, _, offset, len, algorithm] => (offset.as_int(), Some(len.as_int()), *algorithm),
        _ => return Err(iae(vm, "invalid key arguments")),
    };
    if algorithm.is_null_ref() {
        return Err(iae(vm, "missing key algorithm"));
    }
    jstr(vm, algorithm)?;
    let Some(Native::Array(ArrayData::Byte(source))) = payload(vm, args[1]) else {
        return Err(iae(vm, "secret key bytes missing"));
    };
    let size = source.len() as i32;
    let length = length.unwrap_or(size);
    if size == 0 || i64::from(offset) + i64::from(length) > i64::from(size) {
        return Err(iae(vm, "secret key missing or too short"));
    }
    if offset < 0 || length < 0 {
        return Err(aioobe(vm, offset.min(length), size));
    }
    let bytes = source[offset as usize..(offset + length) as usize]
        .iter()
        .map(|&b| b as u8)
        .collect();
    initialize_receiver!(vm, args, Native::Key(bytes))
}

pub(crate) fn gcm_parameter_spec_init(vm: &mut Vm, args: &[JValue]) -> R {
    let tag_bits = int_of(vm, args[1]);
    if tag_bits < 0 {
        return Err(iae(vm, "negative tag length"));
    }
    let mut iv = bytes_of(vm, args[2]).ok_or_else(|| iae(vm, "GCM IV bytes missing"))?;
    if let [_, _, _, offset, length] = args {
        let start = usize::try_from(offset.as_int()).map_err(|_| iae(vm, "invalid IV offset"))?;
        let size = usize::try_from(length.as_int()).map_err(|_| iae(vm, "invalid IV length"))?;
        let Some(end) = start.checked_add(size).filter(|end| *end <= iv.len()) else {
            return Err(iae(vm, "IV range out of bounds"));
        };
        iv.copy_within(start..end, 0);
        iv.truncate(size);
    }
    initialize_receiver!(vm, args, Native::GcmSpec { tag_bits, iv })
}

#[test]
fn parameter_window_copies_only_selected_bytes_and_rejects_bad_bounds() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let class = vm
        .ensure_class_by_desc("Ljavax/crypto/spec/GCMParameterSpec;")
        .unwrap();
    let receiver = JValue::Obj(vm.alloc_instance(class).unwrap());
    let bytes = byte_array(&mut vm, vec![0, 1, 2, 3]).unwrap();
    let init = |vm: &mut Vm, offset, len| {
        inv_virt(
            vm,
            receiver,
            "<init>",
            "(I[BII)V",
            &[
                JValue::Int(128),
                bytes,
                JValue::Int(offset),
                JValue::Int(len),
            ],
        )
    };
    init(&mut vm, 1, 2).unwrap();
    assert!(
        matches!(payload(&vm,receiver),Some(Native::GcmSpec {tag_bits:128,iv}) if iv == &[1,2])
    );
    for (offset, len) in [(-1, 1), (1, -1), (3, 2), (i32::MAX, 1)] {
        assert!(init(&mut vm, offset, len).is_err());
    }
}

pub(super) fn iv_parameter_spec_init(vm: &mut Vm, args: &[JValue]) -> R {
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

pub(super) fn cipher_init_key(vm: &mut Vm, args: &[JValue]) -> R {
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
pub(super) fn aes_ctr(key: &[u8], iv: &[u8], data: &mut [u8]) -> Result<(), &'static str> {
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

pub(super) fn aes_block_mode(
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
pub(super) fn transform(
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
                crate::vm::platform::LegacyCipher::new(&c.transformation, c.mode, &c.key, &c.iv)?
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
        return crate::vm::platform::RsaPublicKey::parse(&c.key)?.encrypt(&input);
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

pub(super) fn cipher_data(vm: &mut Vm, a: &[JValue], finish: bool) -> R {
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

pub(super) fn cipher_do_final_all(vm: &mut Vm, args: &[JValue]) -> R {
    let len = require_payload!(vm, args[1] => Native::Array(ArrayData::Byte(bytes)) => bytes.len() as i32);
    cipher_do_final(vm, &[args[0], args[1], JValue::Int(0), JValue::Int(len)])
}

// ---- javax.crypto.spec.PBEKeySpec / SecretKeyFactory ----

#[test]
fn shared_api_secret_key_window_owns_a_bounded_copy() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let spec = opaque_object(&mut vm, "Ljavax/crypto/spec/SecretKeySpec;").unwrap();
    let data = byte_array(&mut vm, vec![0, 255, 1, 2]).unwrap();
    let alg = vm.alloc_string("AES");
    let init = |vm: &mut Vm, off, len| {
        inv_virt(
            vm,
            spec,
            "<init>",
            "([BIILjava/lang/String;)V",
            &[data, JValue::Int(off), JValue::Int(len), alg],
        )
    };
    init(&mut vm, 1, 2).unwrap();
    for (off, len) in [(-1, 1), (3, 2), (0, -1), (i32::MAX, 1)] {
        assert!(init(&mut vm, off, len).is_err());
    }
    assert!(matches!(payload(&vm,spec),Some(Native::Key(bytes)) if bytes==&[255,1]));
}
