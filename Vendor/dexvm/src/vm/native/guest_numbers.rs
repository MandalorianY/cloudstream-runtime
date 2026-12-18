//! Primitive boxing, coercion and Java numeric formatting.

use super::*;

/// Keep the wrapper descriptor and payload paired for every typed conversion.
/// Dynamic class lookups still use alloc directly.
pub(crate) trait GuestPrimitive: Sized {
    const DESC: &'static str;
    const CLASS: &'static str;
    fn payload(self) -> Native;
}

// Strict reflection and Bundle reads must not use the arithmetic coercions.
macro_rules! primitives {
    ($($ty:ty, $desc:literal, $class:literal, $variant:ident, $reg:ident;)+) => {
        $(impl GuestPrimitive for $ty {
            const CLASS: &'static str = concat!("Ljava/lang/", $class, ";");
            const DESC: &'static str = $desc;
            fn payload(self) -> Native { Native::$variant(self) }
        })+

        pub(super) fn unbox_exact(vm: &Vm, desc: &str, value: JValue) -> Option<JValue> {
            match (desc, payload(vm, value)?) {
                $( (<$ty as GuestPrimitive>::DESC, Native::$variant(inner)) => Some(JValue::$reg((*inner).into())),)+
                _ => None,
            }
        }
    };
}

primitives! {
    bool, "Z", "Boolean", BoolBox, Int;
    i8, "B", "Byte", ByteBox, Int;
    i16, "S", "Short", ShortBox, Int;
    u16, "C", "Character", CharBox, Int;
    i32, "I", "Integer", IntBox, Int;
    i64, "J", "Long", LongBox, Long;
    f32, "F", "Float", FloatBox, Float;
    f64, "D", "Double", DoubleBox, Double;
}

pub(crate) fn box_value<T: GuestPrimitive>(vm: &mut Vm, value: T) -> R {
    alloc(vm, T::CLASS, value.payload())
}

// Use the VM's tolerant unboxing rules, not raw register casts.
pub(super) trait Operand: GuestPrimitive + Copy + PartialOrd {
    fn read(vm: &Vm, value: JValue) -> Self;
    fn register(self) -> JValue;
}

macro_rules! operand {
    ($ty:ty, $read:ident, $variant:ident) => {
        impl Operand for $ty {
            fn read(vm: &Vm, value: JValue) -> Self {
                $read(vm, value)
            }

            fn register(self) -> JValue {
                JValue::$variant(self)
            }
        }
    };
}

impl Operand for bool {
    fn read(vm: &Vm, value: JValue) -> Self {
        int_of(vm, value) != 0
    }
    fn register(self) -> JValue {
        JValue::Int(i32::from(self))
    }
}

operand!(i32, int_of, Int);
operand!(i64, long_of, Long);
operand!(f32, float_of, Float);
operand!(f64, double_of, Double);

// unboxing with tolerant conversions
pub(crate) fn int_of(vm: &Vm, v: JValue) -> i32 {
    match v {
        JValue::Int(i) => i,
        JValue::Long(l) => l as i32,
        JValue::Float(f) => f as i32,
        JValue::Double(d) => d as i32,
        JValue::Null => 0,
        JValue::Obj(_) => match payload(vm, v) {
            Some(Native::IntBox(i)) => *i,
            Some(Native::LongBox(l)) => *l as i32,
            Some(Native::ShortBox(s)) => i32::from(*s),
            Some(Native::ByteBox(b)) => i32::from(*b),
            Some(Native::CharBox(c)) => i32::from(*c),
            Some(Native::FloatBox(f)) => *f as i32,
            Some(Native::DoubleBox(d)) => *d as i32,
            Some(Native::BoolBox(b)) => i32::from(*b),
            _ => 0,
        },
    }
}

