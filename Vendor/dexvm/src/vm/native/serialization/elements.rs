//! JSON element allocation, access, builders, and rendering.

use super::*;

fn json_node_class(v: &JsonVal) -> &'static str {
    match v {
        JsonVal::Object(_) => "Lkotlinx/serialization/json/JsonObject;",
        JsonVal::Array(_) => "Lkotlinx/serialization/json/JsonArray;",
        JsonVal::Null => "Lkotlinx/serialization/json/JsonNull;",
        _ => "Lkotlinx/serialization/json/JsonPrimitive;",
    }
}

pub(super) fn summary_of(v: &JsonVal) -> String {
    match v {
        JsonVal::Array(items) => format!("array[{}]", items.len()),
        JsonVal::Object(m) => format!("object{{{}}}", m.len()),
        JsonVal::Str(s) => format!("str({s})"),
        JsonVal::Int(i) => format!("int({i})"),
        JsonVal::Double(d) => format!("double({d})"),
        JsonVal::Bool(b) => format!("bool({b})"),
        JsonVal::Null => "null".into(),
    }
}

pub(super) fn alloc_json_node(vm: &mut Vm, v: JsonVal) -> R {
    alloc(vm, json_node_class(&v), Native::Json(v))
}

pub(super) fn jsonval_to_string(v: &JsonVal) -> String {
    match v {
        JsonVal::Str(s) => s.clone(),
        JsonVal::Int(i) => i.to_string(),
        JsonVal::Double(d) => d.to_string(),
        JsonVal::Bool(b) => b.to_string(),
        JsonVal::Null | JsonVal::Object(_) | JsonVal::Array(_) => String::new(),
    }
}

pub(super) fn jsonval_to_json(v: &JsonVal) -> String {
    fn quoted(value: &str) -> String {
        let mut out = String::with_capacity(value.len() + 2);
        out.push('"');
        for c in value.chars() {
            match c {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                c if c < ' ' => out.push_str(&format!("\\u{:04x}", c as u32)),
                c => out.push(c),
            }
        }
        out.push('"');
        out
    }
    match v {
        JsonVal::Object(entries) => format!(
            "{{{}}}",
            entries
                .iter()
                .map(|(key, value)| format!("{}:{}", quoted(key), jsonval_to_json(value)))
                .collect::<Vec<_>>()
                .join(",")
        ),
        JsonVal::Array(values) => format!(
            "[{}]",
            values
                .iter()
                .map(jsonval_to_json)
                .collect::<Vec<_>>()
                .join(",")
        ),
        JsonVal::Str(value) => quoted(value),
        JsonVal::Int(value) => value.to_string(),
        JsonVal::Double(value) => value.to_string(),
        JsonVal::Bool(value) => value.to_string(),
        JsonVal::Null => "null".into(),
    }
}

pub(super) fn json_parse_to_element(vm: &mut Vm, args: &[JValue]) -> R {
    let text = jstr(vm, args[1])?;
    let value = parse_for_json(vm, args[0], &text)?;
    alloc_json_node(vm, value)
}

pub(super) fn json_primitive_content(vm: &mut Vm, args: &[JValue]) -> R {
    let content = require_payload!(vm, args[0] => Native::Json(value) => jsonval_to_string(value));
    Ok(new_str(vm, &content))
}

pub(super) fn json_element_get_primitive(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::Json(
            JsonVal::Str(_) | JsonVal::Int(_) | JsonVal::Double(_) | JsonVal::Bool(_),
        )) => Ok(args[0]),
        _ => Err(iae(vm, "JsonElement is not a JsonPrimitive")),
    }
}

pub(super) fn json_element_get_array(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::Json(JsonVal::Array(_))) => Ok(args[0]),
        _ => Err(iae(vm, "JsonElement is not a JsonArray")),
    }
}

pub(super) fn json_element_get_object(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::Json(JsonVal::Object(_))) => Ok(args[0]),
        _ => Err(iae(vm, "JsonElement is not a JsonObject")),
    }
}

