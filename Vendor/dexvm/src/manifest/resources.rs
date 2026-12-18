use std::collections::HashMap;

use super::{chunk_header, parse_string_pool, pool_size, u16_at, u32_at, ManifestError};

// ---------------------------------------------------------------------------
// Binary resource stream (`resources.arsc`)
// ---------------------------------------------------------------------------

/// What an entry in the resource table ultimately resolves to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResEntry {
    /// A string value: either a `@string/...` label or, for raw resources
    /// (icons, drawables), the APK entry path (e.g. `res/9w.png`) — aapt2
    /// encodes both as `TYPE_STRING`.
    Str(String),
    /// An integer value.
    Int(i64),
    /// A reference to another resource id (`@0x7f010000`); the outer
    /// [`ResourceTable::resolve`] follows the chain.
    Ref(u32),
}

/// The parts of a `resources.arsc` table needed to resolve resource ids.
#[derive(Debug, Default)]
pub struct ResourceTable {
    pub identifiers: HashMap<(String, String), u32>,
    /// The table-level string pool (file paths, string values).
    values: Vec<String>,
    /// `type id -> entry index -> resolved entry`.
    types: HashMap<u8, HashMap<u32, ResEntry>>,
}

/// Android `Res_value` data types (the ones relevant here).
pub(super) mod res_type {
    pub const REFERENCE: u8 = 0x01;
    pub const STRING: u8 = 0x03;
    pub const INT_DEC: u8 = 0x10;
    pub const INT_HEX: u8 = 0x11;
    pub const INT_BOOLEAN: u8 = 0x12;
}

impl ResourceTable {
    /// Parses the binary resource table. The container-relative layout is:
    /// a table-level string pool, then one package chunk holding the type
    /// and key string pools plus the per-type entry chunks.
    pub fn parse(data: &[u8]) -> Result<ResourceTable, ManifestError> {
        let mut table = ResourceTable::default();
        let mut off = 0usize;
        let mut first = true;
        while off + 8 <= data.len() {
            let (ctype, _, size) = chunk_header(data, off)?;
            if std::env::var("DEXVM_TRACE").is_ok() {
                eprintln!("arsc walk off={off} ctype={ctype:#06x} size={size}");
            }
            let end = off
                .checked_add(size as usize)
                .filter(|e| *e <= data.len())
                .ok_or_else(|| ManifestError::Parse(format!("chunk @{off} overruns")))?;
            match ctype {
                0x0002 => {
                    // The table header chunk's size field only covers the
                    // leading header; the value pool and package chunks are
                    // siblings right after it, so advance by the 12-byte
                    // ResTable_header instead.
                    off = 12;
                    continue;
                }
                0x0001 if first => {
                    // Table-level (value) string pool.
                    table.values = parse_string_pool(data, off)?.0;
                    first = false;
                }
                0x0001 => {
                    // Type or key pool: consumed by the package chunk.
                }
                0x0200 => parse_package(data, off, end, &mut table)?,
                0x0201 => parse_type_chunk(data, off, end, &mut table, &[], &[], 0x7f)?,
                _ => {}
            }
            off = end;
        }
        Ok(table)
    }

    /// Resolves a resource id (`0x7fpptttt` = package `pp`, type `tt`,
    /// entry `tttt`) to its entry, following reference chains.
    pub fn resolve(&self, resource_id: u32) -> Option<&ResEntry> {
        let mut current = resource_id;
        for _ in 0..8 {
            let type_id = ((current >> 16) & 0xff) as u8;
            let entry = current & 0xffff;
            let value = self.types.get(&type_id)?.get(&entry)?;
            if let ResEntry::Ref(next) = value {
                current = *next;
                continue;
            }
            return Some(value);
        }
        None
    }

    /// The APK entry path behind a resource id (e.g. `res/9w.png`). Raw
    /// resources are `TYPE_STRING` values whose string *is* the entry path.
    pub fn path(&self, resource_id: u32) -> Option<String> {
        self.string(resource_id)
    }

    /// The string value behind a resource id (a `@string/...` label or a
    /// raw-resource file path).
    pub fn string(&self, resource_id: u32) -> Option<String> {
        match self.resolve(resource_id) {
            Some(ResEntry::Str(s)) => Some(s.clone()),
            _ => None,
        }
    }
}

