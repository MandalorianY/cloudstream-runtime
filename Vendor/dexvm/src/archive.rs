//! Indexed package resources. Only DEX entries are inflated during preparation.
use crate::context::ContextError;
use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Read};
use std::sync::Arc;
use zip::ZipArchive;

type PackageArchive = ZipArchive<Cursor<PackageSnapshot>>;
const MAX_EXPANDED_BYTES: u64 = 128 * 1024 * 1024;
const MAX_ARCHIVE_ENTRIES: usize = 4096;

/// Inspect one small entry without preparing code. Check the directory count
/// before opening the archive: a ZIP reader may collapse duplicate names.
pub fn archive_metadata(
    data: &[u8],
    key: &str,
    limit: u64,
) -> Result<(Vec<u8>, HashMap<String, u64>), &'static str> {
    let bad = "invalidArchive";
    if !(22..=64 * 1024 * 1024).contains(&data.len()) {
        return Err(bad);
    }
    let word = |n: usize| u16::from_le_bytes([data[n], data[n + 1]]) as usize;
    let end = (data.len().saturating_sub(65557)..=data.len() - 22)
        .rev()
        .find(|&n| data[n..].starts_with(b"PK\x05\x06") && n + 22 + word(n + 20) == data.len())
        .ok_or(bad)?;
    let count = word(end + 10);
    if word(end + 4) != 0
        || word(end + 6) != 0
        || word(end + 8) != count
        || count > MAX_ARCHIVE_ENTRIES
    {
        return Err("unsupportedArchive");
    }
    let long = |i| word(i) + (word(i + 2) << 16);
    if long(end + 12).checked_add(long(end + 16)) != Some(end) {
        return Err(bad);
    }
    let mut archive = ZipArchive::new(Cursor::new(data)).map_err(|_| bad)?;
    if archive.len() != count {
        return Err(bad);
    }
    let mut remaining = MAX_EXPANDED_BYTES;
    let mut files = HashMap::new();
    for index in 0..count {
        let file = archive.by_index_raw(index).map_err(|_| bad)?;
        let name = std::str::from_utf8(file.name_raw()).map_err(|_| bad)?;
        if file.encrypted()
            || name.starts_with('/')
            || name.contains(['\\', ':'])
            || name.split('/').any(|p| p == "..")
            || files.insert(name.to_owned(), file.size()).is_some()
        {
            return Err(bad);
        }
        remaining = remaining.checked_sub(file.size()).ok_or("tooLarge")?;
        if name == key {
            let at = usize::try_from(file.header_start()).map_err(|_| bad)?;
            let local = data
                .get(at..)
                .filter(|s| s.len() >= 30 && s.starts_with(b"PK\x03\x04"))
                .ok_or(bad)?;
            if local.get(30..30 + word(at + 26)) != Some(key.as_bytes())
                || word(at + 8) != word(file.central_header_start() as usize + 10)
                || file.size() == 0
                || file.size() > limit
                || file.compressed_size() > limit
            {
                return Err(bad);
            }
            if !matches!(
                file.compression(),
                zip::CompressionMethod::Stored | zip::CompressionMethod::Deflated
            ) {
                return Err("unsupportedArchive");
            }
        }
    }
    let entry = archive.by_name(key).map_err(|_| bad)?;
    let size = entry.size();
    let mut raw = Vec::new();
    entry
        .take(size + 1)
        .read_to_end(&mut raw)
        .map_err(|_| bad)?;
    if raw.len() as u64 != size {
        return Err(bad);
    }
    Ok((raw, files))
}

/// Immutable bytes that can outlive the invocation which prepared the archive index.
#[derive(Clone)]
pub struct PackageSnapshot {
    bytes: Arc<dyn AsRef<[u8]> + Send + Sync>,
    digest: Arc<std::sync::OnceLock<String>>,
}

impl PackageSnapshot {
    pub fn new(bytes: impl AsRef<[u8]> + Send + Sync + 'static) -> Self {
        Self {
            bytes: Arc::new(bytes),
            digest: Default::default(),
        }
    }

