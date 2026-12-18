//! JsonPrimitive scalar coercion and nullable access.

use super::*;

// A nullable getter rejects booleans. Only non-null integral getters
// coerce them to zero or one; floating-point getters default to zero.
pub(super) enum NumberMode {
    Primitive,
    Nullable,
    Member,
    Serializer,
}

pub(super) trait JsonNumber: Operand + Default + std::str::FromStr {
    fn convert(value: &JsonVal, mode: NumberMode) -> Option<Self>;
    fn encode(self) -> JsonVal;
}

macro_rules! json_number {
    ($ty:ty, $integral:literal, $variant:ident) => {
        impl JsonNumber for $ty {
            fn encode(self) -> JsonVal {
                JsonVal::$variant(self.into())
            }

            fn convert(value: &JsonVal, mode: NumberMode) -> Option<Self> {
                match value {
                    JsonVal::Int(i) => Some(*i as Self),
                    JsonVal::Double(d) => Some(*d as Self),
                    JsonVal::Bool(b)
                        if $integral
                            && matches!(mode, NumberMode::Primitive | NumberMode::Member) =>
                    {
                        Some(u8::from(*b) as Self)
                    }
                    JsonVal::Str(s)
                        if matches!(mode, NumberMode::Member | NumberMode::Serializer) =>
                    {
                        s.parse().ok()
                    }
                    JsonVal::Str(s) => s.trim().parse().ok(),
                    _ => None,
                }
            }
        }
    };
}

json_number!(i32, true, Int);
json_number!(i64, true, Int);
json_number!(f32, false, Double);
json_number!(f64, false, Double);

pub(super) fn json_number<T: JsonNumber>(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Json(value));
    Ok(T::convert(value, NumberMode::Primitive)
        .unwrap_or_default()
        .register())
}

pub(super) fn json_number_or_null<T: JsonNumber>(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Json(value));
    match T::convert(value, NumberMode::Nullable) {
        Some(number) => box_value(vm, number),
        None => Ok(JValue::Null),
    }
}

/// `JsonElementKt.getBoolean(primitive)`.
pub(super) fn json_primitive_bool(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Json(value));
    Ok(JValue::Int(match value {
        JsonVal::Bool(b) => i32::from(*b),
        JsonVal::Str(s) => i32::from(!matches!(s.trim(), "false" | "0" | "")),
        _ => 0,
    }))
}

/// `JsonElementKt.getBooleanOrNull(primitive)`.
pub(super) fn json_primitive_bool_or_null(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Json(value));
    let b = match value {
        JsonVal::Bool(b) => Some(*b),
        JsonVal::Str(s) => match s.trim() {
            "true" => Some(true),
            "false" => Some(false),
            _ => None,
        },
        _ => None,
    };
    match b {
        Some(b) => box_value::<bool>(vm, b),
        None => Ok(JValue::Null),
    }
}

/// `JsonElementKt.JsonPrimitive(Boolean)`.
pub(super) fn json_primitive_of_bool(vm: &mut Vm, args: &[JValue]) -> R {
    alloc_json_node(vm, JsonVal::Bool(bool_of(vm, args[0])))
}

/// `JsonElementKt.JsonPrimitive(Number)`.
pub(super) fn json_primitive_of_number(vm: &mut Vm, args: &[JValue]) -> R {
    let text = to_string_of(vm, args[0])?;
    let value = text
        .parse::<i64>()
        .map(JsonVal::Int)
        .unwrap_or_else(|_| JsonVal::Double(text.parse().unwrap_or(0.0)));
    alloc_json_node(vm, value)
}
