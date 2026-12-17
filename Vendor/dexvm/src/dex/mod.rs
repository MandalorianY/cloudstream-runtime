//! DEX (Dalvik Executable) format parser.
//!
//! Parses `classes.dex` (and multi-dex parts) into table-oriented structures
//! that the VM can resolve lazily. Follows the DEX format specification
//! (<https://source.android.com/docs/core/runtime/dex-format>).

pub mod insn;
pub mod read;
mod tables;
pub use tables::IdTable;
mod strings;
pub use strings::StringPool;

use std::sync::{Arc, OnceLock};

use read::{Cursor, DexError};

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

#[derive(Debug, Clone)]
pub struct ProtoId {
    pub shorty: u32,
    pub return_type: u32,
    pub params: Vec<u32>,
}

#[derive(Debug, Clone)]
pub struct FieldId {
    pub class: u32,
    pub ty: u32,
    pub name: u32,
}

#[derive(Debug, Clone)]
pub struct MethodId {
    pub class: u32,
    pub proto: u32,
    pub name: u32,
}

#[derive(Debug, Clone)]
pub struct TryItem {
    pub start_addr: u32,
    pub insn_count: u16,
    /// Handler list: (type_idx, handler addr in code units). `catch_all` address if present.
    pub handlers: Vec<(u32, u32)>,
    pub catch_all: Option<u32>,
}

#[derive(Clone)]
pub struct CodeItem {
    pub registers_size: u16,
    pub ins_size: u16,
    pub outs_size: u16,
    source: DexBytes,
    insns_offset: u32,
    insns_count: u32,
    pub tries: Option<Arc<[TryItem]>>,
}

impl std::fmt::Debug for CodeItem {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("CodeItem")
            .field("registers_size", &self.registers_size)
            .field("ins_size", &self.ins_size)
            .field("outs_size", &self.outs_size)
            .field("insns_offset", &self.insns_offset)
            .field("insns_count", &self.insns_count)
            .field("tries", &self.tries)
            .finish()
    }
}

// Decode debug positions only when a guest asks for a stack frame's line.
// Malformed or absent debug data must not prevent executing the method.
fn debug_line(data: &[u8], pc: u32) -> Option<i32> {
    let mut cursor = Cursor::new(data);
    let mut line = i32::try_from(cursor.uleb128().ok()?).ok()?;
    let count = cursor.uleb128().ok()?;
    if count > 65535 {
        return None;
    }
    for _ in 0..count {
        cursor.uleb128().ok()?;
    }
    let mut position = None;
    let mut address = 0u32;
    for _ in 0..65536 {
        match cursor.u8().ok()? {
            0 => return position,
            1 => address = address.checked_add(cursor.uleb128().ok()?)?,
            2 => line = line.checked_add(cursor.sleb128().ok()?)?,
            op @ (3 | 4) => {
                for _ in 0..op {
                    cursor.uleb128().ok()?;
                }
            }
            5 | 6 | 9 => {
                cursor.uleb128().ok()?;
            }
            7 | 8 => {}
            op => {
                let delta = op - 10;
                address = address.checked_add(u32::from(delta / 15))?;
                line = line.checked_add(i32::from(delta % 15) - 4)?;
                if address <= pc {
                    position = Some(line);
                }
            }
        }
        if address > pc {
            return position;
        }
    }
    None
}

#[test]
fn debug_positions_skip_locals_and_handle_signed_deltas() {
    let data = [42, 1, 0, 14, 3, 0, 0, 0, 1, 2, 2, 0x7d, 14, 30, 0];
    assert_eq!(debug_line(&data, 1), Some(42));
    assert_eq!(debug_line(&data, 2), Some(39));
    assert_eq!(debug_line(&data, 3), Some(40));
    assert_eq!(debug_line(&data[..9], 3), None);
}

