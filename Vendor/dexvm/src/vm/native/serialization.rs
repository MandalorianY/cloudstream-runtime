//! kotlinx.serialization host implementation: a small JSON parser producing
//! the `JsonElement` tree, plus the decoder / descriptor natives that the
//! extension's generated serializers (real dex bytecode, e.g. `Lg.deserialize`
//! and `Lg.serialize`) drive to decode and encode cached filter lists.
//!
//! The `JsonElement` tree is represented by [`JsonVal`]; each tree node is a
//! host object of class `JsonObject` / `JsonArray` / `JsonPrimitive` /
//! `JsonNull`. Decoding runs the *real* dex deserializers over a
//! `StreamingJsonDecoder` host object, so the result obeys the extension's
//! own serializer bytecode.

use super::*;

// ---------------------------------------------------------------------------
// JSON parsing
// ---------------------------------------------------------------------------

/// Parses a JSON document into a [`JsonVal`] tree.
pub(crate) fn parse_json(text: &str) -> Result<JsonVal, String> {
    parse_json_options(text, false, false)
}
fn parse_json_options(text: &str, lenient: bool, trailing_comma: bool) -> Result<JsonVal, String> {
    if text.len() > 8 * 1024 * 1024 {
        return Err("JSON size limit".into());
    }
    let mut p = Parser {
        b: text.as_bytes(),
        i: 0,
        lenient,
        trailing_comma,
        depth: 0,
        nodes: 0,
    };
    p.skip_ws();
    let v = p.value()?;
    p.skip_ws();
    if p.i < p.b.len() {
        return Err(format!("trailing data at byte {}", p.i));
    }
    Ok(v)
}

struct Parser<'a> {
    b: &'a [u8],
    i: usize,
    lenient: bool,
    trailing_comma: bool,
    depth: usize,
    nodes: usize,
}

impl<'a> Parser<'a> {
    fn skip_ws(&mut self) {
        while self.i < self.b.len() && matches!(self.b[self.i], b' ' | b'\t' | b'\n' | b'\r') {
            self.i += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.b.get(self.i).copied()
    }

    fn next(&mut self) -> Option<u8> {
        let c = self.peek();
        if c.is_some() {
            self.i += 1;
        }
        c
    }

    fn expect(&mut self, c: u8) -> Result<(), String> {
        match self.next() {
            Some(x) if x == c => Ok(()),
            other => Err(format!("expected {c:?} at byte {} got {other:?}", self.i)),
        }
    }

    fn value(&mut self) -> Result<JsonVal, String> {
        self.skip_ws();
        self.nodes += 1;
        if self.depth >= 128 || self.nodes > 100_000 {
            return Err("JSON structure limit".into());
        }
        self.depth += 1;
        let result = match self.peek() {
            Some(b'{') => self.object(),
            Some(b'[') => self.array(),
            Some(b'"') => self.string().map(JsonVal::Str),
            Some(_) if self.lenient => self.unquoted_value(),
            Some(b't') => self.literal("true").map(|_| JsonVal::Bool(true)),
            Some(b'f') => self.literal("false").map(|_| JsonVal::Bool(false)),
            Some(b'n') => self.literal("null").map(|_| JsonVal::Null),
            Some(c) if c == b'-' || c.is_ascii_digit() => self.number(),
            other => Err(format!("unexpected token {other:?} at byte {}", self.i)),
        };
        self.depth -= 1;
        result
    }
    fn unquoted(&mut self) -> Result<String, String> {
        let start = self.i;
        while let Some(byte) = self.peek() {
            if byte.is_ascii_whitespace()
                || matches!(byte, b'{' | b'}' | b'[' | b']' | b',' | b':' | b'"')
            {
                break;
            }
            self.i += 1;
        }
        if self.i == start {
            return Err(format!("expected token at byte {}", self.i));
        }
        std::str::from_utf8(&self.b[start..self.i])
            .map(str::to_owned)
            .map_err(|_| "invalid UTF-8 token".into())
    }
    fn unquoted_value(&mut self) -> Result<JsonVal, String> {
        let token = self.unquoted()?;
        Ok(match token.as_str() {
            "null" => JsonVal::Null,
            "true" => JsonVal::Bool(true),
            "false" => JsonVal::Bool(false),
            _ => {
                if let Ok(value) = token.parse::<i64>() {
                    JsonVal::Int(value)
                } else if let Ok(value) = token.parse::<f64>() {
                    if value.is_finite() {
                        JsonVal::Double(value)
                    } else {
                        JsonVal::Str(token)
                    }
                } else {
                    JsonVal::Str(token)
                }
            }
        })
    }

    fn literal(&mut self, lit: &str) -> Result<(), String> {
        if self.b[self.i..].starts_with(lit.as_bytes()) {
            self.i += lit.len();
            Ok(())
        } else {
            Err(format!("expected literal {lit:?} at byte {}", self.i))
        }
    }

    fn object(&mut self) -> Result<JsonVal, String> {
        self.expect(b'{')?;
        let mut out = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.i += 1;
            return Ok(JsonVal::Object(out));
        }
        loop {
            self.skip_ws();
            let k = if self.lenient && self.peek() != Some(b'"') {
                self.unquoted()?
            } else {
                self.string()?
            };
            self.skip_ws();
            self.expect(b':')?;
            let v = self.value()?;
            out.push((k, v));
            self.skip_ws();
            match self.next() {
                Some(b',') => {
                    self.skip_ws();
                    if self.trailing_comma && self.peek() == Some(b'}') {
                        self.i += 1;
                        break;
                    }
                    continue;
                }
                Some(b'}') => break,
                other => return Err(format!("expected , or }} at byte {} got {other:?}", self.i)),
            }
        }
        Ok(JsonVal::Object(out))
    }

    fn array(&mut self) -> Result<JsonVal, String> {
        self.expect(b'[')?;
        let mut out = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.i += 1;
            return Ok(JsonVal::Array(out));
        }
        loop {
            let v = self.value()?;
            out.push(v);
            self.skip_ws();
            match self.next() {
                Some(b',') => {
                    self.skip_ws();
                    if self.trailing_comma && self.peek() == Some(b']') {
                        self.i += 1;
                        break;
                    }
                    continue;
                }
                Some(b']') => break,
                other => return Err(format!("expected , or ] at byte {} got {other:?}", self.i)),
            }
        }
        Ok(JsonVal::Array(out))
    }

    fn string(&mut self) -> Result<String, String> {
        self.expect(b'"')?;
        let mut out = Vec::new();
        loop {
            let Some(c) = self.next() else {
                return Err("unterminated string".into());
            };
            match c {
                b'"' => break,
                b'\\' => {
                    let Some(e) = self.next() else {
                        return Err("unterminated escape".into());
                    };
                    match e {
                        b'"' => out.push(b'"'),
                        b'\\' => out.push(b'\\'),
                        b'/' => out.push(b'/'),
                        b'b' => out.push(0x08),
                        b'f' => out.push(0x0c),
                        b'n' => out.push(b'\n'),
                        b'r' => out.push(b'\r'),
                        b't' => out.push(b'\t'),
                        b'u' => {
                            let hex = self
                                .b
                                .get(self.i..self.i + 4)
                                .ok_or("truncated \\u escape")?;
                            let code = u16::from_str_radix(
                                std::str::from_utf8(hex).map_err(|_| "bad \\u escape")?,
                                16,
                            )
                            .map_err(|_| "bad \\u escape")?;
                            self.i += 4;
                            // encode the code point as UTF-8
                            let c = char::from_u32(u32::from(code)).unwrap_or('\u{fffd}');
                            let mut buf = [0u8; 4];
                            out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
                        }
                        other => return Err(format!("bad escape \\{other:?}")),
                    }
                }
                c if c < 0x20 => return Err(format!("control char in string at byte {}", self.i)),
                _ => out.push(c),
            }
        }
        String::from_utf8(out).map_err(|_| "string is not utf-8".to_string())
    }

    fn number(&mut self) -> Result<JsonVal, String> {
        let start = self.i;
        if self.peek() == Some(b'-') {
            self.i += 1;
        }
        while matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
            self.i += 1;
        }
        let mut is_float = false;
        if self.peek() == Some(b'.') {
            is_float = true;
            self.i += 1;
            while matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
                self.i += 1;
            }
        }
        if matches!(self.peek(), Some(b'e') | Some(b'E')) {
            is_float = true;
            self.i += 1;
            if matches!(self.peek(), Some(b'+') | Some(b'-')) {
                self.i += 1;
            }
            while matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
                self.i += 1;
            }
        }
        let text = std::str::from_utf8(&self.b[start..self.i]).map_err(|_| "bad number")?;
        if is_float {
            text.parse::<f64>()
                .map(JsonVal::Double)
                .map_err(|_| format!("bad number {text:?}"))
        } else {
            text.parse::<i64>()
                .map(JsonVal::Int)
                .map_err(|_| format!("bad number {text:?}"))
        }
    }
}

// ---------------------------------------------------------------------------
// element tree
// ---------------------------------------------------------------------------

fn json_node_class(v: &JsonVal) -> &'static str {
    match v {
        JsonVal::Object(_) => "Lkotlinx/serialization/json/JsonObject;",
        JsonVal::Array(_) => "Lkotlinx/serialization/json/JsonArray;",
        JsonVal::Null => "Lkotlinx/serialization/json/JsonNull;",
        _ => "Lkotlinx/serialization/json/JsonPrimitive;",
    }
}

fn summary_of(v: &JsonVal) -> String {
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

fn alloc_json_node(vm: &mut Vm, v: JsonVal) -> R {
    alloc(vm, json_node_class(&v), Native::Json(v))
}

fn jsonval_to_string(v: &JsonVal) -> String {
    match v {
        JsonVal::Str(s) => s.clone(),
        JsonVal::Int(i) => i.to_string(),
        JsonVal::Double(d) => d.to_string(),
        JsonVal::Bool(b) => b.to_string(),
        JsonVal::Null | JsonVal::Object(_) | JsonVal::Array(_) => String::new(),
    }
}

fn jsonval_to_json(v: &JsonVal) -> String {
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

fn json_parse_to_element(vm: &mut Vm, args: &[JValue]) -> R {
    let text = jstr(vm, args[1])?;
    let value = parse_for_json(vm, args[0], &text)?;
    alloc_json_node(vm, value)
}

fn json_primitive_content(vm: &mut Vm, args: &[JValue]) -> R {
    let content = require_payload!(vm, args[0] => Native::Json(value) => jsonval_to_string(value));
    Ok(new_str(vm, &content))
}

fn json_element_get_primitive(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::Json(
            JsonVal::Str(_) | JsonVal::Int(_) | JsonVal::Double(_) | JsonVal::Bool(_),
        )) => Ok(args[0]),
        _ => Err(iae(vm, "JsonElement is not a JsonPrimitive")),
    }
}

fn json_element_get_array(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::Json(JsonVal::Array(_))) => Ok(args[0]),
        _ => Err(iae(vm, "JsonElement is not a JsonArray")),
    }
}

fn json_element_get_object(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::Json(JsonVal::Object(_))) => Ok(args[0]),
        _ => Err(iae(vm, "JsonElement is not a JsonObject")),
    }
}

