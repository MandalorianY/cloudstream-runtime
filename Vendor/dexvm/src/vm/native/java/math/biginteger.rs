//! java.math.BigInteger host shim backed by `num-bigint::BigInt`.

use crate::vm::native::*;
use num_bigint::{BigInt, Sign};
use num_traits::{Signed, ToPrimitive, Zero};

fn big_of(vm: &Vm, v: JValue) -> Option<BigInt> {
    match payload(vm, v) {
        Some(Native::BigInt(b)) => Some(b.clone()),
        _ => None,
    }
}

fn check_big(value: &BigInt) -> Result<(), NatErr> {
    if value.bits() > 8192 {
        return Err(nat_fatal(JvmError::Fatal(
            "guest big integer allocation limit exceeded".into(),
        )));
    }
    Ok(())
}
fn alloc_big(vm: &mut Vm, value: BigInt) -> R {
    check_big(&value)?;
    alloc(vm, "Ljava/math/BigInteger;", Native::BigInt(value))
}

pub(crate) fn lazy_biginteger<const VALUE: i32>(vm: &mut Vm) -> JValue {
    alloc_big(vm, BigInt::from(VALUE)).unwrap_or(JValue::Null)
}

fn set_this(vm: &mut Vm, this: JValue, value: BigInt) -> R {
    check_big(&value)?;
    let JValue::Obj(id) = this else {
        return Err(npe(vm));
    };
    vm.arena.objects[id as usize].native = Some(Native::BigInt(value));
    vm.arena.update_payload_size(id);
    Ok(JValue::Null)
}

fn biginteger_bytes(vm: &mut Vm, bytes: JValue) -> Result<Vec<u8>, NatErr> {
    match payload(vm, bytes) {
        Some(Native::Array(ArrayData::Byte(bs))) if bs.len() <= 1025 => {
            Ok(bs.iter().map(|&b| b as u8).collect())
        }
        Some(Native::Array(ArrayData::Byte(_))) => Err(nat_fatal(JvmError::Fatal(
            "guest big integer allocation limit exceeded".into(),
        ))),
        _ => Err(npe(vm)),
    }
}

fn biginteger_init_random(vm: &mut Vm, args: &[JValue]) -> R {
    let bits = args[1].as_int();
    if bits < 0 {
        return Err(iae(vm, "negative BigInteger bit count"));
    }
    if bits > 8192 {
        return Err(nat_fatal(JvmError::Fatal(
            "guest big integer allocation limit exceeded".into(),
        )));
    }
    let count = (bits as usize).div_ceil(8);
    let array = alloc_arr(vm, "B", count, || ArrayData::Byte(vec![0; count]))?;
    vm.with_native_roots(&[array], |vm, _| {
        inv_virt(vm, args[2], "nextBytes", "([B)V", &[array])?;
        let mut bytes = biginteger_bytes(vm, array)?;
        if let Some(first) = bytes.first_mut() {
            *first &= 0xff >> (count * 8 - bits as usize);
        }
        set_this(vm, args[0], BigInt::from_bytes_be(Sign::Plus, &bytes))
    })
}

fn biginteger_init_magnitude(vm: &mut Vm, args: &[JValue]) -> R {
    let bytes = biginteger_bytes(vm, args[2])?;
    let sign = match args[1].as_int() {
        -1 => Sign::Minus,
        0 if bytes.iter().all(|&byte| byte == 0) => Sign::NoSign,
        1 => Sign::Plus,
        _ => return Err(nfe(vm, "invalid BigInteger sign-magnitude")),
    };
    set_this(vm, args[0], BigInt::from_bytes_be(sign, &bytes))
}

fn biginteger_init_string(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[1])?;
    if s.len() > 8192 {
        return Err(nat_fatal(JvmError::Fatal(
            "guest big integer allocation limit exceeded".into(),
        )));
    }
    let radix = if args.len() > 2 {
        int_of(vm, args[2])
    } else {
        10
    };
    let value = BigInt::parse_bytes(s.trim().as_bytes(), radix as u32)
        .ok_or_else(|| NatErr::Throw(vm.err_nfe(format!("invalid BigInteger: {s}"))))?;
    set_this(vm, args[0], value)
}