impl CodeItem {
    pub(crate) fn source_line(&self, pc: u32) -> Option<i32> {
        let start = (self.insns_offset as usize).checked_sub(8)?;
        let offset =
            u32::from_le_bytes(self.source.get(start..start + 4)?.try_into().ok()?) as usize;
        if offset == 0 {
            return None;
        }
        debug_line(self.source.get(offset..)?, pc)
    }

    fn instruction_bytes(&self) -> &[u8] {
        let start = self.insns_offset as usize;
        &self.source[start..start + self.instruction_count() * 2]
    }

    pub fn instruction_count(&self) -> usize {
        self.insns_count as usize
    }

    pub fn instructions(&self) -> impl ExactSizeIterator<Item = u16> + '_ {
        self.instruction_bytes()
            .chunks_exact(2)
            .map(|unit| u16::from_le_bytes([unit[0], unit[1]]))
    }

    pub fn decoded(&self) -> Result<Arc<insn::Decoded>, DexError> {
        if cfg!(target_endian = "little") {
            // Every pair of initialized bytes is a valid u16. Use the borrowed
            // words only when the validated range is aligned in host memory.
            let (prefix, words, suffix) = unsafe { self.instruction_bytes().align_to::<u16>() };
            if prefix.is_empty() && suffix.is_empty() {
                return insn::decode_all(words).map(Arc::new);
            }
        }
        let words: Vec<_> = self.instructions().collect();
        insn::decode_all(&words).map(Arc::new)
    }

    /// Byte offset of code-unit `pc` inside the original dex (for payload refs).
    pub fn is_wide_pair(&self, pc: usize) -> bool {
        pc + 1 < self.instruction_count()
    }
}

#[derive(Debug, Clone)]
pub struct EncodedField {
    pub field_idx: u32,
    pub access_flags: u32,
}

#[derive(Debug, Clone)]
pub struct EncodedMethod {
    pub method_idx: u32,
    pub access_flags: u32,
    pub code: Option<Arc<CodeItem>>,
}

#[derive(Debug, Clone, Default)]
pub struct ClassData {
    pub static_fields: Vec<EncodedField>,
    pub instance_fields: Vec<EncodedField>,
    pub direct_methods: Vec<EncodedMethod>,
    pub virtual_methods: Vec<EncodedMethod>,
}

#[derive(Debug, Clone)]
pub struct ClassDef {
    pub class_idx: u32,
    pub access_flags: u32,
    /// u32::MAX when the class has no superclass (java.lang.Object).
    pub superclass_idx: u32,
    interfaces_off: u32,
    pub source_file_idx: u32,
    class_data_offset: u32,
    static_values_off: u32,
    pub annotations_off: usize,
}

#[derive(Debug, Clone)]
pub struct DexFile {
    /// Raw bytes (kept for payload access / debugging).
    pub data: DexBytes,
    pub strings: StringPool,
    pub types: Vec<u32>,
    pub protos: IdTable<ProtoId>,
    pub fields: IdTable<FieldId>,
    pub methods: IdTable<MethodId>,
    pub classes: Vec<ClassDef>,
    signature_type_idx: Option<u32>,
    loaded_classes: Vec<OnceLock<Arc<ClassData>>>,
    classes_by_name: OnceLock<Vec<(u32, u32)>>,
}

#[derive(Debug, Clone)]
pub enum DexBytes {
    Owned(Arc<Vec<u8>>),
    Static(&'static [u8]),
}

impl std::ops::Deref for DexBytes {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        match self {
            Self::Owned(bytes) => bytes,
            Self::Static(bytes) => bytes,
        }
    }
}

impl DexFile {
    pub fn parse(data: &[u8]) -> Result<DexFile, DexError> {
        Self::parse_bytes(data, || DexBytes::Owned(Arc::new(data.to_vec())))
    }

    pub(crate) fn parse_owned(data: Vec<u8>) -> Result<DexFile, DexError> {
        let data = Arc::new(data);
        Self::parse_bytes(&data, || DexBytes::Owned(Arc::clone(&data)))
    }