fn json_object_get(vm: &mut Vm, args: &[JValue]) -> R {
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

fn json_object_init(vm: &mut Vm, args: &[JValue]) -> R {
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

fn json_object_contains_key(vm: &mut Vm, args: &[JValue]) -> R {
    let key = jstr(vm, args[1])?;
    let found = match payload(vm, args[0]) {
        Some(Native::Json(JsonVal::Object(entries))) => {
            entries.iter().any(|(name, _)| name == &key)
        }
        _ => return Err(npe(vm)),
    };
    Ok(JValue::Int(i32::from(found)))
}

fn json_object_builder_init(vm: &mut Vm, args: &[JValue]) -> R {
    initialize_receiver!(vm, args, Native::Json(JsonVal::Object(Vec::new())))
}

fn json_object_builder_build(vm: &mut Vm, args: &[JValue]) -> R {
    let object = require_payload!(vm, args[0] => Native::Json(JsonVal::Object(entries)) =>
        JsonVal::Object(entries.clone()));
    alloc_json_node(vm, object)
}

fn json_object_builder_put(vm: &mut Vm, args: &[JValue]) -> R {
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

fn json_builder_put_string(vm: &mut Vm, args: &[JValue]) -> R {
    let value = jstr(vm, args[2])?;
    let element = alloc_json_node(vm, JsonVal::Str(value))?;
    json_object_builder_put(vm, &[args[0], args[1], element])?;
    Ok(element)
}

fn json_builder_put_number(vm: &mut Vm, args: &[JValue]) -> R {
    let text = to_string_of(vm, args[2])?;
    let value = text
        .parse::<i64>()
        .map(JsonVal::Int)
        .unwrap_or_else(|_| JsonVal::Double(text.parse().unwrap_or(0.0)));
    let element = alloc_json_node(vm, value)?;
    json_object_builder_put(vm, &[args[0], args[1], element])?;
    Ok(element)
}

fn json_primitive_is_string(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(JValue::Int(i32::from(matches!(
        payload(vm, args[0]),
        Some(Native::Json(JsonVal::Str(_)))
    ))))
}

fn json_content_or_null(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::Json(JsonVal::Null)) | None => Ok(JValue::Null),
        Some(Native::Json(value)) => {
            let content = jsonval_to_string(value);
            Ok(new_str(vm, &content))
        }
        _ => Err(npe(vm)),
    }
}

fn json_array_init(vm: &mut Vm, args: &[JValue]) -> R {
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

fn json_array_get(vm: &mut Vm, args: &[JValue]) -> R {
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

fn json_array_size(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Json(JsonVal::Array(values)));
    Ok(JValue::Int(values.len() as i32))
}

fn json_array_iterator(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Json(JsonVal::Array(values)));
    let values = values.clone();
    let mut nodes = Vec::with_capacity(values.len());
    for value in values {
        nodes.push(alloc_json_node(vm, value)?);
    }
    let list = list_alloc(vm, nodes)?;
    list_iterator(vm, &[list])
}

fn json_object_values(vm: &mut Vm, args: &[JValue]) -> R {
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

fn descriptor_push_annotation(vm: &mut Vm, args: &[JValue]) -> R {
    // Capture the annotation object (e.g. @ProtoNumber(n)) on the most
    // recently added element — the protobuf decoder reads these to map wire
    // field numbers back to descriptor indexes.
    let anno = args.get(1).copied().unwrap_or(JValue::Null);
    if let Some(Native::SerialDescriptor {
        element_annotations,
        ..
    }) = payload_mut(vm, args[0])
    {
        if let Some(last) = element_annotations.last_mut() {
            last.push(anno);
        }
    }
    Ok(JValue::Null)
}

fn object_members(vm: &Vm, element: JValue) -> &[(String, JsonVal)] {
    match payload(vm, element) {
        Some(Native::Json(JsonVal::Object(m))) => m,
        _ => &[],
    }
}

fn member_by_index(vm: &Vm, element: JValue, descriptor: JValue, index: i32) -> Option<&JsonVal> {
    let Native::SerialDescriptor { elements, .. } = payload(vm, descriptor)? else {
        return None;
    };
    let name = elements.get(index as usize)?;
    object_members(vm, element)
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value)
}

// ---------------------------------------------------------------------------
// serializer dispatch
// ---------------------------------------------------------------------------

/// Invokes `deserializer.deserialize(decoder)` (interface dispatch into real
/// dex bytecode where the serializer is a dex class).
pub(crate) fn invoke_deserialize(vm: &mut Vm, serializer: JValue, decoder: JValue) -> R {
    if vm.trace_enabled {
        eprintln!("DEXVM_TRACE native invoke_deserialize");
    }
    let JValue::Obj(_) = serializer else {
        return Err(nat_fatal(JvmError::Resolution(
            "deserialize: null serializer".into(),
        )));
    };
    vm.invoke_instance_slice(
        InvokeKind::Interface,
        serializer,
        "deserialize",
        "(Lkotlinx/serialization/encoding/Decoder;)Ljava/lang/Object;",
        &[decoder],
    )
    .map_err(nat_fatal)
}

/// Invokes the extension's generated `serializer.serialize(encoder, value)`.
fn invoke_serialize(
    vm: &mut Vm,
    serializer: JValue,
    encoder: JValue,
    value: JValue,
) -> Result<(), NatErr> {
    let JValue::Obj(_) = serializer else {
        return Err(nat_fatal(JvmError::Resolution(
            "serialize: null serializer".into(),
        )));
    };
    vm.invoke_instance_slice(
        InvokeKind::Interface,
        serializer,
        "serialize",
        "(Lkotlinx/serialization/encoding/Encoder;Ljava/lang/Object;)V",
        &[encoder, value],
    )
    .map_err(nat_fatal)?;
    Ok(())
}

fn json_decoder(vm: &mut Vm, element: JValue, module: Option<JValue>) -> R {
    alloc(
        vm,
        "Lkotlinx/serialization/json/internal/StreamingJsonDecoder;",
        Native::JsonDecoder {
            element,
            members: None,
            index: 0,
            module,
        },
    )
}

fn parse_for_json(vm: &mut Vm, json: JValue, text: &str) -> Result<JsonVal, NatErr> {
    let (lenient, trailing) = match payload(vm, json) {
        Some(Native::JsonWithModule {
            lenient,
            trailing_comma,
            ..
        }) => (*lenient, *trailing_comma),
        _ => (false, false),
    };
    let parsed = if !lenient && !trailing {
        parse_json(text)
    } else {
        parse_json_options(text, lenient, trailing)
    };
    parsed.map_err(|error| {
        NatErr::Throw(vm.throwable_of(
            "Lkotlinx/serialization/json/internal/JsonDecodingException;",
            &error,
        ))
    })
}
/// SerializersModule attached to a Json object, if any.
fn json_module_of(vm: &Vm, json: JValue) -> Option<JValue> {
    match payload(vm, json) {
        Some(Native::JsonWithModule { module, .. }) if !module.is_null_ref() => Some(*module),
        _ => None,
    }
}

/// Runs a serializer over an element tree: `JsonElementSerializer` returns
/// the element itself; `ArrayListSerializer` decodes each array item through
/// its child serializer.
fn run_serializer(vm: &mut Vm, serializer: JValue, element: JValue, module: Option<JValue>) -> R {
    let child = match payload(vm, serializer) {
        Some(Native::JsonElementSerializer) => return Ok(element),
        Some(Native::PrimitiveSerializer(kind)) => {
            return decode_primitive(vm, *kind, element);
        }
        Some(Native::ArrayListSerializer { child }) => *child,
        Some(Native::LinkedHashMapSerializer { value, .. }) => {
            return decode_map(vm, serializer, element, module, *value);
        }
        _ => {
            if let JValue::Obj(_) = serializer {
                let dec = json_decoder(vm, element, module)?;
                return invoke_deserialize(vm, serializer, dec);
            }
            let desc = match serializer {
                JValue::Obj(o) => vm.arena.objects[o as usize].class.to_string(),
                _ => String::new(),
            };
            return Err(nat_fatal(JvmError::Resolution(format!(
                "decode: unsupported serializer class {desc}"
            ))));
        }
    };
    let items = match payload(vm, element) {
        Some(Native::Json(JsonVal::Array(items))) => items.clone(),
        _ => Vec::new(),
    };
    if vm.trace_enabled {
        let cls: &str = match payload(vm, element) {
            Some(Native::Json(JsonVal::Array(_))) => "array",
            Some(Native::Json(JsonVal::Object(_))) => "object",
            Some(Native::Json(_)) => "scalar",
            _ => "none",
        };
        eprintln!(
            "DEXVM_TRACE run_serializer array-branch element={cls} items={}",
            items.len()
        );
    }
    let mut out = Vec::with_capacity(items.len());
    for item in &items {
        let node = alloc_json_node(vm, item.clone())?;
        let dec = json_decoder(vm, node, module)?;
        out.push(invoke_deserialize(vm, child, dec)?);
    }
    alloc(vm, "Ljava/util/ArrayList;", Native::List(out))
}

fn json_encoder(vm: &mut Vm) -> R {
    alloc(
        vm,
        "Lkotlinx/serialization/json/internal/StreamingJsonEncoder;",
        Native::JsonEncoder {
            value: None,
            elements: Vec::new(),
        },
    )
}

/// Encodes a value using either a host serializer marker or the extension's
/// generated serializer bytecode.
fn run_serializer_encode(
    vm: &mut Vm,
    serializer: JValue,
    value: JValue,
) -> Result<JsonVal, NatErr> {
    match payload(vm, serializer) {
        Some(Native::JsonElementSerializer) => {
            return match payload(vm, value) {
                Some(Native::Json(value)) => Ok(value.clone()),
                _ => Err(iae(vm, "JsonElement serializer expects JsonElement")),
            };
        }
        Some(Native::PrimitiveSerializer(kind)) => {
            return Ok(match kind {
                PrimitiveSerializerKind::Boolean => JsonVal::Bool(bool_of(vm, value)),
                PrimitiveSerializerKind::String => JsonVal::Str(jstr(vm, value)?),
                PrimitiveSerializerKind::Int => i32::read(vm, value).encode(),
                PrimitiveSerializerKind::Long => i64::read(vm, value).encode(),
                PrimitiveSerializerKind::Float => f32::read(vm, value).encode(),
                PrimitiveSerializerKind::Double => f64::read(vm, value).encode(),
            });
        }
        Some(Native::ArrayListSerializer { child }) => {
            let child = *child;
            let values = coll_elems(vm, value)?;
            let mut encoded = Vec::with_capacity(values.len());
            for value in values {
                encoded.push(run_serializer_encode(vm, child, value)?);
            }
            return Ok(JsonVal::Array(encoded));
        }
        _ => {}
    }

    let encoder = json_encoder(vm)?;
    invoke_serialize(vm, serializer, encoder, value)?;
    match payload(vm, encoder) {
        Some(Native::JsonEncoder {
            value: Some(value), ..
        }) => Ok(value.clone()),
        _ => Err(nat_fatal(JvmError::Resolution(
            "serializer produced no JSON value".into(),
        ))),
    }
}

// ---------------------------------------------------------------------------
// Json / Okio entry points
// ---------------------------------------------------------------------------

/// `Json.decodeFromJsonElement(strategy, element)`.
pub(crate) fn json_decode_from_json_element(vm: &mut Vm, args: &[JValue]) -> R {
    let module = json_module_of(vm, args[0]);
    run_serializer(vm, args[1], args[2], module)
}

/// `Json.decodeFromString(strategy, text)`.
pub(crate) fn json_decode_from_string(vm: &mut Vm, args: &[JValue]) -> R {
    if vm.trace_enabled {
        eprintln!("DEXVM_TRACE native json_decode_from_string");
    }
    let text = jstr(vm, args[2])?;
    decode_document(vm, args, &text, json_module_of(vm, args[0]))
}

fn decode_document(vm: &mut Vm, args: &[JValue], text: &str, module: Option<JValue>) -> R {
    let val = parse_for_json(vm, args[0], text)?;
    let node = alloc_json_node(vm, val)?;
    run_serializer(vm, args[1], node, module)
}

/// `Json.encodeToString(strategy, value)`.
pub(crate) fn json_encode_to_string(vm: &mut Vm, args: &[JValue]) -> R {
    let value = run_serializer_encode(vm, args[1], args[2])?;
    Ok(new_str(vm, &jsonval_to_json(&value)))
}

/// `Json.encodeToJsonElement(strategy, value)`.
pub(crate) fn json_encode_to_json_element(vm: &mut Vm, args: &[JValue]) -> R {
    let value = run_serializer_encode(vm, args[1], args[2])?;
    alloc_json_node(vm, value)
}

/// `OkioStreamsKt.decodeFromBufferedSource(json, strategy, source)` — reads
/// the buffered source to the end and decodes it.
pub(crate) fn okio_decode_from_buffered_source(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[2] => Native::OkioBuf { bytes, pos });
    let window = ByteWindow::remaining(bytes, *pos);
    decode_document(
        vm,
        args,
        &String::from_utf8_lossy(window.slice()),
        json_module_of(vm, args[0]),
    )
}

/// `OkioStreamsKt.encodeToBufferedSink(json, strategy, value, sink)`.
pub(crate) fn okio_encode_to_buffered_sink(vm: &mut Vm, args: &[JValue]) -> R {
    let value = run_serializer_encode(vm, args[1], args[2])?;
    let text = jsonval_to_json(&value);
    if !matches!(payload(vm, args[3]), Some(Native::OkioSink { .. })) {
        return Err(npe(vm));
    }
    append_bytes_bounded(vm, args[3], text.as_bytes())
}

/// `JsonElement$Companion.serializer()` — the JsonElement serializer marker.
pub(crate) fn json_element_companion_serializer(vm: &mut Vm, _args: &[JValue]) -> R {
    // KSerializer (not DeserializationStrategy) so guest `check-cast` to
    // SerializationStrategy succeeds: KSerializer implements both.
    alloc(
        vm,
        "Lkotlinx/serialization/KSerializer;",
        Native::JsonElementSerializer,
    )
}

/// Lazy materializer for the `JsonElement.Companion` static field.
pub(crate) fn lazy_json_element_companion(vm: &mut Vm) -> JValue {
    opaque_object(vm, "Lkotlinx/serialization/json/JsonElement$Companion;").unwrap_or(JValue::Null)
}

pub(crate) fn lazy_json_default(vm: &mut Vm) -> JValue {
    opaque_object(vm, "Lkotlinx/serialization/json/Json$Default;").unwrap_or(JValue::Null)
}

