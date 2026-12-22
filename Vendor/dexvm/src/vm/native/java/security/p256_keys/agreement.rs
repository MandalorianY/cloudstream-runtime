//! Two-party ECDH using the same P-256 key objects as KeyFactory.
use super::*;

const AGREEMENT: &str = "Ljavax/crypto/KeyAgreement;";
const STATE: &str = "Ljava/lang/IllegalStateException;";

fn init(vm: &mut Vm, a: &[JValue]) -> R {
    if specs::class(vm, a[1]) != PRIVATE || !matches!(payload(vm, a[1]), Some(Native::EcPrivate(_)))
    {
        return Err(failure(vm, KEY_ERROR, "Expected P-256 private key"));
    }
    let id = a[0].as_obj();
    vm.instance_field_set(id, "privateKey", a[1]);
    vm.instance_field_set(id, "peerKey", JValue::Null);
    Ok(JValue::Null)
}

fn phase(vm: &mut Vm, a: &[JValue]) -> R {
    let id = a[0].as_obj();
    if !matches!(vm.instance_field(id, "privateKey"), Some(JValue::Obj(_)))
        || matches!(vm.instance_field(id, "peerKey"), Some(JValue::Obj(_)))
    {
        return Err(failure(vm, STATE, "ECDH not ready for phase"));
    }
    if a[2].as_int() == 0 {
        return Err(failure(vm, STATE, "ECDH requires a single final phase"));
    }
    if specs::class(vm, a[1]) != PUBLIC || !matches!(payload(vm, a[1]), Some(Native::EcPublic(_))) {
        return Err(failure(vm, KEY_ERROR, "Expected P-256 public key"));
    }
    vm.instance_field_set(id, "peerKey", a[1]);
    Ok(JValue::Null)
}

fn secret(vm: &mut Vm, a: &[JValue]) -> R {
    let id = a[0].as_obj();
    let private = vm.instance_field(id, "privateKey").unwrap_or(JValue::Null);
    let peer = vm.instance_field(id, "peerKey").unwrap_or(JValue::Null);
    let (Some(Native::EcPrivate(key)), Some(Native::EcPublic(other))) =
        (payload(vm, private), payload(vm, peer))
    else {
        return Err(failure(vm, STATE, "ECDH phase incomplete"));
    };
    let shared = p256::ecdh::diffie_hellman(key.to_nonzero_scalar(), other.as_affine());
    let result = byte_array(vm, shared.raw_secret_bytes().to_vec())?;
    vm.instance_field_set(id, "peerKey", JValue::Null);
    Ok(result)
}

pub(in super::super) const TABLE: &[NativeEntry] = binding_table! {
 [AGREEMENT]
 static "getInstance" "(Ljava/lang/String;)Ljavax/crypto/KeyAgreement;" => |vm,a|{
 if !jstr(vm,a[0])?.eq_ignore_ascii_case("ECDH"){return Err(failure(vm,ALGORITHM_ERROR,"Only ECDH is supported"))}
 alloc(vm,AGREEMENT,Native::Opaque)
 };
 instance "init" "(Ljava/security/Key;)V" => init;
 instance "doPhase" "(Ljava/security/Key;Z)Ljava/security/Key;" => phase;
 instance "generateSecret" "()[B" => rooted_native!(secret);
};

#[cfg(test)]
#[test]
fn ecdh_guest_dispatch_and_phase_reset() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let alg = vm.alloc_string("ECDH");
    let ka = vm
        .invoke_static(
            AGREEMENT,
            "getInstance",
            "(Ljava/lang/String;)Ljavax/crypto/KeyAgreement;",
            vec![alg],
        )
        .unwrap();
    let a = generate_pair(&mut vm, &[]).unwrap();
    let b = generate_pair(&mut vm, &[]).unwrap();
    let mut secrets = Vec::new();
    for (local, remote) in [(a, b), (b, a)] {
        let sk = vm
            .invoke_virtual_args(local, "getPrivate", "()Ljava/security/PrivateKey;", vec![])
            .unwrap();
        let pk = vm
            .invoke_virtual_args(remote, "getPublic", "()Ljava/security/PublicKey;", vec![])
            .unwrap();
        let mut call = |name, sig, args| vm.invoke_virtual_args(ka, name, sig, args);
        let phase = "(Ljava/security/Key;Z)Ljava/security/Key;";
        assert!(call("init", "(Ljava/security/Key;)V", vec![pk]).is_err());
        call("init", "(Ljava/security/Key;)V", vec![sk]).unwrap();
        assert!(call("generateSecret", "()[B", vec![]).is_err());
        assert!(call("doPhase", phase, vec![pk, JValue::Int(0)]).is_err());
        call("doPhase", phase, vec![pk, JValue::Int(1)]).unwrap();
        assert!(call("doPhase", phase, vec![pk, JValue::Int(1)]).is_err());
        let out = call("generateSecret", "()[B", vec![]).unwrap();
        assert!(call("generateSecret", "()[B", vec![]).is_err());
        secrets.push(bytes_of(&vm, out).unwrap());
    }
    assert_eq!(secrets[0].len(), 32);
    assert!(secrets[0] == secrets[1]);
}
