//! Serialize guest graphs without building a second expanded object tree.
use super::*;
use std::{collections::BTreeMap, io::Write, rc::Rc};

const MAXIMUM_BYTES: usize = 16 * 1024 * 1024;

struct Output {
    bytes: Vec<u8>,
    limit: usize,
}
impl Write for Output {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if self.bytes.len().saturating_add(bytes.len()) > self.limit {
            return Err(std::io::Error::other("JSON output limit"));
        }
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
struct Encoder<'a> {
    vm: &'a Vm,
    output: Output,
    fields: HashMap<u32, Rc<Vec<Field>>>,
}
impl Encoder<'_> {
    fn raw(&mut self, bytes: &[u8]) -> Result<(), NatErr> {
        self.output
            .write_all(bytes)
            .map_err(|e| error(e.to_string()))
    }
    fn string(&mut self, value: &str) -> Result<(), NatErr> {
        serde_json::to_writer(&mut self.output, value).map_err(|e| error(e.to_string()))
    }
    fn primitive(&mut self, value: Value) -> Result<(), NatErr> {
        serde_json::to_writer(&mut self.output, &value).map_err(|e| error(e.to_string()))
    }
    fn value(&mut self, value: JValue, depth: usize) -> Result<(), NatErr> {
        if depth > 48 {
            return Err(error("JSON nesting limit"));
        }
        let id = match value {
            JValue::Null => return self.raw(b"null"),
            JValue::Int(v) => return self.primitive(json!(v)),
            JValue::Long(v) => return self.primitive(json!(v)),
            JValue::Float(v) => return self.primitive(json!(v)),
            JValue::Double(v) => return self.primitive(json!(v)),
            JValue::Obj(id) => id,
        };
        let object = self
            .vm
            .arena
            .objects
            .get(id as usize)
            .ok_or_else(|| error("invalid object"))?;
        match &object.native {
            Some(Native::Str(v) | Native::Enum { name: v, .. }) => self.string(v),
            Some(Native::IntBox(v)) => self.primitive(json!(v)),
            Some(Native::LongBox(v)) => self.primitive(json!(v)),
            Some(Native::DoubleBox(v)) => self.primitive(json!(v)),
            Some(Native::FloatBox(v)) => self.primitive(json!(v)),
            Some(Native::BoolBox(v)) => self.primitive(json!(v)),
            Some(
                Native::List(values) | Native::Set(values) | Native::Array(ArrayData::Obj(values)),
            ) => {
                if values.len() > 20_000 {
                    return Err(error("JSON collection limit"));
                }
                self.raw(b"[")?;
                for (index, value) in values.iter().enumerate() {
                    if index != 0 {
                        self.raw(b",")?;
                    }
                    self.value(*value, depth + 1)?;
                }
                self.raw(b"]")
            }
            Some(Native::Map(values)) => {
                if values.len() > 20_000 {
                    return Err(error("JSON map limit"));
                }
                // Match the existing canonical key order and last-key-wins behavior.
                let mut entries = BTreeMap::new();
                for (key, value) in values {
                    let key = match encode(self.vm, *key, depth + 1)? {
                        Value::String(key) => key,
                        other => other.to_string(),
                    };
                    entries.insert(key, *value);
                }
                self.raw(b"{")?;
                for (index, (key, value)) in entries.into_iter().enumerate() {
                    if index != 0 {
                        self.raw(b",")?;
                    }
                    self.string(&key)?;
                    self.raw(b":")?;
                    self.value(value, depth + 1)?;
                }
                self.raw(b"}")
            }
            Some(Native::Pair(first, second)) => {
                self.raw(b"{\"first\":")?;
                self.value(*first, depth + 1)?;
                self.raw(b",\"second\":")?;
                self.value(*second, depth + 1)?;
                self.raw(b"}")
            }
            Some(Native::Opaque) => Err(error(format!(
                "unsupported JSON object {}",
                self.vm
                    .str_of(self.vm.classes[object.class as usize].descriptor)
            ))),
            _ => {
                let cid = object.class;
                let metadata = if let Some(fields) = self.fields.get(&cid) {
                    fields.clone()
                } else {
                    let mut unique = BTreeMap::new();
                    for field in fields(self.vm, cid)? {
                        if field.flags & 0x80 == 0 && !field.name.starts_with('$') {
                            unique.insert(field.json_name.clone(), field);
                        }
                    }
                    let fields = Rc::new(unique.into_values().collect::<Vec<_>>());
                    self.fields.insert(cid, fields.clone());
                    fields
                };
                self.raw(b"{")?;
                for (index, field) in metadata.iter().enumerate() {
                    if index != 0 {
                        self.raw(b",")?;
                    }
                    self.string(&field.json_name)?;
                    self.raw(b":")?;
                    let value = object
                        .fields
                        .get(field.offset)
                        .copied()
                        .ok_or_else(|| error("invalid field storage"))?;
                    if field.ty.desc == "Z" {
                        self.primitive(json!(!value.is_zero()))?;
                    } else {
                        self.value(value, depth + 1).map_err(|e| {
                            error(format!(
                                "field {}.{}: {e:?}",
                                self.vm.str_of(self.vm.classes[cid as usize].descriptor),
                                field.name
                            ))
                        })?;
                    }
                }
                self.raw(b"}")
            }
        }
    }
}
pub(super) fn bytes(vm: &Vm, value: JValue, depth: usize) -> Result<Vec<u8>, NatErr> {
    bounded_bytes(vm, value, depth, MAXIMUM_BYTES)
}