    pub fn parse_static(data: &'static [u8]) -> Result<DexFile, DexError> {
        Self::parse_bytes(data, || DexBytes::Static(data))
    }

    fn parse_bytes(data: &[u8], backing: impl FnOnce() -> DexBytes) -> Result<DexFile, DexError> {
        let mut c = Cursor::new(data);
        let magic = c.bytes(8)?;
        if !magic.starts_with(b"dex\n") {
            return Err(DexError::new(0, "not a dex file (bad magic)"));
        }
        // version: dex/035, 036, 037, 038, 039, 040, 041
        let _version = std::str::from_utf8(&magic[4..7]).unwrap_or("???");
        let _checksum = c.u32()?;
        let _signature = c.bytes(20)?;
        let file_size = c.u32()? as usize;
        if file_size != data.len() {
            return Err(DexError::new(
                12,
                format!("file_size mismatch: {file_size} != {}", data.len()),
            ));
        }
        let header_size = c.u32()?;
        if header_size != 0x70 {
            return Err(DexError::new(
                16,
                format!("unexpected header size {header_size:#x}"),
            ));
        }
        let endian = c.u32()?;
        if endian != 0x1234_5678 {
            return Err(DexError::new(
                20,
                "unexpected endian tag (reversed-endian dex not supported)",
            ));
        }
        let _link_size = c.u32()?;
        let _link_off = c.u32()?;
        let map_off = c.u32()?;
        let string_ids_size = c.u32()? as usize;
        let string_ids_off = c.u32()? as usize;
        let type_ids_size = c.u32()? as usize;
        let type_ids_off = c.u32()? as usize;
        let proto_ids_size = c.u32()? as usize;
        let proto_ids_off = c.u32()? as usize;
        let field_ids_size = c.u32()? as usize;
        let field_ids_off = c.u32()? as usize;
        let method_ids_size = c.u32()? as usize;
        let method_ids_off = c.u32()? as usize;
        let class_defs_size = c.u32()? as usize;
        let class_defs_off = c.u32()? as usize;
        let _data_size = c.u32()?;
        let _data_off = c.u32()?;

        for (offset, count, width) in [
            (string_ids_off, string_ids_size, 4),
            (type_ids_off, type_ids_size, 4),
            (proto_ids_off, proto_ids_size, 12),
            (field_ids_off, field_ids_size, 8),
            (method_ids_off, method_ids_size, 8),
            (class_defs_off, class_defs_size, 32),
        ] {
            let mut table = Cursor::new(data);
            table.seek(offset)?;
            table.check_count(count, width)?;
        }
        let mut code_units = 0usize;
        let mut members = 0usize;
        let backing = backing();
        let strings = StringPool::read(&backing, string_ids_off, string_ids_size)?;

        // --- type ids ---
        let mut types = Vec::with_capacity(type_ids_size);
        for i in 0..type_ids_size {
            types.push(c.u32_at(type_ids_off + i * 4)?);
        }

        // A prototype's parameter list is variable-length. Validate it before exposing the index.
        for i in 0..proto_ids_size {
            let parameters = c.u32_at(proto_ids_off + i * 12 + 8)? as usize;
            let _ = type_list(data, parameters)?;
        }

        // --- class defs ---
        let signature_type_idx = types
            .iter()
            .position(|s: &u32| &strings[*s as usize] == "Ldalvik/annotation/Signature;")
            .map(|i| i as u32);
        let mut classes = Vec::with_capacity(class_defs_size);
        for i in 0..class_defs_size {
            let off = class_defs_off + i * 32;
            let class_idx = c.u32_at(off)?;
            let access_flags = c.u32_at(off + 4)?;
            let superclass_idx = c.u32_at(off + 8)?;
            let interfaces_off = c.u32_at(off + 12)? as usize;
            let source_file_idx = c.u32_at(off + 16)?;
            let annotations_off = c.u32_at(off + 20)? as usize;
            let class_data_off = c.u32_at(off + 24)? as usize;
            let static_values_off = c.u32_at(off + 28)? as usize;

            if annotations_off != 0 {
                parse_runtime_signature(data, annotations_off, &strings, signature_type_idx)?;
            }
            let _ = type_list(data, interfaces_off)?;
            // Validate the entire file up front, but retain only the offsets of class bodies.
            // Most SDK classes are never used during a provider invocation.
            if class_data_off != 0 {
                parse_class_data(data, class_data_off, &mut code_units, &mut members, None)?;
            }

            class_static_values(data, static_values_off)?;
            classes.push(ClassDef {
                class_idx,
                access_flags,
                superclass_idx,
                interfaces_off: interfaces_off as u32,
                source_file_idx,
                class_data_offset: class_data_off as u32,
                static_values_off: static_values_off as u32,
                annotations_off,
            });
        }

        // Sanity: map_list must exist and point at a valid location (we don't
        // require its content, but a malformed dex should fail early).
        if map_off == 0 {
            return Err(DexError::new(52, "missing map_list"));
        }
        let map_size = c.u32_at(map_off as usize)? as usize;
        if map_size > 128 || map_off as usize + 4 + map_size * 12 > data.len() {
            return Err(DexError::new(map_off as usize, "invalid map_list"));
        }

        let data = backing;
        Ok(DexFile {
            fields: tables::fields(&data, field_ids_off, field_ids_size),
            methods: tables::methods(&data, method_ids_off, method_ids_size),
            protos: tables::protos(&data, proto_ids_off, proto_ids_size),
            data,
            strings,
            types,
            classes_by_name: OnceLock::new(),
            signature_type_idx,
            loaded_classes: (0..classes.len()).map(|_| OnceLock::new()).collect(),
            classes,
        })
    }