/// Parses the package chunk: package id, the type/key string pools (their
/// offsets are relative to the package chunk start), and the per-type
/// entry chunks that follow (parsed by the outer walk).
fn parse_package(
    data: &[u8],
    off: usize,
    end: usize,
    table: &mut ResourceTable,
) -> Result<(), ManifestError> {
    if off + 280 > end {
        return Err(ManifestError::Parse("truncated package chunk".into()));
    }
    // ResTable_package: id u8 + 3 pad, name u16[128], typeStrings u32,
    // lastPublicType u32, keyStrings u32, lastPublicKey u32.
    let type_strings = u32_at(data, off + 268) as usize;
    let key_strings = u32_at(data, off + 276) as usize;
    if off + type_strings + 28 > end || off + key_strings + 28 > end {
        return Err(ManifestError::Parse(
            "package pool offset out of range".into(),
        ));
    }
    // Both pools are only needed structurally: type chunk keys resolve
    // through the key pool during type-chunk parsing, which is not
    // validated further here.
    let type_names = parse_string_pool(data, off + type_strings)?.0;
    let key_names = parse_string_pool(data, off + key_strings)?.0;
    let package_id = u32_at(data, off + 8);
    let mut off2 = off + key_strings + pool_size(data, off + key_strings)?;
    while off2 + 8 <= end {
        let (ctype, _, size) = chunk_header(data, off2)?;
        if std::env::var("DEXVM_TRACE").is_ok() {
            eprintln!("arsc pkg walk off={off2} ctype={ctype:#06x} size={size}");
        }
        let cend = off2 + size as usize;
        if cend > end {
            break;
        }
        if ctype == 0x0201 {
            parse_type_chunk(data, off2, cend, table, &type_names, &key_names, package_id)?;
        }
        off2 = cend;
    }
    Ok(())
}

fn parse_type_chunk(
    data: &[u8],
    off: usize,
    end: usize,
    table: &mut ResourceTable,
    type_names: &[String],
    key_names: &[String],
    package_id: u32,
) -> Result<(), ManifestError> {
    // ResTable_type: id u8, res0 u8, res1 u16, entryCount u32,
    // entriesStart u32, config (size field + payload), entry offsets,
    // entries. The offset table directly follows the config block, while
    // the offsets are relative to entriesStart (some builders write an
    // entriesStart that includes a trailing flags word after the config).
    if off + 24 > end {
        return Err(ManifestError::Parse("truncated type chunk".into()));
    }
    let type_id = data[off + 8];
    let entry_count = u32_at(data, off + 12) as usize;
    let entries_start = u32_at(data, off + 16) as usize;
    let config_size = u32_at(data, off + 20) as usize;
    if entry_count == 0 || type_id == 0 {
        return Ok(());
    }
    let offsets_at = off + 20 + config_size;
    let entries = table.types.entry(type_id).or_default();
    for i in 0..entry_count {
        if offsets_at + 4 * i + 4 > end {
            return Err(ManifestError::Parse("entry offsets overrun".into()));
        }
        let rel = u32_at(data, offsets_at + 4 * i) as usize;
        let entry_at = off + entries_start + rel;
        if entry_at + 16 > end {
            continue;
        }
        if let (Some(kind), Some(name)) = (
            type_names.get(type_id as usize - 1),
            key_names.get(u32_at(data, entry_at + 4) as usize),
        ) {
            table.identifiers.insert(
                (kind.clone(), name.clone()),
                (package_id << 24) | ((type_id as u32) << 16) | i as u32,
            );
        }
        // ResTable_entry: size u16, flags u16, key u32, then Res_value.
        let (vsize, _vres0, vtype, vdata) = {
            let v = entry_at + 8;
            (
                u16_at(data, v) as usize,
                data[v + 2],
                data[v + 3],
                u32_at(data, v + 4),
            )
        };
        if vsize < 8 {
            continue;
        }
        let entry = match vtype {
            res_type::REFERENCE => ResEntry::Ref(vdata),
            res_type::STRING => {
                let idx = vdata as usize;
                let value = table
                    .values
                    .get(idx)
                    .ok_or_else(|| ManifestError::Parse(format!("value string {idx} missing")))?
                    .clone();
                ResEntry::Str(value)
            }
            res_type::INT_DEC | res_type::INT_HEX | res_type::INT_BOOLEAN => {
                ResEntry::Int(i64::from(vdata as i32))
            }
            _ => continue,
        };
        if std::env::var("DEXVM_TRACE").is_ok() {
            eprintln!("arsc type {type_id} entry {i}: {entry:?} (vtype {vtype:#04x})");
        }
        // Several type chunks may describe the same (type, entry) across
        // density configs; the first chunk is the default config, so
        // first-wins keeps the canonical value.
        entries.entry(i as u32).or_insert(entry);
    }
    Ok(())
}