pub(super) fn json_object_get(vm: &mut Vm, args: &[JValue]) -> R {
    let key = jstr(vm, args[1])?;
    let value = match payload(vm, args[0]) {
        Some(Native::Json(JsonVal::Object(entries))) => entries
            .iter()
            .find(|(name, _)| *name == key)
            .map(|(_, value)| value.clone()),
        _ => return Err(npe(vm)),
    };
    match value {
        Some(value) => alloc_json_node(vm, value),
        None => Ok(JValue::Null),
    }
}

pub(super) fn json_object_init(vm: &mut Vm, args: &[JValue]) -> R {
    let source = require_payload!(vm, args[1] => Native::Map(entries) => entries.clone());
    let mut entries = Vec::with_capacity(source.len());
    for (key, value) in source {
        let key = jstr(vm, key)?;
        let value = match payload(vm, value) {
            Some(Native::Json(value)) => value.clone(),
            _ => return Err(iae(vm, "JsonObject map value is not a JsonElement")),
        };
        entries.push((key, value));
    }
    initialize_receiver!(vm, args, Native::Json(JsonVal::Object(entries)))
}

pub(super) fn json_object_contains_key(vm: &mut Vm, args: &[JValue]) -> R {
    let key = jstr(vm, args[1])?;
    let found = match payload(vm, args[0]) {
        Some(Native::Json(JsonVal::Object(entries))) => {
            entries.iter().any(|(name, _)| name == &key)
        }
        _ => return Err(npe(vm)),
    };
    Ok(JValue::Int(i32::from(found)))
}

pub(super) fn json_object_builder_init(vm: &mut Vm, args: &[JValue]) -> R {
    initialize_receiver!(vm, args, Native::Json(JsonVal::Object(Vec::new())))
}

pub(super) fn json_object_builder_build(vm: &mut Vm, args: &[JValue]) -> R {
    let object = require_payload!(vm, args[0] => Native::Json(JsonVal::Object(entries)) =>
        JsonVal::Object(entries.clone()));
    alloc_json_node(vm, object)
}

pub(super) fn json_object_builder_put(vm: &mut Vm, args: &[JValue]) -> R {
    let key = jstr(vm, args[1])?;
    let value = match payload(vm, args[2]) {
        Some(Native::Json(value)) => value.clone(),
        _ => return Err(iae(vm, "JsonObjectBuilder value is not a JsonElement")),
    };
    let previous = match payload_mut(vm, args[0]) {
        Some(Native::Json(JsonVal::Object(entries))) => {
            if let Some((_, old)) = entries.iter_mut().find(|(name, _)| name == &key) {
                Some(std::mem::replace(old, value))
            } else {
                entries.push((key, value));
                None
            }
        }
        _ => return Err(npe(vm)),
    };
    match previous {
        Some(previous) => alloc_json_node(vm, previous),
        None => Ok(JValue::Null),
    }
}

pub(super) fn json_builder_put_string(vm: &mut Vm, args: &[JValue]) -> R {
    let value = jstr(vm, args[2])?;
    let element = alloc_json_node(vm, JsonVal::Str(value))?;
    json_object_builder_put(vm, &[args[0], args[1], element])?;
    Ok(element)
}

pub(super) fn json_builder_put_number(vm: &mut Vm, args: &[JValue]) -> R {
    let text = to_string_of(vm, args[2])?;
    let value = text
        .parse::<i64>()
        .map(JsonVal::Int)
        .unwrap_or_else(|_| JsonVal::Double(text.parse().unwrap_or(0.0)));
    let element = alloc_json_node(vm, value)?;
    json_object_builder_put(vm, &[args[0], args[1], element])?;
    Ok(element)
}

pub(super) fn json_primitive_is_string(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(JValue::Int(i32::from(matches!(
        payload(vm, args[0]),
        Some(Native::Json(JsonVal::Str(_)))
    ))))
}

pub(super) fn json_content_or_null(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::Json(JsonVal::Null)) | None => Ok(JValue::Null),
        Some(Native::Json(value)) => {
            let content = jsonval_to_string(value);
            Ok(new_str(vm, &content))
        }
        _ => Err(npe(vm)),
    }
}

