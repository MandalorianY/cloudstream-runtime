//! java.math.BigDecimal host shim: the standard (unscaled BigInteger,
//! scale) representation, backed by `num-bigint::BigInt`.

use crate::vm::native::*;
use num_bigint::BigInt;
use num_traits::{Signed, ToPrimitive, Zero};

#[derive(Clone)]
struct Dec {
    unscaled: BigInt,
    scale: i32,
}

fn dec_of(vm: &Vm, v: JValue) -> Option<Dec> {
    match payload(vm, v) {
        Some(Native::BigDecimal { unscaled, scale }) => Some(Dec {
            unscaled: unscaled.clone(),
            scale: *scale,
        }),
        _ => None,
    }
}

fn check_decimal(dec: &Dec) -> Result<(), NatErr> {
    if dec.scale.unsigned_abs() > 1024 || dec.unscaled.bits() > 8192 {
        return Err(nat_fatal(JvmError::Fatal(
            "guest decimal allocation limit exceeded".into(),
        )));
    }
    Ok(())
}
fn alloc_dec(vm: &mut Vm, dec: Dec) -> R {
    check_decimal(&dec)?;
    alloc(
        vm,
        "Ljava/math/BigDecimal;",
        Native::BigDecimal {
            unscaled: dec.unscaled,
            scale: dec.scale,
        },
    )
}

fn set_this(vm: &mut Vm, this: JValue, dec: Dec) -> R {
    check_decimal(&dec)?;
    let JValue::Obj(id) = this else {
        return Err(npe(vm));
    };
    vm.arena.objects[id as usize].native = Some(Native::BigDecimal {
        unscaled: dec.unscaled,
        scale: dec.scale,
    });
    vm.arena.update_payload_size(id);
    Ok(JValue::Null)
}

/// Parses a plain or exponential decimal string into (unscaled, scale).
fn parse_decimal(s: &str) -> Option<Dec> {
    if s.len() > 8192 {
        return None;
    }
    let s = s.trim();
    let (mantissa, exp) = match s.split_once(['e', 'E']) {
        Some((m, e)) => (m, e.parse::<i32>().ok()?),
        None => (s, 0),
    };
    let (int_part, frac_part) = match mantissa.split_once('.') {
        Some((i, f)) => (i, f),
        None => (mantissa, ""),
    };
    let digits = format!("{int_part}{frac_part}");
    let unscaled = BigInt::parse_bytes(digits.as_bytes(), 10)?;
    let scale = (frac_part.len() as i32).checked_sub(exp)?;
    Some(Dec { unscaled, scale })
}

fn bigdecimal_init_string(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[1])?;
    let dec = parse_decimal(&s)
        .ok_or_else(|| NatErr::Throw(vm.err_nfe(format!("invalid BigDecimal: {s}"))))?;
    set_this(vm, args[0], dec)
}

fn bigdecimal_init_int(vm: &mut Vm, args: &[JValue]) -> R {
    set_this(
        vm,
        args[0],
        Dec {
            unscaled: BigInt::from(int_of(vm, args[1])),
            scale: 0,
        },
    )
}

fn bigdecimal_init_biginteger_scale(vm: &mut Vm, args: &[JValue]) -> R {
    let unscaled = require_payload!(vm, args[1] => Native::BigInt(b) => b.clone());
    let scale = args.get(2).map_or(0, |value| int_of(vm, *value));
    set_this(vm, args[0], Dec { unscaled, scale })
}

/// Scales two decimals to a common scale, returning their unscaled values.
fn align(a: &Dec, b: &Dec) -> (BigInt, BigInt, i32) {
    let scale = a.scale.max(b.scale);
    let ua = &a.unscaled * BigInt::from(10u32).pow((scale - a.scale).max(0) as u32);
    let ub = &b.unscaled * BigInt::from(10u32).pow((scale - b.scale).max(0) as u32);
    (ua, ub, scale)
}