fn division_operands(vm: &mut Vm, args: &[JValue]) -> Result<(BigInt, BigInt), NatErr> {
    let a = big_of(vm, args[0]).ok_or_else(|| npe(vm))?;
    let b = big_of(vm, args[1]).ok_or_else(|| npe(vm))?;
    if b.is_zero() {
        return Err(guest_exception(
            vm,
            "Ljava/lang/ArithmeticException;",
            "BigInteger divide by zero",
        ));
    }
    Ok((a, b))
}
fn biginteger_divide_and_remainder(vm: &mut Vm, args: &[JValue]) -> R {
    let (a, b) = division_operands(vm, args)?;
    let quotient = alloc_big(vm, &a / &b)?;
    let remainder = alloc_big(vm, a % b)?;
    alloc_arr(vm, "Ljava/math/BigInteger;", 2, || {
        ArrayData::Obj(vec![quotient, remainder])
    })
}
/// Java/Kotlin `mod` (always non-negative), distinct from `remainder`.
fn biginteger_mod(vm: &mut Vm, args: &[JValue]) -> R {
    let a = big_of(vm, args[0]).ok_or_else(|| npe(vm))?;
    let m = big_of(vm, args[1]).ok_or_else(|| npe(vm))?;
    if m.sign() != Sign::Plus {
        return Err(guest_exception(
            vm,
            "Ljava/lang/ArithmeticException;",
            "BigInteger: modulus not positive",
        ));
    }
    let r = &a % &m;
    alloc_big(vm, if r.is_negative() { r + m } else { r })
}
fn biginteger_remainder(vm: &mut Vm, args: &[JValue]) -> R {
    let (a, b) = division_operands(vm, args)?;
    alloc_big(vm, a % b)
}
fn biginteger_pow(vm: &mut Vm, args: &[JValue]) -> R {
    let a = big_of(vm, args[0]).ok_or_else(|| npe(vm))?;
    let e = int_of(vm, args[1]).max(0) as u32;
    if e > 8192 || a.bits().saturating_mul(e as u64) > 8192 {
        return Err(nat_fatal(JvmError::Fatal(
            "guest big integer allocation limit exceeded".into(),
        )));
    }
    alloc_big(vm, a.pow(e))
}
fn biginteger_mod_pow(vm: &mut Vm, args: &[JValue]) -> R {
    let a = big_of(vm, args[0]).ok_or_else(|| npe(vm))?;
    let e = big_of(vm, args[1]).ok_or_else(|| npe(vm))?;
    let m = big_of(vm, args[2]).ok_or_else(|| npe(vm))?;
    alloc_big(vm, a.modpow(&e, &m))
}
fn biginteger_mod_inverse(vm: &mut Vm, args: &[JValue]) -> R {
    let a = big_of(vm, args[0]).ok_or_else(|| npe(vm))?;
    let m = big_of(vm, args[1]).ok_or_else(|| npe(vm))?;
    // Extended Euclidean algorithm.
    let (mut old_r, mut r) = (a.clone(), m.clone());
    let (mut old_s, mut s) = (BigInt::from(1), BigInt::from(0));
    while !r.is_zero() {
        vm.execution.check().map_err(nat_fatal)?;
        let q = &old_r / &r;
        let new_r = &old_r - &q * &r;
        old_r = std::mem::replace(&mut r, new_r);
        let new_s = &old_s - &q * &s;
        old_s = std::mem::replace(&mut s, new_s);
    }
    if old_r != BigInt::from(1) {
        return Err(guest_exception(
            vm,
            "Ljava/lang/ArithmeticException;",
            "BigInteger not invertible",
        ));
    }
    let inv = ((old_s % &m) + &m) % &m;
    alloc_big(vm, inv)
}
fn biginteger_shift_left(vm: &mut Vm, args: &[JValue]) -> R {
    let a = big_of(vm, args[0]).ok_or_else(|| npe(vm))?;
    let n = int_of(vm, args[1]);
    if n.unsigned_abs() > 8192 {
        return Err(nat_fatal(JvmError::Fatal(
            "guest big integer allocation limit exceeded".into(),
        )));
    }
    alloc_big(
        vm,
        if n >= 0 {
            a << n as u32
        } else {
            a >> (-n) as u32
        },
    )
}
fn biginteger_shift_right(vm: &mut Vm, args: &[JValue]) -> R {
    let a = big_of(vm, args[0]).ok_or_else(|| npe(vm))?;
    let n = int_of(vm, args[1]);
    if n.unsigned_abs() > 8192 {
        return Err(nat_fatal(JvmError::Fatal(
            "guest big integer allocation limit exceeded".into(),
        )));
    }
    alloc_big(
        vm,
        if n >= 0 {
            a >> n as u32
        } else {
            a << (-n) as u32
        },
    )
}
fn biginteger_signum(vm: &mut Vm, args: &[JValue]) -> R {
    let a = big_of(vm, args[0]).ok_or_else(|| npe(vm))?;
    Ok(JValue::Int(if a.is_zero() {
        0
    } else if a.is_negative() {
        -1
    } else {
        1
    }))
}
fn biginteger_int_value(vm: &mut Vm, args: &[JValue]) -> R {
    let a = big_of(vm, args[0]).ok_or_else(|| npe(vm))?;
    Ok(JValue::Int(a.to_i32().unwrap_or_else(|| {
        (&a & BigInt::from(0xFFFF_FFFFu64)).to_u32().unwrap_or(0) as i32
    })))
}
fn biginteger_long_value(vm: &mut Vm, args: &[JValue]) -> R {
    let a = big_of(vm, args[0]).ok_or_else(|| npe(vm))?;
    Ok(JValue::Long(a.to_i64().unwrap_or(0)))
}
fn biginteger_equals(vm: &mut Vm, args: &[JValue]) -> R {
    let a = big_of(vm, args[0]).ok_or_else(|| npe(vm))?;
    let b = match big_of(vm, args[1]) {
        Some(b) => b,
        None => return Ok(JValue::Int(0)),
    };
    Ok(JValue::Int(i32::from(a == b)))
}
fn biginteger_to_byte_array(vm: &mut Vm, args: &[JValue]) -> R {
    let a = big_of(vm, args[0]).ok_or_else(|| npe(vm))?;
    let bytes = a.to_signed_bytes_be();
    let data: Vec<i8> = bytes.iter().map(|&b| b as i8).collect();
    alloc_arr(vm, "B", data.len(), move || ArrayData::Byte(data))
}
fn biginteger_hash_code(vm: &mut Vm, args: &[JValue]) -> R {
    let a = big_of(vm, args[0]).ok_or_else(|| npe(vm))?;
    let bytes = a.to_signed_bytes_be();
    let mut h: i32 = 0;
    for b in bytes {
        h = h.wrapping_mul(31).wrapping_add(i32::from(b as i8));
    }
    Ok(JValue::Int(h))
}
fn biginteger_gcd(vm: &mut Vm, args: &[JValue]) -> R {
    let mut a = big_of(vm, args[0]).ok_or_else(|| npe(vm))?.abs();
    let mut b = big_of(vm, args[1]).ok_or_else(|| npe(vm))?.abs();
    while !b.is_zero() {
        let r = &a % &b;
        a = std::mem::replace(&mut b, r);
    }
    alloc_big(vm, a)
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/math/BigInteger;"]
        instance "<init>" "(ILjava/util/Random;)V" => rooted_native!(biginteger_init_random);
        instance "<init>" "(I[B)V" => biginteger_init_magnitude;
        instance "and" "(Ljava/math/BigInteger;)Ljava/math/BigInteger;" => |vm, args| {
            let a = big_of(vm, args[0]).ok_or_else(|| npe(vm))?;
            let b = big_of(vm, args[1]).ok_or_else(|| npe(vm))?;
            alloc_big(vm, a & b)
        };
        instance "<init>" "([B)V" => |vm, args| {
            let bytes = biginteger_bytes(vm, args[1])?;
            let value = BigInt::from_signed_bytes_be(&bytes);
            set_this(vm, args[0], value)
        };
        instance "<init>" ["(Ljava/lang/String;)V", "(Ljava/lang/String;I)V"] => biginteger_init_string;
        static "valueOf" "(J)Ljava/math/BigInteger;" => |vm, args| alloc_big(vm, BigInt::from(long_of(vm, args[0])));
        instance "add" "(Ljava/math/BigInteger;)Ljava/math/BigInteger;" => |vm, args| {
            let a = big_of(vm, args[0]).ok_or_else(|| npe(vm))?;
            let b = big_of(vm, args[1]).ok_or_else(|| npe(vm))?;
            alloc_big(vm, a + b)
        };
        instance "subtract" "(Ljava/math/BigInteger;)Ljava/math/BigInteger;" => |vm, args| {
            let a = big_of(vm, args[0]).ok_or_else(|| npe(vm))?;
            let b = big_of(vm, args[1]).ok_or_else(|| npe(vm))?;
            alloc_big(vm, a - b)
        };
        instance "multiply" "(Ljava/math/BigInteger;)Ljava/math/BigInteger;" => |vm, args| {
            let a = big_of(vm, args[0]).ok_or_else(|| npe(vm))?;
            let b = big_of(vm, args[1]).ok_or_else(|| npe(vm))?;
            alloc_big(vm, a * b)
        };
        instance "divide" "(Ljava/math/BigInteger;)Ljava/math/BigInteger;" => |vm, args| {
            let (a, b) = division_operands(vm, args)?;
            alloc_big(vm, a / b)
        };
        instance "divideAndRemainder" "(Ljava/math/BigInteger;)[Ljava/math/BigInteger;" => rooted_native!(biginteger_divide_and_remainder);
        instance "mod" "(Ljava/math/BigInteger;)Ljava/math/BigInteger;" => biginteger_mod;
        instance "remainder" "(Ljava/math/BigInteger;)Ljava/math/BigInteger;" => biginteger_remainder;
        instance "negate" "()Ljava/math/BigInteger;" => |vm, args| {
            let a = big_of(vm, args[0]).ok_or_else(|| npe(vm))?;
            alloc_big(vm, -a)
        };
        instance "abs" "()Ljava/math/BigInteger;" => |vm, args| {
            let a = big_of(vm, args[0]).ok_or_else(|| npe(vm))?;
            alloc_big(vm, a.abs())
        };
        instance "pow" "(I)Ljava/math/BigInteger;" => biginteger_pow;
        instance "modPow" "(Ljava/math/BigInteger;Ljava/math/BigInteger;)Ljava/math/BigInteger;" => biginteger_mod_pow;
        instance "modInverse" "(Ljava/math/BigInteger;)Ljava/math/BigInteger;" => biginteger_mod_inverse;
        instance "gcd" "(Ljava/math/BigInteger;)Ljava/math/BigInteger;" => biginteger_gcd;
        instance "shiftLeft" "(I)Ljava/math/BigInteger;" => biginteger_shift_left;
        instance "shiftRight" "(I)Ljava/math/BigInteger;" => biginteger_shift_right;
        instance "signum" "()I" => biginteger_signum;
        instance "testBit" "(I)Z" => |vm, args| {
            let a = big_of(vm, args[0]).ok_or_else(|| npe(vm))?;
            let n = int_of(vm, args[1]).max(0) as u64;
            Ok(JValue::Int(i32::from(a.bit(n))))
        };
        instance "bitLength" "()I" => |vm, args| {
            let a = big_of(vm, args[0]).ok_or_else(|| npe(vm))?;
            Ok(JValue::Int(a.bits() as i32))
        };
        instance "intValue" "()I" => biginteger_int_value;
        instance "intValueExact" "()I" => biginteger_int_value;
        instance "longValue" "()J" => biginteger_long_value;
        instance "longValueExact" "()J" => biginteger_long_value;
        instance "doubleValue" "()D" => |vm, args| {
            let a = big_of(vm, args[0]).ok_or_else(|| npe(vm))?;
            Ok(JValue::Double(a.to_f64().unwrap_or(0.0)))
        };
        instance "compareTo" "(Ljava/math/BigInteger;)I" => |vm, args| {
            let a = big_of(vm, args[0]).ok_or_else(|| npe(vm))?;
            let b = big_of(vm, args[1]).ok_or_else(|| npe(vm))?;
            Ok(JValue::Int(a.cmp(&b) as i32))
        };
        instance "equals" "(Ljava/lang/Object;)Z" => biginteger_equals;
        instance "toString" "()Ljava/lang/String;" => |vm, args| {
            let a = big_of(vm, args[0]).ok_or_else(|| npe(vm))?;
            Ok(new_str(vm, &a.to_string()))
        };
        instance "toString" "(I)Ljava/lang/String;" => |vm, args| {
            let a = big_of(vm, args[0]).ok_or_else(|| npe(vm))?;
            let radix = int_of(vm, args[1]) as u32;
            Ok(new_str(vm, &a.to_str_radix(radix)))
        };
        instance "toByteArray" "()[B" => biginteger_to_byte_array;
        instance "hashCode" "()I" => biginteger_hash_code;
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn divide_and_remainder_preserves_java_signs_and_zero_errors() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let dividend = alloc_big(&mut vm, BigInt::from(-7)).unwrap();
        let divisor = alloc_big(&mut vm, BigInt::from(3)).unwrap();
        let result = vm
            .invoke_virtual_args(
                dividend,
                "divideAndRemainder",
                "(Ljava/math/BigInteger;)[Ljava/math/BigInteger;",
                vec![divisor],
            )
            .unwrap();
        let Some(Native::Array(ArrayData::Obj(values))) = payload(&vm, result) else {
            panic!("expected a BigInteger array");
        };
        assert_eq!(big_of(&vm, values[0]), Some(BigInt::from(-2)));
        assert_eq!(big_of(&vm, values[1]), Some(BigInt::from(-1)));
        let zero = alloc_big(&mut vm, BigInt::from(0)).unwrap();
        assert!(matches!(
            biginteger_divide_and_remainder(&mut vm, &[dividend, zero]),
            Err(NatErr::Throw(_))
        ));
        assert!(matches!(
            biginteger_remainder(&mut vm, &[dividend, zero]),
            Err(NatErr::Throw(_))
        ));
    }

    #[test]
    fn mod_pow_matches_known_rsa_style_reduction() {
        let base = BigInt::from(4u32);
        let exp = BigInt::from(13u32);
        let modulus = BigInt::from(497u32);
        assert_eq!(base.modpow(&exp, &modulus), BigInt::from(445u32));
    }

    #[test]
    fn mod_is_always_non_negative_unlike_remainder() {
        let a = BigInt::from(-7i32);
        let m = BigInt::from(3u32);
        let r = &a % &m;
        let mod_result = if r.is_negative() { r + &m } else { r };
        assert_eq!(mod_result, BigInt::from(2u32));
    }
}
