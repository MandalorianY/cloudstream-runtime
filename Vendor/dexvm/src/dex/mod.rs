//! DEX (Dalvik Executable) format parser.
//!
//! Parses `classes.dex` (and multi-dex parts) into table-oriented structures
//! that the VM can resolve lazily. Follows the DEX format specification
//! (<https://source.android.com/docs/core/runtime/dex-format>).

mod deferred;
pub mod insn;
pub mod read;
pub use deferred::DeferredLibraries;
mod tables;
pub use tables::IdTable;
mod strings;
pub use strings::StringPool;

use std::sync::{Arc, OnceLock};

use read::{Cursor, DexError};

mod annotations;
mod class_data;
mod code;
pub(crate) use annotations::parse_runtime_signature;
pub(crate) use annotations::ClassNesting;
pub use annotations::{Annotation, EncodedValue};
use class_data::{class_static_values, parse_class_data, type_list};
pub use class_data::{ClassData, ClassDef, EncodedField, EncodedMethod};
pub use code::{CodeItem, TryItem};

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

struct Header {
    map_off: u32,
    string_ids_size: usize,
    string_ids_off: usize,
    type_ids_size: usize,
    type_ids_off: usize,
    proto_ids_size: usize,
    proto_ids_off: usize,
    field_ids_size: usize,
    field_ids_off: usize,
    method_ids_size: usize,
    method_ids_off: usize,
    class_defs_size: usize,
    class_defs_off: usize,
}

impl Header {
    fn read(data: &[u8]) -> Result<Self, DexError> {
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
        Ok(Self {
            map_off,
            string_ids_size,
            string_ids_off,
            type_ids_size,
            type_ids_off,
            proto_ids_size,
            proto_ids_off,
            field_ids_size,
            field_ids_off,
            method_ids_size,
            method_ids_off,
            class_defs_size,
            class_defs_off,
        })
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
        let Header {
            map_off,
            string_ids_size,
            string_ids_off,
            type_ids_size,
            type_ids_off,
            proto_ids_size,
            proto_ids_off,
            field_ids_size,
            field_ids_off,
            method_ids_size,
            method_ids_off,
            class_defs_size,
            class_defs_off,
        } = Header::read(data)?;
        let c = Cursor::new(data);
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
mod tests;