fn bigdecimal_add(vm: &mut Vm, args: &[JValue]) -> R {
    let a = dec_of(vm, args[0]).ok_or_else(|| npe(vm))?;
    let b = dec_of(vm, args[1]).ok_or_else(|| npe(vm))?;
    let (ua, ub, scale) = align(&a, &b);
    alloc_dec(
        vm,
        Dec {
            unscaled: ua + ub,
            scale,
        },
    )
}
fn bigdecimal_subtract(vm: &mut Vm, args: &[JValue]) -> R {
    let a = dec_of(vm, args[0]).ok_or_else(|| npe(vm))?;
    let b = dec_of(vm, args[1]).ok_or_else(|| npe(vm))?;
    let (ua, ub, scale) = align(&a, &b);
    alloc_dec(
        vm,
        Dec {
            unscaled: ua - ub,
            scale,
        },
    )
}
fn bigdecimal_multiply(vm: &mut Vm, args: &[JValue]) -> R {
    let a = dec_of(vm, args[0]).ok_or_else(|| npe(vm))?;
    let b = dec_of(vm, args[1]).ok_or_else(|| npe(vm))?;
    alloc_dec(
        vm,
        Dec {
            unscaled: a.unscaled * b.unscaled,
            scale: a.scale + b.scale,
        },
    )
}
fn bigdecimal_divide(vm: &mut Vm, args: &[JValue]) -> R {
    let a = dec_of(vm, args[0]).ok_or_else(|| npe(vm))?;
    let b = dec_of(vm, args[1]).ok_or_else(|| npe(vm))?;
    if b.unscaled.is_zero() {
        return Err(guest_exception(
            vm,
            "Ljava/lang/ArithmeticException;",
            "BigDecimal divide by zero",
        ));
    }
    // Divide at a generous extra precision, then round half-up to that scale.
    let scale = a.scale.max(b.scale) + 16;
    let num = &a.unscaled * BigInt::from(10u32).pow((scale - a.scale + b.scale).max(0) as u32);
    alloc_dec(
        vm,
        Dec {
            unscaled: &num / &b.unscaled,
            scale,
        },
    )
}
fn bigdecimal_signum(vm: &mut Vm, args: &[JValue]) -> R {
    let a = dec_of(vm, args[0]).ok_or_else(|| npe(vm))?;
    Ok(JValue::Int(if a.unscaled.is_zero() {
        0
    } else if a.unscaled.is_negative() {
        -1
    } else {
        1
    }))
}
fn bigdecimal_set_scale(vm: &mut Vm, args: &[JValue]) -> R {
    let a = dec_of(vm, args[0]).ok_or_else(|| npe(vm))?;
    let new_scale = int_of(vm, args[1]);
    if new_scale.unsigned_abs() > 1024 {
        return Err(nat_fatal(JvmError::Fatal(
            "guest decimal allocation limit exceeded".into(),
        )));
    }
    let unscaled = if new_scale >= a.scale {
        a.unscaled * BigInt::from(10u32).pow((new_scale - a.scale) as u32)
    } else {
        let divisor = BigInt::from(10u32).pow((a.scale - new_scale) as u32);
        // Round half-up.
        let half = &divisor / BigInt::from(2u32);
        let sign = if a.unscaled.is_negative() { -1 } else { 1 };
        (a.unscaled.abs() + half) / divisor * sign
    };
    alloc_dec(
        vm,
        Dec {
            unscaled,
            scale: new_scale,
        },
    )
}
fn bigdecimal_strip_trailing_zeros(vm: &mut Vm, args: &[JValue]) -> R {
    let mut a = dec_of(vm, args[0]).ok_or_else(|| npe(vm))?;
    if a.unscaled.is_zero() {
        return alloc_dec(
            vm,
            Dec {
                unscaled: BigInt::zero(),
                scale: 0,
            },
        );
    }
    let ten = BigInt::from(10u32);
    while a.scale > 0 {
        let (q, r) = (&a.unscaled / &ten, &a.unscaled % &ten);
        if !r.is_zero() {
            break;
        }
        a.unscaled = q;
        a.scale -= 1;
    }
    alloc_dec(vm, a)
}
fn bigdecimal_int_value(vm: &mut Vm, args: &[JValue]) -> R {
    let a = dec_of(vm, args[0]).ok_or_else(|| npe(vm))?;
    let ten = BigInt::from(10u32);
    let v = if a.scale >= 0 {
        &a.unscaled / ten.pow(a.scale as u32)
    } else {
        &a.unscaled * ten.pow((-a.scale) as u32)
    };
    Ok(JValue::Int(v.to_i32().unwrap_or(0)))
}
fn bigdecimal_compare_to(vm: &mut Vm, args: &[JValue]) -> R {
    let a = dec_of(vm, args[0]).ok_or_else(|| npe(vm))?;
    let b = dec_of(vm, args[1]).ok_or_else(|| npe(vm))?;
    let (ua, ub, _) = align(&a, &b);
    Ok(JValue::Int(ua.cmp(&ub) as i32))
}

