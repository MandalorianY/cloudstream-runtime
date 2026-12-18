//! Conversion between org.json values, guest objects and serde_json.

use super::*;

pub(crate) fn lazy_json_null(vm: &mut Vm) -> JValue {
    alloc(vm, "Lorg/json/JSONObject$Null;", Native::JsonNull).unwrap_or(JValue::Null)
}
fn null_value(vm: &mut Vm) -> Result<JValue, JvmError> {
    let field = crate::vm::FieldRef {
        class_desc: vm.intern("Lorg/json/JSONObject;"),
        name: vm.intern("NULL"),
        ty: vm.intern("Ljava/lang/Object;"),
    };
    vm.static_field_get(field)
}
pub(super) fn null_equals(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(JValue::Int(i32::from(
        args[1].is_null_ref() || matches!(payload(vm, args[1]), Some(Native::JsonNull)),
    )))
}
pub(super) fn is_null_value(vm: &Vm, value: JValue) -> bool {
    value.is_null_ref() || matches!(payload(vm, value), Some(Native::JsonNull))
}
// ---------------------------------------------------------------------------
// JSON parsing (string -> JValue tree) via serde_json
// ---------------------------------------------------------------------------

pub(super) fn json_to_jvalue(vm: &mut Vm, v: &Json) -> Result<JValue, String> {
    match v {
        Json::Null => null_value(vm).map_err(|error| error.to_string()),
        Json::Bool(b) => Ok(bool_box(vm, *b)),
        Json::Number(n) => {
            if let Some(i) = n.as_i64() {
                match i32::try_from(i) {
                    Ok(i) => box_value::<i32>(vm, i).map_err(|e| format!("alloc: {e:?}")),
                    Err(_) => box_value::<i64>(vm, i).map_err(|e| format!("alloc: {e:?}")),
                }
            } else if let Some(f) = n.as_f64() {
                box_value::<f64>(vm, f).map_err(|e| format!("alloc: {e:?}"))
            } else {
                Ok(JValue::Null)
            }
        }
        Json::String(s) => Ok(new_str(vm, s)),
        Json::Array(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(json_to_jvalue(vm, item)?);
            }
            alloc(vm, "Lorg/json/JSONArray;", Native::JsonArr(out))
                .map_err(|e| format!("alloc: {e:?}"))
        }
        Json::Object(map) => {
            let mut out = Vec::with_capacity(map.len());
            for (k, v) in map {
                out.push((k.clone(), json_to_jvalue(vm, v)?));
            }
            alloc(vm, "Lorg/json/JSONObject;", Native::JsonObj(out))
                .map_err(|e| format!("alloc: {e:?}"))
        }
    }
}

pub(super) fn bool_box(vm: &mut Vm, b: bool) -> JValue {
    box_value::<bool>(vm, b).unwrap_or(JValue::Null)
}

pub(super) fn opt_jstr(vm: &mut Vm, v: JValue) -> Result<Option<String>, NatErr> {
    if v == JValue::Null {
        Ok(None)
    } else {
        Ok(Some(jstr(vm, v)?))
    }
}

// ---------------------------------------------------------------------------
// payload accessors
// ---------------------------------------------------------------------------

pub(super) fn json_obj(vm: &mut Vm, v: JValue) -> Result<&Vec<(String, JValue)>, NatErr> {
    if !matches!(payload(vm, v), Some(Native::JsonObj(_))) {
        return Err(npe(vm));
    }
    match payload(vm, v) {
        Some(Native::JsonObj(pairs)) => Ok(pairs),
        _ => unreachable!("payload checked"),
    }
}

pub(super) fn json_obj_mut(vm: &mut Vm, v: JValue) -> Result<&mut Vec<(String, JValue)>, NatErr> {
    if !matches!(payload(vm, v), Some(Native::JsonObj(_))) {
        return Err(npe(vm));
    }
    match payload_mut(vm, v) {
        Some(Native::JsonObj(pairs)) => Ok(pairs),
        _ => unreachable!("payload checked"),
    }
}

pub(super) fn json_arr(vm: &mut Vm, v: JValue) -> Result<&Vec<JValue>, NatErr> {
    if !matches!(payload(vm, v), Some(Native::JsonArr(_))) {
        return Err(npe(vm));
    }
    match payload(vm, v) {
        Some(Native::JsonArr(items)) => Ok(items),
        _ => unreachable!("payload checked"),
    }
}

pub(super) fn json_arr_mut(vm: &mut Vm, v: JValue) -> Result<&mut Vec<JValue>, NatErr> {
    if !matches!(payload(vm, v), Some(Native::JsonArr(_))) {
        return Err(npe(vm));
    }
    match payload_mut(vm, v) {
        Some(Native::JsonArr(items)) => Ok(items),
        _ => unreachable!("payload checked"),
    }
}

