use super::*;

/// Request-scoped parsed code. Sharing this value never shares guest objects or mutable class state.
pub struct PreparedProgram {
    pub(super) dexes: Vec<Arc<DexFile>>,
    pub(super) deferred: Option<Arc<crate::dex::DeferredLibraries>>,
    pub(super) application_dex_count: usize,
    pub(super) resources: Arc<ArchiveResources>,
    retained_payload_bytes: usize,
}

impl PreparedProgram {
    /// Retained archive and owned DEX bytes, excluding shared libraries and
    /// transient reservations. This is a cache weight, not a process memory estimate.
    pub fn retained_payload_bytes(&self) -> usize {
        self.retained_payload_bytes
    }

    /// Append a shared, ordered SDK tail without charging its bytes to the package cache.
    pub fn with_deferred_libraries(
        mut self,
        libraries: Arc<crate::dex::DeferredLibraries>,
    ) -> Self {
        self.deferred = Some(libraries);
        self
    }

    pub fn load(data: &[u8], libraries: &[&[u8]]) -> Result<Self, ContextError> {
        Self::load_with_shared_libraries(data, libraries, &[])
    }

    pub fn load_with_static_libraries(
        data: &[u8],
        libraries: &[&[u8]],
        static_libraries: &[&'static [u8]],
    ) -> Result<Self, ContextError> {
        let dexes = Self::parse_static_libraries(static_libraries)?;
        Self::load_with_shared_libraries(data, libraries, &dexes)
    }

    pub fn parse_static_libraries(
        libraries: &[&'static [u8]],
    ) -> Result<Vec<Arc<DexFile>>, ContextError> {
        libraries
            .iter()
            .map(|&raw| {
                DexFile::parse_static(raw)
                    .map(Arc::new)
                    .map_err(|error| ContextError::Dex(error.to_string()))
            })
            .collect()
    }

    /// Application bytecode and supplied libraries keep precedence over the shared SDK.
    pub fn load_with_shared_libraries(
        data: &[u8],
        libraries: &[&[u8]],
        shared_libraries: &[Arc<DexFile>],
    ) -> Result<Self, ContextError> {
        Self::load_checked(data, libraries, shared_libraries, |_| Ok(()))
    }

    /// Check host headroom before owning package bytes or inflating bytecode.
    pub fn load_checked(
        data: &[u8],
        libraries: &[&[u8]],
        shared_libraries: &[Arc<DexFile>],
        reserve: impl Fn(usize) -> Result<(), ContextError>,
    ) -> Result<Self, ContextError> {
        Self::load_checked_with_snapshot(data, None, libraries, shared_libraries, reserve)
    }

    pub fn load_checked_with_snapshot(
        data: &[u8],
        snapshot: Option<crate::PackageSnapshot>,
        libraries: &[&[u8]],
        shared_libraries: &[Arc<DexFile>],
        reserve: impl Fn(usize) -> Result<(), ContextError>,
    ) -> Result<Self, ContextError> {
        let mut dexes = Vec::new();
        let mut resources = ArchiveResources::default();
        let mut load =
            |raw: &[u8], snapshot, dexes: &mut Vec<Arc<DexFile>>| -> Result<(), ContextError> {
                let as_dex_error =
                    |error: crate::dex::read::DexError| ContextError::Dex(error.to_string());
                if raw.starts_with(b"PK\x03\x04") || raw.starts_with(b"PK\x05\x06") {
                    resources.load(dexes.is_empty(), raw, snapshot, &reserve, |raw| {
                        dexes.push(Arc::new(DexFile::parse_owned(raw).map_err(as_dex_error)?));
                        Ok(())
                    })?;
                } else {
                    reserve(raw.len())?;
                    dexes.push(Arc::new(DexFile::parse(raw).map_err(as_dex_error)?));
                }
                Ok(())
            };
        load(data, snapshot, &mut dexes)?;
        let application_dex_count = dexes.len();
        for raw in libraries {
            load(raw, None, &mut dexes)?;
        }
        let retained_payload_bytes = dexes.iter().fold(resources.archive_bytes, |total, dex| {
            total.saturating_add(dex.data.len())
        });
        dexes.extend(shared_libraries.iter().cloned());
        Ok(Self {
            dexes,
            application_dex_count,
            deferred: None,
            resources: Arc::new(resources),
            retained_payload_bytes,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PackageSnapshot;
    use std::{cell::RefCell, io::Write};
    use zip::write::SimpleFileOptions;

    const DEX: &[u8] = include_bytes!("../../../../Tests/Fixtures/runtime-fixture.dex");

    fn archive(resource_bytes: usize) -> PackageSnapshot {
        let mut archive = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let stored =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        archive.start_file("classes.dex", stored).unwrap();
        archive.write_all(DEX).unwrap();
        archive.start_file("cover.bin", stored).unwrap();
        archive.write_all(&vec![42u8; resource_bytes]).unwrap();
        PackageSnapshot::new(archive.finish().unwrap().into_inner())
    }

    #[test]
    fn borrowed_and_snapshot_packages_have_the_same_retained_cost() {
        // Counting the borrowed archive copy twice would exceed the 8 MiB cache.
        let snapshot = archive(4 * 1024 * 1024);
        let bytes = snapshot.as_ref();
        let reserves = RefCell::new(Vec::new());
        let reserve = |size| {
            reserves.borrow_mut().push(size);
            Ok(())
        };
        let borrowed = PreparedProgram::load_checked(bytes, &[], &[], reserve).unwrap();
        assert_eq!(*reserves.borrow(), [bytes.len(), DEX.len()]);
        reserves.borrow_mut().clear();
        let reused = PreparedProgram::load_checked_with_snapshot(
            bytes,
            Some(snapshot.clone()),
            &[],
            &[],
            reserve,
        )
        .unwrap();
        assert_eq!(*reserves.borrow(), [DEX.len()]);
        assert_eq!(borrowed.retained_payload_bytes(), bytes.len() + DEX.len());
        assert_eq!(
            reused.retained_payload_bytes(),
            borrowed.retained_payload_bytes()
        );
    }

    #[test]
    fn only_retained_archive_and_dex_payloads_are_charged() {
        let shared = PreparedProgram::parse_static_libraries(&[DEX]).unwrap();
        let plain = PreparedProgram::load_with_shared_libraries(DEX, &[], &shared).unwrap();
        assert_eq!(plain.retained_payload_bytes(), DEX.len());

        let package = archive(100);
        let library = archive(200);
        let combined = PreparedProgram::load_with_shared_libraries(
            package.as_ref(),
            &[library.as_ref()],
            &shared,
        )
        .unwrap();
        // Both ZIPs provide the same resource path. The app wins, so the library
        // retains its parsed DEX but does not keep the ZIP alive.
        assert_eq!(
            combined.retained_payload_bytes(),
            package.as_ref().len() + 2 * DEX.len()
        );
    }
}
