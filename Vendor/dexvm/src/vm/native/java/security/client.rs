//! One ephemeral client identity per software store. Guest credentials are
//! never persisted. Final key and leaf matching is required by the TLS host.
use super::{
    certificate,
    key_store::{self, error},
};
use crate::vm::{native::*, object::ClientIdentity};
use p256::{
    elliptic_curve::zeroize::Zeroizing,
    pkcs8::{DecodePrivateKey, EncodePrivateKey, PrivateKeyInfoRef},
};
use std::rc::Rc;
use x509_cert::der::{asn1::UintRef, Decode, Reader, SliceReader};

const FACTORY: &str = "Ljavax/net/ssl/KeyManagerFactory;";
const RSA: &str = "Lorg/dexvm/security/RsaPrivateKey;";
const LIMIT: usize = 256 * 1024;
const PART: usize = 64 * 1024;

// Parse PKCS#8 and check the PKCS#1 two-prime envelope. RSA operations
// themselves belong to the system identity importer, not the interpreter.
fn rsa(data: &[u8]) -> Option<()> {
    let info = PrivateKeyInfoRef::try_from(data).ok()?;
    if info.algorithm.oid.to_string() != "1.2.840.113549.1.1.1" {
        return None;
    }
    let mut reader = SliceReader::new(info.private_key.as_bytes()).ok()?;
    let valid = reader
        .sequence(|r| -> Result<bool, x509_cert::der::Error> {
            let mut valid = r.decode::<u8>()? == 0;
            for i in 0..8 {
                let item = r.decode::<UintRef>()?;
                valid &= item.as_bytes().iter().any(|b| *b != 0);
                if i == 0 {
                    valid &= (256..=1024).contains(&item.as_bytes().len());
                }
            }
            Ok(valid)
        })
        .ok()?;
    reader.finish().ok()?;
    valid.then_some(())
}

pub(super) fn import_rsa(vm: &mut Vm, spec: JValue) -> R {
    let JValue::Obj(id) = spec else {
        return Err(npe(vm));
    };
    let encoded = vm.instance_field(id, "encodedKey").and_then(|v| {
        if !matches!(payload(vm,v),Some(Native::Array(ArrayData::Byte(bytes))) if bytes.len()<=PART)
        {
            return None;
        }
        bytes_of(vm, v).map(Zeroizing::new)
    });
    let bytes = encoded
        .filter(|bytes| rsa(bytes).is_some())
        .ok_or_else(|| {
            guest_exception(
                vm,
                "Ljava/security/spec/InvalidKeySpecException;",
                "Expected RSA PKCS#8 key",
            )
        })?;
    alloc(vm, RSA, Native::RsaPrivate(bytes))
}

fn password(vm: &mut Vm, v: JValue) -> Result<Zeroizing<Vec<u16>>, NatErr> {
    if v.is_null_ref() {
        return Ok(Zeroizing::new(Vec::new()));
    }
    match payload(vm, v) {
        Some(Native::Array(ArrayData::Char(chars))) if chars.len() <= 4096 => {
            Ok(Zeroizing::new(chars.clone()))
        }
        _ => Err(error(vm, "Invalid key password")),
    }
}

fn unlock(vm: &mut Vm, key: &ClientIdentity, v: JValue) -> Result<(), NatErr> {
    let supplied = password(vm, v)?;
    if *supplied != *key.password {
        return Err(guest_exception(
            vm,
            "Ljava/security/UnrecoverableKeyException;",
            "Key password mismatch",
        ));
    }
    Ok(())
}

pub(super) fn set_entry(vm: &mut Vm, a: &[JValue]) -> R {
    let name = key_store::alias(vm, a[1])?;
    let index = key_store::find_entry(vm, a)?;
    require_payload!(vm,a[0]=>Native::CertificateKeyStore(Some(items)));
    if (items.len() >= 16 && index.is_none())
        || items.iter().any(|(n, _, id)| *n != name && id.is_some())
    {
        return Err(error(vm, "Only one client identity is supported"));
    }
    let stored = items
        .iter()
        .filter(|(n, _, _)| *n != name)
        .map(|(_, cert, _)| cert.len())
        .sum::<usize>();
    let (key, rsa) = match payload(vm, a[2]) {
        Some(Native::RsaPrivate(bytes)) => (bytes.clone(), true),
        Some(Native::EcPrivate(ec)) => (
            Zeroizing::new(
                ec.to_pkcs8_der()
                    .map_err(|_| error(vm, "Invalid EC key"))?
                    .as_bytes()
                    .to_vec(),
            ),
            false,
        ),
        _ => return Err(error(vm, "A local PKCS#8 private key is required")),
    };
    let password = password(vm, a[3])?;
    let mut total = key.len() + stored;
    let Some(Native::Array(ArrayData::Obj(certs))) = payload(vm, a[4]) else {
        return Err(error(vm, "Missing certificate chain"));
    };
    if !(1..=16).contains(&certs.len()) {
        return Err(error(vm, "Invalid certificate count"));
    }
    let mut chain = Vec::with_capacity(certs.len());
    for cert in certs {
        let Some(bytes) = certificate::x509_der(vm, *cert) else {
            return Err(error(vm, "Expected X.509 certificate"));
        };
        total += bytes.len();
        if bytes.len() > PART || total > LIMIT {
            return Err(error(vm, "Client identity size limit exceeded"));
        }
        let der: Vec<u8> = bytes.iter().map(|b| *b as u8).collect();
        if x509_cert::Certificate::from_der(&der).is_err() {
            return Err(error(vm, "Invalid X.509 certificate"));
        }
        chain.push(der);
    }
    vm.execution
        .check_exact_allocation(total * 2)
        .map_err(nat_fatal)?;
    let entry = (
        name,
        chain[0].clone().into_boxed_slice(),
        Some(Rc::new(ClientIdentity {
            key,
            chain,
            password,
            rsa,
        })),
    );
    require_payload!(mut vm,a[0]=>Native::CertificateKeyStore(Some(items)));
    if let Some(i) = index {
        items[i] = entry;
    } else {
        items.push(entry);
    }
    vm.arena.update_payload_size(a[0].as_obj());
    Ok(JValue::Null)
}