    /// Reuse a live verified owner, never an address or path alone. The weak
    /// index does not keep an evicted program or its host buffers alive.
    pub fn verified(self, expected: &str) -> Option<Self> {
        use std::sync::{Mutex, Weak};
        type Bytes = dyn AsRef<[u8]> + Send + Sync;
        type Entry = (Weak<Bytes>, Weak<std::sync::OnceLock<String>>);
        static LIVE: Mutex<Vec<Entry>> = Mutex::new(Vec::new());
        let candidate = {
            let mut live = LIVE
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            live.retain(|(bytes, _)| bytes.strong_count() != 0);
            live.iter().find_map(|(bytes, digest)| {
                let digest = digest.upgrade()?;
                if digest.get()? != expected {
                    return None;
                }
                Some(Self {
                    bytes: bytes.upgrade()?,
                    digest,
                })
            })
        };
        if let Some(old) = candidate {
            if std::ptr::eq(old.as_ref(), self.as_ref()) || old.as_ref() == self.as_ref() {
                return Some(old);
            }
            return None;
        }
        if self.fingerprint() != expected {
            return None;
        }
        let mut live = LIVE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if live.len() < 64 {
            live.push((Arc::downgrade(&self.bytes), Arc::downgrade(&self.digest)));
        }
        Some(self)
    }

    /// Cache only on this immutable owner. Never trust a path, timestamp or caller-supplied digest.
    pub fn fingerprint(&self) -> &str {
        self.digest
            .get_or_init(|| crate::vm::execution::package_fingerprint(self.as_ref()))
    }
}

impl AsRef<[u8]> for PackageSnapshot {
    fn as_ref(&self) -> &[u8] {
        self.bytes.as_ref().as_ref()
    }
}

struct Entry {
    archive: Arc<PackageArchive>,
    index: usize,
    size: usize,
}

#[derive(Default)]
pub(crate) struct ArchiveResources {
    // Only the primary archive is addressable as a code source. Never expose
    // SDK archives through this handle, even if a library also has resources.
    pub(crate) application: Option<(usize, PackageSnapshot)>,
    files: HashMap<String, Entry>,
    pub(crate) archive_bytes: usize,
}

pub(crate) const APPLICATION_PATH: &str = "/__guest__/application.cs3";

impl ArchiveResources {
    #[cfg(any(feature = "android", feature = "okhttp"))]
    pub(crate) fn application_file(&self, path: &str) -> Option<&PackageSnapshot> {
        if path != APPLICATION_PATH {
            return None;
        }
        self.application.as_ref().map(|(_, snapshot)| snapshot)
    }

    pub(crate) fn owns_dex(&self, index: u32) -> bool {
        self.application
            .as_ref()
            .is_some_and(|(count, _)| (index as usize) < *count)
    }

    pub(crate) fn contains(&self, name: &str) -> bool {
        self.files.contains_key(name)
    }

    pub(crate) fn read(
        &self,
        name: &str,
        reserve: impl FnOnce(usize) -> Result<(), ContextError>,
    ) -> Result<Option<Vec<u8>>, ContextError> {
        let Some(entry) = self.files.get(name) else {
            return Ok(None);
        };
        reserve(entry.size)?;
        // ZipArchive clones only its cursor and the shared index.
        let mut archive = entry.archive.as_ref().clone();
        read_entry(&mut archive, entry.index, entry.size).map(Some)
    }

