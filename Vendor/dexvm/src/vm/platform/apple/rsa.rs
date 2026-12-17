//! JCA public-key encryption using ephemeral SecKey objects. No keychain access.
use p256::pkcs8::SubjectPublicKeyInfoRef;
use std::ffi::c_void;
use std::ptr::null;
type Ref = *const c_void;
#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFDataCreate(allocator: Ref, bytes: *const u8, len: isize) -> Ref;
    fn CFDictionaryCreate(
        allocator: Ref,
        keys: *const Ref,
        values: *const Ref,
        count: isize,
        key_callbacks: Ref,
        value_callbacks: Ref,
    ) -> Ref;
    fn CFDataGetLength(data: Ref) -> isize;
    fn CFDataGetBytePtr(data: Ref) -> *const u8;
    fn CFRelease(value: Ref);
}
#[link(name = "Security", kind = "framework")]
unsafe extern "C" {
    static kSecAttrKeyType: Ref;
    static kSecAttrKeyTypeRSA: Ref;
    static kSecAttrKeyClass: Ref;
    static kSecAttrKeyClassPublic: Ref;
    static kSecKeyAlgorithmRSAEncryptionPKCS1: Ref;
    fn SecKeyCreateWithData(data: Ref, attrs: Ref, error: *mut Ref) -> Ref;
    fn SecKeyGetBlockSize(key: Ref) -> usize;
    fn SecKeyCreateEncryptedData(key: Ref, algorithm: Ref, plaintext: Ref, error: *mut Ref) -> Ref;
}
struct Owned(Ref);
impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: all instances are unique non-null results of Create functions.
        unsafe { CFRelease(self.0) }
    }
}
impl Owned {
    fn checked(ptr: Ref) -> Result<Self, &'static str> {
        if ptr.is_null() {
            Err("security framework operation failed")
        } else {
            Ok(Self(ptr))
        }
    }
    fn data(value: &[u8]) -> Result<Self, &'static str> {
        // SAFETY: CFData copies exactly the supplied slice.
        Self::checked(unsafe { CFDataCreate(null(), value.as_ptr(), value.len() as isize) })
    }
}
pub(crate) struct PublicKey(Owned, usize);
impl PublicKey {
    pub(crate) fn parse(spki: &[u8]) -> Result<Self, &'static str> {
        if spki.len() > 4096 {
            return Err("oversized public key");
        }
        let info = SubjectPublicKeyInfoRef::try_from(spki).map_err(|_| "invalid SPKI")?;
        if info.algorithm.oid.to_string() != "1.2.840.113549.1.1.1" {
            return Err("not an RSA key");
        }
        let bytes = Owned::data(
            info.subject_public_key
                .as_bytes()
                .ok_or("invalid public key")?,
        )?;
        // SAFETY: attributes reference process-lifetime Security constants; the
        // arrays and the data stay live for the complete synchronous import.
        unsafe {
            let keys = [kSecAttrKeyType, kSecAttrKeyClass];
            let values = [kSecAttrKeyTypeRSA, kSecAttrKeyClassPublic];
            let attrs = Owned::checked(CFDictionaryCreate(
                null(),
                keys.as_ptr(),
                values.as_ptr(),
                2,
                null(),
                null(),
            ))?;
            let key = Owned::checked(SecKeyCreateWithData(bytes.0, attrs.0, std::ptr::null_mut()))?;
            let size = SecKeyGetBlockSize(key.0);
            if !(128..=1024).contains(&size) {
                return Err("unsupported RSA size");
            }
            Ok(Self(key, size))
        }
    }
    pub(crate) fn encrypt(&self, input: &[u8]) -> Result<Vec<u8>, &'static str> {
        if input.len() > self.1 - 11 {
            return Err("RSA input too long");
        }
        let data = Owned::data(input)?;
        // SAFETY: all arguments live through encryption. Copy the checked,
        // fixed-size CFData before releasing its backing storage.
        unsafe {
            let out = Owned::checked(SecKeyCreateEncryptedData(
                self.0 .0,
                kSecKeyAlgorithmRSAEncryptionPKCS1,
                data.0,
                std::ptr::null_mut(),
            ))?;
            if CFDataGetLength(out.0) != self.1 as isize {
                return Err("invalid RSA result length");
            }
            let ptr = CFDataGetBytePtr(out.0);
            if ptr.is_null() {
                return Err("empty RSA result");
            }
            Ok(std::slice::from_raw_parts(ptr, self.1).to_vec())
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use base64::Engine;
    pub(crate) fn fixture() -> Vec<u8> {
        base64::engine::general_purpose::STANDARD.decode("MIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKCAQEArG0oMhWZKLTd3D8T3D2AzIPFkyebFS6CDRlRiojjnPQ2C+IHb7LINVxTodf7OG1bHgU4cpi2AYsws3+xHab7YJs/komXHZ0wHzj24nH2XoI1ydAZFfWLDctRVavDQ+9y0iwsWz1YInBw0eIkZaedb2v/eVuRI7MOpGxtoaajCXAnvVIjOW0UYJ3hmSphpGariYpLLsckw/vn3OIeAkqoIUQ5ufgFIWhxTOTjqOYxqMcDhoqS5N1RcApym/2vl42jKPguJ4CStbThyumaxOmq7S0TUQ68BHxhqtmsxpxQDuaEj4wAlrSsARmGP+Fy8EjstV653Ut9j61MkDxZFEVTKwIDAQAB").unwrap()
    }
    #[test]
    fn imports_spki_and_checks_padding_limit() {
        let bytes = fixture();
        let key = PublicKey::parse(&bytes).unwrap();
        assert_eq!(key.encrypt(&[1; 245]).unwrap().len(), 256);
        assert!(key.encrypt(&[1; 246]).is_err());
        assert!(PublicKey::parse(&bytes[..100]).is_err());
    }
}
