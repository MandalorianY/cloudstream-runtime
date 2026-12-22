//! Ephemeral certificate and client identity KeyStore and the existing Android signing fallback.

use crate::vm::native::*;
#[cfg(feature = "java")]
use crate::vm::object::CertificateEntry;

const KEY_STORE: &str = "Ljava/security/KeyStore;";
const ANDROID: &str = "AndroidKeyStore";
const SOFTWARE: &str = "PKCS12";
#[cfg(feature = "java")]
const MAX_ENTRIES: usize = 16;
#[cfg(feature = "java")]
const MAX_CERTIFICATE_BYTES: usize = 64 * 1024;
#[cfg(feature = "java")]
const MAX_STORE_BYTES: usize = 256 * 1024;
#[cfg(feature = "java")]
const MAX_ALIAS_BYTES: usize = 512;

pub(super) fn error(vm: &mut Vm, message: &'static str) -> NatErr {
    guest_exception(vm, "Ljava/security/KeyStoreException;", message)
}

fn get_instance(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(kind) = peek_str(vm, args[0]) else {
        return Err(npe(vm));
    };
    if kind.eq_ignore_ascii_case(ANDROID) {
        return opaque_object(vm, KEY_STORE);
    }
    #[cfg(feature = "java")]
    if kind.eq_ignore_ascii_case(SOFTWARE) {
        return alloc(vm, KEY_STORE, Native::CertificateKeyStore(None));
    }
    Err(error(vm, "Unsupported KeyStore type"))
}

fn get_instance_with_provider(vm: &mut Vm, args: &[JValue]) -> R {
    let (Some(kind), Some(provider)) = (peek_str(vm, args[0]), peek_str(vm, args[1])) else {
        return Err(npe(vm));
    };
    if kind.eq_ignore_ascii_case(ANDROID) && provider.eq_ignore_ascii_case(ANDROID) {
        return opaque_object(vm, KEY_STORE);
    }
    Err(error(vm, "Unsupported KeyStore type or provider"))
}

fn android_fallback(vm: &Vm, store: JValue) -> bool {
    matches!(payload(vm, store), Some(Native::Opaque))
}

#[cfg(feature = "java")]
pub(super) fn entries(vm: &Vm, store: JValue) -> Result<&[CertificateEntry], &'static str> {
    match payload(vm, store) {
        Some(Native::CertificateKeyStore(Some(entries))) => Ok(entries),
        Some(Native::CertificateKeyStore(None)) => Err("Uninitialized KeyStore"),
        _ => Err("Software certificate and client identity KeyStore required"),
    }
}

#[cfg(feature = "java")]
pub(super) fn alias(vm: &mut Vm, alias: JValue) -> Result<String, NatErr> {
    let Some(alias) = peek_str(vm, alias) else {
        return Err(npe(vm));
    };
    if alias.len() > MAX_ALIAS_BYTES {
        return Err(error(vm, "KeyStore alias limit exceeded"));
    }
    let normalized = alias.to_lowercase();
    if normalized.len() > MAX_ALIAS_BYTES {
        return Err(error(vm, "KeyStore alias limit exceeded"));
    }
    Ok(normalized)
}

fn load(vm: &mut Vm, args: &[JValue]) -> R {
    let store = args[0];
    if android_fallback(vm, store) {
        return Ok(JValue::Null);
    }
    #[cfg(feature = "java")]
    if matches!(payload(vm, store), Some(Native::CertificateKeyStore(_))) {
        if args[1..].iter().any(|arg| !arg.is_null_ref()) {
            return Err(ioe(
                vm,
                "Only empty in-memory certificate stores are supported",
            ));
        }
        require_payload!(mut vm, store => Native::CertificateKeyStore(entries));
        *entries = Some(Vec::new());
        vm.arena.update_payload_size(store.as_obj());
        return Ok(JValue::Null);
    }
    Err(error(vm, "Unsupported KeyStore"))
}

#[cfg(feature = "java")]
fn set_certificate_entry(vm: &mut Vm, args: &[JValue]) -> R {
    use x509_cert::der::Decode;
    let store = args[0];
    let name = alias(vm, args[1])?;
    let items = match entries(vm, store) {
        Ok(items) => items,
        Err(reason) => return Err(error(vm, reason)),
    };
    let Some(bytes) = super::certificate::x509_der(vm, args[2]) else {
        return Err(error(vm, "A local X.509 certificate is required"));
    };
    if bytes.is_empty() || bytes.len() > MAX_CERTIFICATE_BYTES {
        return Err(error(vm, "KeyStore certificate size limit exceeded"));
    }
    let replacement = items.iter().position(|(existing, _, _)| existing == &name);
    let stored_bytes: usize = items.iter().map(|(_, der, _)| der.len()).sum();
    let previous_size = replacement.map_or(0, |index| items[index].1.len());
    if (replacement.is_none() && items.len() >= MAX_ENTRIES)
        || stored_bytes - previous_size + bytes.len() > MAX_STORE_BYTES
    {
        return Err(error(vm, "KeyStore capacity exceeded"));
    }
    vm.execution
        .check_exact_allocation(
            bytes.len() * 2 + name.capacity() + std::mem::size_of::<CertificateEntry>(),
        )
        .map_err(nat_fatal)?;
    let der: Box<[u8]> = bytes.iter().map(|&byte| byte as u8).collect();
    // Revalidate the snapshot: guest fields can hold a mutated certificate array.
    if x509_cert::Certificate::from_der(&der).is_err() {
        return Err(error(vm, "Invalid DER certificate"));
    }
    require_payload!(mut vm, store => Native::CertificateKeyStore(Some(items)));
    if let Some(index) = replacement {
        if items[index].2.is_some() {
            return Err(error(vm, "Certificate cannot overwrite a key entry"));
        }
        items[index].1 = der;
    } else {
        if items.try_reserve_exact(1).is_err() {
            return Err(error(vm, "KeyStore allocation failed"));
        }
        items.push((name, der, None));
    }
    vm.arena.update_payload_size(store.as_obj());
    Ok(JValue::Null)
}

