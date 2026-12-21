use crate::vm::native::*;

// Unbox at the receiver's precision before narrowing to the target type.
// Byte and short conversions must not pass through an intermediate i32.
macro_rules! numeric_accessors {
    ($class:expr, $ty:ident) => {
        binding_table! { [$class]
            instance "intValue" "()I" => typed!(|x: $ty| x as i32);
            instance "longValue" "()J" => typed!(|x: $ty| x as i64);
            instance "floatValue" "()F" => typed!(|x: $ty| x as f32);
            instance "doubleValue" "()D" => typed!(|x: $ty| x as f64);
            instance "byteValue" "()B" => typed!(|x: $ty| i32::from(x as i8));
            instance "shortValue" "()S" => typed!(|x: $ty| i32::from(x as i16));
        }
    };
}

mod annotations;
mod boolean;
mod byte;
mod character;
mod class;
mod classloader;
mod double;
#[path = "enum.rs"]
mod r#enum;
mod float;
mod generic_type;
mod integer;
mod long;
mod math;
mod number;
mod object;
mod reflect;
mod short;
mod soft_reference;
mod string;
#[cfg(test)]
mod string_format_tests;
mod stringbuilder;
mod system;
mod thread;
mod throwable;

pub(crate) use boolean::*;
pub(crate) use class::*;
pub(crate) use string::*;
pub(crate) use thread::run_started_thread;
pub(crate) use throwable::*;

/// All java.lang native tables, grouped for `register`.
pub(crate) const LANG_TABLE: &[&[NativeEntry]] = &[
    annotations::TABLE,
    object::TABLE,
    string::TABLE,
    stringbuilder::TABLE,
    class::TABLE,
    classloader::TABLE,
    reflect::TABLE,
    generic_type::TABLE,
    r#enum::TABLE,
    throwable::TABLE,
    system::TABLE,
    thread::TABLE,
    math::TABLE,
    number::TABLE,
    integer::TABLE,
    long::TABLE,
    short::TABLE,
    byte::TABLE,
    character::TABLE,
    boolean::TABLE,
    float::TABLE,
    double::TABLE,
    soft_reference::TABLE,
];