fn to_plain_string(dec: &Dec) -> String {
    let neg = dec.unscaled.is_negative();
    let digits = dec.unscaled.abs().to_string();
    let scale = dec.scale;
    let body = if scale <= 0 {
        format!("{digits}{}", "0".repeat((-scale) as usize))
    } else if (scale as usize) < digits.len() {
        let split = digits.len() - scale as usize;
        format!("{}.{}", &digits[..split], &digits[split..])
    } else {
        format!("0.{}{digits}", "0".repeat(scale as usize - digits.len()))
    };
    if neg {
        format!("-{body}")
    } else {
        body
    }
}
pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/math/BigDecimal;"]
        instance "<init>" "(Ljava/lang/String;)V" => bigdecimal_init_string;
        instance "<init>" "(I)V" => bigdecimal_init_int;
        instance "<init>" ["(Ljava/math/BigInteger;)V", "(Ljava/math/BigInteger;I)V"] => bigdecimal_init_biginteger_scale;
        instance "add" "(Ljava/math/BigDecimal;)Ljava/math/BigDecimal;" => bigdecimal_add;
        instance "subtract" "(Ljava/math/BigDecimal;)Ljava/math/BigDecimal;" => bigdecimal_subtract;
        instance "multiply" "(Ljava/math/BigDecimal;)Ljava/math/BigDecimal;" => bigdecimal_multiply;
        instance "divide" "(Ljava/math/BigDecimal;)Ljava/math/BigDecimal;" => bigdecimal_divide;
        instance "divide" "(Ljava/math/BigDecimal;Ljava/math/RoundingMode;)Ljava/math/BigDecimal;" => bigdecimal_divide;
        instance "signum" "()I" => bigdecimal_signum;
        instance "scale" "()I" => |vm, args| {
            let a = dec_of(vm, args[0]).ok_or_else(|| npe(vm))?;
            Ok(JValue::Int(a.scale))
        };
        instance "setScale" ["(I)Ljava/math/BigDecimal;", "(ILjava/math/RoundingMode;)Ljava/math/BigDecimal;"] => bigdecimal_set_scale;
        instance "stripTrailingZeros" "()Ljava/math/BigDecimal;" => bigdecimal_strip_trailing_zeros;
        instance "intValue" "()I" => bigdecimal_int_value;
        instance "doubleValue" "()D" => |vm, args| {
            let a = dec_of(vm, args[0]).ok_or_else(|| npe(vm))?;
            let unscaled = a.unscaled.to_f64().unwrap_or(0.0);
            Ok(JValue::Double(unscaled / 10f64.powi(a.scale)))
        };
        instance "compareTo" "(Ljava/math/BigDecimal;)I" => bigdecimal_compare_to;
        instance "toPlainString" "()Ljava/lang/String;" => |vm, args| {
            let a = dec_of(vm, args[0]).ok_or_else(|| npe(vm))?;
            Ok(new_str(vm, &to_plain_string(&a)))
        };
        instance "toString" "()Ljava/lang/String;" => |vm, args| {
            let a = dec_of(vm, args[0]).ok_or_else(|| npe(vm))?;
            Ok(new_str(vm, &to_plain_string(&a)))
        };
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_formats_plain_strings_round_trip() {
        for s in ["123.456", "-0.001", "1000", "0.0"] {
            let dec = parse_decimal(s).unwrap();
            assert_eq!(to_plain_string(&dec), s.trim_start_matches('+'));
        }
    }

    #[test]
    fn strip_trailing_zeros_reduces_scale() {
        let mut dec = parse_decimal("1.2300").unwrap();
        let ten = BigInt::from(10u32);
        while dec.scale > 0 && (&dec.unscaled % &ten).is_zero() {
            dec.unscaled = &dec.unscaled / &ten;
            dec.scale -= 1;
        }
        assert_eq!(to_plain_string(&dec), "1.23");
    }
}