pub(super) fn find_entry(vm: &mut Vm, args: &[JValue]) -> Result<Option<usize>, NatErr> {
    if android_fallback(vm, args[0]) {
        return Ok(None);
    }
    #[cfg(feature = "java")]
    {
        let name = alias(vm, args[1])?;
        match entries(vm, args[0]) {
            Ok(items) => Ok(items.iter().position(|(existing, _, _)| existing == &name)),
            Err(reason) => Err(error(vm, reason)),
        }
    }
    #[cfg(not(feature = "java"))]
    Err(error(vm, "Unsupported KeyStore"))
}

fn get_certificate(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(index) = find_entry(vm, args)? else {
        return Ok(JValue::Null);
    };
    #[cfg(feature = "java")]
    {
        require_payload!(vm, args[0] => Native::CertificateKeyStore(Some(items)));
        let der = &items[index].1;
        vm.execution
            .check_exact_allocation(der.len() * 2)
            .map_err(nat_fatal)?;
        let copy = der.to_vec();
        super::certificate::allocate_x509(vm, copy)
    }
    #[cfg(not(feature = "java"))]
    {
        let _ = index;
        Err(error(vm, "Unsupported KeyStore"))
    }
}

fn contains_alias(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(JValue::Int(i32::from(find_entry(vm, args)?.is_some())))
}

fn delete_entry(vm: &mut Vm, args: &[JValue]) -> R {
    #[cfg(feature = "java")]
    if let Some(index) = find_entry(vm, args)? {
        require_payload!(mut vm, args[0] => Native::CertificateKeyStore(Some(items)));
        items.remove(index);
        vm.arena.update_payload_size(args[0].as_obj());
    }
    #[cfg(not(feature = "java"))]
    find_entry(vm, args)?;
    Ok(JValue::Null)
}

fn get_entry<const MODE: u8>(vm: &mut Vm, args: &[JValue]) -> R {
    if !android_fallback(vm, args[0]) {
        #[cfg(feature = "java")]
        {
            if let Err(reason) = entries(vm, args[0]) {
                return Err(error(vm, reason));
            }
            if let Some(index) = find_entry(vm, args)? {
                if let Some(key) = entries(vm, args[0])
                    .ok()
                    .and_then(|items| items[index].2.clone())
                {
                    return super::client::get_entry(vm, args, key, MODE);
                }
            }
        }
        #[cfg(not(feature = "java"))]
        return Err(error(vm, "Unsupported KeyStore"));
    }
    Ok(if MODE == 0 {
        JValue::Int(0)
    } else {
        JValue::Null
    })
}

fn unsupported_software_mutation(vm: &mut Vm, args: &[JValue]) -> R {
    if android_fallback(vm, args[0]) {
        return Ok(JValue::Null);
    }
    Err(error(vm, "Software KeyStore does not support persistence"))
}

pub(super) const TABLE: &[NativeEntry] = binding_table! {
    [KEY_STORE]
        static "getInstance" "(Ljava/lang/String;)Ljava/security/KeyStore;" => get_instance;
        static "getInstance" "(Ljava/lang/String;Ljava/lang/String;)Ljava/security/KeyStore;" => get_instance_with_provider;
        static "getDefaultType" "()Ljava/lang/String;" => |vm, _| {
            Ok(vm.alloc_string(if cfg!(feature = "java") { SOFTWARE } else { ANDROID }))
        };
        instance "load" ["(Ljava/security/KeyStore$LoadStoreParameter;)V", "(Ljava/io/InputStream;[C)V"] => load;
        instance "store" "(Ljava/security/KeyStore$LoadStoreParameter;)V" => unsupported_software_mutation;
        instance "containsAlias" "(Ljava/lang/String;)Z" => contains_alias;
        instance "isKeyEntry" "(Ljava/lang/String;)Z" => get_entry::<0>;
        instance "getKey" "(Ljava/lang/String;[C)Ljava/security/Key;" => get_entry::<1>;
        instance "getCertificate" "(Ljava/lang/String;)Ljava/security/cert/Certificate;" => get_certificate;
        instance "getCertificateChain" "(Ljava/lang/String;)[Ljava/security/cert/Certificate;" => get_entry::<2>;
        instance "deleteEntry" "(Ljava/lang/String;)V" => delete_entry;
        #[cfg(feature = "java")]
        instance "setKeyEntry" "(Ljava/lang/String;Ljava/security/Key;[C[Ljava/security/cert/Certificate;)V" => super::client::set_entry;
        #[cfg(not(feature = "java"))]
        instance "setKeyEntry" "(Ljava/lang/String;Ljava/security/Key;[C[Ljava/security/cert/Certificate;)V" => unsupported_software_mutation;
        #[cfg(feature = "java")]
        instance "setCertificateEntry" "(Ljava/lang/String;Ljava/security/cert/Certificate;)V" => set_certificate_entry;
};