    pub fn type_descriptor(&self, type_idx: u32) -> &str {
        let s = self.types.get(type_idx as usize).copied().unwrap_or(0) as usize;
        self.strings
            .get(s)
            .map(|s| s.as_ref())
            .unwrap_or("<invalid-type>")
    }

    pub fn class_data(&self, class: &ClassDef) -> Result<Option<ClassData>, DexError> {
        if class.class_data_offset == 0 {
            return Ok(None);
        }
        parse_class_data(
            &self.data,
            class.class_data_offset as usize,
            &mut 0,
            &mut 0,
            Some(&self.data),
        )
        .map(Some)
    }

    pub fn loaded_class_data(&self, index: usize) -> Result<Option<Arc<ClassData>>, DexError> {
        let class = &self.classes[index];
        if class.class_data_offset == 0 {
            return Ok(None);
        }
        let slot = &self.loaded_classes[index];
        if let Some(data) = slot.get() {
            return Ok(Some(data.clone()));
        }
        let data = self.class_data(class)?;
        Ok(data.map(|data| slot.get_or_init(|| Arc::new(data)).clone()))
    }

    pub fn interfaces(&self, class: &ClassDef) -> Result<Vec<u32>, DexError> {
        Ok(type_list(&self.data, class.interfaces_off as usize)?.collect())
    }