/// Lazy materializer for the `JsonObject.Companion` static field.
pub(crate) fn lazy_json_object_companion(vm: &mut Vm) -> JValue {
    opaque_object(vm, "Lkotlinx/serialization/json/JsonObject$Companion;").unwrap_or(JValue::Null)
}

// ---------------------------------------------------------------------------
// StreamingJsonDecoder (Decoder / CompositeDecoder)
// ---------------------------------------------------------------------------

/// `Decoder.beginStructure(descriptor)` — the host decoder is reused across
/// nesting levels, like kotlinx's StreamingJsonDecoder.
pub(crate) fn dec_begin_structure(vm: &mut Vm, args: &[JValue]) -> R {
    if vm.trace_enabled {
        eprintln!("DEXVM_TRACE native dec_begin_structure");
    }
    let _ = vm;
    Ok(args[0])
}

/// `CompositeDecoder.decodeSequentially()` — always sequential; the
/// generated serializers then walk elements by descriptor index.
pub(crate) fn dec_decode_sequentially(vm: &mut Vm, _args: &[JValue]) -> R {
    if vm.trace_enabled {
        eprintln!("DEXVM_TRACE native dec_decode_sequentially");
    }
    Ok(JValue::Int(1))
}

/// `CompositeDecoder.decodeElementIndex(descriptor)` — walks the object
/// members in order, returning descriptor indexes of matching keys, or -1
/// when exhausted (non-sequential fallback; unused in the sequential path).
pub(crate) fn dec_decode_element_index(vm: &mut Vm, args: &[JValue]) -> R {
    if vm.trace_enabled {
        eprintln!("DEXVM_TRACE native dec_decode_element_index");
    }
    require_payload!(vm, args[0] => Native::JsonDecoder { element, index, .. });
    let members = object_members(vm, *element);
    let Some(Native::SerialDescriptor { elements, .. }) = payload(vm, args[1]) else {
        return Ok(JValue::Int(-1));
    };
    let next = members
        .iter()
        .zip(elements)
        .enumerate()
        .skip(*index as usize)
        .find(|(_, ((key, _), name))| key == *name);
    if let Some((i, _)) = next {
        require_payload!(mut vm, args[0] => Native::JsonDecoder { index, .. });
        *index = (i + 1) as i32;
        return Ok(JValue::Int(i as i32));
    }
    Ok(JValue::Int(-1))
}

/// `CompositeDecoder.decodeStringElement(descriptor, index)`.
pub(crate) fn dec_decode_string_element(vm: &mut Vm, args: &[JValue]) -> R {
    if vm.trace_enabled {
        eprintln!("DEXVM_TRACE native dec_decode_string_element");
    }
    let element = require_payload!(vm, args[0] => Native::JsonDecoder { element, .. } => *element);
    let index = int_of(vm, args[2]);
    let s = member_by_index(vm, element, args[1], index)
        .map(jsonval_to_string)
        .unwrap_or_default();
    Ok(new_str(vm, &s))
}

fn member_primitive<'a>(vm: &'a Vm, args: &[JValue]) -> Option<&'a JsonVal> {
    let element = match payload(vm, args[0]) {
        Some(Native::JsonDecoder { element, .. }) => *element,
        _ => return None,
    };
    let index = int_of(vm, args[2]);
    member_by_index(vm, element, args[1], index)
}

/// `CompositeDecoder.decodeIntElement(descriptor, index)`.
pub(crate) fn dec_decode_int_element(vm: &mut Vm, args: &[JValue]) -> R {
    if vm.trace_enabled {
        eprintln!("DEXVM_TRACE native dec_decode_int_element");
    }
    decode_integral_member::<i32>(vm, args)
}

fn decode_integral_member<T: JsonNumber>(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(member_primitive(vm, args)
        .and_then(|v| T::convert(v, NumberMode::Member))
        .unwrap_or_default()
        .register())
}

fn decode_float(vm: &mut Vm, value: Option<f64>) -> R {
    value
        .map(|v| JValue::Float(v as f32))
        .ok_or_else(|| iae(vm, "Invalid float value"))
}

fn decode_double(vm: &mut Vm, value: Option<f64>) -> R {
    value
        .map(JValue::Double)
        .ok_or_else(|| iae(vm, "Invalid double value"))
}

/// Converts a JSON number or numeric string to a decimal value.
fn decimal_value(value: &JsonVal) -> Option<f64> {
    match value {
        JsonVal::Int(value) => Some(*value as f64),
        JsonVal::Double(value) => Some(*value),
        JsonVal::Str(value) => value.parse().ok(),
        _ => None,
    }
}

/// `CompositeDecoder.decodeFloatElement(descriptor, index)`.
pub(crate) fn dec_decode_float_element(vm: &mut Vm, args: &[JValue]) -> R {
    decode_float(vm, member_primitive(vm, args).and_then(decimal_value))
}

/// `CompositeDecoder.decodeDoubleElement(descriptor, index)`.
pub(crate) fn dec_decode_double_element(vm: &mut Vm, args: &[JValue]) -> R {
    decode_double(vm, member_primitive(vm, args).and_then(decimal_value))
}

/// `CompositeDecoder.decodeBooleanElement(descriptor, index)`.
pub(crate) fn dec_decode_bool_element(vm: &mut Vm, args: &[JValue]) -> R {
    let v = member_primitive(vm, args).unwrap_or(&JsonVal::Bool(false));
    Ok(JValue::Int(match v {
        JsonVal::Bool(b) => i32::from(*b),
        JsonVal::Str(s) => i32::from(!matches!(s.as_str(), "false" | "0" | "")),
        _ => 0,
    }))
}

/// `CompositeDecoder.decodeCollectionSize(descriptor)`.
pub(crate) fn dec_decode_collection_size(vm: &mut Vm, args: &[JValue]) -> R {
    let element = require_payload!(vm, args[0] => Native::JsonDecoder { element, .. } => *element);
    let n = match payload(vm, element) {
        Some(Native::Json(JsonVal::Array(items))) => items.len(),
        _ => 0,
    };
    Ok(JValue::Int(n as i32))
}

fn decode_member(vm: &mut Vm, args: &[JValue], nullable: bool) -> R {
    require_payload!(vm, args[0] => Native::JsonDecoder { element, module, .. });
    let module = *module;
    let index = int_of(vm, args[2]);
    let Some(child) = member_by_index(vm, *element, args[1], index).cloned() else {
        return Ok(JValue::Null);
    };
    if nullable && matches!(child, JsonVal::Null) {
        return Ok(JValue::Null);
    }
    if vm.trace_enabled {
        eprintln!(
            "DEXVM_TRACE decodeSerializableElement idx={index} child={:?}",
            summary_of(&child)
        );
    }
    let node = alloc_json_node(vm, child)?;
    run_serializer(vm, args[3], node, module)
}

/// `CompositeDecoder.decodeSerializableElement(descriptor, index, serializer,
/// previous)`.
pub(crate) fn dec_decode_serializable_element(vm: &mut Vm, args: &[JValue]) -> R {
    decode_member(vm, args, false)
}

/// `CompositeDecoder.decodeNullableSerializableElement(...)` — null members
/// decode to null, otherwise forwards to the non-null path.
pub(crate) fn dec_decode_nullable_serializable_element(vm: &mut Vm, args: &[JValue]) -> R {
    decode_member(vm, args, true)
}

/// `CompositeDecoder.endStructure(descriptor)`.
pub(crate) fn dec_end_structure(vm: &mut Vm, _args: &[JValue]) -> R {
    if vm.trace_enabled {
        eprintln!("DEXVM_TRACE native dec_end_structure");
    }
    Ok(JValue::Null)
}

/// `CompositeDecoder.decodeJsonElement()` (Decoder extension) — returns the
/// element currently being decoded.
pub(crate) fn dec_decode_json_element(vm: &mut Vm, args: &[JValue]) -> R {
    if vm.trace_enabled {
        eprintln!("DEXVM_TRACE native dec_decode_json_element");
    }
    let element = require_payload!(vm, args[0] => Native::JsonDecoder { element, .. } => *element);
    Ok(element)
}

fn decoder_value(vm: &mut Vm, receiver: JValue) -> Result<Option<&JsonVal>, NatErr> {
    require_payload!(vm, receiver => Native::JsonDecoder { element, .. });
    Ok(match payload(vm, *element) {
        Some(Native::Json(value)) => Some(value),
        _ => None,
    })
}

pub(crate) fn dec_decode_int(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(JValue::Int(match decoder_value(vm, args[0])? {
        Some(JsonVal::Int(i)) => *i as i32,
        Some(JsonVal::Double(d)) => *d as i32,
        Some(JsonVal::Bool(b)) => i32::from(*b),
        _ => 0,
    }))
}

// ---------------------------------------------------------------------------
// StreamingJsonEncoder (Encoder / CompositeEncoder)
// ---------------------------------------------------------------------------

pub(crate) fn enc_begin_structure(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::JsonEncoder { value, elements });
    *value = None;
    elements.clear();
    Ok(args[0])
}

fn descriptor_element_name(vm: &Vm, descriptor: JValue, index: i32) -> String {
    match payload(vm, descriptor) {
        Some(Native::SerialDescriptor { elements, .. }) => elements
            .get(index as usize)
            .cloned()
            .unwrap_or_else(|| index.to_string()),
        _ => index.to_string(),
    }
}

fn encoder_push_member(vm: &mut Vm, args: &[JValue], value: JsonVal) -> R {
    let name = descriptor_element_name(vm, args[1], int_of(vm, args[2]));
    require_payload!(mut vm, args[0] => Native::JsonEncoder { elements, .. });
    elements.push((name, value));
    Ok(JValue::Null)
}

pub(crate) fn enc_encode_serializable_element(vm: &mut Vm, args: &[JValue]) -> R {
    let value = run_serializer_encode(vm, args[3], args[4])?;
    encoder_push_member(vm, args, value)
}

pub(crate) fn enc_encode_nullable_serializable_element(vm: &mut Vm, args: &[JValue]) -> R {
    if args[4].is_null_ref() {
        return encoder_push_member(vm, args, JsonVal::Null);
    }
    enc_encode_serializable_element(vm, args)
}

fn encoder_set_value(vm: &mut Vm, encoder: JValue, value: JsonVal) -> R {
    require_payload!(mut vm, encoder => Native::JsonEncoder { value: slot, .. });
    *slot = Some(value);
    Ok(JValue::Null)
}

fn encode_number<T: JsonNumber>(vm: &mut Vm, args: &[JValue]) -> R {
    encoder_set_value(vm, args[0], T::read(vm, args[1]).encode())
}

fn encode_number_member<T: JsonNumber>(vm: &mut Vm, args: &[JValue]) -> R {
    encoder_push_member(vm, args, T::read(vm, args[3]).encode())
}

/// The nullable wrapper only changes null handling at call sites in the
/// generated serializer, so retaining the underlying serializer is enough.
pub(crate) fn builtin_get_nullable(_vm: &mut Vm, args: &[JValue]) -> R {
    Ok(args[0])
}

pub(crate) fn lazy_primitive_serializer(
    vm: &mut Vm,
    desc: &str,
    kind: PrimitiveSerializerKind,
) -> JValue {
    alloc(vm, desc, Native::PrimitiveSerializer(kind)).unwrap_or(JValue::Null)
}

pub(crate) fn lazy_json_element_serializer(vm: &mut Vm) -> JValue {
    alloc(
        vm,
        "Lkotlinx/serialization/json/JsonElementSerializer;",
        Native::JsonElementSerializer,
    )
    .expect("JsonElementSerializer singleton")
}

// ---------------------------------------------------------------------------
// descriptors
// ---------------------------------------------------------------------------

/// `PluginGeneratedSerialDescriptor.<init>(serialName, previous, count)`.
pub(crate) fn descriptor_init(vm: &mut Vm, args: &[JValue]) -> R {
    let name = jstr(vm, args[1]).unwrap_or_default();
    let desc = descriptor_payload(name);
    require_payload!(mut vm, args[0] => n);
    *n = desc;
    Ok(JValue::Null)
}

/// `PluginGeneratedSerialDescriptor.addElement(name, isInline)`.
pub(crate) fn descriptor_add_element(vm: &mut Vm, args: &[JValue]) -> R {
    let name = jstr(vm, args[1]).unwrap_or_default();
    require_payload!(mut vm, args[0] => Native::SerialDescriptor { elements, element_annotations, .. });
    elements.push(name);
    // Keep the parallel per-element annotation list in sync so a following
    // `pushAnnotation` lands on this element.
    element_annotations.push(Vec::new());
    Ok(JValue::Null)
}

/// `getElementName(descriptor, index)`.
pub(crate) fn descriptor_get_element_name(vm: &mut Vm, args: &[JValue]) -> R {
    let index = int_of(vm, args[1]);
    let name = match payload(vm, args[0]) {
        Some(Native::SerialDescriptor { elements, .. }) => {
            elements.get(index as usize).cloned().unwrap_or_default()
        }
        _ => String::new(),
    };
    Ok(new_str(vm, &name))
}

