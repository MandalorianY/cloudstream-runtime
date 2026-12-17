//! java.security.SecureRandom host shim. Each request uses the OS CSPRNG.
//! Provider-backed subclasses execute their genuine SecureRandomSpi bytecode.

use crate::vm::native::*;

use crate::vm::platform::fill_os;

fn sr_init(vm: &mut Vm, args: &[JValue]) -> R {
    let JValue::Obj(id) = args[0] else {
        return Err(npe(vm));
    };
    vm.arena.objects[id as usize].native = Some(Native::SecureRandom(0));
    Ok(JValue::Null)
}

pub(crate) fn sr_next_bytes(vm: &mut Vm, args: &[JValue]) -> R {
    if let Some(Native::DelegatedSecureRandom(spi)) = payload(vm, args[0]).cloned() {
        return vm
            .invoke_virtual_args(JValue::Obj(spi), "engineNextBytes", "([B)V", vec![args[1]])
            .map_err(NatErr::Fatal);
    }
    if !matches!(payload(vm, args[0]), Some(Native::SecureRandom(_))) {
        return Err(npe(vm));
    }
    require_payload!(mut vm, args[1] => Native::Array(ArrayData::Byte(bs)));
    fill_os(bs).map_err(|_| {
        NatErr::Fatal(crate::vm::error::JvmError::Fatal(
            "OS entropy unavailable".into(),
        ))
    })?;
    Ok(JValue::Null)
}

pub(crate) fn sr_set_seed(vm: &mut Vm, args: &[JValue]) -> R {
    if let Some(Native::DelegatedSecureRandom(spi)) = payload(vm, args[0]).cloned() {
        return vm
            .invoke_virtual_args(JValue::Obj(spi), "engineSetSeed", "([B)V", vec![args[1]])
            .map_err(NatErr::Fatal);
    }
    if !matches!(payload(vm, args[0]), Some(Native::SecureRandom(_))) {
        return Err(npe(vm));
    }
    if bytes_of(vm, args[1]).is_none() {
        return Err(npe(vm));
    }
    // An application seed cannot replace or weaken OS entropy. This backend
    // exposes no deterministic seeded mode; supplemental seed bytes are ignored.
    Ok(JValue::Null)
}

fn sr_word(vm: &mut Vm, receiver: JValue) -> Result<u32, NatErr> {
    let bytes = alloc_arr(vm, "B", 4, || ArrayData::Byte(vec![0; 4]))?;
    sr_next_bytes(vm, &[receiver, bytes])?;
    require_payload!(vm, bytes => Native::Array(ArrayData::Byte(bytes)));
    Ok(u32::from_be_bytes([
        bytes[0] as u8,
        bytes[1] as u8,
        bytes[2] as u8,
        bytes[3] as u8,
    ]))
}

fn bounded_word(bound: u32, mut next: impl FnMut() -> Result<u32, NatErr>) -> Result<u32, NatErr> {
    // Discard the incomplete bucket so modulo reduction remains unbiased.
    let rejected = bound.wrapping_neg() % bound;
    loop {
        let value = next()?;
        if value >= rejected {
            return Ok(value % bound);
        }
    }
}

pub(crate) fn sr_next_int_bound(vm: &mut Vm, args: &[JValue]) -> R {
    let bound = int_of(vm, args[1]);
    if bound <= 0 {
        return Err(iae(vm, "bound must be positive"));
    }
    Ok(JValue::Int(
        bounded_word(bound as u32, || sr_word(vm, args[0]))? as i32,
    ))
}

fn sr_wide_word(vm: &mut Vm, receiver: JValue) -> Result<u64, NatErr> {
    Ok((u64::from(sr_word(vm, receiver)?) << 32) | u64::from(sr_word(vm, receiver)?))
}

#[cfg(test)]
#[test]
fn bounded_secure_words_reject_the_incomplete_bucket() {
    let mut draws = [0, 5, 6].into_iter();
    assert_eq!(bounded_word(10, || Ok(draws.next().unwrap())).unwrap(), 6);
    assert!(draws.next().is_none());
    assert_eq!(bounded_word(16, || Ok(u32::MAX)).unwrap(), 15);
}

/// Native methods for Ljava/security/SecureRandom;
#[cfg(feature = "kotlin")]
fn random_bytes(vm: &mut Vm, args: &[JValue]) -> R {
    let count = usize::try_from(int_of(vm, args[1])).map_err(|_| iae(vm, "negative byte count"))?;
    vm.check_array_allocation("B", count).map_err(nat_fatal)?;
    let mut bytes = vec![0i8; count];
    fill_os(&mut bytes).map_err(|_| nat_fatal(JvmError::Fatal("OS entropy unavailable".into())))?;
    alloc(vm, "[B", Native::Array(ArrayData::Byte(bytes)))
}

#[cfg(feature = "kotlin")]
fn fill_random_array(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[1] => Native::Array(ArrayData::Byte(bytes)));
    fill_os(bytes).map_err(|_| nat_fatal(JvmError::Fatal("OS entropy unavailable".into())))?;
    Ok(args[1])
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Lkotlin/random/Random$Default;"]
        #[cfg(feature = "kotlin")]
        instance "nextBytes" "([B)[B" => fill_random_array;
    ["Lkotlin/random/Random;"]
        #[cfg(feature = "kotlin")]
        instance "nextBytes" "(I)[B" => random_bytes;
    ["Ljava/security/SecureRandom;"]
        instance "nextInt" "()I" => |vm, args| Ok(JValue::Int(sr_word(vm, args[0])? as i32));
        instance "nextInt" "(I)I" => sr_next_int_bound;
        instance "nextLong" "()J" => rooted_native!(sr_next_long);
        instance "nextDouble" "()D" => rooted_native!(sr_next_double);
        instance "nextFloat" "()F" => |vm, args|
        Ok(JValue::Float((sr_word(vm, args[0])? >> 8) as f32 * (1.0 / (1 << 24) as f32)));
        instance "nextBoolean" "()Z" => |vm, args|
        Ok(JValue::Int((sr_word(vm, args[0])? >> 31) as i32));
        instance "<init>" "(Ljava/security/SecureRandomSpi;Ljava/security/Provider;)V" => |vm, args| {
            let JValue::Obj(id) = args[0] else {
                return Err(npe(vm));
            };
            let JValue::Obj(spi) = args[1] else {
                return Err(npe(vm));
            };
            vm.arena.objects[id as usize].native = Some(Native::DelegatedSecureRandom(spi));
            Ok(JValue::Null)
        };
    ["Ljava/security/SecureRandomSpi;"] instance "<init>" "()V" => |_vm, _args| Ok(JValue::Null);
    ["Ljava/security/SecureRandom;"]
        instance "<init>" "()V" => sr_init;
        instance "nextBytes" "([B)V" => sr_next_bytes;
        instance "setSeed" "([B)V" => sr_set_seed;
};

fn sr_next_long(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(JValue::Long(sr_wide_word(vm, args[0])? as i64))
}

fn sr_next_double(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(JValue::Double(
        (sr_wide_word(vm, args[0])? >> 11) as f64 * (1.0 / (1u64 << 53) as f64),
    ))
}