/// Owned lookup: clones the value out so callers can mutate `vm` afterwards.
pub(super) fn json_find(vm: &mut Vm, obj: JValue, key: &str) -> Result<Option<JValue>, NatErr> {
    for (k, v) in json_obj(vm, obj)? {
        if *k == key {
            return Ok(Some(*v));
        }
    }
    Ok(None)
}

// ---------------------------------------------------------------------------
// value formatting via serde_json
// ---------------------------------------------------------------------------

/// org.json `numberToString`: integral doubles print as long integers, so
/// normalize before handing the value to serde_json.
fn normalize_number(n: f64) -> f64 {
    if n.is_finite() && n.fract() == 0.0 && n.abs() < 9.0e15 {
        n.trunc()
    } else {
        n
    }
}

/// JValue tree -> serde_json::Value (insertion order preserved).
fn jvalue_to_json(vm: &mut Vm, v: &JValue) -> Result<Json, NatErr> {
    match v {
        JValue::Null => Ok(Json::Null),
        JValue::Int(i) => Ok(Json::from(*i)),
        JValue::Long(l) => Ok(Json::from(*l)),
        JValue::Float(f) => Ok(Json::from(normalize_number(f64::from(*f)))),
        JValue::Double(d) => Ok(Json::from(normalize_number(*d))),
        JValue::Obj(_) => match payload(vm, *v) {
            Some(Native::JsonNull) => Ok(Json::Null),
            Some(Native::Str(s)) => Ok(Json::String(s.clone())),
            Some(Native::IntBox(x)) => Ok(Json::from(*x)),
            Some(Native::LongBox(x)) => Ok(Json::from(*x)),
            Some(Native::FloatBox(x)) => Ok(Json::from(normalize_number(f64::from(*x)))),
            Some(Native::DoubleBox(x)) => Ok(Json::from(normalize_number(*x))),
            Some(Native::BoolBox(b)) => Ok(Json::from(*b)),
            Some(Native::JsonObj(pairs)) => {
                let pairs = pairs.clone();
                let mut map = JsonMap::new();
                for (k, val) in &pairs {
                    map.insert(k.clone(), jvalue_to_json(vm, val)?);
                }
                Ok(Json::Object(map))
            }
            Some(Native::JsonArr(items)) => {
                let items = items.clone();
                let mut arr = Vec::with_capacity(items.len());
                for item in &items {
                    arr.push(jvalue_to_json(vm, item)?);
                }
                Ok(Json::Array(arr))
            }
            _ => Err(npe(vm)),
        },
    }
}

/// `JSONObject.getString`-style rendering: strings unwrap, numbers print as
/// `numberToString`, booleans as true/false, null as "null".
pub(super) fn value_to_string(vm: &mut Vm, v: &JValue) -> Result<String, NatErr> {
    let json = jvalue_to_json(vm, v)?;
    Ok(match &json {
        Json::String(s) => s.clone(),
        Json::Null => "null".into(),
        Json::Bool(b) => {
            if *b {
                "true".into()
            } else {
                "false".into()
            }
        }
        _ => json.to_string(),
    })
}

pub(super) fn quote_string(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into())
}

pub(super) fn serialize_value(vm: &mut Vm, v: &JValue) -> Result<String, NatErr> {
    Ok(jvalue_to_json(vm, v)?.to_string())
}

// ---------------------------------------------------------------------------
// natives
// ---------------------------------------------------------------------------

pub(super) fn json_wrap(vm: &mut Vm, value: JValue, depth: usize, remaining: &mut usize) -> R {
    if depth >= 32 || *remaining == 0 {
        return Err(guest_exception(
            vm,
            "Lorg/json/JSONException;",
            "JSON collection limit",
        ));
    }
    *remaining -= 1;
    match payload(vm, value) {
        Some(
            Native::List(values) | Native::Set(values) | Native::Array(ArrayData::Obj(values)),
        ) => {
            let values = values.clone();
            let mut array = Vec::with_capacity(values.len());
            for value in values {
                array.push(json_wrap(vm, value, depth + 1, remaining)?);
            }
            alloc(vm, "Lorg/json/JSONArray;", Native::JsonArr(array))
        }
        Some(Native::Map(entries)) => {
            let entries = entries.clone();
            let mut object = Vec::with_capacity(entries.len());
            for (key, value) in entries {
                object.push((jstr(vm, key)?, json_wrap(vm, value, depth + 1, remaining)?));
            }
            alloc(vm, "Lorg/json/JSONObject;", Native::JsonObj(object))
        }
        _ if value.is_null_ref() => null_value(vm).map_err(nat_fatal),
        _ => Ok(value),
    }
}
