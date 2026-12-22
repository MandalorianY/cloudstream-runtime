use super::*;

/// Raw encoded-value entries from `static_values` / annotation members.
#[derive(Debug, Clone, PartialEq)]
pub enum EncodedValue {
    Byte(i8),
    Short(i16),
    Char(u16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    MethodType(u32),
    MethodHandle(u32),
    String(u32),
    Type(u32),
    Field(u32),
    Method(u32),
    Enum(u32),
    Array(Vec<EncodedValue>),
    Annotation(Annotation),
    Null,
    Bool(bool),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Annotation {
    pub type_idx: u32,
    pub elements: Vec<(u32, EncodedValue)>,
}

#[derive(Default)]
pub(crate) struct ClassNesting {
    pub enclosing_class: Option<u32>,
    pub enclosing_method: Option<u32>,
    pub has_name: Option<bool>,
}

impl EncodedValue {
    /// Decode one encoded value. The header's low five bits are `value_type`;
    /// the high three bits are `value_arg` (payload byte count minus one for
    /// byte-width values, or the boolean value for `VALUE_BOOLEAN`).
    pub fn decode(c: &mut Cursor) -> Result<EncodedValue, DexError> {
        Self::decode_at(c, 0, &mut 65_536)
    }
    fn decode_at(
        c: &mut Cursor,
        depth: usize,
        remaining: &mut usize,
    ) -> Result<EncodedValue, DexError> {
        if *remaining == 0 {
            return Err(DexError::new(c.pos, "encoded value node limit exceeded"));
        }
        *remaining -= 1;
        if depth >= 32 {
            return Err(DexError::new(c.pos, "encoded value nesting limit exceeded"));
        }
        let b = c.u8()?;
        let value_type = b & 0x1f;
        let value_arg = (b >> 5) as usize;
        let size = value_arg + 1;
        let read_signed = |c: &mut Cursor, n: usize| -> Result<i64, DexError> {
            let mut v: u64 = 0;
            for i in 0..n {
                v |= u64::from(c.u8()?) << (8 * i);
            }
            // sign extend
            let shift = 64 - 8 * n;
            Ok(((v << shift) as i64) >> shift)
        };
        let read_unsigned = |c: &mut Cursor, n: usize| -> Result<u32, DexError> {
            let mut v = 0u32;
            for i in 0..n {
                v |= u32::from(c.u8()?) << (8 * i);
            }
            Ok(v)
        };
        let invalid_arg = |c: &Cursor| {
            DexError::new(
                c.pos - 1,
                format!("invalid value_arg {value_arg} for encoded value type {value_type:#x}"),
            )
        };
        match value_type {
            0x00 if value_arg == 0 => Ok(EncodedValue::Byte(read_signed(c, size)? as i8)),
            0x02 if value_arg <= 1 => Ok(EncodedValue::Short(read_signed(c, size)? as i16)),
            0x03 => Ok(EncodedValue::Char({
                if value_arg > 1 {
                    return Err(invalid_arg(c));
                }
                let mut v: u64 = 0;
                for i in 0..size {
                    v |= u64::from(c.u8()?) << (8 * i);
                }
                v as u16
            })),
            0x04 if value_arg <= 3 => Ok(EncodedValue::Int(read_signed(c, size)? as i32)),
            0x06 if value_arg <= 7 => Ok(EncodedValue::Long(read_signed(c, size)?)),
            0x10 if value_arg <= 3 => {
                // float: value_arg size <= 4, stored shifted right
                let mut v: u64 = 0;
                for i in 0..size {
                    v |= u64::from(c.u8()?) << (8 * i);
                }
                Ok(EncodedValue::Float(f32::from_bits(
                    (v << (32 - 8 * size)) as u32,
                )))
            }
            0x11 if value_arg <= 7 => {
                let mut v: u64 = 0;
                for i in 0..size {
                    v |= u64::from(c.u8()?) << (8 * i);
                }
                Ok(EncodedValue::Double(f64::from_bits(v << (64 - 8 * size))))
            }
            0x15..=0x1b if value_arg <= 3 => {
                let index = read_unsigned(c, size)?;
                Ok(match value_type {
                    0x15 => EncodedValue::MethodType(index),
                    0x16 => EncodedValue::MethodHandle(index),
                    0x17 => EncodedValue::String(index),
                    0x18 => EncodedValue::Type(index),
                    0x19 => EncodedValue::Field(index),
                    0x1a => EncodedValue::Method(index),
                    0x1b => EncodedValue::Enum(index),
                    _ => unreachable!(),
                })
            }
            0x1c if value_arg == 0 => {
                let n = c.uleb128()? as usize;
                c.check_count(n, 1)?;
                let mut items = Vec::with_capacity(n);
                for _ in 0..n {
                    items.push(EncodedValue::decode_at(c, depth + 1, remaining)?);
                }
                Ok(EncodedValue::Array(items))
            }
            0x1d if value_arg == 0 => {
                let type_idx = c.uleb128()?;
                let n = c.uleb128()? as usize;
                c.check_count(n, 2)?;
                let mut elements = Vec::with_capacity(n);
                for _ in 0..n {
                    let name_idx = c.uleb128()?;
                    let v = EncodedValue::decode_at(c, depth + 1, remaining)?;
                    elements.push((name_idx, v));
                }
                Ok(EncodedValue::Annotation(Annotation { type_idx, elements }))
            }
            0x1e if value_arg == 0 => Ok(EncodedValue::Null),
            0x1f if value_arg <= 1 => Ok(EncodedValue::Bool(value_arg != 0)),
            0x00 | 0x02..=0x04 | 0x06 | 0x10..=0x11 | 0x15..=0x1f => Err(invalid_arg(c)),
            other => Err(DexError::new(
                c.pos - 1,
                format!("unknown encoded value type {other:#x}"),
            )),
        }
    }
}

impl DexFile {
    pub fn generic_signature(&self, class: &ClassDef) -> Result<Option<String>, DexError> {
        if class.annotations_off == 0 {
            return Ok(None);
        }
        parse_runtime_signature(
            &self.data,
            class.annotations_off,
            &self.strings,
            self.signature_type_idx,
        )
    }

    pub(crate) fn class_annotation(
        &self,
        class: &ClassDef,
        descriptor: &str,
        visibility: u8,
    ) -> Result<Option<Annotation>, DexError> {
        if class.annotations_off == 0 {
            return Ok(None);
        }
        let directory = Cursor::new(&self.data);
        self.annotation_in_set(
            directory.u32_at(class.annotations_off)?,
            descriptor,
            visibility,
        )
    }

    pub(crate) fn declared_runtime_annotations(
        &self,
        class: &ClassDef,
    ) -> Result<Vec<Annotation>, DexError> {
        if class.annotations_off == 0 {
            return Ok(Vec::new());
        }
        let offset = Cursor::new(&self.data).u32_at(class.annotations_off)?;
        self.annotations_in_set(offset, None, 1)
    }

    pub(crate) fn field_annotation(
        &self,
        class: &ClassDef,
        field: u32,
        descriptor: &str,
        visibility: u8,
    ) -> Result<Option<Annotation>, DexError> {
        let offset = self.field_annotation_offset(class, field)?;
        self.annotation_in_set(offset, descriptor, visibility)
    }

    pub(crate) fn field_runtime_annotations(
        &self,
        class: &ClassDef,
        field: u32,
    ) -> Result<Vec<Annotation>, DexError> {
        let offset = self.field_annotation_offset(class, field)?;
        self.annotations_in_set(offset, None, 1)
    }

    pub(crate) fn method_runtime_annotations(
        &self,
        class: &ClassDef,
        method: u32,
    ) -> Result<Vec<Annotation>, DexError> {
        let offset = self.method_annotation_offset(class, method)?;
        self.annotations_in_set(offset, None, 1)
    }

    pub(crate) fn method_annotation(
        &self,
        class: &ClassDef,
        method: u32,
        descriptor: &str,
        visibility: u8,
    ) -> Result<Option<Annotation>, DexError> {
        let offset = self.method_annotation_offset(class, method)?;
        self.annotation_in_set(offset, descriptor, visibility)
    }

    fn method_annotation_offset(&self, class: &ClassDef, method: u32) -> Result<u32, DexError> {
        if class.annotations_off == 0 {
            return Ok(0);
        }
        let mut directory = Cursor::new(&self.data);
        directory.seek(class.annotations_off + 4)?;
        let fields = directory.u32()? as usize;
        let methods = directory.u32()? as usize;
        directory.seek(class.annotations_off + 16)?;
        directory.check_count(fields, 8)?;
        directory.seek(directory.pos + fields * 8)?;
        directory.check_count(methods, 8)?;
        for _ in 0..methods {
            let index = directory.u32()?;
            let offset = directory.u32()?;
            if index == method {
                return Ok(offset);
            }
        }
        Ok(0)
    }

    fn field_annotation_offset(&self, class: &ClassDef, field: u32) -> Result<u32, DexError> {
        if class.annotations_off == 0 {
            return Ok(0);
        }
        let mut directory = Cursor::new(&self.data);
        directory.seek(class.annotations_off + 4)?;
        let count = directory.u32()? as usize;
        directory.seek(class.annotations_off + 16)?;
        directory.check_count(count, 8)?;
        for _ in 0..count {
            let index = directory.u32()?;
            let offset = directory.u32()?;
            if index == field {
                return Ok(offset);
            }
        }
        Ok(0)
    }

    fn annotation_in_set(
        &self,
        offset: u32,
        descriptor: &str,
        visibility: u8,
    ) -> Result<Option<Annotation>, DexError> {
        let Some(annotation_type) = self.type_id_of(descriptor) else {
            return Ok(None);
        };
        Ok(self
            .annotations_in_set(offset, Some(annotation_type), visibility)?
            .pop())
    }

    fn annotations_in_set(
        &self,
        offset: u32,
        target: Option<u32>,
        visibility: u8,
    ) -> Result<Vec<Annotation>, DexError> {
        if offset == 0 {
            return Ok(Vec::new());
        }
        let mut set = Cursor::new(&self.data);
        set.seek(offset as usize)?;
        let count = set.u32()? as usize;
        set.check_count(count, 4)?;
        let mut annotations = Vec::new();
        for _ in 0..count {
            let mut item = Cursor::new(&self.data);
            item.seek(set.u32()? as usize)?;
            if item.u8()? != visibility {
                continue;
            }
            let annotation_type = item.uleb128()?;
            if target.is_some_and(|target| target != annotation_type) {
                continue;
            }
            if annotations.len() >= 256 {
                return Err(DexError::new(item.pos, "annotation set limit"));
            }
            let count = item.uleb128()? as usize;
            item.check_count(count, 2)?;
            if count > 256 {
                return Err(DexError::new(item.pos, "annotation member limit"));
            }
            let mut elements = Vec::with_capacity(count);
            for _ in 0..count {
                elements.push((item.uleb128()?, EncodedValue::decode(&mut item)?));
            }
            annotations.push(Annotation {
                type_idx: annotation_type,
                elements,
            });
            if target.is_some() {
                break;
            }
        }
        Ok(annotations)
    }

    pub(crate) fn class_nesting(&self, class: &ClassDef) -> Result<ClassNesting, DexError> {
        let mut nesting = ClassNesting::default();
        if class.annotations_off == 0 {
            return Ok(nesting);
        }
        let mut set = Cursor::new(&self.data);
        let offset = set.u32_at(class.annotations_off)? as usize;
        if offset == 0 {
            return Ok(nesting);
        }
        set.seek(offset)?;
        let count = set.u32()? as usize;
        set.check_count(count, 4)?;
        for _ in 0..count {
            let mut item = Cursor::new(&self.data);
            item.seek(set.u32()? as usize)?;
            if item.u8()? != 2 {
                continue;
            }
            let annotation = item.uleb128()?;
            let Some(name) = self
                .types
                .get(annotation as usize)
                .and_then(|i| self.strings.get(*i as usize))
            else {
                return Err(DexError::new(item.pos, "class annotation type index"));
            };
            let property = match name {
                "Ldalvik/annotation/EnclosingClass;" => "value",
                "Ldalvik/annotation/InnerClass;" => "name",
                "Ldalvik/annotation/EnclosingMethod;" => "value",
                _ => continue,
            };
            let elements = item.uleb128()? as usize;
            item.check_count(elements, 2)?;
            for _ in 0..elements {
                let key = item.uleb128()? as usize;
                let value = EncodedValue::decode(&mut item)?;
                if self.strings.get(key) != Some(property) {
                    continue;
                }
                match (property, value) {
                    ("value", EncodedValue::Type(class)) if (class as usize) < self.types.len() => {
                        nesting.enclosing_class = Some(class)
                    }
                    ("value", EncodedValue::Method(method))
                        if self.method_key(method).is_some() =>
                    {
                        nesting.enclosing_method = Some(method)
                    }
                    ("name", EncodedValue::String(_)) => nesting.has_name = Some(true),
                    ("name", EncodedValue::Null) => nesting.has_name = Some(false),
                    _ => {}
                }
            }
        }
        Ok(nesting)
    }
}

pub(crate) fn parse_runtime_signature(
    data: &[u8],
    annotations_off: usize,
    strings: &StringPool,
    signature_type_idx: Option<u32>,
) -> Result<Option<String>, DexError> {
    let Some(sig_type_idx) = signature_type_idx else {
        return Ok(None);
    };
    let c = &mut Cursor::new(data);
    c.seek(annotations_off)?;
    // annotations_directory_item: class_annotations_off + section sizes.
    let class_annotations_off = c.u32()? as usize;
    if class_annotations_off == 0 {
        return Ok(None);
    }
    c.seek(class_annotations_off)?;
    let n = c.u32()? as usize;
    for _ in 0..n {
        let ann_off = c.u32()? as usize;
        let ac = &mut Cursor::new(data);
        ac.seek(ann_off)?;
        let _visibility = ac.u8()?;
        let type_idx = ac.uleb128()?;
        let sz = ac.uleb128()? as usize;
        ac.check_count(sz, 2)?;
        let mut elements = Vec::with_capacity(sz);
        for _ in 0..sz {
            let name_idx = ac.uleb128()?;
            let v = EncodedValue::decode(ac)?;
            elements.push((name_idx, v));
        }
        if type_idx == sig_type_idx {
            for (_, v) in elements {
                if let EncodedValue::Array(items) = v {
                    let mut sig = String::new();
                    for it in items {
                        if let EncodedValue::String(s) = it {
                            sig.push_str(&strings[s as usize]);
                        }
                    }
                    if !sig.is_empty() {
                        return Ok(Some(sig));
                    }
                }
            }
        }
    }
    Ok(None)
}

impl DexFile {
    pub fn has_method_annotation(
        &self,
        descriptor: &str,
        name: &str,
        signature: &str,
        annotation: &str,
    ) -> Result<bool, DexError> {
        let Some(class) = self
            .classes
            .iter()
            .find(|c| &self.strings[self.types[c.class_idx as usize] as usize] == descriptor)
        else {
            return Ok(false);
        };
        if class.annotations_off == 0 {
            return Ok(false);
        }
        let mut cursor = Cursor::new(&self.data);
        cursor.seek(class.annotations_off + 4)?;
        let fields = cursor.u32()? as usize;
        let methods = cursor.u32()? as usize;
        let _parameters = cursor.u32()?;
        cursor.check_count(fields, 8)?;
        cursor.seek(class.annotations_off + 16 + fields * 8)?;
        cursor.check_count(methods, 8)?;
        for _ in 0..methods {
            let index = cursor.u32()? as usize;
            let offset = cursor.u32()? as usize;
            let Some(method) = self.methods.get(index) else {
                return Err(DexError::new(cursor.pos, "annotation method index"));
            };
            if &self.strings[method.name as usize] != name {
                continue;
            }
            let proto = self.protos.at(method.proto as usize);
            let mut sig = "(".to_owned();
            for ty in &proto.params {
                sig.push_str(&self.strings[self.types[*ty as usize] as usize]);
            }
            sig.push(')');
            sig.push_str(&self.strings[self.types[proto.return_type as usize] as usize]);
            if sig != signature {
                continue;
            }
            let mut set = Cursor::new(&self.data);
            set.seek(offset)?;
            let count = set.u32()? as usize;
            set.check_count(count, 4)?;
            for _ in 0..count {
                let offset = set.u32()? as usize;
                let mut item = Cursor::new(&self.data);
                item.seek(offset)?;
                let visibility = item.u8()?;
                let ty = item.uleb128()? as usize;
                if visibility == 1
                    && self
                        .types
                        .get(ty)
                        .and_then(|t| self.strings.get(*t as usize))
                        .is_some_and(|s| s == annotation)
                {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }
}
