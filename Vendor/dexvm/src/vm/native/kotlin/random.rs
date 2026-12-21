//! Seeded kotlin.random.Random. Keep generator state local to the guest object.
use crate::vm::native::*;

fn advance(state: &mut [u32; 6]) -> u32 {
    let [x, y, z, w, v, counter] = *state;
    let t = x ^ (x >> 2);
    let next = t ^ (t << 1) ^ v ^ (v << 4);
    let counter = counter.wrapping_add(362_437);
    *state = [y, z, w, v, next, counter];
    next.wrapping_add(counter)
}

pub(super) fn seeded(vm: &mut Vm, a: &[JValue]) -> R {
    let seed = long_of(vm, a[0]) as u64;
    let (low, high) = (seed as u32, (seed >> 32) as u32);
    let mut state = [low, high, 0, 0, !low, (low << 10) ^ (high >> 4)];
    for _ in 0..64 {
        advance(&mut state);
    }
    alloc(vm, "Lkotlin/random/Random;", Native::KotlinRandom(state))
}

pub(super) fn word(vm: &mut Vm, receiver: JValue) -> Result<u32, NatErr> {
    if let Some(Native::KotlinRandom(state)) = payload_mut(vm, receiver) {
        return Ok(advance(state));
    }
    let mut bytes = [0; 4];
    getrandom::fill(&mut bytes).map_err(|_| iae(vm, "random source unavailable"))?;
    Ok(u32::from_ne_bytes(bytes))
}

pub(super) fn float(vm: &mut Vm, a: &[JValue]) -> R {
    Ok(JValue::Float((word(vm, a[0])? >> 8) as f32 / 16_777_216.0))
}

pub(super) fn bounded(vm: &mut Vm, receiver: JValue, from: i32, until: i32) -> R {
    let width = until.wrapping_sub(from) as u32;
    loop {
        vm.execution.check().map_err(nat_fatal)?;
        let bits = word(vm, receiver)?;
        if width.is_power_of_two() {
            let offset = bits.checked_shr(32 - width.trailing_zeros()).unwrap_or(0);
            return Ok(JValue::Int(from.wrapping_add(offset as i32)));
        }
        if width > i32::MAX as u32 {
            if (from..until).contains(&(bits as i32)) {
                return Ok(JValue::Int(bits as i32));
            }
        } else {
            let positive = bits >> 1;
            let offset = positive % width;
            if positive - offset <= (1 << 31) - width {
                return Ok(JValue::Int(from + offset as i32));
            }
        }
    }
}

#[test]
fn seeded_mixed_draws_match_kotlin_jvm() {
    with_vm(|vm| {
        for _ in 0..2 {
            let r = vm
                .invoke_static(
                    "Lkotlin/random/RandomKt;",
                    "Random",
                    "(I)Lkotlin/random/Random;",
                    vec![JValue::Int(42)],
                )
                .unwrap();
            assert_eq!(
                vm.invoke_virtual(r, "nextInt", "()I").unwrap(),
                JValue::Int(972016666)
            );
            assert_eq!(
                vm.invoke_virtual(r, "nextFloat", "()F").unwrap(),
                JValue::Float(0.4052601)
            );
            assert_eq!(
                vm.invoke_virtual_args(r, "nextInt", "(I)I", vec![JValue::Int(100)])
                    .unwrap(),
                JValue::Int(41)
            );
        }
    });
}
