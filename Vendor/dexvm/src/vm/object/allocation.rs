use crate::vm::*;

impl Vm {
    // ---- objects ----

    /// Allocates a host-backed object of a shim class (resolved on demand)
    /// with the given native payload. Useful to feed interceptor chains and
    /// other host objects from tests and embedders.
    pub fn alloc_native(&mut self, desc: &str, native: object::Native) -> Result<JValue, JvmError> {
        let class = self.ensure_class_by_desc(desc)?;
        // A host-created instance must have the same slots as a guest allocation.
        Ok(JValue::Obj(self.alloc_with_payload(class, Some(native))))
    }

    /// Host schemas and DEX classes use the same inherited field slot order.
    pub fn instance_field(&self, obj: u32, name: &str) -> Option<JValue> {
        let object = self.arena.get(obj)?;
        let slot = self.class_field_offset(object.class, name)?;
        object.fields.get(slot as usize).copied()
    }

    pub fn instance_field_id(&self, obj: u32, name: &str) -> Option<(usize, JValue)> {
        let object = self.arena.get(obj)?;
        let slot = self.class_field_offset(object.class, name)? as usize;
        Some((
            slot,
            object.fields.get(slot).copied().unwrap_or(JValue::Null),
        ))
    }

    pub fn instance_field_set(&mut self, obj: u32, name: &str, v: JValue) -> bool {
        let Some((index, _)) = self.instance_field_id(obj, name) else {
            return false;
        };
        let Some(slot) = self
            .arena
            .get_mut(obj)
            .and_then(|o| o.fields.get_mut(index))
        else {
            return false;
        };
        *slot = v;
        true
    }

    /// Whether the class has declared or inherited instance fields.
    pub fn class_has_instance_fields(&self, class: u32) -> bool {
        self.classes
            .get(class as usize)
            .is_some_and(|c| !c.instance_fields.is_empty())
    }

    /// Slot index of the named instance field on `class`, or `None`.
    pub fn class_field_offset(&self, class: u32, name: &str) -> Option<u32> {
        let c = self.classes.get(class as usize)?;
        c.instance_fields
            .iter()
            .position(|f| self.str_of(f.0) == name)
            .map(|i| i as u32)
    }

    /// Depth-first search for the `[B` byte array held somewhere inside an
    /// in-dex object graph (e.g. an okhttp `ResponseBody` subclass wrapping
    /// a byte container like MoeTruyen's `Lc`).
    pub fn object_bytes(&self, v: JValue) -> Option<Vec<u8>> {
        fn walk(vm: &Vm, v: JValue, depth: usize) -> Option<Vec<u8>> {
            if depth > 4 {
                return None;
            }
            if let Some(n) = crate::vm::native::payload(vm, v) {
                if let object::Native::Array(object::ArrayData::Byte(bs)) = n {
                    return Some(bs.iter().map(|&b| b as u8).collect());
                }
                return None;
            }
            let JValue::Obj(id) = v else {
                return None;
            };
            let o = vm.arena.get(id)?;
            for f in &o.fields {
                if let Some(bytes) = walk(vm, *f, depth + 1) {
                    return Some(bytes);
                }
            }
            None
        }
        walk(self, v, 0)
    }

    pub fn alloc_instance(&mut self, class_id: u32) -> Result<u32, JvmError> {
        Ok(self.alloc_with_payload(class_id, None))
    }

    pub(crate) fn alloc_with_payload(&mut self, class_id: u32, native: Option<Native>) -> u32 {
        let fields: Vec<JValue> = {
            let c = &self.classes[class_id as usize];
            c.instance_fields
                .iter()
                .map(|&(_, ty, _)| default_of(self.str_of(ty)))
                .collect()
        };
        self.arena.alloc(class_id, fields, native)
    }

    pub fn alloc_string(&mut self, s: &str) -> JValue {
        self.alloc_text(std::borrow::Cow::Borrowed(s))
    }

    /// Transfer parsed host text into the guest heap without a second string buffer.
    pub fn alloc_owned_string(&mut self, text: String) -> JValue {
        self.alloc_text(std::borrow::Cow::Owned(text))
    }

    pub fn alloc_text(&mut self, text: std::borrow::Cow<'_, str>) -> JValue {
        let s = text.as_ref();
        assert!(
            !self.arena.enforce_limits || s.len() <= 8 * 1024 * 1024,
            "guest string allocation limit exceeded"
        );
        // Store handles in the weak index. The guest already owns the string's
        // bytes, which can include an entire HTTP response.
        use std::hash::{BuildHasher, RandomState};
        let key = <RandomState as BuildHasher>::hash_one(self.runtime_strings.hasher(), s);
        if let Some(ids) = self.runtime_strings.get(&key) {
            for &id in ids {
                if matches!(&self.arena.objects[id as usize].native, Some(Native::Str(text)) if text == s)
                {
                    if self.arena.root_allocations {
                        self.arena.native_roots.push(id);
                    }
                    return JValue::Obj(id);
                }
            }
        }
        let id = self.arena.alloc(
            self.hot.string,
            Vec::new(),
            Some(Native::Str(text.into_owned())),
        );
        self.runtime_strings.entry(key).or_default().push(id);
        JValue::Obj(id)
    }

    pub fn dex_string(&mut self, dex_idx: u32, string_id: u32) -> Result<JValue, JvmError> {
        if let Some(&o) = self.string_objs.get(&(dex_idx, string_id)) {
            return Ok(JValue::Obj(o));
        }
        let s = self
            .dex_at(dex_idx)
            .strings
            .get(string_id as usize)
            .ok_or_else(|| JvmError::Resolution(format!("bad string idx {string_id}")))?;
        let o = self.arena.alloc(
            self.hot.string,
            Vec::new(),
            Some(Native::Str(s.to_string())),
        );
        self.string_objs.insert((dex_idx, string_id), o);
        Ok(JValue::Obj(o))
    }

    pub fn class_obj(&mut self, class_id: u32) -> Result<JValue, JvmError> {
        let desc = self.str_of(self.classes[class_id as usize].descriptor);
        if let [code @ (b'B' | b'C' | b'D' | b'F' | b'I' | b'J' | b'S' | b'V' | b'Z')] =
            desc.as_bytes()
        {
            return self.primitive_class_obj(*code);
        }
        if let Some(o) = self.classes[class_id as usize].class_obj {
            return Ok(JValue::Obj(o));
        }
        let class_class = self.ensure_class_by_desc("Ljava/lang/Class;")?;
        let native = Native::ClassObj(ClassOrPrim::Class(class_id));
        let o = self.arena.alloc(class_class, Vec::new(), Some(native));
        self.classes[class_id as usize].class_obj = Some(o);
        Ok(JValue::Obj(o))
    }

    pub(in crate::vm) fn primitive_class_obj(&mut self, code: u8) -> Result<JValue, JvmError> {
        if let Some(&object) = self.primitive_class_objects.get(&code) {
            return Ok(JValue::Obj(object));
        }
        let class = self.ensure_class_by_desc("Ljava/lang/Class;")?;
        let object = self.arena.alloc(
            class,
            Vec::new(),
            Some(Native::ClassObj(ClassOrPrim::Primitive(code))),
        );
        self.primitive_class_objects.insert(code, object);
        Ok(JValue::Obj(object))
    }
}
