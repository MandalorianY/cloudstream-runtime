use super::*;

pub(super) fn fcmp<T: PartialOrd + PartialEq>(a: T, b: T, nan_is_gt: bool) -> i32 {
    if a < b {
        -1
    } else if a > b {
        1
    } else if a == b {
        0
    } else if nan_is_gt {
        1
    } else {
        -1
    }
}

pub(super) fn ordered_branch<T: PartialOrd>(op: IfOp, left: T, right: T) -> bool {
    match op {
        IfOp::Lt | IfOp::Ltz => left < right,
        IfOp::Ge | IfOp::Gez => left >= right,
        IfOp::Gt | IfOp::Gtz => left > right,
        IfOp::Le | IfOp::Lez => left <= right,
        IfOp::Eq | IfOp::Ne | IfOp::Ez | IfOp::Nz => false,
    }
}

pub(super) fn jval_eq(a: &JValue, b: &JValue) -> bool {
    match (a, b) {
        (JValue::Int(x), JValue::Int(y)) => x == y,
        (JValue::Long(x), JValue::Long(y)) => x == y,
        (JValue::Float(x), JValue::Float(y)) => x.to_bits() == y.to_bits(),
        (JValue::Double(x), JValue::Double(y)) => x.to_bits() == y.to_bits(),
        (JValue::Obj(x), JValue::Obj(y)) => x == y,
        (JValue::Null, other) | (other, JValue::Null) => other.is_null_ref(),
        _ => false,
    }
}

// The decoder and evaluator expand the same operand/operation schema.
macro_rules! unary_evaluator {
    ($($code:literal $op:ident $from:ident($x:ident) => $to:ident($value:expr);)+) => {
        pub(super) fn unary(op: Unop, raw: JValue) -> Result<JValue, JvmError> {
            let kind = match op { $(Unop::$op => NumericType::$from,)+ };
            match (op, numeric_register(raw, kind)?) {
                $((Unop::$op, JValue::$from($x)) => Ok(JValue::$to($value)),)+
                _ => Err(JvmError::Fatal("invalid unary operands".into())),
            }
        }
    };
}
crate::dex::insn::unary_ops!(unary_evaluator);

/// Interpret register bits according to the opcode, without numeric conversion.
pub(super) fn numeric_register(
    value: JValue,
    numeric_type: NumericType,
) -> Result<JValue, JvmError> {
    match (numeric_type, value) {
        (NumericType::Int, JValue::Int(_))
        | (NumericType::Long, JValue::Long(_))
        | (NumericType::Float, JValue::Float(_))
        | (NumericType::Double, JValue::Double(_)) => Ok(value),
        (NumericType::Float, JValue::Int(bits)) => Ok(JValue::Float(f32::from_bits(bits as u32))),
        (NumericType::Double, JValue::Long(bits)) => {
            Ok(JValue::Double(f64::from_bits(bits as u64)))
        }
        (NumericType::Int, JValue::Float(value)) => Ok(JValue::Int(value.to_bits() as i32)),
        (NumericType::Long, JValue::Double(value)) => Ok(JValue::Long(value.to_bits() as i64)),
        _ => Err(JvmError::Fatal(format!(
            "invalid {numeric_type:?} register: {}",
            value.ty_tag()
        ))),
    }
}

// Generate both integer widths and both IEEE widths without dynamic dispatch.
// Long shifts use an int distance, including shifts by negative distances.
macro_rules! binary_evaluator {
    (integer: $($int:ident => $uint:ty),+; float: $($float:ident),+) => {
        pub(super) fn binop(vm: &mut Vm, op: Binop, a: JValue, b: JValue) -> Result<JValue, u32> {
            let b = match (op, a, b) {
                (Binop::Shl | Binop::Shr | Binop::Ushr, JValue::Long(_), JValue::Int(n)) => JValue::Long(i64::from(n)),
                _ => b,
            };
            match (a, b) {
                $((JValue::$int(x), JValue::$int(y)) => Ok(JValue::$int(match op {
                    Binop::Add => x.wrapping_add(y),
                    Binop::Sub => x.wrapping_sub(y),
                    Binop::Mul => x.wrapping_mul(y),
                    Binop::Div | Binop::Rem if y == 0 => return Err(vm.err_arithmetic("/ by zero")),
                    Binop::Div => x.wrapping_div(y),
                    Binop::Rem => x.wrapping_rem(y),
                    Binop::And => x & y,
                    Binop::Or => x | y,
                    Binop::Xor => x ^ y,
                    Binop::Shl => x.wrapping_shl(y as u32),
                    Binop::Shr => x.wrapping_shr(y as u32),
                    Binop::Ushr => (x as $uint).wrapping_shr(y as u32) as _,
                })),)+
                $((JValue::$float(x), JValue::$float(y)) => Ok(JValue::$float(match op {
                    Binop::Add => x + y,
                    Binop::Sub => x - y,
                    Binop::Mul => x * y,
                    Binop::Div => x / y,
                    Binop::Rem => x % y,
                    _ => return Err(vm.err_arithmetic("bad binop operands")),
                })),)+
                _ => Err(vm.err_arithmetic("bad binop operands")),
            }
        }
    };
}
binary_evaluator!(integer: Int => u32, Long => u64; float: Float, Double);

#[test]
pub(super) fn arithmetic_boundaries() {
    let (Insn::Unop(op, _, _), _) = crate::dex::insn::decode(&[0x87], 0).unwrap() else {
        panic!("expected float-to-int");
    };
    for (x, expected) in [
        (f32::NAN, 0),
        (f32::INFINITY, i32::MAX),
        (f32::NEG_INFINITY, i32::MIN),
    ] {
        assert_eq!(
            unary(op, JValue::Int(x.to_bits() as i32)).unwrap(),
            JValue::Int(expected)
        );
    }
    use JValue::{Int, Long};
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    assert_eq!(binop(&mut vm, Binop::Ushr, Long(-1), Int(-1)), Ok(Long(1)));
    assert_eq!(
        binop(&mut vm, Binop::Div, Int(i32::MIN), Int(-1)),
        Ok(Int(i32::MIN))
    );
    assert!(binop(&mut vm, Binop::Div, Int(1), Int(0)).is_err());
}