/// `getElementsCount(descriptor)`.
pub(crate) fn descriptor_get_elements_count(vm: &mut Vm, args: &[JValue]) -> R {
    let n = match payload(vm, args[0]) {
        Some(Native::SerialDescriptor { elements, .. }) => elements.len(),
        _ => 0,
    };
    Ok(JValue::Int(n as i32))
}

/// `getSerialName(descriptor)`.
pub(crate) fn descriptor_get_serial_name(vm: &mut Vm, args: &[JValue]) -> R {
    let name = match payload(vm, args[0]) {
        Some(Native::SerialDescriptor { name, .. }) => name.clone(),
        _ => String::new(),
    };
    Ok(new_str(vm, &name))
}

// ---------------------------------------------------------------------------
// ArrayListSerializer
// ---------------------------------------------------------------------------

/// `ArrayListSerializer.<init>(elementSerializer)`.
pub(crate) fn array_list_serializer_init(vm: &mut Vm, args: &[JValue]) -> R {
    let child = args[1];
    require_payload!(mut vm, args[0] => n);
    *n = Native::ArrayListSerializer { child };
    Ok(JValue::Null)
}

/// `ArrayListSerializer.deserialize(decoder)` — decodes the array currently
/// under the decoder.
pub(crate) fn array_list_serializer_deserialize(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[1]) {
        Some(Native::JsonDecoder {
            element, module, ..
        }) => run_serializer(vm, args[0], *element, *module),
        // protobuf: consume the repeated field's consecutive wire entries.
        #[cfg(feature = "proto")]
        Some(Native::ProtoDecoder { .. }) => {
            let child =
                require_payload!(vm, args[0] => Native::ArrayListSerializer { child } => *child);
            crate::vm::native::proto::proto_list_deserialize(vm, args[1], child)
        }
        _ => Err(npe(vm)),
    }
}

// ---------------------------------------------------------------------------
// serializer construction / JsonElement builders
// ---------------------------------------------------------------------------

/// Shared no-op `<init>` for serializer shim classes that only carry the
/// serializer object around (the real dex bytecode drives the encode/decode).
fn serializer_opaque_init(vm: &mut Vm, args: &[JValue]) -> R {
    initialize_receiver!(vm, args, Native::Opaque)
}

/// `JsonObject$Companion.serializer()` / `JsonArray$Companion.serializer()`
/// — the JsonElement serializer marker (decode/encode return the tree node).
fn json_element_serializer_marker(vm: &mut Vm, _args: &[JValue]) -> R {
    // KSerializer implements both SerializationStrategy and
    // DeserializationStrategy, matching real kotlinx objects.
    alloc(
        vm,
        "Lkotlinx/serialization/KSerializer;",
        Native::JsonElementSerializer,
    )
}

/// `JsonNames.names()` — annotation alternatives; none by default.
fn json_names_names(vm: &mut Vm, _args: &[JValue]) -> R {
    alloc_empty_arr(vm, "Ljava/lang/String;")
}

/// `BinaryFormat.getSerializersModule()` — the module is opaque.
fn serializers_module_alloc(_vm: &mut Vm, _args: &[JValue]) -> R {
    alloc(
        _vm,
        "Lkotlinx/serialization/modules/SerializersModule;",
        Native::Opaque,
    )
}

/// `Json.getSerializersModule()` — returns the module carried by Json, if any.
fn json_get_serializers_module(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::JsonWithModule { module, .. }) if !module.is_null_ref() => Ok(*module),
        _ => opaque_object(vm, "Lkotlinx/serialization/modules/SerializersModule;"),
    }
}

/// `SerializersModuleBuilder.<init>()` — starts an empty registry.
fn serializers_module_builder_init(vm: &mut Vm, args: &[JValue]) -> R {
    initialize_receiver!(vm, args, Native::SerializersModule { polys: Vec::new() })
}

/// `PolymorphicModuleBuilder.<init>(base, serializer)` — opens one
/// polymorphic base registration.
fn polymorphic_module_builder_init(vm: &mut Vm, args: &[JValue]) -> R {
    initialize_receiver!(
        vm,
        args,
        Native::SerializersModule {
            polys: vec![(args[1], Vec::new(), None)],
        }
    )
}

/// `PolymorphicModuleBuilder.subclass(kclass, serializer)` — registers a
/// subtype on the currently open base.
fn polymorphic_module_builder_subclass(vm: &mut Vm, args: &[JValue]) -> R {
    let this = receiver_id(vm, args)?;
    require_payload!(mut vm, JValue::Obj(this) => Native::SerializersModule { polys });
    let Some((_, subs, _)) = polys.last_mut() else {
        return Err(npe(vm));
    };
    subs.push((args[1], args[2]));
    Ok(JValue::Null)
}

/// `PolymorphicModuleBuilder.defaultDeserializer(lambda)` — fallback for
/// unknown discriminator values.
fn polymorphic_module_builder_default_deserializer(vm: &mut Vm, args: &[JValue]) -> R {
    let this = receiver_id(vm, args)?;
    require_payload!(mut vm, JValue::Obj(this) => Native::SerializersModule { polys });
    let Some((_, _, slot)) = polys.last_mut() else {
        return Err(npe(vm));
    };
    *slot = Some(args[1]);
    Ok(JValue::Null)
}

/// `PolymorphicModuleBuilder.buildTo(builder)` — merges the registration
/// into the SerializersModuleBuilder.
fn polymorphic_module_builder_build_to(vm: &mut Vm, args: &[JValue]) -> R {
    let polys = match payload(vm, args[0]) {
        Some(Native::SerializersModule { polys }) => polys.clone(),
        _ => Vec::new(),
    };
    require_payload!(mut vm, args[1] => Native::SerializersModule { polys: target });
    target.extend(polys);
    Ok(JValue::Null)
}

/// `SerializersModuleBuilder.build()` — yields the completed module.
fn serializers_module_builder_build(vm: &mut Vm, args: &[JValue]) -> R {
    let polys = match payload(vm, args[0]) {
        Some(Native::SerializersModule { polys }) => polys.clone(),
        _ => Vec::new(),
    };
    alloc(
        vm,
        "Lkotlinx/serialization/modules/SerializersModule;",
        Native::SerializersModule { polys },
    )
}

/// `SerializersModuleKt.plus(a, b)` — folds the second module into the first.
fn serializers_module_plus(vm: &mut Vm, args: &[JValue]) -> R {
    let mut polys = match payload(vm, args[0]) {
        Some(Native::SerializersModule { polys }) => polys.clone(),
        _ => Vec::new(),
    };
    if let Some(Native::SerializersModule { polys: more }) = payload(vm, args[1]) {
        polys.extend(more.clone());
    }
    alloc(
        vm,
        "Lkotlinx/serialization/modules/SerializersModule;",
        Native::SerializersModule { polys },
    )
}

/// `JsonBuilder.setSerializersModule(module)` — keeps the module on the
/// builder so `Json$default` can attach it to the resulting Json.
fn json_builder_set_serializers_module(vm: &mut Vm, args: &[JValue]) -> R {
    if let Some(Native::JsonWithModule { module, .. }) = payload_mut(vm, args[0]) {
        *module = args[1];
    } else {
        return Err(npe(vm));
    }
    Ok(JValue::Null)
}

/// `PolymorphicSerializer.<init>(kclass, annotations)` — remembers the base.
fn polymorphic_serializer_init(vm: &mut Vm, args: &[JValue]) -> R {
    initialize_receiver!(vm, args, Native::Polymorphic { base: args[1] })
}

/// `PolymorphicSerializer.getDescriptor()` — minimal base descriptor.
fn polymorphic_get_descriptor(vm: &mut Vm, _args: &[JValue]) -> R {
    new_descriptor(vm, "Polymorphic".into())
}

/// Resolves a serializer object's descriptor name through the guest's
/// `getDescriptor()` (plugin generated serializers carry the serial name).
fn serializer_descriptor_name(vm: &mut Vm, serializer: JValue) -> Result<String, NatErr> {
    let JValue::Obj(_) = serializer else {
        return Ok(String::new());
    };
    let desc = vm
        .invoke_instance_slice(
            InvokeKind::Interface,
            serializer,
            "getDescriptor",
            "()Lkotlinx/serialization/descriptors/SerialDescriptor;",
            &[],
        )
        .map_err(nat_fatal)?;
    match payload(vm, desc) {
        Some(Native::SerialDescriptor { name, .. }) => Ok(name.clone()),
        _ => Ok(String::new()),
    }
}

/// `PolymorphicSerializer.deserialize(decoder)` — reads the "type"
/// discriminator and dispatches to the subtype serializer registered in the
/// Json's SerializersModule.
fn polymorphic_deserialize(vm: &mut Vm, args: &[JValue]) -> R {
    let base = match payload(vm, args[0]) {
        Some(Native::Polymorphic { base }) => *base,
        _ => {
            return Err(nat_fatal(JvmError::Resolution(
                "polymorphic: no base class".into(),
            )))
        }
    };
    let (element, module) = match payload(vm, args[1]) {
        Some(Native::JsonDecoder {
            element, module, ..
        }) => (*element, *module),
        _ => {
            return Err(nat_fatal(JvmError::Resolution(
                "polymorphic: no decoder".into(),
            )))
        }
    };
    let discriminator = match payload(vm, element) {
        Some(Native::Json(JsonVal::Object(entries))) => entries
            .iter()
            .find(|(k, _)| k == "type")
            .and_then(|(_, v)| match v {
                JsonVal::Str(s) => Some(s.clone()),
                _ => None,
            }),
        _ => None,
    };
    let Some(discriminator) = discriminator else {
        return Err(nat_fatal(JvmError::Resolution(
            "polymorphic: no type discriminator".into(),
        )));
    };
    let Some(module) = module else {
        return Err(nat_fatal(JvmError::Resolution(format!(
            "polymorphic: no module for {discriminator}"
        ))));
    };
    let polys = match payload(vm, module) {
        Some(Native::SerializersModule { polys }) => polys.clone(),
        _ => Vec::new(),
    };
    let mut found = None;
    let mut fallback = None;
    let mut candidates = Vec::new();
    for (poly_base, subs, default) in polys {
        if poly_base == base {
            fallback = default;
            for (kclass, serializer) in subs {
                let name = serializer_descriptor_name(vm, serializer)?;
                candidates.push(name.clone());
                if name == discriminator {
                    found = Some((kclass, serializer));
                    break;
                }
            }
        }
    }
    let serializer = if let Some((_, serializer)) = found {
        serializer
    } else {
        let Some(default) = fallback else {
            return Err(nat_fatal(JvmError::Resolution(format!(
                "polymorphic: no subtype for {discriminator} (candidates: {})",
                candidates.join(",")
            ))));
        };
        let key = new_str(vm, &discriminator);
        invoke_function1(vm, default, key)?
    };
    run_serializer(vm, serializer, element, Some(module))
}

/// `JsonBuilder.set*(...)` — builder configuration is not tracked.
fn json_builder_set(_vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(JValue::Null)
}

fn json_builder_lenient(vm: &mut Vm, args: &[JValue]) -> R {
    let enabled = args[1].as_int() != 0;
    require_payload!(mut vm, args[0] => Native::JsonWithModule { lenient, .. });
    *lenient = enabled;
    Ok(JValue::Null)
}
fn json_builder_trailing(vm: &mut Vm, args: &[JValue]) -> R {
    let enabled = args[1].as_int() != 0;
    require_payload!(mut vm, args[0] => Native::JsonWithModule { trailing_comma, .. });
    *trailing_comma = enabled;
    Ok(JValue::Null)
}
/// Each builder inherits configuration without mutating the shared default Json.
fn json_builder_default(vm: &mut Vm, args: &[JValue]) -> R {
    let state = if args[2].as_int() & 1 == 0 {
        match payload(vm, args[0]) {
            Some(Native::JsonWithModule {
                module,
                lenient,
                trailing_comma,
            }) => (*module, *lenient, *trailing_comma),
            _ => (JValue::Null, false, false),
        }
    } else {
        (JValue::Null, false, false)
    };
    let builder = alloc(
        vm,
        "Lkotlinx/serialization/json/JsonBuilder;",
        Native::JsonWithModule {
            module: state.0,
            lenient: state.1,
            trailing_comma: state.2,
        },
    )?;
    if args[2].as_int() & 2 == 0 {
        invoke_function1(vm, args[1], builder)?;
    }
    let Some(native @ Native::JsonWithModule { .. }) = payload(vm, builder).cloned() else {
        return Err(npe(vm));
    };
    alloc(vm, "Lkotlinx/serialization/json/Json;", native)
}

/// `ProtoNumber.number()` — protobuf field annotation; 0 by default.
fn proto_number_number(_vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(JValue::Int(0))
}

/// `JsonClassDiscriminator.discriminator()` — kotlinx default discriminator.
fn json_class_discriminator(vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(new_str(vm, "type"))
}

