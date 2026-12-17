//! org.json host implementation (`JSONObject` / `JSONArray`). Values are
//! stored as [`JValue`] so strings, boxed numbers and nested objects all stay
//! ordinary VM objects. Parsing and serialization are delegated to
//! `serde_json` (with `preserve_order`, so key order matches org.json).
//! Optional typed reads return null for mismatched types. Invalid JSON raises
//! a guest JSONException so extension fallback logic can catch it.

use super::*;

use serde_json::{Map as JsonMap, Value as Json};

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
fn null_equals(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(JValue::Int(i32::from(
        args[1].is_null_ref() || matches!(payload(vm, args[1]), Some(Native::JsonNull)),
    )))
}
fn is_null_value(vm: &Vm, value: JValue) -> bool {
    value.is_null_ref() || matches!(payload(vm, value), Some(Native::JsonNull))
}
// ---------------------------------------------------------------------------
// JSON parsing (string -> JValue tree) via serde_json
// ---------------------------------------------------------------------------

fn json_to_jvalue(vm: &mut Vm, v: &Json) -> Result<JValue, String> {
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

fn bool_box(vm: &mut Vm, b: bool) -> JValue {
    box_value::<bool>(vm, b).unwrap_or(JValue::Null)
}

fn opt_jstr(vm: &mut Vm, v: JValue) -> Result<Option<String>, NatErr> {
    if v == JValue::Null {
        Ok(None)
    } else {
        Ok(Some(jstr(vm, v)?))
    }
}

// ---------------------------------------------------------------------------
// payload accessors
// ---------------------------------------------------------------------------

fn json_obj(vm: &mut Vm, v: JValue) -> Result<&Vec<(String, JValue)>, NatErr> {
    if !matches!(payload(vm, v), Some(Native::JsonObj(_))) {
        return Err(npe(vm));
    }
    match payload(vm, v) {
        Some(Native::JsonObj(pairs)) => Ok(pairs),
        _ => unreachable!("payload checked"),
    }
}

fn json_obj_mut(vm: &mut Vm, v: JValue) -> Result<&mut Vec<(String, JValue)>, NatErr> {
    if !matches!(payload(vm, v), Some(Native::JsonObj(_))) {
        return Err(npe(vm));
    }
    match payload_mut(vm, v) {
        Some(Native::JsonObj(pairs)) => Ok(pairs),
        _ => unreachable!("payload checked"),
    }
}

fn json_arr(vm: &mut Vm, v: JValue) -> Result<&Vec<JValue>, NatErr> {
    if !matches!(payload(vm, v), Some(Native::JsonArr(_))) {
        return Err(npe(vm));
    }
    match payload(vm, v) {
        Some(Native::JsonArr(items)) => Ok(items),
        _ => unreachable!("payload checked"),
    }
}

fn json_arr_mut(vm: &mut Vm, v: JValue) -> Result<&mut Vec<JValue>, NatErr> {
    if !matches!(payload(vm, v), Some(Native::JsonArr(_))) {
        return Err(npe(vm));
    }
    match payload_mut(vm, v) {
        Some(Native::JsonArr(items)) => Ok(items),
        _ => unreachable!("payload checked"),
    }
}

/// Owned lookup: clones the value out so callers can mutate `vm` afterwards.
fn json_find(vm: &mut Vm, obj: JValue, key: &str) -> Result<Option<JValue>, NatErr> {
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
fn value_to_string(vm: &mut Vm, v: &JValue) -> Result<String, NatErr> {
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

fn quote_string(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into())
}

fn serialize_value(vm: &mut Vm, v: &JValue) -> Result<String, NatErr> {
    Ok(jvalue_to_json(vm, v)?.to_string())
}

// ---------------------------------------------------------------------------
// natives
// ---------------------------------------------------------------------------

fn next_json(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::JsonCursor { source, position });
    let mut stream = serde_json::Deserializer::from_str(&source[*position..]).into_iter::<Json>();
    let Some(Ok(value)) = stream.next() else {
        return Err(guest_exception(
            vm,
            "Lorg/json/JSONException;",
            "Invalid or missing JSON value",
        ));
    };
    *position += stream.byte_offset();
    if value.is_null() {
        return Ok(lazy_json_null(vm));
    }
    json_to_jvalue(vm, &value).map_err(|e| nat_fatal(JvmError::Resolution(e)))
}

fn json_object_init(vm: &mut Vm, args: &[JValue]) -> R {
    match args.len() {
        1 => alloc(vm, "Lorg/json/JSONObject;", Native::JsonObj(Vec::new())),
        2 => match opt_jstr(vm, args[1])? {
            Some(s) => parse_json_text(vm, &s, false),
            None => Err(npe(vm)),
        },
        _ => Err(npe(vm)),
    }
}

fn parse_json_text(vm: &mut Vm, text: &str, want_array: bool) -> R {
    let parsed: Json = serde_json::from_str(text).map_err(|e| {
        NatErr::Throw(vm.throwable_of("Lorg/json/JSONException;", format!("JSON parse error: {e}")))
    })?;
    match parsed {
        Json::Array(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in &items {
                out.push(json_to_jvalue(vm, item).map_err(|e| {
                    nat_fatal(JvmError::Resolution(format!("JSON parse error: {e}")))
                })?);
            }
            alloc(vm, "Lorg/json/JSONArray;", Native::JsonArr(out))
        }
        value if !want_array => json_to_jvalue(vm, &value)
            .map_err(|e| nat_fatal(JvmError::Resolution(format!("JSON parse error: {e}")))),
        _ => Err(guest_exception(
            vm,
            "Lorg/json/JSONException;",
            "JSON parse error: expected array",
        )),
    }
}

fn json_object_init_map(vm: &mut Vm, args: &[JValue]) -> R {
    let npe = npe(vm);
    let mut out = Vec::new();
    match payload(vm, args[1]) {
        Some(Native::Map(entries)) => {
            for (k, v) in entries {
                let key = match payload(vm, *k) {
                    Some(Native::Str(s)) => s.clone(),
                    _ => return Err(npe),
                };
                out.push((key, *v));
            }
        }
        _ => return Err(npe),
    }
    alloc(vm, "Lorg/json/JSONObject;", Native::JsonObj(out))
}

fn json_get(vm: &mut Vm, args: &[JValue]) -> R {
    let key = jstr(vm, args[1])?;
    Ok(json_find(vm, args[0], &key)?.unwrap_or(JValue::Null))
}

fn json_get_string(vm: &mut Vm, args: &[JValue]) -> R {
    let key = jstr(vm, args[1])?;
    let value = json_find(vm, args[0], &key)?.ok_or_else(|| npe(vm))?;
    let text = value_to_string(vm, &value)?;
    Ok(new_str(vm, &text))
}

fn json_property_names(vm: &mut Vm, object: JValue) -> Result<Vec<JValue>, NatErr> {
    let names: Vec<String> = json_obj(vm, object)?
        .iter()
        .map(|(k, _)| k.clone())
        .collect();
    Ok(names.iter().map(|key| new_str(vm, key)).collect())
}

fn json_keys(vm: &mut Vm, args: &[JValue]) -> R {
    let keys = json_property_names(vm, args[0])?;
    let list = alloc(vm, "Ljava/util/ArrayList;", Native::List(keys))?;
    let id = match list {
        JValue::Obj(id) => id,
        _ => unreachable!("alloc returns Obj"),
    };
    alloc(
        vm,
        "Ljava/util/Iterator;",
        Native::Iter(IterKind::List { list: id, idx: 0 }),
    )
}

fn json_names(vm: &mut Vm, args: &[JValue]) -> R {
    let keys = json_property_names(vm, args[0])?;
    if keys.is_empty() {
        return Ok(JValue::Null);
    }
    alloc(vm, "Lorg/json/JSONArray;", Native::JsonArr(keys))
}

fn json_put_obj(vm: &mut Vm, args: &[JValue]) -> R {
    let key = jstr(vm, args[1])?;
    let pairs = json_obj_mut(vm, args[0])?;
    if args[2].is_null_ref() {
        pairs.retain(|(name, _)| name != &key);
        return Ok(args[0]);
    }
    if let Some((_, slot)) = pairs.iter_mut().find(|(k, _)| *k == key) {
        *slot = args[2];
    } else {
        pairs.push((key, args[2]));
    }
    Ok(args[0])
}

fn json_put_prim(vm: &mut Vm, args: &[JValue]) -> R {
    let key = jstr(vm, args[1])?;
    let value = args[2];
    let pairs = json_obj_mut(vm, args[0])?;
    if let Some((_, slot)) = pairs.iter_mut().find(|(k, _)| *k == key) {
        *slot = value;
    } else {
        pairs.push((key, value));
    }
    Ok(args[0])
}

fn json_opt_string(vm: &mut Vm, args: &[JValue]) -> R {
    let key = jstr(vm, args[1])?;
    let dflt = match args.len() {
        3 => opt_jstr(vm, args[2])?.unwrap_or_default(),
        _ => String::new(),
    };
    match json_find(vm, args[0], &key)? {
        Some(value) if !is_null_value(vm, value) => {
            let text = value_to_string(vm, &value)?;
            Ok(new_str(vm, &text))
        }
        _ => Ok(new_str(vm, &dflt)),
    }
}

// Object and array overloads differ only in how they locate a value.
fn opt_integer<T: Operand + Default>(vm: &mut Vm, args: &[JValue], lookup: NativeFn) -> R {
    let value = lookup(vm, args)?;
    let fallback = args
        .get(2)
        .copied()
        .unwrap_or_else(|| T::default().register());
    Ok(json_integral(vm, value, fallback))
}

fn opt_container(vm: &mut Vm, args: &[JValue], lookup: NativeFn, array: bool) -> R {
    let value = lookup(vm, args)?;
    Ok(match (payload(vm, value), array) {
        (Some(Native::JsonObj(_)), false) | (Some(Native::JsonArr(_)), true) => value,
        _ => JValue::Null,
    })
}

fn json_integral(vm: &Vm, value: JValue, fallback: JValue) -> JValue {
    let number = match value {
        JValue::Int(_) | JValue::Long(_) | JValue::Float(_) | JValue::Double(_) => value,
        _ => match payload(vm, value) {
            Some(
                Native::IntBox(_)
                | Native::LongBox(_)
                | Native::FloatBox(_)
                | Native::DoubleBox(_)
                | Native::ByteBox(_)
                | Native::ShortBox(_),
            ) => value,
            Some(Native::Str(text)) => match text.trim().parse::<f64>() {
                Ok(number) => JValue::Double(number),
                Err(_) => return fallback,
            },
            _ => return fallback,
        },
    };
    match fallback {
        JValue::Long(_) => JValue::Long(long_of(vm, number)),
        _ => JValue::Int(int_of(vm, number)),
    }
}

fn json_opt_double(vm: &mut Vm, args: &[JValue]) -> R {
    let key = jstr(vm, args[1])?;
    let default = args
        .get(2)
        .map(|value| double_of(vm, *value))
        .unwrap_or(f64::NAN);
    let value = json_find(vm, args[0], &key)?.unwrap_or(JValue::Null);
    let number = match payload(vm, value) {
        Some(Native::IntBox(value)) => Some(f64::from(*value)),
        Some(Native::LongBox(value)) => Some(*value as f64),
        Some(Native::FloatBox(value)) => Some(f64::from(*value)),
        Some(Native::DoubleBox(value)) => Some(*value),
        Some(Native::Str(value)) => value.parse::<f64>().ok(),
        _ => None,
    };
    Ok(JValue::Double(number.unwrap_or(default)))
}

fn json_opt_bool(vm: &mut Vm, args: &[JValue]) -> R {
    let key = jstr(vm, args[1])?;
    let default = args.get(2).is_some_and(|value| bool_of(vm, *value));
    let value = json_find(vm, args[0], &key)?.unwrap_or(JValue::Null);
    let boolean = match payload(vm, value) {
        Some(Native::BoolBox(value)) => Some(*value),
        Some(Native::Str(value)) if value.eq_ignore_ascii_case("true") => Some(true),
        Some(Native::Str(value)) if value.eq_ignore_ascii_case("false") => Some(false),
        _ => None,
    };
    Ok(JValue::Int(i32::from(boolean.unwrap_or(default))))
}

fn json_array_init(vm: &mut Vm, args: &[JValue]) -> R {
    match args.len() {
        1 => alloc(vm, "Lorg/json/JSONArray;", Native::JsonArr(Vec::new())),
        2 => match opt_jstr(vm, args[1])? {
            Some(s) => parse_json_text(vm, &s, true),
            None => Err(npe(vm)),
        },
        _ => Err(npe(vm)),
    }
}

fn json_array_init_collection(vm: &mut Vm, args: &[JValue]) -> R {
    let values = if args[1].is_null_ref() {
        Vec::new()
    } else {
        coll_elems(vm, args[1])?
    };
    let mut wrapped = Vec::with_capacity(values.len());
    let mut remaining = 20_000usize;
    for value in values {
        wrapped.push(json_wrap(vm, value, 0, &mut remaining)?);
    }
    alloc(vm, "Lorg/json/JSONArray;", Native::JsonArr(wrapped))
}

fn json_wrap(vm: &mut Vm, value: JValue, depth: usize, remaining: &mut usize) -> R {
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

fn json_array_get(vm: &mut Vm, args: &[JValue]) -> R {
    let idx = int_of(vm, args[1]) as usize;
    match json_arr(vm, args[0])?.get(idx) {
        Some(v) => Ok(*v),
        None => Ok(JValue::Null),
    }
}

fn json_array_get_string(vm: &mut Vm, args: &[JValue]) -> R {
    let idx = int_of(vm, args[1]) as usize;
    match json_arr(vm, args[0])?.get(idx).copied() {
        Some(v) => {
            let text = value_to_string(vm, &v)?;
            Ok(new_str(vm, &text))
        }
        None => Err(npe(vm)),
    }
}

fn json_array_opt_string(vm: &mut Vm, args: &[JValue]) -> R {
    let value = json_array_get(vm, args)?;
    if value.is_null_ref() {
        return Ok(args.get(2).copied().unwrap_or_else(|| new_str(vm, "")));
    }
    if peek_str(vm, value).is_some() {
        return Ok(value);
    }
    let text = to_string_of(vm, value)?;
    Ok(new_str(vm, &text))
}

fn json_array_get_int(vm: &mut Vm, args: &[JValue]) -> R {
    let value = json_array_get(vm, args)?;
    let result = json_integral(vm, value, JValue::Null);
    if result.is_null_ref() {
        return Err(guest_exception(
            vm,
            "Lorg/json/JSONException;",
            "JSONArray value cannot be converted to int",
        ));
    }
    Ok(result)
}

fn json_array_put(vm: &mut Vm, args: &[JValue]) -> R {
    let value = match args[1] {
        JValue::Int(value) => box_value::<i32>(vm, value)?,
        JValue::Long(value) => box_value::<i64>(vm, value)?,
        value => value,
    };
    json_arr_mut(vm, args[0])?.push(value);
    Ok(args[0])
}

fn json_array_to_string(vm: &mut Vm, args: &[JValue]) -> R {
    let text = serialize_value(vm, &args[0])?;
    Ok(new_str(vm, &text))
}

// ---------------------------------------------------------------------------
// table
// ---------------------------------------------------------------------------

fn json_array_put_bool(vm: &mut Vm, args: &[JValue]) -> R {
    let value = box_value::<bool>(vm, args[1].as_int() != 0)?;
    json_array_put(vm, &[args[0], value])
}

fn json_array_put_double(vm: &mut Vm, args: &[JValue]) -> R {
    let number = double_of(vm, args[1]);
    if !number.is_finite() {
        return Err(guest_exception(
            vm,
            "Lorg/json/JSONException;",
            "Non-finite number",
        ));
    }
    let value = box_value::<f64>(vm, number)?;
    json_array_put(vm, &[args[0], value])
}

pub(crate) const JSON_TABLE: &[NativeEntry] = binding_table! {
    ["Lorg/json/JSONArray;"]
        instance "put" "(Z)Lorg/json/JSONArray;" => json_array_put_bool;
        instance "put" "(D)Lorg/json/JSONArray;" => json_array_put_double;
    ["Lorg/json/JSONTokener;"]
        instance "<init>" "(Ljava/lang/String;)V" => |vm, a| {
            let source = jstr(vm, a[1])?;
            let position = if source.starts_with('\u{feff}') { 3 } else { 0 };
            vm.arena.objects[a[0].as_obj() as usize].native = Some(Native::JsonCursor { source, position });
            Ok(JValue::Null)
        };
        instance "nextValue" "()Ljava/lang/Object;" => next_json;
    ["Lorg/json/JSONObject;"]
        instance "<init>" "(Lorg/json/JSONTokener;)V" => |vm, a| {
            let obj = next_json(vm, &a[1..])?;
            if !matches!(payload(vm, obj), Some(Native::JsonObj(_))) {
                return Err(guest_exception(vm, "Lorg/json/JSONException;", "Expected JSON object"));
            }
            Ok(obj)
        };
    ["Lorg/json/JSONArray;"]
        instance "isNull" "(I)Z" => |vm, args| {
            let value = json_array_get(vm, args)?;
            Ok(JValue::Int(i32::from(is_null_value(vm, value))))
        };
    ["Lorg/json/JSONObject$Null;"]
        instance "equals" "(Ljava/lang/Object;)Z" => null_equals;
        instance "hashCode" "()I" => return_int::<0>;
        instance "toString" "()Ljava/lang/String;" => |vm, _| Ok(new_str(vm, "null"));
    ["Lorg/json/JSONObject;"]
        instance "isNull" "(Ljava/lang/String;)Z" => |vm, args| {
            let key = jstr(vm, args[1])?;
            let value = json_find(vm, args[0], &key)?.unwrap_or(JValue::Null);
            Ok(JValue::Int(i32::from(is_null_value(vm, value))))
        };
        instance "optBoolean" ["(Ljava/lang/String;)Z", "(Ljava/lang/String;Z)Z"] => json_opt_bool;
        instance "opt" "(Ljava/lang/String;)Ljava/lang/Object;" => json_get;
    ["Lorg/json/JSONArray;"]
        instance "optJSONObject" "(I)Lorg/json/JSONObject;" => |vm, args| opt_container(vm, args, json_array_get, false);
        instance "optJSONArray" "(I)Lorg/json/JSONArray;" => |vm, args| opt_container(vm, args, json_array_get, true);
    ["Lorg/json/JSONObject;"]
        instance "<init>" ["()V", "(Ljava/lang/String;)V"] => json_object_init;
        instance "<init>" "(Ljava/util/Map;)V" => json_object_init_map;
        instance "get" "(Ljava/lang/String;)Ljava/lang/Object;" => json_get;
        instance "getString" "(Ljava/lang/String;)Ljava/lang/String;" => json_get_string;
        instance "getJSONObject" "(Ljava/lang/String;)Lorg/json/JSONObject;" => json_get;
        instance "getJSONArray" "(Ljava/lang/String;)Lorg/json/JSONArray;" => json_get;
        instance "getLong" "(Ljava/lang/String;)J" => |vm, args| {
            let key = jstr(vm, args[1])?;
            let value = json_find(vm, args[0], &key)?.ok_or_else(|| npe(vm))?;
            Ok(JValue::Long(long_of(vm, value)))
        };
        instance "getInt" "(Ljava/lang/String;)I" => |vm, args| {
            let key = jstr(vm, args[1])?;
            let value = json_find(vm, args[0], &key)?.ok_or_else(|| npe(vm))?;
            Ok(JValue::Int(int_of(vm, value)))
        };
        instance "getBoolean" "(Ljava/lang/String;)Z" => |vm, args| {
            let key = jstr(vm, args[1])?;
            let value = json_find(vm, args[0], &key)?.ok_or_else(|| npe(vm))?;
            Ok(JValue::Int(i32::from(bool_of(vm, value))))
        };
        instance "has" "(Ljava/lang/String;)Z" => |vm, args| {
            let key = jstr(vm, args[1])?;
            let has = json_find(vm, args[0], &key)?.is_some();
            Ok(JValue::Int(i32::from(has)))
        };
        instance "keys" "()Ljava/util/Iterator;" => json_keys;
        instance "length" "()I" => |vm, args| Ok(JValue::Int(json_obj(vm, args[0])?.len() as i32));
        instance "names" "()Lorg/json/JSONArray;" => json_names;
        instance "put" "(Ljava/lang/String;Ljava/lang/Object;)Lorg/json/JSONObject;" => json_put_obj;
        instance "put" "(Ljava/lang/String;I)Lorg/json/JSONObject;" => json_put_prim;
        instance "put" "(Ljava/lang/String;J)Lorg/json/JSONObject;" => json_put_prim;
        instance "put" "(Ljava/lang/String;D)Lorg/json/JSONObject;" => json_put_prim;
        instance "put" "(Ljava/lang/String;Z)Lorg/json/JSONObject;" => |vm, args| {
            let b = args[2] != JValue::Null && int_of(vm, args[2]) != 0;
            let boxed = bool_box(vm, b);
            json_put_prim(vm, &[args[0], args[1], boxed])
        };
        instance "optString" "(Ljava/lang/String;)Ljava/lang/String;" => json_opt_string;
        instance "optString" "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;" => json_opt_string;
        instance "optDouble" ["(Ljava/lang/String;)D", "(Ljava/lang/String;D)D"] => json_opt_double;
        instance "optLong" ["(Ljava/lang/String;)J", "(Ljava/lang/String;J)J"] => |vm, args| opt_integer::<i64>(vm, args, json_get);
        instance "optInt" ["(Ljava/lang/String;)I", "(Ljava/lang/String;I)I"] => |vm, args| opt_integer::<i32>(vm, args, json_get);
        instance "optJSONObject" "(Ljava/lang/String;)Lorg/json/JSONObject;" => |vm, args| opt_container(vm, args, json_get, false);
        instance "optJSONArray" "(Ljava/lang/String;)Lorg/json/JSONArray;" => |vm, args| opt_container(vm, args, json_get, true);
        instance "remove" "(Ljava/lang/String;)Ljava/lang/Object;" => json_get;
        instance "toString" "()Ljava/lang/String;" => |vm, args| {
            let text = serialize_value(vm, &args[0])?;
            Ok(new_str(vm, &text))
        };
        static "quote" "(Ljava/lang/String;)Ljava/lang/String;" => |vm, args| {
            let s = opt_jstr(vm, args[0])?.unwrap_or_default();
            Ok(new_str(vm, &quote_string(&s)))
        };
    ["Lorg/json/JSONArray;"]
        instance "<init>" ["()V", "(Ljava/lang/String;)V"] => json_array_init;
        instance "<init>" "(Ljava/util/Collection;)V" => rooted_native!(json_array_init_collection);
        instance "getInt" "(I)I" => json_array_get_int;
        instance "optInt" ["(I)I", "(II)I"] => |vm, args| opt_integer::<i32>(vm, args, json_array_get);
        instance "optLong" ["(I)J", "(IJ)J"] => |vm, args| opt_integer::<i64>(vm, args, json_array_get);
        instance "put" "(J)Lorg/json/JSONArray;" => json_array_put;
        instance "length" "()I" => |vm, args| Ok(JValue::Int(json_arr(vm, args[0])?.len() as i32));
        instance "get" "(I)Ljava/lang/Object;" => json_array_get;
        instance "getString" "(I)Ljava/lang/String;" => json_array_get_string;
        instance "optString" "(I)Ljava/lang/String;" => rooted_native!(json_array_opt_string);
        instance "optString" "(ILjava/lang/String;)Ljava/lang/String;" => rooted_native!(json_array_opt_string);
        instance "getJSONObject" "(I)Lorg/json/JSONObject;" => json_array_get;
        instance "getJSONArray" "(I)Lorg/json/JSONArray;" => json_array_get;
        instance "put" ["(Ljava/lang/Object;)Lorg/json/JSONArray;", "(I)Lorg/json/JSONArray;"] => json_array_put;
        instance "opt" "(I)Ljava/lang/Object;" => json_array_get;
        instance "toString" "()Ljava/lang/String;" => json_array_to_string;
};

#[test]
fn array_opt_string_coerces_values_and_preserves_fallbacks() {
    let data = crate::test_fixture();
    let mut context =
        crate::context::Context::new_with(&data, crate::SandboxOptions::allow_all()).unwrap();
    let vm = context.vm();
    let number = box_value::<i32>(vm, 12).unwrap();
    let null = lazy_json_null(vm);
    let array = alloc(
        vm,
        "Lorg/json/JSONArray;",
        Native::JsonArr(vec![number, null]),
    )
    .unwrap();
    for (index, expected) in [(0, "12"), (1, "null"), (-1, "")] {
        let value = json_array_opt_string(vm, &[array, JValue::Int(index)]).unwrap();
        assert_eq!(peek_str(vm, value), Some(expected));
    }
    let value = json_array_opt_string(vm, &[array, JValue::Int(2), JValue::Null]).unwrap();
    assert!(value.is_null_ref());
}

#[cfg(test)]
#[test]
fn array_is_null_distinguishes_explicit_null_and_missing_from_text() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    vm.register_natives();
    let array = json_to_jvalue(&mut vm, &serde_json::json!([null, "null", false])).unwrap();
    for (index, expected) in [(-1, 1), (0, 1), (1, 0), (2, 0), (3, 1)] {
        let value = vm
            .invoke_virtual_args(array, "isNull", "(I)Z", vec![JValue::Int(index)])
            .unwrap();
        assert_eq!(value, JValue::Int(expected));
    }
}

#[cfg(test)]
#[test]
fn array_get_int_coerces_numbers_but_throws_for_missing_and_malformed() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let number = vm.alloc_string("-42.9");
    let bad = vm.alloc_string("not a number");
    let array = alloc(
        &mut vm,
        "Lorg/json/JSONArray;",
        Native::JsonArr(vec![number, bad]),
    )
    .unwrap();
    assert_eq!(
        json_array_get_int(&mut vm, &[array, JValue::Int(0)]).unwrap(),
        JValue::Int(-42)
    );
    for index in [-1, 1, 2] {
        assert!(matches!(
            json_array_get_int(&mut vm, &[array, JValue::Int(index)]),
            Err(NatErr::Throw(_))
        ));
    }
}