pub(crate) fn bounded_bytes(
    vm: &Vm,
    value: JValue,
    depth: usize,
    limit: usize,
) -> Result<Vec<u8>, NatErr> {
    let mut encoder = Encoder {
        vm,
        output: Output {
            bytes: Vec::new(),
            limit: limit.min(MAXIMUM_BYTES),
        },
        fields: HashMap::new(),
    };
    encoder.value(value, depth)?;
    Ok(encoder.output.bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_json_preserves_escaped_text_and_canonical_map_keys() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let title = vm.alloc_string("Épisode 🎬\n\"quoted\"\\path\0");
        let boolean = alloc(&mut vm, "Ljava/lang/Boolean;", Native::BoolBox(true)).unwrap();
        let values = alloc(
            &mut vm,
            "Ljava/util/ArrayList;",
            Native::List(vec![title, boolean, JValue::Null, JValue::Long(i64::MAX)]),
        )
        .unwrap();
        let z = vm.alloc_string("z");
        let a = vm.alloc_string("a");
        let number = vm.alloc_string("7");
        let map = alloc(
            &mut vm,
            "Ljava/util/LinkedHashMap;",
            Native::Map(vec![
                (z, JValue::Int(0)),
                (a, values),
                (z, JValue::Int(9)),
                (JValue::Int(7), JValue::Int(1)),
                (number, JValue::Int(2)),
            ]),
        )
        .unwrap();
        let expected =
            json!({"7":2,"a":["Épisode 🎬\n\"quoted\"\\path\0",true,null,i64::MAX],"z":9});
        assert_eq!(bytes(&vm, map, 0).unwrap(), expected.to_string().as_bytes());
    }

    #[test]
    fn recursive_guest_graphs_and_oversized_collections_return_errors() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let list = alloc(&mut vm, "Ljava/util/ArrayList;", Native::List(vec![])).unwrap();
        vm.arena.objects[list.as_obj() as usize].native = Some(Native::List(vec![list]));
        assert!(format!("{:?}", bytes(&vm, list, 0).unwrap_err()).contains("JSON nesting limit"));
        vm.arena.objects[list.as_obj() as usize].native =
            Some(Native::List(vec![JValue::Null; 20_001]));
        assert!(format!("{:?}", bytes(&vm, list, 0).unwrap_err()).contains("JSON collection limit"));
    }

    #[test]
    fn caller_can_enforce_a_smaller_output_budget() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let value = vm.alloc_owned_string("x".repeat(400));
        assert!(bounded_bytes(&vm, value, 0, 100).is_err());
        assert_eq!(bounded_bytes(&vm, value, 0, 402).unwrap().len(), 402);
    }

    #[test]
    fn escaped_output_is_bounded_even_when_guest_string_is_smaller() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let string = vm.alloc_owned_string("\0".repeat(3 * 1024 * 1024));
        assert!(format!("{:?}", bytes(&vm, string, 0).unwrap_err()).contains("JSON output limit"));
    }
}