    pub fn static_values(&self, class: &ClassDef) -> Result<Vec<EncodedValue>, DexError> {
        class_static_values(&self.data, class.static_values_off as usize)
    }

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
        if class.annotations_off == 0 {
            return Ok(Vec::new());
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
                return self.annotations_in_set(offset, None, 1);
            }
        }
        Ok(Vec::new())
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
                    ("value", EncodedValue::Method(method)) if self.method_key(method).is_some() => {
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

    pub fn method_key(&self, method_idx: u32) -> Option<(u32, u32, u32)> {
        let m = self.methods.get(method_idx as usize)?;
        Some((m.class, m.proto, m.name))
    }

    /// Find the type id whose descriptor equals `desc`.
    pub fn type_id_of(&self, desc: &str) -> Option<u32> {
        self.types
            .iter()
            .position(|&index| self.strings.get(index as usize).is_some_and(|s| s == desc))
            .map(|index| index as u32)
    }

    /// Look up a class without decoding a descriptor at every binary search step.
    pub fn class_by_descriptor(&self, desc: &str) -> Option<usize> {
        self.lookup_class(desc, Self::descriptor_key(desc))
    }

    pub(crate) fn descriptor_key(desc: &str) -> u32 {
        use std::hash::{DefaultHasher, Hasher};
        let mut hash = DefaultHasher::new();
        hash.write(desc.as_bytes());
        hash.finish() as u32
    }

    pub(crate) fn lookup_class(&self, desc: &str, key: u32) -> Option<usize> {
        let index = self.classes_by_name.get_or_init(|| {
            // DEX class counts are u32. Keep the index at eight bytes per class
            // and preserve the first definition for duplicate descriptors.
            let mut entries: Vec<_> = self
                .classes
                .iter()
                .enumerate()
                .map(|(i, class)| {
                    (
                        Self::descriptor_key(self.type_descriptor(class.class_idx)),
                        i as u32,
                    )
                })
                .collect();
            entries.sort_unstable();
            entries
        });
        let start = index.partition_point(|&(hash, _)| hash < key);
        index[start..]
            .iter()
            .take_while(|&&(hash, _)| hash == key)
            .map(|&(_, i)| i as usize)
            .find(|&i| self.type_descriptor(self.classes[i].class_idx) == desc)
    }
}

// Keep cold class metadata inside the validated DEX. Only a loaded class needs owned values.
fn type_list(data: &[u8], offset: usize) -> Result<impl Iterator<Item = u32> + '_, DexError> {
    let mut c = Cursor::new(data);
    let list = if offset == 0 {
        &data[..0]
    } else {
        c.seek(offset)?;
        let count = c.u32()? as usize;
        c.check_count(count, 2)?;
        c.bytes(count * 2)?
    };
    Ok(list
        .chunks_exact(2)
        .map(|pair| u32::from(u16::from_le_bytes([pair[0], pair[1]]))))
}

fn class_static_values(data: &[u8], offset: usize) -> Result<Vec<EncodedValue>, DexError> {
    if offset == 0 {
        return Ok(Vec::new());
    }
    let mut cursor = Cursor::new(data);
    cursor.seek(offset)?;
    let count = cursor.uleb128()? as usize;
    cursor.check_count(count, 1)?;
    (0..count)
        .map(|_| EncodedValue::decode(&mut cursor))
        .collect()
}

/// Parses the class annotations of the class whose `annotations_off`
/// (class_def field) points at an `annotations_directory_item` and returns
/// the runtime generic signature string from any
/// `Ldalvik/annotation/Signature;` class annotation (value = array of
/// strings).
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