fn descriptor_payload(name: String) -> Native {
    Native::SerialDescriptor {
        name,
        elements: Vec::new(),
        element_annotations: Vec::new(),
    }
}

fn new_descriptor(vm: &mut Vm, name: String) -> R {
    alloc(
        vm,
        "Lkotlinx/serialization/internal/PluginGeneratedSerialDescriptor;",
        descriptor_payload(name),
    )
}

// Generated serializers populate either descriptor with subsequent addElement calls.
fn named_descriptor(vm: &mut Vm, args: &[JValue]) -> R {
    let name = jstr(vm, args[0]).unwrap_or_default();
    new_descriptor(vm, name)
}

/// `InlineClassDescriptor.<init>(name, serializer)`.
fn inline_class_descriptor_init(vm: &mut Vm, args: &[JValue]) -> R {
    let name = jstr(vm, args[1]).unwrap_or_default();
    initialize_receiver!(vm, args, descriptor_payload(name))
}

/// `InlineClassDescriptor.addElement(name, isInline)`.
fn inline_class_descriptor_add_element(vm: &mut Vm, args: &[JValue]) -> R {
    let name = jstr(vm, args[1]).unwrap_or_default();
    require_payload!(mut vm, args[0] => Native::SerialDescriptor { elements, .. });
    elements.push(name);
    Ok(JValue::Null)
}

/// `ArrayListSerializer.getDescriptor()`.
fn array_list_serializer_descriptor(vm: &mut Vm, _args: &[JValue]) -> R {
    new_descriptor(vm, "kotlin.collections.ArrayList".into())
}

/// `BuiltinSerializersKt.ListSerializer(child)`.
fn list_serializer(vm: &mut Vm, args: &[JValue]) -> R {
    let child = args[0];
    alloc(
        vm,
        "Lkotlinx/serialization/internal/ArrayListSerializer;",
        Native::ArrayListSerializer { child },
    )
}

/// `BuiltinSerializersKt.MapSerializer(k, v)`.
fn map_serializer(vm: &mut Vm, _args: &[JValue]) -> R {
    opaque_object(
        vm,
        "Lkotlinx/serialization/internal/LinkedHashMapSerializer;",
    )
}

/// `BuiltinSerializersKt.serializer(StringCompanionObject)`.
fn string_serializer_of(vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(lazy_primitive_serializer(
        vm,
        "Lkotlinx/serialization/internal/StringSerializer;",
        PrimitiveSerializerKind::String,
    ))
}

/// `EnumsKt.createSimpleEnumSerializer` / `createAnnotatedEnumSerializer`.
fn enum_serializer_create(vm: &mut Vm, args: &[JValue]) -> R {
    let values = match payload(vm, args[1]) {
        Some(Native::Array(ArrayData::Obj(values))) => values.clone(),
        _ => Vec::new(),
    };
    let supplied = match args.get(2).and_then(|v| payload(vm, *v)) {
        Some(Native::Array(ArrayData::Obj(names))) => names.clone(),
        _ => vec![],
    };
    let mut names = Vec::with_capacity(values.len());
    for (index, value) in values.iter().enumerate() {
        let name = supplied
            .get(index)
            .and_then(|v| jstr(vm, *v).ok())
            .unwrap_or_else(|| match payload(vm, *value) {
                Some(Native::Enum { name, .. }) => name.clone(),
                _ => String::new(),
            });
        names.push(name);
    }
    alloc(
        vm,
        "Lkotlinx/serialization/internal/EnumSerializer;",
        Native::EnumSerializer { values, names },
    )
}

fn enum_serializer_init(vm: &mut Vm, args: &[JValue]) -> R {
    let value = enum_serializer_create(vm, &args[1..])?;
    let native = payload(vm, value).cloned().ok_or_else(|| npe(vm))?;
    let JValue::Obj(id) = args[0] else {
        return Err(npe(vm));
    };
    vm.arena.objects[id as usize].native = Some(native);
    Ok(JValue::Null)
}
/// `EnumSerializer.deserialize(decoder)` — maps the JSON string value to the
/// enum constant via its serial name.
fn enum_serializer_deserialize(vm: &mut Vm, args: &[JValue]) -> R {
    let (values, names) = match payload(vm, args[0]) {
        Some(Native::EnumSerializer { values, names }) => (values.clone(), names.clone()),
        _ => return Err(npe(vm)),
    };
    let element = require_payload!(vm, args[1] => Native::JsonDecoder { element, .. } => *element);
    let value = match payload(vm, element) {
        Some(Native::Json(JsonVal::Str(s))) => s.clone(),
        _ => String::new(),
    };
    for (i, name) in names.iter().enumerate() {
        if *name == value {
            return Ok(values.get(i).copied().unwrap_or(JValue::Null));
        }
    }
    Err(nat_fatal(JvmError::Resolution(format!(
        "enum: no constant for {value}"
    ))))
}

fn decode_map(
    vm: &mut Vm,
    _serializer: JValue,
    element: JValue,
    module: Option<JValue>,
    value_ser: JValue,
) -> R {
    let entries = match payload(vm, element) {
        Some(Native::Json(JsonVal::Object(entries))) => entries.clone(),
        _ => Vec::new(),
    };
    let mut out = Vec::with_capacity(entries.len());
    for (key, val) in &entries {
        let kobj = new_str(vm, key);
        let node = alloc_json_node(vm, val.clone())?;
        let v = run_serializer(vm, value_ser, node, module)?;
        if vm.trace_enabled {
            let vc = match v {
                JValue::Obj(o) => vm
                    .class_desc_str(vm.arena.objects[o as usize].class)
                    .rsplit('/')
                    .next()
                    .unwrap_or("?")
                    .to_string(),
                other => format!("{other:?}"),
            };
            eprintln!("DEXVM_TRACE decode_map key={key} value={vc}");
        }
        out.push((kobj, v));
    }
    alloc(vm, "Ljava/util/LinkedHashMap;", Native::Map(out))
}

fn linked_hash_map_init(vm: &mut Vm, args: &[JValue]) -> R {
    let JValue::Obj(o) = args[0] else {
        return Err(npe(vm));
    };
    vm.arena.objects[o as usize].native = Some(Native::LinkedHashMapSerializer {
        key: args[1],
        value: args[2],
    });
    Ok(JValue::Null)
}

/// `LinkedHashMapSerializer.deserialize(decoder)` — decodes the decoder's
/// current JSON object into a LinkedHashMap.
fn linked_hash_map_deserialize(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::LinkedHashMapSerializer { value, .. });
    let (element, module) = match payload(vm, args[1]) {
        Some(Native::JsonDecoder {
            element, module, ..
        }) => (*element, *module),
        _ => return Err(npe(vm)),
    };
    decode_map(vm, args[0], element, module, *value)
}

/// Direct `deserialize(Decoder)` call on primitive serializers
/// (StringSerializer, IntSerializer, LongSerializer).
fn primitive_serializer_deserialize(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::PrimitiveSerializer(kind));
    let element = match payload(vm, args[1]) {
        Some(Native::JsonDecoder { element, .. }) => *element,
        _ => JValue::Null,
    };
    decode_primitive(vm, *kind, element)
}

fn decode_primitive(vm: &mut Vm, kind: PrimitiveSerializerKind, element: JValue) -> R {
    let value = match payload(vm, element) {
        Some(Native::Json(value)) => value,
        _ => &JsonVal::Null,
    };
    match kind {
        PrimitiveSerializerKind::Boolean => {
            let flag = match value {
                JsonVal::Bool(b) => *b,
                JsonVal::Str(s) if s == "true" || s == "false" => s == "true",
                _ => return Err(iae(vm, "expected boolean")),
            };
            box_value(vm, flag)
        }
        PrimitiveSerializerKind::String => Ok(new_str(vm, &jsonval_to_string(value))),
        PrimitiveSerializerKind::Int => Ok(i32::convert(value, NumberMode::Serializer)
            .unwrap_or_default()
            .register()),
        PrimitiveSerializerKind::Long => Ok(i64::convert(value, NumberMode::Serializer)
            .unwrap_or_default()
            .register()),
        PrimitiveSerializerKind::Float => decode_float(vm, decimal_value(value)),
        PrimitiveSerializerKind::Double => decode_double(vm, decimal_value(value)),
    }
}

/// `EnumSerializer.getDescriptor()` — the enum serial name.
fn enum_serializer_descriptor(vm: &mut Vm, args: &[JValue]) -> R {
    let (names, _) = match payload(vm, args[0]) {
        Some(Native::EnumSerializer { values, names }) => (names.clone(), values),
        _ => return Err(npe(vm)),
    };
    alloc(
        vm,
        "Lkotlinx/serialization/internal/EnumDescriptor;",
        Native::SerialDescriptor {
            name: String::new(),
            elements: names,
            element_annotations: Vec::new(),
        },
    )
}

/// Invokes a `Function1` with one argument (unit lambdas like
/// `JsonObjectBuilder.() -> Unit` compile to Function1).
fn invoke_function1(vm: &mut Vm, f: JValue, arg: JValue) -> R {
    if f.is_null_ref() {
        return Ok(JValue::Null);
    }
    invoke_one(vm, f, arg)
}

/// `JsonArrayBuilder.<init>()`.
fn json_array_builder_init(vm: &mut Vm, args: &[JValue]) -> R {
    initialize_receiver!(vm, args, Native::Json(JsonVal::Array(Vec::new())))
}

/// `JsonArrayBuilder.add(element)Z` — appends and always returns true.
fn json_array_builder_add(vm: &mut Vm, args: &[JValue]) -> R {
    let element = match payload(vm, args[1]) {
        Some(Native::Json(value)) => value.clone(),
        _ => return Err(iae(vm, "JsonArrayBuilder value is not a JsonElement")),
    };
    require_payload!(mut vm, args[0] => Native::Json(JsonVal::Array(values)));
    values.push(element);
    Ok(JValue::Int(1))
}

/// `JsonArrayBuilder.build()`.
fn json_array_builder_build(vm: &mut Vm, args: &[JValue]) -> R {
    let array = require_payload!(vm, args[0] => Native::Json(JsonVal::Array(values)) =>
        JsonVal::Array(values.clone()));
    alloc_json_node(vm, array)
}

/// `JsonElementBuildersKt.add(builder, String)Z`.
fn json_array_add_string(vm: &mut Vm, args: &[JValue]) -> R {
    let value = jstr(vm, args[1])?;
    let node = alloc_json_node(vm, JsonVal::Str(value))?;
    json_array_builder_add(vm, &[args[0], node])?;
    Ok(JValue::Int(1))
}

/// `JsonElementBuildersKt.addAllStrings(builder, collection)Z`.
fn json_array_add_all_strings(vm: &mut Vm, args: &[JValue]) -> R {
    let items = coll_elems(vm, args[1])?;
    for item in items {
        let value = jstr(vm, item)?;
        let node = alloc_json_node(vm, JsonVal::Str(value))?;
        json_array_builder_add(vm, &[args[0], node])?;
    }
    Ok(JValue::Int(1))
}

/// `JsonElementBuildersKt.addJsonObject(builder, block)Z`.
fn json_array_add_json_object(vm: &mut Vm, args: &[JValue]) -> R {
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
fn json_builder_put_json_object(vm: &mut Vm, args: &[JValue]) -> R {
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
fn json_builder_put_json_array(vm: &mut Vm, args: &[JValue]) -> R {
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
fn json_builder_put_bool(vm: &mut Vm, args: &[JValue]) -> R {
    let element = alloc_json_node(vm, JsonVal::Bool(bool_of(vm, args[2])))?;
    json_object_builder_put(vm, &[args[0], args[1], element])?;
    Ok(element)
}

/// `JsonElementBuildersKt.put(builder, key, null)`.
fn json_builder_put_null(vm: &mut Vm, args: &[JValue]) -> R {
    let element = alloc_json_node(vm, JsonVal::Null)?;
    json_object_builder_put(vm, &[args[0], args[1], element])?;
    Ok(element)
}

/// `BinaryFormat.decodeFromByteArray(strategy, bytes)`.
fn binary_format_decode_bytes(vm: &mut Vm, args: &[JValue]) -> R {
    let bytes = bytes_of(vm, args[2]).ok_or_else(|| npe(vm))?;
    decode_document(vm, args, &String::from_utf8_lossy(&bytes), None)
}

/// `BinaryFormat.encodeToByteArray(strategy, value)`.
fn binary_format_encode_bytes(vm: &mut Vm, args: &[JValue]) -> R {
    let value = run_serializer_encode(vm, args[1], args[2])?;
    let text = jsonval_to_json(&value);
    byte_array(vm, text.into_bytes())
}

/// `JvmStreamsKt.decodeFromStream(json, strategy, stream)` — reads the
/// ByteArrayInputStream payload to the end and decodes it.
fn jvm_streams_decode(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[2] => Native::ByteArrayInputStream { bytes, pos });
    let window = ByteWindow::remaining(bytes, *pos);
    decode_document(vm, args, &String::from_utf8_lossy(window.slice()), None)
}

// ---------------------------------------------------------------------------
// JsonObject / JsonArray collection surface
// ---------------------------------------------------------------------------

/// `JsonObject.size()`.
fn json_object_size(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Json(JsonVal::Object(entries)));
    Ok(JValue::Int(entries.len() as i32))
}

/// `JsonObject.isEmpty()`.
fn json_object_is_empty(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::Json(JsonVal::Object(entries))) => {
            Ok(JValue::Int(i32::from(entries.is_empty())))
        }
        _ => Err(npe(vm)),
    }
}

