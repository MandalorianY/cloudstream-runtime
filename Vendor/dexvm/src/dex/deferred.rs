//! Class routing for fingerprint-verified, process-lifetime SDK files only.
//! Untrusted application and caller-supplied DEX still use the full parser.
use super::{read::decode_mutf8, Arc, Cursor, DexError, DexFile, Header, OnceLock};

struct Library {
    bytes: &'static [u8],
    parsed: OnceLock<Result<Arc<DexFile>, DexError>>,
}

pub struct DeferredLibraries {
    libraries: Vec<Library>,
    // Hash, library ordinal, class ordinal. Sort ties in classpath order.
    classes: Vec<(u32, u32, u32)>,
}

impl DeferredLibraries {
    pub fn index(files: &[&'static [u8]]) -> Result<Self, DexError> {
        let mut libraries = Vec::with_capacity(files.len());
        let mut classes = Vec::new();
        for (slot, &bytes) in files.iter().enumerate() {
            let header = Header::read(bytes)?;
            let mut cursor = Cursor::new(bytes);
            for i in 0..header.class_defs_size {
                let off = header.class_defs_off + i * 32;
                let ty = cursor.u32_at(off)? as usize;
                if ty >= header.type_ids_size {
                    return Err(DexError::new(off, "invalid SDK class type"));
                }
                let string = cursor.u32_at(header.type_ids_off + ty * 4)? as usize;
                if string >= header.string_ids_size {
                    return Err(DexError::new(off, "invalid SDK descriptor index"));
                }
                let start = cursor.u32_at(header.string_ids_off + string * 4)? as usize;
                cursor.seek(start)?;
                cursor.uleb128()?;
                let data = &bytes[cursor.pos..];
                let end = data
                    .iter()
                    .position(|&b| b == 0)
                    .ok_or_else(|| DexError::new(start, "unterminated SDK descriptor"))?;
                let raw = &data[..end];
                let hash = match std::str::from_utf8(raw) {
                    Ok(desc) => DexFile::descriptor_key(desc),
                    Err(_) => DexFile::descriptor_key(&decode_mutf8(raw)?),
                };
                classes.push((hash, slot as u32, i as u32));
            }
            libraries.push(Library {
                bytes,
                parsed: OnceLock::new(),
            });
        }
        classes.sort_unstable();
        Ok(Self { libraries, classes })
    }

    pub fn is_loaded(&self, slot: usize) -> bool {
        self.libraries
            .get(slot)
            .and_then(|lib| lib.parsed.get())
            .is_some_and(Result::is_ok)
    }

    pub(crate) fn len(&self) -> usize {
        self.libraries.len()
    }

    pub(crate) fn get(&self, slot: usize) -> Result<&Arc<DexFile>, DexError> {
        let lib = &self.libraries[slot];
        lib.parsed
            .get_or_init(|| DexFile::parse_static(lib.bytes).map(Arc::new))
            .as_ref()
            .map_err(Clone::clone)
    }

    pub(crate) fn lookup(&self, desc: &str, hash: u32) -> Result<Option<(u32, usize)>, DexError> {
        let start = self.classes.partition_point(|entry| entry.0 < hash);
        for &(_, slot, class) in self.classes[start..]
            .iter()
            .take_while(|entry| entry.0 == hash)
        {
            let dex = self.get(slot as usize)?;
            let index = class as usize;
            if dex.type_descriptor(dex.classes[index].class_idx) == desc {
                return Ok(Some((slot, index)));
            }
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEX: &[u8] = include_bytes!("../../../../Tests/Fixtures/runtime-fixture.dex");
    const OWNER: &str = "Lapp/cloudstream/RuntimeFixture;";

    #[test]
    fn concurrent_first_lookup_shares_one_parse_and_keeps_first_definition() {
        let libs = DeferredLibraries::index(&[DEX, DEX]).unwrap();
        let barrier = std::sync::Barrier::new(4);
        std::thread::scope(|scope| {
            let workers: Vec<_> = (0..4)
                .map(|_| {
                    scope.spawn(|| {
                        barrier.wait();
                        let (slot, index) = libs
                            .lookup(OWNER, DexFile::descriptor_key(OWNER))
                            .unwrap()
                            .unwrap();
                        assert_eq!(slot, 0);
                        let file = libs.get(slot as usize).unwrap();
                        assert_eq!(file.class_by_descriptor(OWNER), Some(index));
                        file.clone()
                    })
                })
                .collect();
            for worker in workers {
                assert!(Arc::ptr_eq(&worker.join().unwrap(), libs.get(0).unwrap()));
            }
        });
        assert!(!libs.is_loaded(1));
    }

    #[test]
    fn eager_definitions_win_and_failed_parses_do_not_fall_through() {
        let mut bad = DEX.to_vec();
        bad[52..56].fill(0); // descriptor tables are intact, but map_list is missing
        let libs = Arc::new(DeferredLibraries::index(&[bad.leak(), DEX]).unwrap());
        let mut vm = crate::Vm::new_with_libraries(
            vec![Arc::new(DexFile::parse_static(DEX).unwrap())],
            Some(libs.clone()),
            Box::new(std::io::sink()),
        )
        .unwrap();
        assert_eq!(vm.class_location(OWNER).unwrap().0, 0);
        assert!(libs.libraries[0].parsed.get().is_none());
        vm.check_class_linkage(OWNER).unwrap();
        let mut other =
            crate::Vm::new_with_libraries(vec![], Some(libs.clone()), Box::new(std::io::sink()))
                .unwrap();
        for _ in 0..2 {
            let error = other.check_class_linkage(OWNER).unwrap_err();
            assert!(error.to_string().contains("missing map_list"));
        }
        assert!(matches!(libs.libraries[0].parsed.get(), Some(Err(_))));
        assert!(!libs.is_loaded(1));
    }
}