fn parse_class_data(
    data: &[u8],
    off: usize,
    code_units: &mut usize,
    members: &mut usize,
    source: Option<&DexBytes>,
) -> Result<ClassData, DexError> {
    let c = &mut Cursor::new(data);
    c.seek(off)?;
    let static_fields_size = c.uleb128()? as usize;
    let instance_fields_size = c.uleb128()? as usize;
    let direct_methods_size = c.uleb128()? as usize;
    let virtual_methods_size = c.uleb128()? as usize;

    *members = members.saturating_add(
        static_fields_size + instance_fields_size + direct_methods_size + virtual_methods_size,
    );
    if *members > 1_048_576 {
        return Err(DexError::new(off, "DEX cumulative member limit exceeded"));
    }
    c.check_count(static_fields_size, 2)?;
    let mut static_fields = Vec::with_capacity(source.map_or(0, |_| static_fields_size));
    let mut idx = 0u32;
    for _ in 0..static_fields_size {
        idx += c.uleb128()?;
        let access_flags = c.uleb128()?;
        if source.is_some() {
            static_fields.push(EncodedField {
                field_idx: idx,
                access_flags,
            });
        }
    }
    c.check_count(instance_fields_size, 2)?;
    let mut instance_fields = Vec::with_capacity(source.map_or(0, |_| instance_fields_size));
    let mut idx = 0u32;
    for _ in 0..instance_fields_size {
        idx += c.uleb128()?;
        let access_flags = c.uleb128()?;
        if source.is_some() {
            instance_fields.push(EncodedField {
                field_idx: idx,
                access_flags,
            });
        }
    }
    c.check_count(direct_methods_size, 3)?;
    let mut direct_methods = Vec::with_capacity(source.map_or(0, |_| direct_methods_size));
    let mut idx = 0u32;
    for _ in 0..direct_methods_size {
        idx += c.uleb128()?;
        let access_flags = c.uleb128()?;
        let code_off = c.uleb128()?;
        let code = if code_off == 0 {
            None
        } else {
            parse_code_item(data, code_off as usize, code_units, source)?.map(Arc::new)
        };
        if source.is_some() {
            direct_methods.push(EncodedMethod {
                method_idx: idx,
                access_flags,
                code,
            });
        }
    }
    c.check_count(virtual_methods_size, 3)?;
    let mut virtual_methods = Vec::with_capacity(source.map_or(0, |_| virtual_methods_size));
    let mut idx = 0u32;
    for _ in 0..virtual_methods_size {
        idx += c.uleb128()?;
        let access_flags = c.uleb128()?;
        let code_off = c.uleb128()?;
        let code = if code_off == 0 {
            None
        } else {
            parse_code_item(data, code_off as usize, code_units, source)?.map(Arc::new)
        };
        if source.is_some() {
            virtual_methods.push(EncodedMethod {
                method_idx: idx,
                access_flags,
                code,
            });
        }
    }
    Ok(ClassData {
        static_fields,
        instance_fields,
        direct_methods,
        virtual_methods,
    })
}

fn parse_code_item(
    data: &[u8],
    off: usize,
    code_units: &mut usize,
    source: Option<&DexBytes>,
) -> Result<Option<CodeItem>, DexError> {
    let c = &mut Cursor::new(data);
    c.seek(off)?;
    let registers_size = c.u16()?;
    let ins_size = c.u16()?;
    let outs_size = c.u16()?;
    if ins_size > registers_size {
        return Err(DexError::new(off, "method input registers exceed frame"));
    }
    let tries_size = c.u16()?;
    let _debug_info_off = c.u32()?;
    let insns_size = c.u32()? as usize;
    *code_units = code_units.saturating_add(insns_size);
    if insns_size > 65_536 || *code_units > 2_097_152 {
        return Err(DexError::new(
            off,
            "DEX instruction allocation limit exceeded",
        ));
    }
    let insns_offset = u32::try_from(c.pos)
        .map_err(|_| DexError::new(off, "DEX instruction offset exceeds u32"))?;
    c.bytes(insns_size * 2)?;
    // align to 4 bytes for the try list
    if (tries_size > 0) && (insns_size % 2 == 1) {
        c.u16()?; // padding
    }
    let mut tries = Vec::new();
    // handler_off values are relative to the start of the
    // encoded_catch_handler_list, which begins right after the tries array
    // (each try item is 8 bytes: start_addr u32, insn_count u16, handler_off u16).
    let tries_start = c.pos;
    for _ in 0..tries_size {
        let start_addr = c.u32()?;
        let insn_count = c.u16()?;
        let handler_off = c.u16()? as usize;
        // handler list starts at handler_off relative to the encoded_catch_handler_list
        let list_pos = tries_start + tries_size as usize * 8 + handler_off;
        let saved = c.pos;
        c.seek(list_pos)?;
        let n = c.sleb128()?;
        let mut handlers = Vec::new();
        let mut catch_all = None;
        if n > 0 {
            for _ in 0..n {
                let type_idx = c.uleb128()?;
                let addr = c.uleb128()?;
                if source.is_some() {
                    handlers.push((type_idx, addr));
                }
            }
        } else {
            for _ in 0..-n {
                let type_idx = c.uleb128()?;
                let addr = c.uleb128()?;
                if source.is_some() {
                    handlers.push((type_idx, addr));
                }
            }
            catch_all = Some(c.uleb128()?);
        }
        c.seek(saved)?;
        if source.is_some() {
            tries.push(TryItem {
                start_addr,
                insn_count,
                handlers,
                catch_all,
            });
        }
    }
    Ok(source.map(|source| CodeItem {
        registers_size,
        ins_size,
        outs_size,
        source: source.clone(),
        insns_offset,
        insns_count: insns_size as u32,
        tries: (!tries.is_empty()).then(|| tries.into()),
    }))
}

