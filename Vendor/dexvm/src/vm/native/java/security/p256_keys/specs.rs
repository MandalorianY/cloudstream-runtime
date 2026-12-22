//! JCA explicit parameters and provider dispatch for the software P-256 backend.
use super::*;

const PROVIDER: &str = "Ljava/security/Provider;";
const NAME: &str = "DexVM-P256";
const PARAMS: &str = "Ljava/security/spec/ECParameterSpec;";
const PRIV: &str = "Ljava/security/spec/ECPrivateKeySpec;";
const PUB: &str = "Ljava/security/spec/ECPublicKeySpec;";
const INVALID: &str = "Ljava/security/spec/InvalidKeySpecException;";

// SEC 2, secp256r1. Never silently reinterpret another curve's coordinates.
const P: &str = "ffffffff00000001000000000000000000000000ffffffffffffffffffffffff";
const A: &str = "ffffffff00000001000000000000000000000000fffffffffffffffffffffffc";
const B: &str = "5ac635d8aa3a93e7b3ebbd55769886bc651d06b0cc53b0f63bce3c3e27d2604b";
const N: &str = "ffffffff00000000ffffffffffffffffbce6faada7179e84f3b9cac2fc632551";

fn providers(vm: &mut Vm, _: &[JValue]) -> R {
    let provider = alloc(vm, PROVIDER, Native::Str(NAME.into()))?;
    vm.with_native_roots(&[provider], |vm, _| {
        alloc_arr(vm, PROVIDER, 1, || ArrayData::Obj(vec![provider]))
    })
}
pub(super) fn class(vm: &Vm, v: JValue) -> String {
    if let JValue::Obj(id) = v {
        vm.str_of(vm.classes[vm.arena.objects[id as usize].class as usize].descriptor)
            .to_string()
    } else {
        String::new()
    }
}
fn supplied(vm: &mut Vm, a: &[JValue], kind: &str) -> R {
    if class(vm, a[1]) != PROVIDER || !matches!(payload(vm,a[1]),Some(Native::Str(s)) if s==NAME) {
        return Err(iae(vm, "Expected a registered provider"));
    }
    if kind == SIGNATURE {
        signature_instance(vm, a)
    } else {
        if !jstr(vm, a[0])?.eq_ignore_ascii_case("EC") {
            return Err(failure(
                vm,
                ALGORITHM_ERROR,
                "Provider only supports EC keys",
            ));
        }
        instance(vm, a, kind)
    }
}
fn field(vm: &Vm, v: JValue, k: &str) -> JValue {
    if let JValue::Obj(id) = v {
        vm.instance_field(id, k).unwrap_or(JValue::Null)
    } else {
        JValue::Null
    }
}
fn init(vm: &mut Vm, a: &[JValue], keys: &[&str]) -> R {
    for (k, v) in keys.iter().zip(&a[1..]) {
        if matches!(v, JValue::Null) || !vm.instance_field_set(a[0].as_obj(), k, *v) {
            return Err(npe(vm));
        }
    }
    Ok(JValue::Null)
}
fn number(vm: &Vm, v: JValue) -> Option<[u8; 32]> {
    let Native::BigInt(i) = payload(vm, v)? else {
        return None;
    };
    if i.sign() == num_bigint::Sign::Minus || i.bits() > 256 {
        return None;
    }
    let bytes = Zeroizing::new(i.to_bytes_be().1);
    let mut out = [0; 32];
    out[32 - bytes.len()..].copy_from_slice(&bytes);
    Some(out)
}
fn equals(vm: &Vm, v: JValue, value: &str) -> bool {
    matches!(payload(vm,v),Some(Native::BigInt(i)) if i.bits()<=256 && i.to_str_radix(16)==value)
}
fn point(vm: &Vm, v: JValue) -> Option<p256::PublicKey> {
    if let Some(Native::EcPublic(k)) = payload(vm, v) {
        return Some(**k);
    }
    let x = number(vm, field(vm, v, "x"))?;
    let y = number(vm, field(vm, v, "y"))?;
    let encoded = p256::Sec1Point::from_affine_coordinates(&x.into(), &y.into(), false);
    p256::PublicKey::from_sec1_bytes(encoded.as_bytes()).ok()
}
pub(super) fn valid(vm: &Vm, v: JValue) -> bool {
    if class(vm, v) != PARAMS {
        return false;
    }
    let curve = field(vm, v, "curve");
    equals(vm, field(vm, field(vm, curve, "field"), "p"), P)
        && equals(vm, field(vm, curve, "a"), A)
        && equals(vm, field(vm, curve, "b"), B)
        && equals(vm, field(vm, v, "order"), N)
        && matches!(field(vm, v, "cofactor"), JValue::Int(1))
        && point(vm, field(vm, v, "generator"))
            .is_some_and(|k| k.as_affine() == &p256::AffinePoint::GENERATOR)
}
pub(super) fn coordinate(vm: &Vm, v: JValue, x: bool) -> JValue {
    field(vm, v, if x { "x" } else { "y" })
}
pub(super) fn decode(vm: &mut Vm, a: &[JValue], private: bool) -> Option<R> {
    if class(vm, a[1]) != if private { PRIV } else { PUB } {
        return None;
    }
    if matches!(payload(vm, a[0]), Some(Native::RsaFactory))
        || !valid(vm, field(vm, a[1], "params"))
    {
        return Some(Err(failure(
            vm,
            INVALID,
            "Expected P-256 parameters and EC factory",
        )));
    }
    let value = field(vm, a[1], "value");
    Some(if private {
        match number(vm, value).and_then(|b| p256::SecretKey::from_slice(&*Zeroizing::new(b)).ok())
        {
            Some(key) => alloc(vm, PRIVATE, Native::EcPrivate(Box::new(key))),
            None => Err(failure(vm, INVALID, "Invalid private scalar")),
        }
    } else {
        match point(vm, value) {
            Some(key) => alloc(vm, PUBLIC, Native::EcPublic(Box::new(key))),
            None => Err(failure(vm, INVALID, "Point not on P-256")),
        }
    })
}
fn scalar(vm: &mut Vm, a: &[JValue]) -> R {
    require_payload!(vm, a[0] => Native::EcPrivate(key));
    let n = num_bigint::BigInt::from_bytes_be(
        num_bigint::Sign::Plus,
        &Zeroizing::new(key.to_bytes())[..],
    );
    alloc(vm, "Ljava/math/BigInteger;", Native::BigInt(n))
}
fn parameters(vm: &mut Vm) -> R {
    let params = alloc(vm, PARAMS, Native::Opaque)?;
    vm.with_native_roots(&[params], |vm, _| {
        let curve = opaque_object(vm, "Ljava/security/spec/EllipticCurve;")?;
        vm.instance_field_set(params.as_obj(), "curve", curve);
        let fp = opaque_object(vm, "Ljava/security/spec/ECFieldFp;")?;
        vm.instance_field_set(curve.as_obj(), "field", fp);
        for (obj, k, hex) in [
            (fp, "p", P),
            (curve, "a", A),
            (curve, "b", B),
            (params, "order", N),
        ] {
            let i = num_bigint::BigInt::parse_bytes(hex.as_bytes(), 16)
                .ok_or_else(|| iae(vm, "Invalid curve constant"))?;
            let v = alloc(vm, "Ljava/math/BigInteger;", Native::BigInt(i))?;
            vm.instance_field_set(obj.as_obj(), k, v);
        }
        let generator = p256::PublicKey::from_affine(p256::AffinePoint::GENERATOR)
            .map_err(|_| iae(vm, "Invalid generator"))?;
        let g = alloc(vm, POINT, Native::EcPublic(Box::new(generator)))?;
        vm.instance_field_set(params.as_obj(), "generator", g);
        vm.instance_field_set(params.as_obj(), "cofactor", JValue::Int(1));
        Ok(params)
    })
}
fn key_spec(vm: &mut Vm, a: &[JValue]) -> R {
    require_payload!(vm, a[2] => Native::ClassObj(ClassOrPrim::Class(c)));
    let desc = vm.str_of(vm.classes[*c as usize].descriptor).to_string();
    if matches!(payload(vm, a[0]), Some(Native::RsaFactory)) {
        return Err(failure(vm, INVALID, "Expected EC factory"));
    }
    let value = match (desc.as_str(), payload(vm, a[1]).cloned()) {
        (PRIV, Some(Native::EcPrivate(_))) => scalar(vm, &a[1..])?,
        (PUB, Some(Native::EcPublic(key))) => alloc(vm, POINT, Native::EcPublic(key))?,
        _ => return Err(failure(vm, INVALID, "Incompatible EC key specification")),
    };
    vm.with_native_roots(&[value], |vm, _| {
        let spec = alloc(vm, &desc, Native::Opaque)?;
        vm.instance_field_set(spec.as_obj(), "value", value);
        vm.with_native_roots(&[spec], |vm, _| {
            let p = parameters(vm)?;
            vm.instance_field_set(spec.as_obj(), "params", p);
            Ok(spec)
        })
    })
}
pub(in super::super) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/security/Security;"] static "getProviders" "()[Ljava/security/Provider;" => providers;
    [PROVIDER]
        instance "getName" "()Ljava/lang/String;" => |vm, a| match payload(vm, a[0]) {
            Some(Native::Str(s)) if s == NAME => Ok(vm.alloc_string(NAME)),
            _ => Err(npe(vm)),
        };
    [GENERATOR]
        static "getInstance" "(Ljava/lang/String;Ljava/security/Provider;)Ljava/security/KeyPairGenerator;" => |vm, a| supplied(vm, a, GENERATOR);
    [SIGNATURE]
        static "getInstance" "(Ljava/lang/String;Ljava/security/Provider;)Ljava/security/Signature;" => |vm, a| supplied(vm, a, SIGNATURE);
    [FACTORY]
        static "getInstance" "(Ljava/lang/String;Ljava/security/Provider;)Ljava/security/KeyFactory;" => |vm, a| supplied(vm, a, FACTORY);
    [GENERATOR] instance "initialize" "(Ljava/security/spec/AlgorithmParameterSpec;Ljava/security/SecureRandom;)V" => initialize;
    [FACTORY] instance "getKeySpec" "(Ljava/security/Key;Ljava/lang/Class;)Ljava/security/spec/KeySpec;" => rooted_native!(key_spec);
    ["Ljava/security/interfaces/ECPrivateKey;"] instance "getS" "()Ljava/math/BigInteger;" => scalar;
    [POINT] instance "<init>" "(Ljava/math/BigInteger;Ljava/math/BigInteger;)V" => |vm, a| init(vm, a, &["x", "y"]);
    ["Ljava/security/spec/ECFieldFp;"] instance "<init>" "(Ljava/math/BigInteger;)V" => |vm, a| init(vm, a, &["p"]);
    ["Ljava/security/spec/EllipticCurve;"]
        instance "<init>" "(Ljava/security/spec/ECField;Ljava/math/BigInteger;Ljava/math/BigInteger;)V" => |vm, a| init(vm, a, &["field", "a", "b"]);
    [PARAMS]
        instance "<init>" "(Ljava/security/spec/EllipticCurve;Ljava/security/spec/ECPoint;Ljava/math/BigInteger;I)V" => |vm, a| init(vm, a, &["curve", "generator", "order", "cofactor"]);
    [PRIV] instance "<init>" "(Ljava/math/BigInteger;Ljava/security/spec/ECParameterSpec;)V" => |vm, a| init(vm, a, &["value", "params"]);
    [PUB] instance "<init>" "(Ljava/security/spec/ECPoint;Ljava/security/spec/ECParameterSpec;)V" => |vm, a| init(vm, a, &["value", "params"]);
    [PRIV]
        instance "getS" "()Ljava/math/BigInteger;" => |vm, a| Ok(
            field(vm, a[0], "value")
        );
    [PUB] instance "getW" "()Ljava/security/spec/ECPoint;" => |vm, a| Ok(field(vm, a[0], "value"));
};