pub(super) fn json_array_init(vm: &mut Vm, args: &[JValue]) -> R {
    let values = coll_elems(vm, args[1])?
        .into_iter()
        .map(|value| match payload(vm, value) {
            Some(Native::Json(value)) => Ok(value.clone()),
            _ => Err(npe(vm)),
        })
        .collect::<Result<Vec<_>, _>>()?;
    require_payload!(mut vm, args[0] => native);
    *native = Native::Json(JsonVal::Array(values));
    Ok(JValue::Null)
}

pub(super) fn json_array_get(vm: &mut Vm, args: &[JValue]) -> R {
    let index = int_of(vm, args[1]);
    let value = match payload(vm, args[0]) {
        Some(Native::Json(JsonVal::Array(values))) if index >= 0 => {
            values.get(index as usize).cloned()
        }
        _ => None,
    }
    .ok_or_else(|| ioobe(vm, index))?;
    alloc_json_node(vm, value)
}

pub(super) fn json_array_size(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Json(JsonVal::Array(values)));
    Ok(JValue::Int(values.len() as i32))
}

pub(super) fn json_array_iterator(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Json(JsonVal::Array(values)));
    let values = values.clone();
    let mut nodes = Vec::with_capacity(values.len());
    for value in values {
        nodes.push(alloc_json_node(vm, value)?);
    }
    let list = list_alloc(vm, nodes)?;
    list_iterator(vm, &[list])
}

pub(super) fn json_object_values(vm: &mut Vm, args: &[JValue]) -> R {
    let values = match payload(vm, args[0]) {
        Some(Native::Json(JsonVal::Object(entries))) => entries
            .iter()
            .map(|(_, value)| value.clone())
            .collect::<Vec<_>>(),
        _ => return Err(npe(vm)),
    };
    let mut nodes = Vec::with_capacity(values.len());
    for value in values {
        nodes.push(alloc_json_node(vm, value)?);
    }
    list_alloc(vm, nodes)
}

/// Invokes a `Function1` with one argument (unit lambdas like
/// `JsonObjectBuilder.() -> Unit` compile to Function1).
pub(super) fn invoke_function1(vm: &mut Vm, f: JValue, arg: JValue) -> R {
    if f.is_null_ref() {
        return Ok(JValue::Null);
    }
    invoke_one(vm, f, arg)
}

/// `JsonArrayBuilder.<init>()`.
pub(super) fn json_array_builder_init(vm: &mut Vm, args: &[JValue]) -> R {
    initialize_receiver!(vm, args, Native::Json(JsonVal::Array(Vec::new())))
}

/// `JsonArrayBuilder.add(element)Z` — appends and always returns true.
pub(super) fn json_array_builder_add(vm: &mut Vm, args: &[JValue]) -> R {
    let element = match payload(vm, args[1]) {
        Some(Native::Json(value)) => value.clone(),
        _ => return Err(iae(vm, "JsonArrayBuilder value is not a JsonElement")),
    };
    require_payload!(mut vm, args[0] => Native::Json(JsonVal::Array(values)));
    values.push(element);
    Ok(JValue::Int(1))
}

/// `JsonArrayBuilder.build()`.
pub(super) fn json_array_builder_build(vm: &mut Vm, args: &[JValue]) -> R {
    let array = require_payload!(vm, args[0] => Native::Json(JsonVal::Array(values)) =>
        JsonVal::Array(values.clone()));
    alloc_json_node(vm, array)
}

/// `JsonElementBuildersKt.add(builder, String)Z`.
pub(super) fn json_array_add_string(vm: &mut Vm, args: &[JValue]) -> R {
    let value = jstr(vm, args[1])?;
    let node = alloc_json_node(vm, JsonVal::Str(value))?;
    json_array_builder_add(vm, &[args[0], node])?;
    Ok(JValue::Int(1))
}

/// `JsonElementBuildersKt.addAllStrings(builder, collection)Z`.
pub(super) fn json_array_add_all_strings(vm: &mut Vm, args: &[JValue]) -> R {
    let items = coll_elems(vm, args[1])?;
    for item in items {
        let value = jstr(vm, item)?;
        let node = alloc_json_node(vm, JsonVal::Str(value))?;
        json_array_builder_add(vm, &[args[0], node])?;
    }
    Ok(JValue::Int(1))
}

