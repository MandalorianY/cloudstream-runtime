//! java.util.Random host shims.

use crate::vm::native::*;

// java.util.Random
// ---------------------------------------------------------------------------

// java.util.Random uses a 48-bit state, independent of SecureRandom.
const MULTIPLIER: u64 = 0x5deece66d;
const MASK: u64 = (1 << 48) - 1;

fn bits(seed: &mut u64, count: u32) -> u32 {
    *seed = seed.wrapping_mul(MULTIPLIER).wrapping_add(11) & MASK;
    (*seed >> (48 - count)) as u32
}

pub(crate) fn random_init(vm: &mut Vm, args: &[JValue]) -> R {
    let seed = (now_millis() as u64) ^ next_random_u64();
    require_payload!(mut vm, args[0] => Native::Random(dst));
    *dst = (seed ^ MULTIPLIER) & MASK;
    Ok(JValue::Null)
}

pub(crate) fn random_init_seed(vm: &mut Vm, args: &[JValue]) -> R {
    let seed = long_of(vm, args[1]) as u64;
    require_payload!(mut vm, args[0] => Native::Random(dst));
    *dst = (seed ^ MULTIPLIER) & MASK;
    Ok(JValue::Null)
}

pub(crate) fn random_next_int(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => n);
    match n {
        Native::Random(seed) => Ok(JValue::Int(bits(seed, 32) as i32)),
        _ => Err(npe(vm)),
    }
}

pub(crate) fn random_next_int_bound(vm: &mut Vm, args: &[JValue]) -> R {
    let bound = int_of(vm, args[1]);
    if bound <= 0 {
        return Err(iae(vm, "bound must be positive"));
    }
    require_payload!(mut vm, args[0] => n);
    match n {
        Native::Random(seed) => {
            let limit = bound as u32;
            if limit.is_power_of_two() {
                let v = u64::from(bits(seed, 31)) * u64::from(limit);
                return Ok(JValue::Int((v >> 31) as i32));
            }
            // Reject the incomplete final bucket instead of biasing small results.
            let ceiling = (1u32 << 31) / limit * limit;
            loop {
                let value = bits(seed, 31);
                if value < ceiling {
                    return Ok(JValue::Int((value % limit) as i32));
                }
            }
        }
        _ => Err(npe(vm)),
    }
}

pub(crate) fn random_next_long(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => n);
    match n {
        Native::Random(seed) => Ok(JValue::Long(
            (i64::from(bits(seed, 32)) << 32).wrapping_add(i64::from(bits(seed, 32) as i32)),
        )),
        _ => Err(npe(vm)),
    }
}

pub(crate) fn random_next_double(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => n);
    match n {
        Native::Random(seed) => {
            let v = ((u64::from(bits(seed, 26)) << 27) | u64::from(bits(seed, 27))) as f64
                * (1.0 / ((1u64 << 53) as f64));
            Ok(JValue::Double(v))
        }
        _ => Err(npe(vm)),
    }
}

pub(crate) fn random_next_float(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => n);
    match n {
        Native::Random(seed) => {
            let v = (bits(seed, 24) as f32) * (1.0 / ((1u32 << 24) as f32));
            Ok(JValue::Float(v))
        }
        _ => Err(npe(vm)),
    }
}

pub(crate) fn random_next_boolean(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => n);
    match n {
        Native::Random(seed) => Ok(JValue::Int(bits(seed, 1) as i32)),
        _ => Err(npe(vm)),
    }
}

pub(crate) fn random_next_bytes(vm: &mut Vm, args: &[JValue]) -> R {
    let mut seed = match payload_mut(vm, args[0]) {
        Some(Native::Random(seed)) => *seed,
        _ => return Err(npe(vm)),
    };
    require_payload!(mut vm, args[1] => Native::Array(ArrayData::Byte(bs)));
    for chunk in bs.chunks_mut(4) {
        let word = bits(&mut seed, 32).to_le_bytes();
        for (byte, value) in chunk.iter_mut().zip(word) {
            *byte = value as i8;
        }
    }
    if let Some(Native::Random(dst)) = payload_mut(vm, args[0]) {
        *dst = seed;
    }
    Ok(JValue::Null)
}