/// `JsonArray.isEmpty()`.
fn json_array_is_empty(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Json(JsonVal::Array(values)));
    Ok(JValue::Int(i32::from(values.is_empty())))
}

/// `JsonObject.entrySet()` — a Set of Map.Entry backed by a HashMap.
fn json_object_entry_set(vm: &mut Vm, args: &[JValue]) -> R {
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

// ---------------------------------------------------------------------------
// JsonPrimitive accessors
// ---------------------------------------------------------------------------

// A nullable getter rejects booleans. Only non-null integral getters
// coerce them to zero or one; floating-point getters default to zero.
enum NumberMode {
    Primitive,
    Nullable,
    Member,
    Serializer,
}

trait JsonNumber: Operand + Default + std::str::FromStr {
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

fn json_number<T: JsonNumber>(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Json(value));
    Ok(T::convert(value, NumberMode::Primitive)
        .unwrap_or_default()
        .register())
}

fn json_number_or_null<T: JsonNumber>(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Json(value));
    match T::convert(value, NumberMode::Nullable) {
        Some(number) => box_value(vm, number),
        None => Ok(JValue::Null),
    }
}

/// `JsonElementKt.getBoolean(primitive)`.
fn json_primitive_bool(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Json(value));
    Ok(JValue::Int(match value {
        JsonVal::Bool(b) => i32::from(*b),
        JsonVal::Str(s) => i32::from(!matches!(s.trim(), "false" | "0" | "")),
        _ => 0,
    }))
}