pub(crate) fn long_of(vm: &Vm, v: JValue) -> i64 {
    match v {
        JValue::Long(l) => l,
        JValue::Int(i) => i64::from(i),
        JValue::Float(f) => f as i64,
        JValue::Double(d) => d as i64,
        JValue::Null => 0,
        JValue::Obj(_) => match payload(vm, v) {
            Some(Native::LongBox(l)) => *l,
            Some(Native::IntBox(i)) => i64::from(*i),
            Some(Native::ShortBox(s)) => i64::from(*s),
            Some(Native::ByteBox(b)) => i64::from(*b),
            Some(Native::CharBox(c)) => i64::from(*c),
            Some(Native::FloatBox(f)) => *f as i64,
            Some(Native::DoubleBox(d)) => *d as i64,
            _ => 0,
        },
    }
}

pub(crate) fn float_of(vm: &Vm, v: JValue) -> f32 {
    match v {
        JValue::Float(f) => f,
        JValue::Int(i) => i as f32,
        JValue::Long(l) => l as f32,
        JValue::Double(d) => d as f32,
        JValue::Null => 0.0,
        JValue::Obj(_) => match payload(vm, v) {
            Some(Native::FloatBox(f)) => *f,
            Some(Native::IntBox(i)) => *i as f32,
            Some(Native::LongBox(l)) => *l as f32,
            Some(Native::DoubleBox(d)) => *d as f32,
            _ => 0.0,
        },
    }
}

pub(crate) fn double_of(vm: &Vm, v: JValue) -> f64 {
    match v {
        JValue::Double(d) => d,
        JValue::Float(f) => f64::from(f),
        JValue::Int(i) => f64::from(i),
        JValue::Long(l) => l as f64,
        JValue::Null => 0.0,
        JValue::Obj(_) => match payload(vm, v) {
            Some(Native::DoubleBox(d)) => *d,
            Some(Native::FloatBox(f)) => f64::from(*f),
            Some(Native::IntBox(i)) => f64::from(*i),
            Some(Native::LongBox(l)) => *l as f64,
            _ => 0.0,
        },
    }
}

pub(crate) fn bool_of(vm: &Vm, v: JValue) -> bool {
    match v {
        JValue::Int(i) => i != 0,
        JValue::Long(l) => l != 0,
        JValue::Null => false,
        JValue::Obj(_) => match payload(vm, v) {
            Some(Native::BoolBox(b)) => *b,
            _ => false,
        },
        _ => false,
    }
}

/// Java-style string rendering (Float.toString / Double.toString rules).
fn format_float<T: std::fmt::Display + Into<f64> + Copy>(value: T) -> String {
    let number = value.into();
    if number.is_infinite() {
        return if number.is_sign_positive() {
            "Infinity"
        } else {
            "-Infinity"
        }
        .to_owned();
    }
    // Render at the original precision, not the widened f64 precision.
    let mut text = value.to_string();
    if !number.is_nan() && !text.contains(['.', 'e', 'E']) {
        text.push_str(".0");
    }
    text
}

pub(crate) fn fmt_f32(value: f32) -> String {
    format_float(value)
}

pub(crate) fn fmt_f64(value: f64) -> String {
    format_float(value)
}

const DIGITS: &[char] = &[
    '0', '1', '2', '3', '4', '5', '6', '7', '8', '9', 'a', 'b', 'c', 'd', 'e', 'f', 'g', 'h', 'i',
    'j', 'k', 'l', 'm', 'n', 'o', 'p', 'q', 'r', 's', 't', 'u', 'v', 'w', 'x', 'y', 'z',
];

pub(crate) fn int_to_string(v: i32, radix: u32) -> String {
    let radix = radix.clamp(2, 36);
    if v == 0 {
        return "0".to_string();
    }
    let neg = v < 0;
    let mut u = v.wrapping_abs() as u32;
    let mut buf = Vec::new();
    while u > 0 {
        buf.push(DIGITS[(u % radix) as usize]);
        u /= radix;
    }
    if neg {
        buf.push('-');
    }
    buf.iter().rev().collect()
}

pub(crate) fn long_to_string_help(v: i64, radix: u32) -> String {
    let radix = radix.clamp(2, 36);
    if v == 0 {
        return "0".to_string();
    }
    let neg = v < 0;
    let mut u = v.wrapping_abs() as u64;
    let mut buf = Vec::new();
    while u > 0 {
        buf.push(DIGITS[(u % u64::from(radix)) as usize]);
        u /= u64::from(radix);
    }
    if neg {
        buf.push('-');
    }
    buf.iter().rev().collect()
}