    pub(crate) fn load(
        &mut self,
        application: bool,
        data: &[u8],
        snapshot: Option<PackageSnapshot>,
        reserve: &impl Fn(usize) -> Result<(), ContextError>,
        mut parse_dex: impl FnMut(Vec<u8>) -> Result<(), ContextError>,
    ) -> Result<(), ContextError> {
        let snapshot = match snapshot.filter(|snapshot| std::ptr::eq(snapshot.as_ref(), data)) {
            Some(snapshot) => snapshot,
            None => {
                reserve(data.len())?;
                PackageSnapshot::new(data.to_vec())
            }
        };
        let mut archive = ZipArchive::new(Cursor::new(snapshot.clone())).map_err(bad_archive)?;
        if archive.len() > MAX_ARCHIVE_ENTRIES {
            return Err(bad_archive("too many archive entries"));
        }
        let mut unpacked = 0;
        let mut names = HashSet::new();
        let mut dex = Vec::new();
        let mut files = Vec::new();
        for index in 0..archive.len() {
            let entry = archive.by_index_raw(index).map_err(bad_archive)?;
            if entry.is_dir() {
                continue;
            }
            unpacked = entry
                .size()
                .checked_add(unpacked)
                .filter(|&size| size <= MAX_EXPANDED_BYTES)
                .ok_or_else(|| bad_archive("expanded archive exceeds runtime limit"))?;
            let size = entry.size() as usize;
            let name = entry.name().map_err(bad_archive)?.into_owned();
            if !names.insert(name.clone()) {
                return Err(bad_archive("duplicate archive entry"));
            }
            if let Some(number) = name
                .strip_prefix("classes")
                .and_then(|name| name.strip_suffix(".dex"))
            {
                dex.push((number.parse::<u32>().unwrap_or(0), index, size));
            } else {
                files.push((name, index, size));
            }
        }
        if dex.is_empty() {
            return Err(bad_archive("no classes*.dex entry"));
        }
        dex.sort_by_key(|&(number, _, _)| number);
        if application {
            self.application = Some((dex.len(), snapshot));
        }
        for (_, index, size) in dex {
            // Transfer the inflated buffer into the parsed DEX without a second copy.
            reserve(size)?;
            parse_dex(read_entry(&mut archive, index, size)?)?;
        }
        let archive = Arc::new(archive);
        let previous_names = self.files.len();
        for (name, index, size) in files {
            self.files.entry(name).or_insert_with(|| Entry {
                archive: Arc::clone(&archive),
                index,
                size,
            });
        }
        // A library with no unique resource does not retain its archive.
        if application || self.files.len() != previous_names {
            self.archive_bytes = self.archive_bytes.saturating_add(data.len());
        }
        Ok(())
    }
}

fn read_entry(
    archive: &mut PackageArchive,
    index: usize,
    size: usize,
) -> Result<Vec<u8>, ContextError> {
    let mut entry = archive.by_index(index).map_err(bad_archive)?;
    let mut bytes = vec![0; size];
    entry.read_exact(&mut bytes).map_err(bad_archive)?;
    // Reach EOF so the ZIP reader checks the entry CRC even at the declared size.
    if entry.read(&mut [0]).map_err(bad_archive)? != 0 {
        return Err(bad_archive("expanded archive length mismatch"));
    }
    Ok(bytes)
}

fn bad_archive(error: impl std::fmt::Display) -> ContextError {
    ContextError::BadArchive(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell, io::Write};

    #[test]
    fn live_snapshot_reuse_requires_identical_bytes() {
        let first = PackageSnapshot::new(vec![1u8, 2]);
        let hash = first.fingerprint().to_string();
        let original = first.verified(&hash).unwrap();
        let next = PackageSnapshot::new(vec![1u8, 2]).verified(&hash).unwrap();
        assert!(std::ptr::eq(original.as_ref(), next.as_ref()));
        assert!(PackageSnapshot::new(vec![2u8, 1]).verified(&hash).is_none());
    }

    #[test]
    fn unused_assets_stay_compressed_and_reads_check_headroom() {
        let dex = crate::test_fixture();
        let asset = b"unopened resource".repeat(128 * 1024);
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        writer.start_file("classes.dex", options).unwrap();
        writer.write_all(&dex).unwrap();
        writer
            .start_file("assets/nested/config.json", options)
            .unwrap();
        writer.write_all(&asset).unwrap();
        let bytes = PackageSnapshot::new(writer.finish().unwrap().into_inner());
        let reserved = RefCell::new(Vec::new());
        let mut resources = ArchiveResources::default();
        resources
            .load(
                true,
                bytes.as_ref(),
                Some(bytes.clone()),
                &|size| {
                    reserved.borrow_mut().push(size);
                    Ok(())
                },
                |bytecode| {
                    assert_eq!(bytecode, dex);
                    Ok(())
                },
            )
            .unwrap();
        assert_eq!(reserved.into_inner(), [dex.len()]);
        drop(bytes);
        let path = "assets/nested/config.json";
        assert!(resources.contains(path));
        assert!(resources
            .read(path, |size| {
                assert_eq!(size, asset.len());
                Err(bad_archive("test budget"))
            })
            .is_err());
        assert_eq!(resources.read(path, |_| Ok(())).unwrap(), Some(asset));
    }
}