pub(crate) fn random_set_seed(vm: &mut Vm, args: &[JValue]) -> R {
    let seed = long_of(vm, args[1]) as u64;
    require_payload!(mut vm, args[0] => Native::Random(dst));
    *dst = (seed ^ MULTIPLIER) & MASK;
    Ok(JValue::Null)
}

// One guest execution thread per VM. No mutable random state is shared by guests.
const THREAD_RANDOM: &str = "Ljava/util/concurrent/ThreadLocalRandom;";

fn current(vm: &mut Vm, _: &[JValue]) -> R {
    let ty = vm.intern(THREAD_RANDOM);
    let name = vm.intern("INSTANCE");
    let rng = vm
        .static_field_get(crate::vm::FieldRef {
            class_desc: ty,
            name,
            ty,
        })
        .map_err(nat_fatal)?;
    if let Some(slot @ Native::Opaque) = payload_mut(vm, rng) {
        *slot = Native::Random(0);
        random_init(vm, &[rng])?;
    }
    Ok(rng)
}

fn bounded_long(vm: &mut Vm, a: &[JValue]) -> R {
    let (origin, bound) = if a.len() == 2 {
        (0, a[1].as_long())
    } else {
        (a[1].as_long(), a[2].as_long())
    };
    if origin >= bound {
        return Err(iae(vm, "origin must be below bound"));
    }
    // Unsigned width also covers ranges spanning more than i64::MAX values.
    let width = bound.wrapping_sub(origin) as u64;
    let skip = width.wrapping_neg() % width;
    loop {
        vm.execution.check().map_err(nat_fatal)?;
        let n = getrandom::u64()
            .map_err(|_| NatErr::Fatal(JvmError::Fatal("OS entropy unavailable".into())))?;
        if n >= skip {
            return Ok(JValue::Long(origin.wrapping_add((n % width) as i64)));
        }
    }
}

/// Native methods for Ljava/util/Random;
pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    [THREAD_RANDOM]
        static "current" "()Ljava/util/concurrent/ThreadLocalRandom;" => current;
        instance "nextLong" ["(J)J","(JJ)J"] => bounded_long;
        instance "setSeed" "(J)V" => |vm,_| Err(NatErr::Throw(vm.throwable_of(
            "Ljava/lang/UnsupportedOperationException;", "cannot reseed ThreadLocalRandom"
        )));
    ["Ljava/util/Random;"]
        instance "<init>" "()V" => random_init;
        instance "<init>" "(J)V" => random_init_seed;
        instance "nextInt" "()I" => random_next_int;
        instance "nextInt" "(I)I" => random_next_int_bound;
        instance "nextLong" "()J" => random_next_long;
        instance "nextDouble" "()D" => random_next_double;
        instance "nextFloat" "()F" => random_next_float;
        instance "nextBoolean" "()Z" => random_next_boolean;
        instance "nextBytes" "([B)V" => random_next_bytes;
        instance "setSeed" "(J)V" => random_set_seed;
};

#[test]
fn shared_api_thread_local_ranges_cover_extreme_signed_bounds() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let current = |vm: &mut Vm| {
        vm.invoke_static(
            "Ljava/util/concurrent/ThreadLocalRandom;",
            "current",
            "()Ljava/util/concurrent/ThreadLocalRandom;",
            vec![],
        )
        .unwrap()
    };
    let rng = current(&mut vm);
    assert_eq!(current(&mut vm), rng);
    let mut draw = |lo, hi| {
        inv_virt(
            &mut vm,
            rng,
            "nextLong",
            "(JJ)J",
            &[JValue::Long(lo), JValue::Long(hi)],
        )
    };
    for (lo, hi) in [
        (i64::MIN, i64::MAX),
        (-27, -3),
        (i64::MAX - 1, i64::MAX),
        (-4, 5),
    ] {
        for _ in 0..64 {
            assert!((lo..hi).contains(&draw(lo, hi).unwrap().as_long()));
        }
    }
    assert!(draw(0, 0).is_err());
    assert!(draw(2, 1).is_err());
    assert!(inv_virt(&mut vm, rng, "setSeed", "(J)V", &[JValue::Long(0)]).is_err());
}
