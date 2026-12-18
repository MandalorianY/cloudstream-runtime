use super::*;

/// Request-scoped parsed code. Sharing this value never shares guest objects or mutable class state.
pub struct PreparedProgram {
    pub(super) dexes: Vec<Arc<DexFile>>,
    pub(super) application_dex_count: usize,
    pub(super) resources: Arc<ArchiveResources>,
}

impl PreparedProgram {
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
        dexes.extend(shared_libraries.iter().cloned());
        Ok(Self {
            dexes,
            application_dex_count,
            resources: Arc::new(resources),
        })
    }
}
