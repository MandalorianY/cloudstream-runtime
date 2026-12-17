//! Apple platform adapter for legacy content formats, not application storage.
//! One cryptor per initialized guest Cipher, never shared across guest workers.
use std::{ffi::c_void, ptr::NonNull, rc::Rc};

type Handle = *mut c_void;
unsafe extern "C" {
    fn CCCryptorCreate(
        operation: u32,
        algorithm: u32,
        options: u32,
        key: *const u8,
        key_len: usize,
        iv: *const u8,
        handle: *mut Handle,
    ) -> i32;
    fn CCCryptorUpdate(
        handle: Handle,
        input: *const u8,
        length: usize,
        output: *mut u8,
        capacity: usize,
        moved: *mut usize,
    ) -> i32;
    fn CCCryptorFinal(handle: Handle, output: *mut u8, capacity: usize, moved: *mut usize) -> i32;
    fn CCCryptorRelease(handle: Handle) -> i32;
}

struct Owned(NonNull<c_void>);
impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: only successful creates become Owned; released by the last owner.
        unsafe {
            CCCryptorRelease(self.0.as_ptr());
        }
    }
}

#[derive(Clone)]
pub(crate) struct Cryptor(Rc<Owned>, Option<usize>);

impl Cryptor {
    pub(crate) fn new(name: &str, mode: u8, key: &[u8], iv: &[u8]) -> Result<Self, &'static str> {
        const TRIPLE_DES: u32 = 2;
        const RC4: u32 = 4;
        const PKCS7: u32 = 1;
        let (alg, options, vector) = match name {
            "DESEDE/CBC/PKCS5PADDING" if key.len() == 24 && iv.len() == 8 => {
                (TRIPLE_DES, PKCS7, iv.as_ptr())
            }
            "RC4" if (1..=512).contains(&key.len()) && iv.is_empty() => (RC4, 0, std::ptr::null()),
            _ => return Err("invalid legacy cipher key or IV"),
        };
        let op = match mode {
            1 => 0,
            2 => 1,
            _ => return Err("invalid cipher operation"),
        };
        let mut handle = std::ptr::null_mut();
        // SAFETY: CommonCrypto copies the supplied key and IV during creation.
        // The sizes above match the algorithms' fixed block and key requirements.
        let status = unsafe {
            CCCryptorCreate(
                op,
                alg,
                options,
                key.as_ptr(),
                key.len(),
                vector,
                &mut handle,
            )
        };
        if status != 0 {
            return Err("platform cipher unavailable");
        }
        Ok(Self(
            Rc::new(Owned(NonNull::new(handle).ok_or("missing cryptor")?)),
            (alg == TRIPLE_DES && mode == 2).then_some(0),
        ))
    }

    pub(crate) fn process(&mut self, data: &[u8], finish: bool) -> Result<Vec<u8>, &'static str> {
        if let Some(total) = &mut self.1 {
            *total = total
                .checked_add(data.len())
                .ok_or("cipher length overflow")?;
            if finish && (*total == 0 || !total.is_multiple_of(8)) {
                return Err("invalid padded block length");
            }
        }
        let handle = Rc::get_mut(&mut self.0)
            .ok_or("shared cipher state")?
            .0
            .as_ptr();
        // Allow one partial input block and one final padding block.
        let mut out = vec![0u8; data.len().checked_add(16).ok_or("cipher size overflow")?];
        let mut written = 0;
        if !data.is_empty() {
            // SAFETY: input and output are disjoint allocations with the stated sizes.
            let status = unsafe {
                CCCryptorUpdate(
                    handle,
                    data.as_ptr(),
                    data.len(),
                    out.as_mut_ptr(),
                    out.len(),
                    &mut written,
                )
            };
            if status != 0 || written > out.len() {
                return Err("cipher update failed");
            }
        }
        if finish {
            let tail = &mut out[written..];
            let mut last = 0;
            // SAFETY: tail is the remaining writable portion of the live output.
            let status =
                unsafe { CCCryptorFinal(handle, tail.as_mut_ptr(), tail.len(), &mut last) };
            if status != 0 || last > tail.len() {
                return Err("cipher final failed");
            }
            written += last;
        }
        out.truncate(written);
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rc4_rfc6229_first_block_in_two_updates() {
        let mut c = Cryptor::new("RC4", 2, &[1, 2, 3, 4, 5], &[]).unwrap();
        let mut bytes = c.process(&[0; 7], false).unwrap();
        bytes.extend(c.process(&[0; 9], true).unwrap());
        assert_eq!(bytes, 0xb2396305f03dc027ccc3524a0a1118a8u128.to_be_bytes());
    }
    #[test]
    fn triple_des_padded_split_roundtrip_and_bad_length() {
        let name = "DESEDE/CBC/PKCS5PADDING";
        let key: Vec<u8> = (1..=24).collect();
        let mut enc = Cryptor::new(name, 1, &key, &[4; 8]).unwrap();
        let data = b"an odd sized input";
        let ciphertext = enc.process(data, true).unwrap();
        assert_eq!(ciphertext.len(), 24);
        let mut dec = Cryptor::new(name, 2, &key, &[4; 8]).unwrap();
        let mut plain = dec.process(&ciphertext[..11], false).unwrap();
        plain.extend(dec.process(&ciphertext[11..], true).unwrap());
        assert_eq!(plain, data);
        let mut dec = Cryptor::new(name, 2, &key, &[4; 8]).unwrap();
        assert!(dec.process(&ciphertext[..23], true).is_err());
        assert!(Cryptor::new(name, 2, &key, &[4; 7]).is_err());
    }
}