/// `JsonElementKt.getBooleanOrNull(primitive)`.
fn json_primitive_bool_or_null(vm: &mut Vm, args: &[JValue]) -> R {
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
fn json_primitive_of_bool(vm: &mut Vm, args: &[JValue]) -> R {
    alloc_json_node(vm, JsonVal::Bool(bool_of(vm, args[0])))
}

/// `JsonElementKt.JsonPrimitive(Number)`.
fn json_primitive_of_number(vm: &mut Vm, args: &[JValue]) -> R {
    let text = to_string_of(vm, args[0])?;
    let value = text
        .parse::<i64>()
        .map(JsonVal::Int)
        .unwrap_or_else(|_| JsonVal::Double(text.parse().unwrap_or(0.0)));
    alloc_json_node(vm, value)
}

// ---------------------------------------------------------------------------
// natives table
// ---------------------------------------------------------------------------

pub(crate) const SERIALIZATION_TABLE: &[NativeEntry] = binding_table! {
    ["Lkotlinx/serialization/json/Json;"]
        instance "parseToJsonElement" "(Ljava/lang/String;)Lkotlinx/serialization/json/JsonElement;" => json_parse_to_element;
        instance "getSerializersModule" "()Lkotlinx/serialization/modules/SerializersModule;" => json_get_serializers_module;
    ["Lkotlinx/serialization/json/JsonPrimitive;"] instance "getContent" "()Ljava/lang/String;" => json_primitive_content;
    ["Lkotlinx/serialization/json/JsonElementKt;"]
        static "getJsonPrimitive" "(Lkotlinx/serialization/json/JsonElement;)Lkotlinx/serialization/json/JsonPrimitive;" => json_element_get_primitive;
        static "getJsonArray" "(Lkotlinx/serialization/json/JsonElement;)Lkotlinx/serialization/json/JsonArray;" => json_element_get_array;
        static "getJsonObject" "(Lkotlinx/serialization/json/JsonElement;)Lkotlinx/serialization/json/JsonObject;" => json_element_get_object;
    ["Lkotlinx/serialization/json/JsonObject;"]
        instance "get" "(Ljava/lang/Object;)Ljava/lang/Object;" => json_object_get;
        instance "<init>" "(Ljava/util/Map;)V" => json_object_init;
        instance "containsKey" "(Ljava/lang/Object;)Z" => json_object_contains_key;
    ["Lkotlinx/serialization/json/JsonObjectBuilder;"]
        instance "<init>" "()V" => json_object_builder_init;
        instance "build" "()Lkotlinx/serialization/json/JsonObject;" => json_object_builder_build;
        instance "put" "(Ljava/lang/String;Lkotlinx/serialization/json/JsonElement;)Lkotlinx/serialization/json/JsonElement;" => json_object_builder_put;
    ["Lkotlinx/serialization/json/JsonElementBuildersKt;"]
        static "put" "(Lkotlinx/serialization/json/JsonObjectBuilder;Ljava/lang/String;Ljava/lang/String;)Lkotlinx/serialization/json/JsonElement;" => json_builder_put_string;
        static "put" "(Lkotlinx/serialization/json/JsonObjectBuilder;Ljava/lang/String;Ljava/lang/Number;)Lkotlinx/serialization/json/JsonElement;" => json_builder_put_number;
    ["Lkotlinx/serialization/json/JsonElementKt;"]
        static "JsonPrimitive" "(Ljava/lang/String;)Lkotlinx/serialization/json/JsonPrimitive;" => |vm, args| {
            let value = jstr(vm, args[0])?;
            alloc_json_node(vm, JsonVal::Str(value))
        };
        static "getContentOrNull" "(Lkotlinx/serialization/json/JsonPrimitive;)Ljava/lang/String;" => json_content_or_null;
    ["Lkotlinx/serialization/json/JsonPrimitive;"] instance "isString" "()Z" => json_primitive_is_string;
    ["Lkotlinx/serialization/json/JsonArray;"]
        instance "<init>" "(Ljava/util/List;)V" => json_array_init;
        instance "get" ["(I)Lkotlinx/serialization/json/JsonElement;", "(I)Ljava/lang/Object;"] => json_array_get;
        instance "size" "()I" => json_array_size;
        instance "iterator" "()Ljava/util/Iterator;" => json_array_iterator;
    ["Lkotlinx/serialization/json/JsonObject;"] instance "values" "()Ljava/util/Collection;" => json_object_values;
    ["Lkotlinx/serialization/json/Json;"]
        instance "decodeFromJsonElement" "(Lkotlinx/serialization/DeserializationStrategy;Lkotlinx/serialization/json/JsonElement;)Ljava/lang/Object;" => json_decode_from_json_element;
        instance "decodeFromString" "(Lkotlinx/serialization/DeserializationStrategy;Ljava/lang/String;)Ljava/lang/Object;" => json_decode_from_string;
        instance "encodeToString" "(Lkotlinx/serialization/SerializationStrategy;Ljava/lang/Object;)Ljava/lang/String;" => json_encode_to_string;
        instance "encodeToJsonElement" "(Lkotlinx/serialization/SerializationStrategy;Ljava/lang/Object;)Lkotlinx/serialization/json/JsonElement;" => json_encode_to_json_element;
    ["Lkotlinx/serialization/json/JsonElement$Companion;"]
        instance "serializer" "()Lkotlinx/serialization/KSerializer;" => json_element_companion_serializer;
    ["Lkotlinx/serialization/json/okio/OkioStreamsKt;"]
        static "decodeFromBufferedSource" "(Lkotlinx/serialization/json/Json;Lkotlinx/serialization/DeserializationStrategy;Lokio/BufferedSource;)Ljava/lang/Object;" => okio_decode_from_buffered_source;
        static "encodeToBufferedSink" "(Lkotlinx/serialization/json/Json;Lkotlinx/serialization/SerializationStrategy;Ljava/lang/Object;Lokio/BufferedSink;)V" => okio_encode_to_buffered_sink;
    ["Lkotlinx/serialization/builtins/BuiltinSerializersKt;"]
        static "getNullable" "(Lkotlinx/serialization/KSerializer;)Lkotlinx/serialization/KSerializer;" => builtin_get_nullable;
    ["Lkotlinx/serialization/internal/PluginExceptionsKt;"]
        static "throwMissingFieldException" "(IILkotlinx/serialization/descriptors/SerialDescriptor;)V" =>
            |vm, _args| Err(iae(vm, "required serialized field is missing"));
    ["Lkotlinx/serialization/json/internal/StreamingJsonEncoder;"]
        instance "beginStructure" "(Lkotlinx/serialization/descriptors/SerialDescriptor;)Lkotlinx/serialization/encoding/CompositeEncoder;" => enc_begin_structure;
        instance "encodeStringElement" "(Lkotlinx/serialization/descriptors/SerialDescriptor;ILjava/lang/String;)V" => |vm, args| {
            let value = jstr(vm, args[3])?;
            encoder_push_member(vm, args, JsonVal::Str(value))
        };
        instance "encodeIntElement" "(Lkotlinx/serialization/descriptors/SerialDescriptor;II)V" => encode_number_member::<i32>;
        instance "encodeLongElement" "(Lkotlinx/serialization/descriptors/SerialDescriptor;IJ)V" => encode_number_member::<i64>;
        instance "encodeBooleanElement" "(Lkotlinx/serialization/descriptors/SerialDescriptor;IZ)V" =>
            |vm, args| encoder_push_member(vm, args, JsonVal::Bool(bool_of(vm, args[3])));
        instance "encodeFloatElement" "(Lkotlinx/serialization/descriptors/SerialDescriptor;IF)V" => encode_number_member::<f32>;
        instance "encodeDoubleElement" "(Lkotlinx/serialization/descriptors/SerialDescriptor;ID)V" => encode_number_member::<f64>;
        instance "encodeSerializableElement" "(Lkotlinx/serialization/descriptors/SerialDescriptor;ILkotlinx/serialization/SerializationStrategy;Ljava/lang/Object;)V" => enc_encode_serializable_element;
        instance "encodeNullableSerializableElement" "(Lkotlinx/serialization/descriptors/SerialDescriptor;ILkotlinx/serialization/SerializationStrategy;Ljava/lang/Object;)V" => enc_encode_nullable_serializable_element;
        instance "shouldEncodeElementDefault" "(Lkotlinx/serialization/descriptors/SerialDescriptor;I)Z" => return_int::<1>;
        instance "endStructure" "(Lkotlinx/serialization/descriptors/SerialDescriptor;)V" => |vm, args| {
            require_payload!(mut vm, args[0] => Native::JsonEncoder { value, elements });
            *value = Some(JsonVal::Object(std::mem::take(elements)));
            Ok(JValue::Null)
        };
        instance "encodeString" "(Ljava/lang/String;)V" => |vm, args| {
            let value = jstr(vm, args[1])?;
            encoder_set_value(vm, args[0], JsonVal::Str(value))
        };
        instance "encodeInt" "(I)V" => encode_number::<i32>;
        instance "encodeLong" "(J)V" => encode_number::<i64>;
        instance "encodeBoolean" "(Z)V" => |vm, args| encoder_set_value(vm, args[0], JsonVal::Bool(bool_of(vm, args[1])));
        instance "encodeFloat" "(F)V" => encode_number::<f32>;
        instance "encodeDouble" "(D)V" => encode_number::<f64>;
    ["Lkotlinx/serialization/json/internal/StreamingJsonDecoder;"]
        instance "beginStructure" "(Lkotlinx/serialization/descriptors/SerialDescriptor;)Lkotlinx/serialization/encoding/CompositeDecoder;" => dec_begin_structure;
        instance "decodeSequentially" "()Z" => dec_decode_sequentially;
        instance "decodeElementIndex" "(Lkotlinx/serialization/descriptors/SerialDescriptor;)I" => dec_decode_element_index;
        instance "decodeStringElement" "(Lkotlinx/serialization/descriptors/SerialDescriptor;I)Ljava/lang/String;" => dec_decode_string_element;
        instance "decodeIntElement" "(Lkotlinx/serialization/descriptors/SerialDescriptor;I)I" => dec_decode_int_element;
        instance "decodeLongElement" "(Lkotlinx/serialization/descriptors/SerialDescriptor;I)J" => decode_integral_member::<i64>;
        instance "decodeFloatElement" "(Lkotlinx/serialization/descriptors/SerialDescriptor;I)F" => dec_decode_float_element;
        instance "decodeDoubleElement" "(Lkotlinx/serialization/descriptors/SerialDescriptor;I)D" => dec_decode_double_element;
        instance "decodeBooleanElement" "(Lkotlinx/serialization/descriptors/SerialDescriptor;I)Z" => dec_decode_bool_element;
        instance "decodeCollectionSize" "(Lkotlinx/serialization/descriptors/SerialDescriptor;)I" => dec_decode_collection_size;
        instance "decodeSerializableElement" "(Lkotlinx/serialization/descriptors/SerialDescriptor;ILkotlinx/serialization/DeserializationStrategy;Ljava/lang/Object;)Ljava/lang/Object;" => dec_decode_serializable_element;
        instance "decodeNullableSerializableElement" "(Lkotlinx/serialization/descriptors/SerialDescriptor;ILkotlinx/serialization/DeserializationStrategy;Ljava/lang/Object;)Ljava/lang/Object;" => dec_decode_nullable_serializable_element;
        instance "endStructure" "(Lkotlinx/serialization/descriptors/SerialDescriptor;)V" => dec_end_structure;
        instance "decodeJsonElement" "()Lkotlinx/serialization/json/JsonElement;" => dec_decode_json_element;
        instance "decodeString" "()Ljava/lang/String;" => |vm, args| {
            let text = decoder_value(vm, args[0])?.map(jsonval_to_string).unwrap_or_default();
            Ok(new_str(vm, &text))
        };
        instance "decodeInt" "()I" => dec_decode_int;
        instance "decodeFloat" "()F" => |vm, args| {
            let value = decoder_value(vm, args[0])?.and_then(decimal_value);
            decode_float(vm, value)
        };
        instance "decodeDouble" "()D" => |vm, args| {
            let value = decoder_value(vm, args[0])?.and_then(decimal_value);
            decode_double(vm, value)
        };
    ["Lkotlinx/serialization/internal/PluginGeneratedSerialDescriptor;"]
        instance "<init>" "(Ljava/lang/String;Lkotlinx/serialization/internal/GeneratedSerializer;I)V" => descriptor_init;
        instance "addElement" "(Ljava/lang/String;Z)V" => descriptor_add_element;
        instance "getElementName" "(I)Ljava/lang/String;" => descriptor_get_element_name;
        instance "getElementsCount" "()I" => descriptor_get_elements_count;
        instance "getSerialName" "()Ljava/lang/String;" => descriptor_get_serial_name;
        instance "pushAnnotation" "(Ljava/lang/annotation/Annotation;)V" => descriptor_push_annotation;
    ["Lkotlinx/serialization/internal/ArrayListSerializer;"]
        instance "<init>" "(Lkotlinx/serialization/KSerializer;)V" => array_list_serializer_init;
        instance "deserialize" "(Lkotlinx/serialization/encoding/Decoder;)Ljava/lang/Object;" => array_list_serializer_deserialize;
    ["Lkotlinx/serialization/UnknownFieldException;"] instance "<init>" "(I)V" => descriptor_init_placeholder;
    ["Lkotlinx/serialization/internal/LinkedHashMapSerializer;"]
        instance "<init>" "(Lkotlinx/serialization/KSerializer;Lkotlinx/serialization/KSerializer;)V" => linked_hash_map_init;
        instance "deserialize" "(Lkotlinx/serialization/encoding/Decoder;)Ljava/lang/Object;" => linked_hash_map_deserialize;
    // Kotlin's default for a generated serializer with no type parameters.
    // Generic guest serializers override this method with their actual types.
    ["Lkotlinx/serialization/internal/GeneratedSerializer;"]
        instance "typeParametersSerializers" "()[Lkotlinx/serialization/KSerializer;" => |vm, _| alloc_empty_arr(vm, "Lkotlinx/serialization/KSerializer;");
    ["Lkotlinx/serialization/internal/BooleanSerializer;"]
        instance "deserialize" "(Lkotlinx/serialization/encoding/Decoder;)Ljava/lang/Object;" => primitive_serializer_deserialize;
    ["Lkotlinx/serialization/internal/StringSerializer;"]
        instance "deserialize" "(Lkotlinx/serialization/encoding/Decoder;)Ljava/lang/Object;" => primitive_serializer_deserialize;
    ["Lkotlinx/serialization/internal/IntSerializer;"]
        instance "deserialize" "(Lkotlinx/serialization/encoding/Decoder;)Ljava/lang/Object;" => primitive_serializer_deserialize;
    ["Lkotlinx/serialization/internal/LongSerializer;"]
        instance "deserialize" "(Lkotlinx/serialization/encoding/Decoder;)Ljava/lang/Object;" => primitive_serializer_deserialize;
    ["Lkotlinx/serialization/internal/FloatSerializer;"]
        instance "deserialize" "(Lkotlinx/serialization/encoding/Decoder;)Ljava/lang/Object;" => primitive_serializer_deserialize;
    ["Lkotlinx/serialization/internal/DoubleSerializer;"]
        instance "deserialize" "(Lkotlinx/serialization/encoding/Decoder;)Ljava/lang/Object;" => primitive_serializer_deserialize;
    ["Lkotlinx/serialization/internal/LinkedHashMapSerializer;"]
        instance "getDescriptor" "()Lkotlinx/serialization/descriptors/SerialDescriptor;" =>
            |vm, _| new_descriptor(vm, "LinkedHashMap".into());
    ["Lkotlinx/serialization/json/JsonObject$Companion;"]
        instance "serializer" "()Lkotlinx/serialization/KSerializer;" => json_element_serializer_marker;
    ["Lkotlinx/serialization/json/JsonArray$Companion;"]
        instance "serializer" "()Lkotlinx/serialization/KSerializer;" => json_element_serializer_marker;
    ["Lkotlinx/serialization/json/JsonNames;"] instance "names" "()[Ljava/lang/String;" => json_names_names;
    ["Lkotlinx/serialization/BinaryFormat;"]
        instance "getSerializersModule" "()Lkotlinx/serialization/modules/SerializersModule;" => serializers_module_alloc;
        instance "decodeFromByteArray" "(Lkotlinx/serialization/DeserializationStrategy;[B)Ljava/lang/Object;" => binary_format_decode_bytes;
        instance "encodeToByteArray" "(Lkotlinx/serialization/SerializationStrategy;Ljava/lang/Object;)[B" => binary_format_encode_bytes;
    ["Lkotlinx/serialization/json/JsonTransformingSerializer;"]
        instance "<init>" "(Lkotlinx/serialization/KSerializer;)V" => serializer_opaque_init;
    ["Lkotlinx/serialization/internal/PairSerializer;"]
        instance "<init>" "(Lkotlinx/serialization/KSerializer;Lkotlinx/serialization/KSerializer;)V" => serializer_opaque_init;
    ["Lkotlinx/serialization/json/JsonArrayBuilder;"]
        instance "<init>" "()V" => json_array_builder_init;
        instance "build" "()Lkotlinx/serialization/json/JsonArray;" => json_array_builder_build;
        instance "add" "(Lkotlinx/serialization/json/JsonElement;)Z" => json_array_builder_add;
    ["Lkotlinx/serialization/protobuf/ProtoNumber;"] instance "number" "()I" => proto_number_number;
    ["Lkotlinx/serialization/internal/ReferenceArraySerializer;"]
        instance "<init>" "(Lkotlin/reflect/KClass;Lkotlinx/serialization/KSerializer;)V" => serializer_opaque_init;
    ["Lkotlinx/serialization/json/JsonKt;"]
        static "Json$default" "(Lkotlinx/serialization/json/Json;Lkotlin/jvm/functions/Function1;ILjava/lang/Object;)Lkotlinx/serialization/json/Json;" => json_builder_default;
    ["Lkotlinx/serialization/json/JsonBuilder;"]
        instance "setIgnoreUnknownKeys" "(Z)V" => json_builder_set;
        instance "setLenient" "(Z)V" => json_builder_lenient;
        instance "setEncodeDefaults" "(Z)V" => json_builder_set;
        instance "setExplicitNulls" "(Z)V" => json_builder_set;
        instance "setSerializersModule" "(Lkotlinx/serialization/modules/SerializersModule;)V" => json_builder_set_serializers_module;
        instance "setAllowSpecialFloatingPointValues" "(Z)V" => json_builder_set;
        instance "setPrettyPrint" "(Z)V" => json_builder_set;
        instance "setAllowTrailingComma" "(Z)V" => json_builder_trailing;
        instance "setUseArrayPolymorphism" "(Z)V" => json_builder_set;
        instance "getSerializersModule" "()Lkotlinx/serialization/modules/SerializersModule;" => serializers_module_alloc;
    ["Lkotlinx/serialization/json/JvmStreamsKt;"]
        static "decodeFromStream" "(Lkotlinx/serialization/json/Json;Lkotlinx/serialization/DeserializationStrategy;Ljava/io/InputStream;)Ljava/lang/Object;" => jvm_streams_decode;
    ["Lkotlinx/serialization/descriptors/SerialDescriptorsKt;"]
        static "PrimitiveSerialDescriptor" "(Ljava/lang/String;Lkotlinx/serialization/descriptors/PrimitiveKind;)Lkotlinx/serialization/descriptors/SerialDescriptor;" => named_descriptor;
        static "buildClassSerialDescriptor$default" "(Ljava/lang/String;[Lkotlinx/serialization/descriptors/SerialDescriptor;Lkotlin/jvm/functions/Function1;ILjava/lang/Object;)Lkotlinx/serialization/descriptors/SerialDescriptor;" => named_descriptor;
    ["Lkotlinx/serialization/SealedClassSerializer;"]
        instance "<init>" "(Ljava/lang/String;Lkotlin/reflect/KClass;[Lkotlin/reflect/KClass;[Lkotlinx/serialization/KSerializer;[Ljava/lang/annotation/Annotation;)V" => serializer_opaque_init;
    ["Lkotlinx/serialization/internal/ObjectSerializer;"]
        instance "<init>" "(Ljava/lang/String;Ljava/lang/Object;[Ljava/lang/annotation/Annotation;)V" => serializer_opaque_init;
    ["Lkotlinx/serialization/internal/EnumsKt;"]
        static "createSimpleEnumSerializer" "(Ljava/lang/String;[Ljava/lang/Enum;)Lkotlinx/serialization/KSerializer;" => enum_serializer_create;
    ["Lkotlinx/serialization/internal/EnumSerializer;"]
        instance "<init>" "(Ljava/lang/String;[Ljava/lang/Enum;)V" => enum_serializer_init;
        instance "deserialize" "(Lkotlinx/serialization/encoding/Decoder;)Ljava/lang/Object;" => enum_serializer_deserialize;
        instance "getDescriptor" "()Lkotlinx/serialization/descriptors/SerialDescriptor;" => enum_serializer_descriptor;
    ["Lkotlinx/serialization/internal/EnumsKt;"]
        static "createAnnotatedEnumSerializer" "(Ljava/lang/String;[Ljava/lang/Enum;[Ljava/lang/String;[[Ljava/lang/annotation/Annotation;[Ljava/lang/annotation/Annotation;)Lkotlinx/serialization/KSerializer;" => enum_serializer_create;
    ["Lkotlinx/serialization/internal/LinkedHashSetSerializer;"]
        instance "<init>" "(Lkotlinx/serialization/KSerializer;)V" => serializer_opaque_init;
    ["Lkotlinx/serialization/modules/PolymorphicModuleBuilder;"]
        instance "<init>" "(Lkotlin/reflect/KClass;Lkotlinx/serialization/KSerializer;)V" => polymorphic_module_builder_init;
        instance "subclass" "(Lkotlin/reflect/KClass;Lkotlinx/serialization/KSerializer;)V" => polymorphic_module_builder_subclass;
        instance "buildTo" "(Lkotlinx/serialization/modules/SerializersModuleBuilder;)V" => polymorphic_module_builder_build_to;
        instance "defaultDeserializer" "(Lkotlin/jvm/functions/Function1;)V" => polymorphic_module_builder_default_deserializer;
    ["Lkotlinx/serialization/ContextualSerializer;"]
        instance "<init>" "(Lkotlin/reflect/KClass;Lkotlinx/serialization/KSerializer;[Lkotlinx/serialization/KSerializer;)V" => serializer_opaque_init;
    ["Lkotlinx/serialization/json/Json$Default;"]
        instance "parseToJsonElement" "(Ljava/lang/String;)Lkotlinx/serialization/json/JsonElement;" => json_parse_to_element;
    ["Lkotlinx/serialization/modules/SerializersModuleBuilder;"]
        instance "<init>" "()V" => serializers_module_builder_init;
        instance "build" "()Lkotlinx/serialization/modules/SerializersModule;" => serializers_module_builder_build;
        instance "contextual" "(Lkotlin/reflect/KClass;Lkotlin/jvm/functions/Function1;)V" => json_builder_set;
    ["Lkotlinx/serialization/modules/SerializersModuleKt;"]
        static "plus" "(Lkotlinx/serialization/modules/SerializersModule;Lkotlinx/serialization/modules/SerializersModule;)Lkotlinx/serialization/modules/SerializersModule;" => serializers_module_plus;
    ["Lkotlinx/serialization/internal/InlineClassDescriptor;"]
        instance "<init>" "(Ljava/lang/String;Lkotlinx/serialization/internal/GeneratedSerializer;)V" => inline_class_descriptor_init;
        instance "addElement" "(Ljava/lang/String;Z)V" => inline_class_descriptor_add_element;
    ["Lkotlinx/serialization/PolymorphicSerializer;"]
        instance "<init>" "(Lkotlin/reflect/KClass;[Ljava/lang/annotation/Annotation;)V" => polymorphic_serializer_init;
        instance "deserialize" "(Lkotlinx/serialization/encoding/Decoder;)Ljava/lang/Object;" => polymorphic_deserialize;
        instance "getDescriptor" "()Lkotlinx/serialization/descriptors/SerialDescriptor;" => polymorphic_get_descriptor;
    ["Lkotlinx/serialization/SerializationException;"] instance "<init>" "(Ljava/lang/String;)V" => serializer_opaque_init;
    ["Lkotlinx/serialization/json/JsonClassDiscriminator;"] instance "discriminator" "()Ljava/lang/String;" => json_class_discriminator;
    ["Lkotlinx/serialization/json/JsonElementBuildersKt;"]
        static "putJsonObject" "(Lkotlinx/serialization/json/JsonObjectBuilder;Ljava/lang/String;Lkotlin/jvm/functions/Function1;)Lkotlinx/serialization/json/JsonElement;" => json_builder_put_json_object;
        static "putJsonArray" "(Lkotlinx/serialization/json/JsonObjectBuilder;Ljava/lang/String;Lkotlin/jvm/functions/Function1;)Lkotlinx/serialization/json/JsonElement;" => json_builder_put_json_array;
        static "add" "(Lkotlinx/serialization/json/JsonArrayBuilder;Ljava/lang/String;)Z" => json_array_add_string;
        static "addAllStrings" "(Lkotlinx/serialization/json/JsonArrayBuilder;Ljava/util/Collection;)Z" => json_array_add_all_strings;
        static "addJsonObject" "(Lkotlinx/serialization/json/JsonArrayBuilder;Lkotlin/jvm/functions/Function1;)Z" => json_array_add_json_object;
        static "put" "(Lkotlinx/serialization/json/JsonObjectBuilder;Ljava/lang/String;Ljava/lang/Boolean;)Lkotlinx/serialization/json/JsonElement;" => json_builder_put_bool;
        static "put" "(Lkotlinx/serialization/json/JsonObjectBuilder;Ljava/lang/String;Ljava/lang/Void;)Lkotlinx/serialization/json/JsonElement;" => json_builder_put_null;
    ["Lkotlinx/serialization/json/JsonElementKt;"]
        static "getInt" "(Lkotlinx/serialization/json/JsonPrimitive;)I" => json_number::<i32>;
        static "getIntOrNull" "(Lkotlinx/serialization/json/JsonPrimitive;)Ljava/lang/Integer;" => json_number_or_null::<i32>;
        static "getLong" "(Lkotlinx/serialization/json/JsonPrimitive;)J" => json_number::<i64>;
        static "getLongOrNull" "(Lkotlinx/serialization/json/JsonPrimitive;)Ljava/lang/Long;" => json_number_or_null::<i64>;
        static "getFloat" "(Lkotlinx/serialization/json/JsonPrimitive;)F" => json_number::<f32>;
        static "getFloatOrNull" "(Lkotlinx/serialization/json/JsonPrimitive;)Ljava/lang/Float;" => json_number_or_null::<f32>;
        static "getDouble" "(Lkotlinx/serialization/json/JsonPrimitive;)D" => json_number::<f64>;
        static "getBoolean" "(Lkotlinx/serialization/json/JsonPrimitive;)Z" => json_primitive_bool;
        static "getBooleanOrNull" "(Lkotlinx/serialization/json/JsonPrimitive;)Ljava/lang/Boolean;" => json_primitive_bool_or_null;
        static "JsonPrimitive" "(Ljava/lang/Boolean;)Lkotlinx/serialization/json/JsonPrimitive;" => json_primitive_of_bool;
        static "JsonPrimitive" "(Ljava/lang/Number;)Lkotlinx/serialization/json/JsonPrimitive;" => json_primitive_of_number;
    ["Lkotlinx/serialization/json/JsonObject;"]
        instance "entrySet" "()Ljava/util/Set;" => json_object_entry_set;
        instance "size" "()I" => json_object_size;
        instance "isEmpty" "()Z" => json_object_is_empty;
    ["Lkotlinx/serialization/json/JsonArray;"] instance "isEmpty" "()Z" => json_array_is_empty;
    ["Lkotlinx/serialization/internal/ArrayListSerializer;"]
        instance "getDescriptor" "()Lkotlinx/serialization/descriptors/SerialDescriptor;" => array_list_serializer_descriptor;
    ["Lkotlinx/serialization/builtins/BuiltinSerializersKt;"]
        static "ListSerializer" "(Lkotlinx/serialization/KSerializer;)Lkotlinx/serialization/KSerializer;" => list_serializer;
        static "MapSerializer" "(Lkotlinx/serialization/KSerializer;Lkotlinx/serialization/KSerializer;)Lkotlinx/serialization/KSerializer;" => map_serializer;
        static "serializer" "(Lkotlin/jvm/internal/StringCompanionObject;)Lkotlinx/serialization/KSerializer;" => string_serializer_of;
    ["Lkotlinx/serialization/internal/PluginGeneratedSerialDescriptor;"]
        instance "pushClassAnnotation" "(Ljava/lang/annotation/Annotation;)V" => descriptor_push_annotation;
};

/// `UnknownFieldException.<init>(index)` — allocated but never thrown in the
/// sequential decode path.
pub(crate) fn descriptor_init_placeholder(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => n);
    let _ = n;
    Ok(JValue::Null)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Context;

    #[test]
    fn numeric_getters_distinguish_nullable_and_primitive_coercion() {
        with_vm(|vm| {
            let yes = alloc_json_node(vm, JsonVal::Bool(true)).unwrap();
            assert_eq!(json_number::<i32>(vm, &[yes]).unwrap(), JValue::Int(1));
            assert_eq!(json_number::<f64>(vm, &[yes]).unwrap(), JValue::Double(0.0));
            assert_eq!(
                json_number_or_null::<i64>(vm, &[yes]).unwrap(),
                JValue::Null
            );
            let text = alloc_json_node(vm, JsonVal::Str(" 4294967297 ".into())).unwrap();
            let long = json_number_or_null::<i64>(vm, &[text]).unwrap();
            assert!(matches!(
                payload(vm, long),
                Some(Native::LongBox(4294967297))
            ));
            assert_eq!(
                json_number_or_null::<i32>(vm, &[text]).unwrap(),
                JValue::Null
            );
        });
    }

    #[test]
    fn member_codec_preserves_long_width_and_rejects_padded_numbers() {
        with_vm(|vm| {
            let descriptor = alloc(
                vm,
                "Ljava/lang/Object;",
                Native::SerialDescriptor {
                    name: "Record".into(),
                    elements: vec!["large".into(), "padded".into()],
                    element_annotations: vec![vec![], vec![]],
                },
            )
            .unwrap();
            let tree = alloc_json_node(
                vm,
                JsonVal::Object(vec![
                    ("large".into(), i64::MAX.encode()),
                    ("padded".into(), JsonVal::Str(" 42 ".into())),
                ]),
            )
            .unwrap();
            let decoder = json_decoder(vm, tree, None).unwrap();
            let args = [decoder, descriptor];
            assert_eq!(dec_decode_element_index(vm, &args).unwrap(), JValue::Int(0));
            assert_eq!(
                decode_integral_member::<i64>(vm, &[decoder, descriptor, JValue::Int(0)]).unwrap(),
                JValue::Long(i64::MAX)
            );
            assert_eq!(dec_decode_element_index(vm, &args).unwrap(), JValue::Int(1));
            assert_eq!(
                dec_decode_int_element(vm, &[decoder, descriptor, JValue::Int(1)]).unwrap(),
                JValue::Int(0)
            );
            assert_eq!(
                dec_decode_element_index(vm, &args).unwrap(),
                JValue::Int(-1)
            );
        });
    }

    #[test]
    fn sdk_singletons_preserve_false_and_json_trees() {
        let vm = &mut Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let tree = alloc_json_node(vm, JsonVal::Bool(false)).unwrap();
        let boolean = crate::vm::native::test_support::singleton(
            vm,
            "Lkotlinx/serialization/internal/BooleanSerializer;",
            "INSTANCE",
        );
        let value = run_serializer(vm, boolean, tree, None).unwrap();
        assert!(matches!(payload(vm, value), Some(Native::BoolBox(false))));
        assert!(matches!(
            run_serializer_encode(vm, boolean, value).unwrap(),
            JsonVal::Bool(false)
        ));
        let element = lazy_json_element_serializer(vm);
        assert_eq!(run_serializer(vm, element, tree, None).unwrap(), tree);
        let invalid = alloc_json_node(vm, JsonVal::Int(42)).unwrap();
        assert!(run_serializer(vm, boolean, invalid, None).is_err());
    }

    #[test]
    fn json_options_are_opt_in_and_structure_is_bounded() {
        assert!(parse_json(r#"{key: value}"#).is_err());
        assert!(parse_json_options(r#"{key: value}"#, true, false).is_ok());
        assert!(parse_json_options(r#"{key: value,}"#, true, false).is_err());
        assert!(parse_json_options(r#"{key: value,}"#, true, true).is_ok());
        assert!(parse_json_options("[1,2,]", false, true).is_ok());
        assert!(parse_json_options("[,1]", true, true).is_err());
        assert!(parse_json_options("[1,,]", true, true).is_err());
        assert!(parse_json_options("[true,false,null,12,1.5,word]", true, false).is_ok());
        let nested = "[".repeat(129) + "0" + &"]".repeat(129);
        assert!(parse_json(&nested).is_err());
    }

    fn configure_json(vm: &mut Vm, args: &[JValue]) -> R {
        json_builder_lenient(vm, &[args[1], JValue::Int(1)])?;
        json_builder_trailing(vm, &[args[1], JValue::Int(1)])?;
        Ok(JValue::Null)
    }

    #[test]
    fn json_builder_preserves_base_and_invalid_input_throws_catchable_exception() {
        let data = crate::test_fixture();
        let mut ctx = Context::new(&data).unwrap();
        let vm = ctx.vm();
        vm.register_native(ne!(
            "Ltest/JsonOptions;",
            "invoke",
            "(Ljava/lang/Object;)Ljava/lang/Object;",
            true,
            configure_json
        ))
        .unwrap();
        let callback = opaque_object(vm, "Ltest/JsonOptions;").unwrap();
        let base = opaque_object(vm, "Lkotlinx/serialization/json/Json;").unwrap();
        let customized =
            json_builder_default(vm, &[base, callback, JValue::Int(0), JValue::Null]).unwrap();
        assert_ne!(base, customized);
        let input = new_str(vm, "{key: value,}");
        let exception = json_parse_to_element(vm, &[base, input]).unwrap_err();
        assert!(
            matches!(exception, NatErr::Throw(id) if vm.class_desc_str(vm.arena.objects[id as usize].class) == "kotlinx.serialization.json.internal.JsonDecodingException")
        );
        assert!(json_parse_to_element(vm, &[customized, input]).is_ok());
        let copied = json_builder_default(
            vm,
            &[customized, JValue::Null, JValue::Int(2), JValue::Null],
        )
        .unwrap();
        assert!(json_parse_to_element(vm, &[copied, input]).is_ok());
        assert!(json_parse_to_element(vm, &[base, input]).is_err());
    }

    #[test]
    fn json_tree_accessors_parse_and_navigate() {
        let data = crate::test_fixture();
        let mut ctx = Context::new(&data).unwrap();
        let vm = ctx.vm();
        let json = opaque_object(vm, "Lkotlinx/serialization/json/Json;").unwrap();
        let text = new_str(vm, r#"{"name":"Dex","items":[1,2]}"#);
        let root = json_parse_to_element(vm, &[json, text]).unwrap();
        assert_eq!(json_element_get_object(vm, &[root]).unwrap(), root);

        let key = new_str(vm, "name");
        let name = json_object_get(vm, &[root, key]).unwrap();
        let content = json_primitive_content(vm, &[name]).unwrap();
        assert_eq!(jstr(vm, content).unwrap(), "Dex");

        let key = new_str(vm, "items");
        let items = json_object_get(vm, &[root, key]).unwrap();
        assert_eq!(json_element_get_array(vm, &[items]).unwrap(), items);
        assert_eq!(json_array_size(vm, &[items]).unwrap(), JValue::Int(2));
        let first = json_array_get(vm, &[items, JValue::Int(0)]).unwrap();
        let content = json_primitive_content(vm, &[first]).unwrap();
        assert_eq!(jstr(vm, content).unwrap(), "1");

        let iterator = json_array_iterator(vm, &[items]).unwrap();
        assert_eq!(iter_has_next(vm, &[iterator]).unwrap(), JValue::Int(1));
    }
}