#[cfg(test)]
#[test]
fn tokener_advances_by_one_value_including_quoted_json() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let tok = alloc(
        &mut vm,
        "Lorg/json/JSONTokener;",
        Native::JsonCursor {
            source: r#""a" {"b":2}"#.into(),
            position: 0,
        },
    )
    .unwrap();
    let first = next_json(&mut vm, &[tok]).unwrap();
    assert_eq!(jstr(&mut vm, first).unwrap(), "a");
    let second = next_json(&mut vm, &[tok]).unwrap();
    assert!(matches!(payload(&vm, second), Some(Native::JsonObj(_))));
    assert!(next_json(&mut vm, &[tok]).is_err());
}

#[test]
fn array_primitive_put_preserves_types_and_rejects_nonfinite_values() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let array = alloc(&mut vm, "Lorg/json/JSONArray;", Native::JsonArr(vec![])).unwrap();
    vm.invoke_virtual_args(
        array,
        "put",
        "(Z)Lorg/json/JSONArray;",
        vec![JValue::Int(1)],
    )
    .unwrap();
    vm.invoke_virtual_args(
        array,
        "put",
        "(D)Lorg/json/JSONArray;",
        vec![JValue::Double(1.25)],
    )
    .unwrap();
    assert!(json_array_put_double(&mut vm, &[array, JValue::Double(f64::NAN)]).is_err());
    let encoded = json_array_to_string(&mut vm, &[array]).unwrap();
    assert_eq!(jstr(&mut vm, encoded).unwrap(), "[true,1.25]");
}
