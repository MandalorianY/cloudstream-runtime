//! Validate and share host-installed SDK bytes and parsed backing programs.
use super::*;
use dexvm::dex::DexFile;
use std::sync::{Arc, OnceLock};

static HOST_SDK: OnceLock<Vec<&'static [u8]>> = OnceLock::new();
static SDK_MAIN: OnceLock<Result<Arc<DexFile>, String>> = OnceLock::new();

pub fn install_sdk(files: Vec<&'static [u8]>) -> bool {
    if files.len() != SDK_HASHES.len() || HOST_SDK.get().is_some() {
        return false;
    }
    let matches =
        |bytes: &[u8], expected: &str| dexvm::vm::execution::package_fingerprint(bytes) == expected;
    // Balance the main DEX against all support files. No bytes are published
    // until both halves pass, even when thread creation is unavailable.
    let support = || {
        files[1..]
            .iter()
            .zip(&SDK_HASHES[1..])
            .all(|(bytes, hash)| matches(bytes, hash))
    };
    let valid = std::thread::scope(|scope| {
        let worker = std::thread::Builder::new().spawn_scoped(scope, support);
        let primary = matches(files[0], SDK_HASHES[0]);
        let rest = match worker {
            Ok(worker) => worker.join().unwrap_or(false),
            Err(_) => support(),
        };
        primary && rest
    });
    valid && HOST_SDK.set(files).is_ok()
}

pub fn sdk_libraries() -> Result<&'static [&'static [u8]], &'static str> {
    #[cfg(not(test))]
    return HOST_SDK
        .get()
        .map(Vec::as_slice)
        .ok_or("SDK resources not installed");
    #[cfg(test)]
    Ok(BUNDLED_SDK)
}

fn parsed_main_sdk(bytes: &'static [u8]) -> Result<Arc<DexFile>, String> {
    SDK_MAIN
        .get_or_init(|| {
            DexFile::parse_static(bytes)
                .map(Arc::new)
                .map_err(|error| error.to_string())
        })
        .clone()
}

/// Reuse only the verified main DEX when a single-SDK consumer supplies those
/// exact bytes. Do not initialize support libraries or retain an explicit SDK.
pub fn matching_bundled_main_sdk(supplied: &[u8]) -> Option<Arc<DexFile>> {
    let main = sdk_libraries().ok()?.first().copied()?;
    if std::ptr::eq(main, supplied) || main == supplied {
        parsed_main_sdk(main).ok()
    } else {
        None
    }
}

pub(super) struct BundledSdk {
    pub(super) main: Arc<DexFile>,
    support: Arc<dexvm::dex::DeferredLibraries>,
}

pub(super) fn prepared_sdk_libraries() -> Result<&'static BundledSdk, String> {
    static LIBRARIES: OnceLock<Result<BundledSdk, String>> = OnceLock::new();
    let sdk = sdk_libraries()?;
    LIBRARIES
        .get_or_init(|| {
            let (&main, support) = sdk.split_first().ok_or("SDK resources not installed")?;
            Ok(BundledSdk {
                main: parsed_main_sdk(main)?,
                support: Arc::new(
                    dexvm::dex::DeferredLibraries::index(support)
                        .map_err(|error| error.to_string())?,
                ),
            })
        })
        .as_ref()
        .map_err(String::clone)
}

pub(crate) fn inspection_program(bytes: &[u8]) -> Result<PreparedProgram, String> {
    let libraries = prepared_sdk_libraries()?;
    PreparedProgram::load_with_shared_libraries(bytes, &[], std::slice::from_ref(&libraries.main))
        .map(|program| program.with_deferred_libraries(libraries.support.clone()))
        .map_err(|error| error.to_string())
}

pub(super) fn bundled_program(
    bytes: &[u8],
    fingerprint: String,
    host: &HostCapabilities,
) -> Result<Arc<PreparedProgram>, AdapterFailure> {
    let retain = host.memory_pressure.is_none() && host.exact_memory_pressure.is_none();
    let libraries = prepared_sdk_libraries()
        .map_err(|error| AdapterFailure::new(Status::InternalFailure, error))?;
    host.programs.prepare(fingerprint, retain, || {
        PreparedProgram::load_checked_with_snapshot(
            bytes,
            host.package_snapshot.clone(),
            &[],
            std::slice::from_ref(&libraries.main),
            |size| reserve_package(host, size),
        )
        .map(|program| program.with_deferred_libraries(libraries.support.clone()))
        .map_err(package_failure)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use dexvm::dex::DeferredLibraries;

    #[test]
    fn bundled_support_is_parsed_on_first_use_and_shared_across_guests() {
        let (main, support) = BUNDLED_SDK.split_first().unwrap();
        let libs = Arc::new(DeferredLibraries::index(support).unwrap());
        let program = PreparedProgram::load_with_shared_libraries(
            include_bytes!("../../../../Tests/Fixtures/catalog.cs3"),
            &[],
            &[parsed_main_sdk(main).unwrap()],
        )
        .unwrap()
        .with_deferred_libraries(libs.clone());
        let mut runtime = Runtime::prepare_program(&program).unwrap();
        let vm = runtime.context.vm();
        assert!(vm.class_location("Lmissing/Unknown;").is_none());
        assert!(
            !libs.is_loaded(0),
            "Jackson registration should not parse Jackson"
        );
        assert!(!libs.is_loaded(5), "unrelated package parsed Gson");
        assert!(!libs.is_loaded(6), "unrelated package parsed Rhino");
        let gson = "Lcom/google/gson/Gson;";
        let first = vm.check_class_linkage(gson).unwrap();
        assert!(libs.is_loaded(5));
        assert!(!libs.is_loaded(6));
        let index = vm.class_location(gson).unwrap().0;
        assert_eq!(index as usize, vm.application_dexes().count() + 6);
        let mut next = Runtime::prepare_program(&program).unwrap();
        let other = next.context.vm();
        let second = other.check_class_linkage(gson).unwrap();
        assert!(std::ptr::eq(vm.dex_at(index), other.dex_at(index)));
        assert!(!std::ptr::eq(
            &vm.classes[first as usize],
            &other.classes[second as usize]
        ));
        let owner = vm
            .check_class_linkage("Lcom/fasterxml/jackson/databind/ObjectMapper;")
            .unwrap();
        assert!(libs.is_loaded(0));
        let key = (
            vm.intern("writeValueAsString"),
            vm.intern("(Ljava/lang/Object;)Ljava/lang/String;"),
        );
        let class = &vm.classes[owner as usize];
        assert!(class.methods[class.dispatch[&key] as usize].is_native());
        assert!(!libs.is_loaded(6));
        assert!(vm
            .check_class_linkage("Lorg/mozilla/javascript/Context;")
            .is_ok());
        assert!(libs.is_loaded(6));
    }
}