#[test]
fn explicit_p256_specs_round_trip_and_reject_invalid_keys() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let providers = vm
        .invoke_static(
            "Ljava/security/Security;",
            "getProviders",
            "()[Ljava/security/Provider;",
            vec![],
        )
        .unwrap();
    let Some(Native::Array(ArrayData::Obj(items))) = payload(&vm, providers) else {
        panic!("missing providers")
    };
    let provider = items[0];
    let ec = vm.alloc_string("EC");
    let generator = vm
        .invoke_static(
            GENERATOR,
            "getInstance",
            "(Ljava/lang/String;Ljava/security/Provider;)Ljava/security/KeyPairGenerator;",
            vec![ec, provider],
        )
        .unwrap();
    let factory = vm
        .invoke_static(
            FACTORY,
            "getInstance",
            "(Ljava/lang/String;Ljava/security/Provider;)Ljava/security/KeyFactory;",
            vec![ec, provider],
        )
        .unwrap();
    let params = parameters(&mut vm).unwrap();
    vm.invoke_virtual_args(
        generator,
        "initialize",
        "(Ljava/security/spec/AlgorithmParameterSpec;Ljava/security/SecureRandom;)V",
        vec![params, JValue::Null],
    )
    .unwrap();
    let pair = generate_pair(&mut vm, &[]).unwrap();
    for (desc, member, method, sig) in [
        (
            PRIV,
            "privateKey",
            "generatePrivate",
            "(Ljava/security/spec/KeySpec;)Ljava/security/PrivateKey;",
        ),
        (
            PUB,
            "publicKey",
            "generatePublic",
            "(Ljava/security/spec/KeySpec;)Ljava/security/PublicKey;",
        ),
    ] {
        let key = field(&vm, pair, member);
        let c = vm.ensure_class_by_desc(desc).unwrap();
        let target = vm.class_obj(c).unwrap();
        let spec = vm
            .invoke_virtual_args(
                factory,
                "getKeySpec",
                "(Ljava/security/Key;Ljava/lang/Class;)Ljava/security/spec/KeySpec;",
                vec![key, target],
            )
            .unwrap();
        let restored = vm
            .invoke_virtual_args(factory, method, sig, vec![spec])
            .unwrap();
        let before = encoded_key(&mut vm, &[key]).unwrap();
        let after = encoded_key(&mut vm, &[restored]).unwrap();
        assert_eq!(bytes_of(&vm, before), bytes_of(&vm, after));
        let zero = alloc(&mut vm, "Ljava/math/BigInteger;", Native::BigInt(0.into())).unwrap();
        let bad = if desc == PRIV {
            zero
        } else {
            let point = alloc(&mut vm, POINT, Native::Opaque).unwrap();
            vm.invoke_virtual_args(
                point,
                "<init>",
                "(Ljava/math/BigInteger;Ljava/math/BigInteger;)V",
                vec![zero, zero],
            )
            .unwrap();
            point
        };
        vm.instance_field_set(spec.as_obj(), "value", bad);
        assert!(vm
            .invoke_virtual_args(factory, method, sig, vec![spec])
            .is_err());
    }
    vm.instance_field_set(params.as_obj(), "cofactor", JValue::Int(2));
    assert!(initialize(&mut vm, &[generator, params]).is_err());
}
