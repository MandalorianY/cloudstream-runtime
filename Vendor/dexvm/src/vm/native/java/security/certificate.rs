//! JCA certificate decoding backed by RustCrypto's X.509 parser.
use crate::vm::native::*;
use x509_cert::der::{Decode, DecodePem, Encode, Header};
use x509_cert::Certificate;

const FACTORY: &str = "Ljava/security/cert/CertificateFactory;";
const CERTIFICATE: &str = "Ljava/security/cert/Certificate;";
const X509: &str = "Ljava/security/cert/X509Certificate;";
const ERROR: &str = "Ljava/security/cert/CertificateException;";
const PEM_END: &[u8] = b"-----END CERTIFICATE-----";

fn invalid(vm: &mut Vm, reason: &str) -> NatErr {
    NatErr::Throw(vm.throwable_of(ERROR, reason))
}

fn get_instance(vm: &mut Vm, args: &[JValue]) -> R {
    if !matches!(
        jstr(vm, args[0])?.to_ascii_uppercase().as_str(),
        "X.509" | "X509"
    ) {
        return Err(invalid(vm, "Unsupported certificate type"));
    }
    alloc(vm, FACTORY, Native::Opaque)
}

fn read_byte(vm: &mut Vm, stream: JValue) -> Result<u8, NatErr> {
    let value = inv_virt(vm, stream, "read", "()I", &[])?;
    u8::try_from(value.as_int()).map_err(|_| invalid(vm, "Unexpected end of certificate stream"))
}

fn push_byte(vm: &mut Vm, stream: JValue, bytes: &mut Vec<u8>) -> Result<(), NatErr> {
    if bytes.len() == bytes.capacity() {
        let capacity = bytes.capacity().max(64);
        vm.execution
            .check_allocation(capacity.saturating_mul(2))
            .map_err(nat_fatal)?;
        bytes
            .try_reserve_exact(capacity)
            .map_err(|_| invalid(vm, "Certificate allocation failed"))?;
    }
    bytes.push(read_byte(vm, stream)?);
    Ok(())
}

fn read_certificate(vm: &mut Vm, stream: JValue) -> Result<Vec<u8>, NatErr> {
    let first = loop {
        let byte = read_byte(vm, stream)?;
        if !byte.is_ascii_whitespace() {
            break byte;
        }
    };
    let mut bytes = vec![first];
    match first {
        0x30 => {
            let length = read_byte(vm, stream)?;
            bytes.push(length);
            // The high bit signals a length encoded in the subsequent octets.
            if length > 0x80 {
                for _ in 0..(length & 0x7f) {
                    bytes.push(read_byte(vm, stream)?);
                }
            }
            let header = Header::from_der(&bytes)
                .map_err(|_| invalid(vm, "Invalid DER certificate header"))?;
            let length = usize::try_from(header.length())
                .map_err(|_| invalid(vm, "Invalid certificate length"))?;
            for _ in 0..length {
                push_byte(vm, stream, &mut bytes)?;
            }
            Certificate::from_der(&bytes)
                .map_err(|error| invalid(vm, &format!("Invalid DER certificate: {error}")))?;
            Ok(bytes)
        }
        b'-' => {
            while !bytes.ends_with(PEM_END) {
                push_byte(vm, stream, &mut bytes)?;
            }
            Certificate::from_pem(&bytes)
                .and_then(|cert| cert.to_der())
                .map_err(|_| invalid(vm, "Invalid PEM certificate"))
        }
        _ => Err(invalid(vm, "Expected an X.509 certificate")),
    }
}

fn generate_certificate(vm: &mut Vm, args: &[JValue]) -> R {
    let der = read_certificate(vm, args[1])?;
    allocate_x509(vm, der)
}

pub(super) fn allocate_x509(vm: &mut Vm, der: Vec<u8>) -> R {
    let encoded = byte_array(vm, der)?;
    vm.with_native_roots(&[encoded], |vm, _| {
        let certificate = alloc(vm, X509, Native::Opaque)?;
        if !vm.instance_field_set(certificate.as_obj(), "encoded", encoded) {
            return Err(invalid(vm, "Certificate encoding is unavailable"));
        }
        Ok(certificate)
    })
}

pub(super) fn x509_der(vm: &Vm, value: JValue) -> Option<&[i8]> {
    let JValue::Obj(id) = value else { return None };
    // A guest-provided subclass cannot supply its own trust material by
    // overriding getEncoded; use only the local certificate representation.
    let class = vm.arena.get(id)?.class;
    if vm.str_of(vm.classes.get(class as usize)?.descriptor) != X509 {
        return None;
    }
    let encoded = vm.instance_field(id, "encoded")?;
    match payload(vm, encoded) {
        Some(Native::Array(ArrayData::Byte(bytes))) => Some(bytes),
        _ => None,
    }
}

fn get_encoded(vm: &mut Vm, args: &[JValue]) -> R {
    let bytes = vm
        .instance_field(args[0].as_obj(), "encoded")
        .and_then(|field| bytes_of(vm, field))
        .ok_or_else(|| invalid(vm, "Certificate has no encoding"))?;
    byte_array(vm, bytes)
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    [FACTORY]
        static "getInstance" "(Ljava/lang/String;)Ljava/security/cert/CertificateFactory;" => get_instance;
        instance "generateCertificate" "(Ljava/io/InputStream;)Ljava/security/cert/Certificate;" => rooted_native!(generate_certificate);
    [CERTIFICATE]
        instance "getType" "()Ljava/lang/String;" => |vm, _| Ok(vm.alloc_string("X.509"));
        instance "getEncoded" "()[B" => get_encoded;
};

#[cfg(test)]
mod tests {
    use super::*;
    use std::io;

    const PEM: &[u8] = include_bytes!("../../../../../../../Tests/Fixtures/x509-certificate.pem");

    fn stream(vm: &mut Vm, bytes: Vec<u8>) -> JValue {
        byte_input(vm, bytes.into()).unwrap()
    }

    #[test]
    fn certificate_factory_parses_der_and_pem_without_consuming_the_next_certificate() {
        let der = Certificate::from_pem(PEM).unwrap().to_der().unwrap();
        let mut vm = Vm::new(vec![], Box::new(io::sink())).unwrap();
        let algorithm = vm.alloc_string("X.509");
        let factory = vm
            .invoke_static(
                FACTORY,
                "getInstance",
                "(Ljava/lang/String;)Ljava/security/cert/CertificateFactory;",
                vec![algorithm],
            )
            .unwrap();
        for input in [der.as_slice(), PEM] {
            let source = stream(&mut vm, [input, input].concat());
            for _ in 0..2 {
                let certificate = vm
                    .invoke_virtual_args(
                        factory,
                        "generateCertificate",
                        "(Ljava/io/InputStream;)Ljava/security/cert/Certificate;",
                        vec![source],
                    )
                    .unwrap();
                let class = vm.object_class(certificate).unwrap();
                let x509 = vm.ensure_class_by_desc(X509).unwrap();
                assert!(vm.is_assignable(class, x509).unwrap());
                let encoded = vm
                    .invoke_virtual_args(certificate, "getEncoded", "()[B", vec![])
                    .unwrap();
                assert_eq!(bytes_of(&vm, encoded).unwrap(), der);
            }
        }
        let truncated = stream(&mut vm, der[..der.len() - 1].to_vec());
        assert!(matches!(
            generate_certificate(&mut vm, &[factory, truncated]),
            Err(NatErr::Throw(_))
        ));
    }
}