/// Iterate over a type_list (shared helper used for interface lists etc.).
pub fn read_type_list(c: &mut Cursor, off: usize) -> Result<Vec<u32>, DexError> {
    if off == 0 {
        return Ok(Vec::new());
    }
    let n = c.u32_at(off)? as usize;
    let mut list = Cursor::new(c.data);
    list.seek(off + 4)?;
    list.check_count(n, 2)?;
    let mut v = Vec::with_capacity(n);
    for j in 0..n {
        v.push(c.u16_at(off + 4 + j * 2)? as u32);
    }
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Minimal hand-assembled dex: header + one string "hi" + empty tables.
    fn minimal_dex() -> Vec<u8> {
        let mut d = Vec::new();
        d.extend_from_slice(b"dex\n035\0");
        d.extend_from_slice(&[0u8; 4]); // checksum
        d.extend_from_slice(&[0u8; 20]); // signature
        let file_size = 0x88; // header(0x70) + string_id(4) + string data(4) + map(16)
        d.extend_from_slice(&(file_size as u32).to_le_bytes());
        d.extend_from_slice(&0x70u32.to_le_bytes()); // header_size
        d.extend_from_slice(&0x1234_5678u32.to_le_bytes()); // endian
        d.extend_from_slice(&0u32.to_le_bytes()); // link_size
        d.extend_from_slice(&0u32.to_le_bytes()); // link_off
        d.extend_from_slice(&0x78u32.to_le_bytes()); // map_off
        d.extend_from_slice(&1u32.to_le_bytes()); // string_ids_size
        d.extend_from_slice(&0x70u32.to_le_bytes()); // string_ids_off
        d.extend_from_slice(&0u32.to_le_bytes()); // type_ids_size
        d.extend_from_slice(&0u32.to_le_bytes()); // type_ids_off
        d.extend_from_slice(&0u32.to_le_bytes()); // proto_ids_size
        d.extend_from_slice(&0u32.to_le_bytes()); // proto_ids_off
        d.extend_from_slice(&0u32.to_le_bytes()); // field_ids_size
        d.extend_from_slice(&0u32.to_le_bytes()); // field_ids_off
        d.extend_from_slice(&0u32.to_le_bytes()); // method_ids_size
        d.extend_from_slice(&0u32.to_le_bytes()); // method_ids_off
        d.extend_from_slice(&0u32.to_le_bytes()); // class_defs_size
        d.extend_from_slice(&0u32.to_le_bytes()); // class_defs_off
        d.extend_from_slice(&0u32.to_le_bytes()); // data_size
        d.extend_from_slice(&0u32.to_le_bytes()); // data_off
                                                  // string_ids[0] = offset of string_data at 0x74
        d.extend_from_slice(&0x74u32.to_le_bytes());
        // string_data "hi": uleb utf16_len=2, bytes 'h','i', NUL
        d.push(2);
        d.extend_from_slice(b"hi\0");
        // map_list: one entry: type 0x0000 (header), size 1, off 0
        d.extend_from_slice(&1u32.to_le_bytes());
        d.extend_from_slice(&0x0000u32.to_le_bytes());
        d.extend_from_slice(&1u32.to_le_bytes());
        d.extend_from_slice(&0u32.to_le_bytes());
        d
    }

    #[test]
    fn class_index_verifies_descriptor_and_keeps_first_definition() {
        let mut dex = DexFile::parse(&minimal_dex()).unwrap();
        dex.types.push(0);
        let class = ClassDef {
            class_idx: 0,
            access_flags: 0,
            superclass_idx: u32::MAX,
            interfaces_off: 0,
            source_file_idx: u32::MAX,
            class_data_offset: 0,
            static_values_off: 0,
            annotations_off: 0,
        };
        dex.classes.extend([class.clone(), class]);
        assert_eq!(dex.class_by_descriptor("hi"), Some(0));
        // Simulate a key collision: the hash alone never grants a match.
        assert_eq!(
            dex.lookup_class("other", DexFile::descriptor_key("hi")),
            None
        );
    }

    #[test]
    fn code_decodes_from_shared_dex_bytes_with_either_alignment() {
        for offset in [0, 1] {
            let mut raw = vec![0; offset + 16];
            raw[offset + 12..offset + 16].copy_from_slice(&1u32.to_le_bytes());
            raw.extend_from_slice(&0x000eu16.to_le_bytes());
            let source = DexBytes::Owned(Arc::new(raw));
            let code = parse_code_item(&source, offset, &mut 0, Some(&source))
                .unwrap()
                .unwrap();
            drop(source);

            assert_eq!(code.instructions().collect::<Vec<_>>(), vec![0x000e]);
            assert!(matches!(
                code.decoded().unwrap().insns[0],
                insn::Insn::ReturnVoid
            ));
            assert!(code.tries.is_none());
        }
    }

    #[test]
    fn parses_minimal_dex() {
        let dex = DexFile::parse(&minimal_dex()).expect("parse");
        assert_eq!(dex.strings.len(), 1);
        assert_eq!(&dex.strings[0], "hi");
        assert!(dex.types.is_empty());
    }

    #[test]
    fn parser_reuses_owned_bytecode_buffer() {
        let bytes = minimal_dex();
        let address = bytes.as_ptr();
        let dex = DexFile::parse_owned(bytes).expect("parse");
        assert_eq!(dex.data.as_ptr(), address);
    }

    #[test]
    fn rejects_bad_magic() {
        assert!(DexFile::parse(b"notadex........").is_err());
    }

    #[test]
    fn rejects_reversed_endian() {
        let mut d = minimal_dex();
        d[40..44].copy_from_slice(&0x7856_3412u32.to_le_bytes());
        assert!(DexFile::parse(&d).is_err());
    }

    #[test]
    fn decode_mutf8_with_nul() {
        assert_eq!(read::decode_mutf8(b"a\xc0\x80b\0").unwrap(), "a\u{0}b");
        assert_eq!(read::decode_mutf8(b"h\xc3\xa9llo\0").unwrap(), "héllo");
    }

    #[test]
    fn sleb128_roundtrip() {
        let mut c = Cursor::new(&[0xc0, 0xbb, 0x78]); // -123456 (encoded)
        assert_eq!(c.sleb128().unwrap(), -123456);
    }

    #[test]
    fn decodes_encoded_value_header_and_fixed_width_indices() {
        let mut byte = Cursor::new(&[0x00, 0xfe]);
        assert_eq!(
            EncodedValue::decode(&mut byte).unwrap(),
            EncodedValue::Byte(-2)
        );

        let mut int = Cursor::new(&[0x24, 0x34, 0x12]);
        assert_eq!(
            EncodedValue::decode(&mut int).unwrap(),
            EncodedValue::Int(0x1234)
        );

        let mut string = Cursor::new(&[0x37, 0x34, 0x12]);
        assert_eq!(
            EncodedValue::decode(&mut string).unwrap(),
            EncodedValue::String(0x1234)
        );

        let mut false_value = Cursor::new(&[0x1f]);
        assert_eq!(
            EncodedValue::decode(&mut false_value).unwrap(),
            EncodedValue::Bool(false)
        );
        let mut true_value = Cursor::new(&[0x3f]);
        assert_eq!(
            EncodedValue::decode(&mut true_value).unwrap(),
            EncodedValue::Bool(true)
        );
    }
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