pub(super) fn get_entry(vm: &mut Vm, a: &[JValue], key: Rc<ClientIdentity>, mode: u8) -> R {
    if mode == 0 {
        return Ok(JValue::Int(1));
    }
    if mode == 1 {
        unlock(vm, &key, a[2])?;
        if key.rsa {
            return alloc(vm, RSA, Native::RsaPrivate(key.key.clone()));
        }
        let private =
            p256::SecretKey::from_pkcs8_der(&key.key).map_err(|_| error(vm, "Invalid EC key"))?;
        return alloc(
            vm,
            "Lorg/dexvm/security/P256PrivateKey;",
            Native::EcPrivate(Box::new(private)),
        );
    }
    let mut values = Vec::new();
    for der in &key.chain {
        let cert =
            vm.with_native_roots(&values, |vm, _| certificate::allocate_x509(vm, der.clone()))?;
        values.push(cert);
    }
    object_array(vm, "Ljava/security/cert/Certificate;", values)
}

fn instance(vm: &mut Vm, a: &[JValue]) -> R {
    let algorithm = jstr(vm, a[0])?;
    if !["X509", "SunX509", "PKIX"]
        .iter()
        .any(|name| name.eq_ignore_ascii_case(&algorithm))
    {
        return Err(guest_exception(
            vm,
            "Ljava/security/NoSuchAlgorithmException;",
            "Unsupported key manager algorithm",
        ));
    }
    opaque_object(vm, FACTORY)
}
fn init(vm: &mut Vm, a: &[JValue]) -> R {
    let key = if a[1].is_null_ref() {
        None
    } else {
        match key_store::entries(vm, a[1]) {
            Ok(items) => items.iter().find_map(|(_, _, key)| key.clone()),
            Err(reason) => return Err(error(vm, reason)),
        }
    };
    if let Some(ref key) = key {
        unlock(vm, key, a[2])?;
    }
    vm.arena.objects[a[0].as_obj() as usize].native = Some(Native::ClientManager(key));
    vm.arena.update_payload_size(a[0].as_obj());
    Ok(JValue::Null)
}

fn managers(vm: &mut Vm, a: &[JValue]) -> R {
    let Some(Native::ClientManager(key)) = payload(vm, a[0]) else {
        return Err(guest_exception(
            vm,
            "Ljava/lang/IllegalStateException;",
            "KeyManagerFactory not initialized",
        ));
    };
    let manager = alloc(
        vm,
        "Lorg/dexvm/security/TlsKeyManager;",
        Native::ClientManager(key.clone()),
    )?;
    object_array(vm, "Ljavax/net/ssl/KeyManager;", vec![manager])
}

pub(super) const TABLE: &[NativeEntry] = binding_table! {
    [FACTORY]
        static "getDefaultAlgorithm" "()Ljava/lang/String;" => |vm,_|Ok(vm.alloc_string("X509"));
        static "getInstance" "(Ljava/lang/String;)Ljavax/net/ssl/KeyManagerFactory;" => instance;
        instance "init" "(Ljava/security/KeyStore;[C)V" => init;
        instance "getKeyManagers" "()[Ljavax/net/ssl/KeyManager;" => managers;
};

#[cfg(test)]
pub(crate) fn test_client_factory(vm: &mut Vm) -> JValue {
    alloc(
        vm,
        "Ljavax/net/ssl/SSLSocketFactory;",
        Native::ClientManager(Some(Rc::new(ClientIdentity {
            key: Zeroizing::new(vec![1, 2, 3]),
            chain: vec![vec![4, 5, 6]],
            password: Zeroizing::new(Vec::new()),
            rsa: true,
        }))),
    )
    .unwrap()
}
