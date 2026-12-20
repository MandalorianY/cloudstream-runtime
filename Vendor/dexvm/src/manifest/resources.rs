use std::collections::HashMap;
use std::mem::size_of;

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
    text_arrays: HashMap<u32, Vec<TextItem>>,
}

#[derive(Debug)]
enum TextItem {
    Pool(u32),
    Ref(u32),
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
    /// Cache weight of the decoded table, including strings expanded from the pool.
    pub(crate) fn cache_weight(&self) -> usize {
        fn map_size<K, V>(values: &HashMap<K, V>) -> usize {
            values.capacity() * 2 * (size_of::<(K, V)>() + 1)
        }
        let names = self
            .identifiers
            .keys()
            .map(|(kind, name)| kind.capacity() + name.capacity())
            .sum::<usize>();
        let entries = self.types.values().map(|entries| {
            map_size(entries)
                + entries
                    .values()
                    .filter_map(|value| match value {
                        ResEntry::Str(text) => Some(text.capacity()),
                        _ => None,
                    })
                    .sum::<usize>()
        });
        size_of::<Self>()
            + map_size(&self.identifiers)
            + names
            + self.values.capacity() * size_of::<String>()
            + self.values.iter().map(String::capacity).sum::<usize>()
            + map_size(&self.types)
            + entries.sum::<usize>()
            + map_size(&self.text_arrays)
            + self
                .text_arrays
                .values()
                .map(|items| items.capacity() * size_of::<TextItem>())
                .sum::<usize>()
    }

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
            let value = self.entry(current)?;
            if let ResEntry::Ref(next) = value {
                current = *next;
                continue;
            }
            return Some(value);
        }
        None
    }

    fn entry(&self, id: u32) -> Option<&ResEntry> {
        self.types.get(&((id >> 16) as u8))?.get(&(id & 0xffff))
    }

    /// The labels or values of an Android string-array in document order.
    pub fn text_array(&self, mut id: u32) -> Option<Vec<&str>> {
        let package = id >> 24;
        for _ in 0..8 {
            if let Some(items) = self.text_arrays.get(&id) {
                return items
                    .iter()
                    .map(|item| match item {
                        TextItem::Pool(index) => {
                            self.values.get(*index as usize).map(String::as_str)
                        }
                        TextItem::Ref(reference) => {
                            let mut reference = *reference;
                            for _ in 0..8 {
                                if reference >> 24 != package {
                                    return None;
                                }
                                match self.entry(reference)? {
                                    ResEntry::Str(text) => return Some(text.as_str()),
                                    ResEntry::Ref(alias) => reference = *alias,
                                    _ => return None,
                                }
                            }
                            None
                        }
                    })
                    .collect();
            }
            let ResEntry::Ref(alias) = self.entry(id)? else {
                return None;
            };
            if *alias >> 24 != package {
                return None;
            }
            id = *alias;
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
    let kind = type_names.get(type_id as usize - 1);
    for i in 0..entry_count {
        if offsets_at + 4 * i + 4 > end {
            return Err(ManifestError::Parse("entry offsets overrun".into()));
        }
        let rel = u32_at(data, offsets_at + 4 * i) as usize;
        let entry_at = off + entries_start + rel;
        if entry_at + 16 > end {
            continue;
        }
        let id = (package_id << 24) | ((type_id as u32) << 16) | i as u32;
        if let (Some(kind), Some(name)) = (kind, key_names.get(u32_at(data, entry_at + 4) as usize))
        {
            table.identifiers.insert((kind.clone(), name.clone()), id);
        }
        if u16_at(data, entry_at + 2) & 1 != 0 {
            if kind.is_some_and(|kind| kind == "array") && !table.text_arrays.contains_key(&id) {
                if let Some(items) = parse_text_array(&data[entry_at..end]) {
                    table.text_arrays.insert(id, items);
                }
            }
            continue;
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

fn parse_text_array(entry: &[u8]) -> Option<Vec<TextItem>> {
    // ResTable_map_entry has a 16-byte header. Each map's named value is 12 bytes.
    let header = entry.get(..16)?;
    let start = u16_at(header, 0) as usize;
    let count = u32_at(header, 12) as usize;
    if start < 16 || count > 512 {
        return None;
    }
    entry
        .get(start..start + count * 12)?
        .chunks_exact(12)
        .map(|item| {
            if u16_at(item, 4) != 8 {
                return None;
            }
            let value = u32_at(item, 8);
            match item[7] {
                res_type::STRING => Some(TextItem::Pool(value)),
                res_type::REFERENCE => Some(TextItem::Ref(value)),
                _ => None,
            }
        })
        .collect()
}