pub(crate) fn parse_int_radix(vm: &mut Vm, s: &str, radix: u32) -> Result<i32, NatErr> {
    if !(2..=36).contains(&radix) {
        return Err(nfe(vm, format!("radix {radix} out of range")));
    }
    i32::from_str_radix(s, radix).map_err(|_| nfe(vm, format!("For input string: \"{s}\"")))
}

pub(crate) fn parse_long_radix(vm: &mut Vm, s: &str, radix: u32) -> Result<i64, NatErr> {
    if !(2..=36).contains(&radix) {
        return Err(nfe(vm, format!("radix {radix} out of range")));
    }
    i64::from_str_radix(s, radix).map_err(|_| nfe(vm, format!("For input string: \"{s}\"")))
}

pub(crate) fn parse_float(vm: &mut Vm, raw: &str) -> Result<f32, NatErr> {
    let s: String = raw.chars().filter(|&c| c != '_').collect();
    let s = s.trim().to_ascii_lowercase();
    let s = if let Some(stripped) = s.strip_suffix('f') {
        stripped.to_string()
    } else {
        s
    };
    if s == "infinity" || s == "+infinity" {
        return Ok(f32::INFINITY);
    }
    if s == "-infinity" {
        return Ok(f32::NEG_INFINITY);
    }
    if s == "nan" {
        return Ok(f32::NAN);
    }
    s.parse::<f32>()
        .map_err(|_| nfe(vm, format!("For input string: \"{raw}\"")))
}

pub(crate) fn parse_double(vm: &mut Vm, raw: &str) -> Result<f64, NatErr> {
    let s: String = raw.chars().filter(|&c| c != '_').collect();
    let s = s.trim().to_ascii_lowercase();
    if s == "infinity" || s == "+infinity" {
        return Ok(f64::INFINITY);
    }
    if s == "-infinity" {
        return Ok(f64::NEG_INFINITY);
    }
    if s == "nan" {
        return Ok(f64::NAN);
    }
    s.parse::<f64>()
        .map_err(|_| nfe(vm, format!("For input string: \"{raw}\"")))
}

pub(crate) fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

static RNG: AtomicU64 = AtomicU64::new(0x9E3779B97F4A7C15);
pub(crate) fn next_random_u64() -> u64 {
    let mut cur = RNG.load(AtomicOrdering::Relaxed);
    loop {
        let next = cur
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        if RNG
            .compare_exchange_weak(cur, next, AtomicOrdering::Relaxed, AtomicOrdering::Relaxed)
            .is_ok()
        {
            return next;
        }
        cur = RNG.load(AtomicOrdering::Relaxed);
    }
}

pub(crate) fn floor_div_i(a: i32, b: i32) -> i32 {
    let q = a / b;
    let r = a % b;
    if r != 0 && ((r < 0) != (b < 0)) {
        q - 1
    } else {
        q
    }
}
pub(crate) fn floor_div_l(a: i64, b: i64) -> i64 {
    let q = a / b;
    let r = a % b;
    if r != 0 && ((r < 0) != (b < 0)) {
        q - 1
    } else {
        q
    }
}
pub(crate) fn floor_mod_i(a: i32, b: i32) -> i32 {
    a - floor_div_i(a, b) * b
}
pub(crate) fn floor_mod_l(a: i64, b: i64) -> i64 {
    a - floor_div_l(a, b) * b
}

pub(crate) fn comma_group(mut s: String) -> String {
    let neg = s.starts_with('-');
    if neg {
        s = s[1..].to_string();
    }
    let b = s.as_bytes();
    let rem = b.len() % 3;
    let mut out = String::with_capacity(b.len() + b.len() / 3);
    for (idx, &c) in b.iter().enumerate() {
        if idx > 0 && (idx - rem).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c as char);
    }
    if neg {
        out.insert(0, '-');
    }
    out
}
