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

pub(super) fn quote_string(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into())
}

pub(super) fn value_to_string(vm: &mut Vm, v: &JValue) -> Result<String, NatErr> {
    if let Some(text) = peek_str(vm, *v) {
        return Ok(text.to_owned());
    }
    serialize_value(vm, *v, None)
}

// Stream containers directly into a single bounded output. Nested JSON values
// are mutable guest objects, so cycles and repeated subgraphs are possible.
struct Encoder {
    text: String,
    indent: Option<usize>,
}

enum EncodeError {
    Guest(&'static str),
    Runtime(JvmError),
}

impl From<JvmError> for EncodeError {
    fn from(error: JvmError) -> Self {
        Self::Runtime(error)
    }
}

impl Encoder {
    fn append(&mut self, vm: &Vm, text: &str) -> Result<(), EncodeError> {
        self.reserve(vm, text.len())?;
        self.text.push_str(text);
        Ok(())
    }

    fn reserve(&self, vm: &Vm, count: usize) -> Result<(), EncodeError> {
        let size = self.text.len().saturating_add(count);
        if size > 8 * 1024 * 1024 {
            return Err(vm.execution.allocation_denied(size).into());
        }
        if size > self.text.capacity() {
            vm.execution.check_allocation(size)?;
        }
        Ok(())
    }

    fn line(&mut self, vm: &Vm, depth: usize) -> Result<(), EncodeError> {
        if let Some(width) = self.indent {
            let count = depth.saturating_mul(width);
            self.append(vm, "\n")?;
            self.reserve(vm, count)?;
            self.text.extend(std::iter::repeat_n(' ', count));
        }
        Ok(())
    }

    fn write(&mut self, vm: &Vm, value: JValue, depth: usize) -> Result<(), EncodeError> {
        vm.execution.check_cancellation()?;
        if depth >= 128 {
            return Err(EncodeError::Guest("JSON nesting limit"));
        }
        let number = |x: f64| {
            if x.fract() == 0.0 && x.abs() < 9.0e15 {
                Json::from(x as i64)
            } else {
                Json::from(x)
            }
        };
        let item = match value {
            JValue::Null => Json::Null,
            JValue::Int(n) => Json::from(n),
            JValue::Long(n) => Json::from(n),
            JValue::Float(n) => number(f64::from(n)),
            JValue::Double(n) => number(n),
            JValue::Obj(_) => match payload(vm, value) {
                Some(Native::JsonNull) => Json::Null,
                Some(Native::Str(s)) => return self.append(vm, &quote_string(s)),
                Some(Native::IntBox(n)) => Json::from(*n),
                Some(Native::LongBox(n)) => Json::from(*n),
                Some(Native::FloatBox(n)) => number(f64::from(*n)),
                Some(Native::DoubleBox(n)) => number(*n),
                Some(Native::BoolBox(b)) => Json::from(*b),
                Some(Native::JsonObj(pairs)) => {
                    self.append(vm, "{")?;
                    for (i, (k, v)) in pairs.iter().enumerate() {
                        if i != 0 {
                            self.append(vm, ",")?;
                        }
                        self.line(vm, depth + 1)?;
                        self.append(vm, &quote_string(k))?;
                        self.append(vm, if self.indent.is_some() { ": " } else { ":" })?;
                        self.write(vm, *v, depth + 1)?;
                    }
                    if !pairs.is_empty() {
                        self.line(vm, depth)?;
                    }
                    return self.append(vm, "}");
                }
                Some(Native::JsonArr(items)) => {
                    self.append(vm, "[")?;
                    for (i, v) in items.iter().enumerate() {
                        if i != 0 {
                            self.append(vm, ",")?;
                        }
                        self.line(vm, depth + 1)?;
                        self.write(vm, *v, depth + 1)?;
                    }
                    if !items.is_empty() {
                        self.line(vm, depth)?;
                    }
                    return self.append(vm, "]");
                }
                _ => return Err(EncodeError::Guest("invalid JSON value")),
            },
        };
        self.append(vm, &item.to_string())
    }
}

pub(super) fn serialize_value(
    vm: &mut Vm,
    value: JValue,
    indent: Option<usize>,
) -> Result<String, NatErr> {
    let mut encoder = Encoder {
        text: String::new(),
        indent,
    };
    encoder.write(vm, value, 0).map_err(|error| match error {
        EncodeError::Guest(message) => guest_exception(vm, "Lorg/json/JSONException;", message),
        EncodeError::Runtime(error) => nat_fatal(error),
    })?;
    Ok(encoder.text)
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

#[test]
fn json_optional_and_required_values_roundtrip_with_indentation() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let object = json_to_jvalue(&mut vm, &serde_json::json!({"n":" 1.5 "})).unwrap();
    let key = vm.alloc_string("n");
    let sig = "(Ljava/lang/String;Ljava/lang/Object;)Lorg/json/JSONObject;";
    vm.invoke_virtual_args(object, "putOpt", sig, vec![key, JValue::Null])
        .unwrap();
    assert_eq!(
        vm.invoke_virtual_args(object, "getDouble", "(Ljava/lang/String;)D", vec![key])
            .unwrap(),
        JValue::Double(1.5)
    );
    let arr = json_to_jvalue(&mut vm, &serde_json::json!([false])).unwrap();
    vm.invoke_virtual_args(object, "putOpt", sig, vec![key, arr])
        .unwrap();
    assert!(vm
        .invoke_virtual_args(object, "getDouble", "(Ljava/lang/String;)D", vec![key])
        .is_err());
    let pretty = |vm: &mut Vm, v: JValue, n: i32| {
        vm.invoke_virtual_args(v, "toString", "(I)Ljava/lang/String;", vec![JValue::Int(n)])
    };
    let encoded = pretty(&mut vm, object, 3).unwrap();
    assert_eq!(
        peek_str(&vm, encoded),
        Some("{\n   \"n\": [\n      false\n   ]\n}")
    );
    let encoded = pretty(&mut vm, arr, 1).unwrap();
    assert_eq!(peek_str(&vm, encoded), Some("[\n false\n]"));
    assert!(pretty(&mut vm, arr, i32::MAX).is_err());
    vm.invoke_virtual_args(object, "putOpt", sig, vec![key, object])
        .unwrap();
    assert!(matches!(
        pretty(&mut vm, object, 2),
        Err(JvmError::Uncaught(_))
    ));
}