/// `JsonElementBuildersKt.addJsonObject(builder, block)Z`.
pub(super) fn json_array_add_json_object(vm: &mut Vm, args: &[JValue]) -> R {
    let builder = alloc(
        vm,
        "Lkotlinx/serialization/json/JsonObjectBuilder;",
        Native::Json(JsonVal::Object(Vec::new())),
    )?;
    invoke_function1(vm, args[1], builder)?;
    let object = json_object_builder_build(vm, &[builder])?;
    json_array_builder_add(vm, &[args[0], object])?;
    Ok(JValue::Int(1))
}

/// `JsonElementBuildersKt.putJsonObject(builder, key, block)`.
pub(super) fn json_builder_put_json_object(vm: &mut Vm, args: &[JValue]) -> R {
    let builder = alloc(
        vm,
        "Lkotlinx/serialization/json/JsonObjectBuilder;",
        Native::Json(JsonVal::Object(Vec::new())),
    )?;
    invoke_function1(vm, args[2], builder)?;
    let object = json_object_builder_build(vm, &[builder])?;
    json_object_builder_put(vm, &[args[0], args[1], object])?;
    Ok(object)
}

/// `JsonElementBuildersKt.putJsonArray(builder, key, block)`.
pub(super) fn json_builder_put_json_array(vm: &mut Vm, args: &[JValue]) -> R {
    let builder = alloc(
        vm,
        "Lkotlinx/serialization/json/JsonArrayBuilder;",
        Native::Json(JsonVal::Array(Vec::new())),
    )?;
    invoke_function1(vm, args[2], builder)?;
    let array = json_array_builder_build(vm, &[builder])?;
    json_object_builder_put(vm, &[args[0], args[1], array])?;
    Ok(array)
}

/// `JsonElementBuildersKt.put(builder, key, Boolean)`.
pub(super) fn json_builder_put_bool(vm: &mut Vm, args: &[JValue]) -> R {
    let element = alloc_json_node(vm, JsonVal::Bool(bool_of(vm, args[2])))?;
    json_object_builder_put(vm, &[args[0], args[1], element])?;
    Ok(element)
}

/// `JsonElementBuildersKt.put(builder, key, null)`.
pub(super) fn json_builder_put_null(vm: &mut Vm, args: &[JValue]) -> R {
    let element = alloc_json_node(vm, JsonVal::Null)?;
    json_object_builder_put(vm, &[args[0], args[1], element])?;
    Ok(element)
}

/// `JsonObject.size()`.
pub(super) fn json_object_size(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Json(JsonVal::Object(entries)));
    Ok(JValue::Int(entries.len() as i32))
}

/// `JsonObject.isEmpty()`.
pub(super) fn json_object_is_empty(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::Json(JsonVal::Object(entries))) => {
            Ok(JValue::Int(i32::from(entries.is_empty())))
        }
        _ => Err(npe(vm)),
    }
}

/// `JsonArray.isEmpty()`.
pub(super) fn json_array_is_empty(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Json(JsonVal::Array(values)));
    Ok(JValue::Int(i32::from(values.is_empty())))
}

/// `JsonObject.entrySet()` — a Set of Map.Entry backed by a HashMap.
pub(super) fn json_object_entry_set(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Json(JsonVal::Object(entries)));
    let entries = entries.clone();
    let mut map_entries = Vec::with_capacity(entries.len());
    for (key, value) in entries {
        map_entries.push((new_str(vm, &key), alloc_json_node(vm, value)?));
    }
    let map = alloc(vm, "Ljava/util/HashMap;", Native::Map(map_entries.clone()))?;
    let JValue::Obj(mid) = map else {
        return Err(npe(vm));
    };
    let mut items = Vec::with_capacity(map_entries.len());
    for idx in 0..map_entries.len() {
        items.push(alloc(
            vm,
            "Ljava/util/Map$Entry;",
            Native::MapEntry { map: mid, idx },
        )?);
    }
    alloc(vm, "Ljava/util/HashSet;", Native::Set(items))
}
