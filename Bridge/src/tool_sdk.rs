//! SDK setup for standalone tools and tests only. Library consumers own their buffers.
use cloudstream_adapter::operations::install_sdk;
use std::{path::PathBuf, sync::OnceLock};

pub fn install() -> Result<(), String> {
    static FILES: OnceLock<Vec<Vec<u8>>> = OnceLock::new();
    static INSTALLED: OnceLock<Result<(), String>> = OnceLock::new();
    INSTALLED
        .get_or_init(|| {
            #[cfg(test)]
            let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../Resources/Cloudstream");
            #[cfg(not(test))]
            let root = std::env::var_os("CLOUDSTREAM_SDK_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("Resources/Cloudstream"));
            let inventory: Vec<serde_json::Value> = serde_json::from_str(include_str!(
                "../../Adapters/Cloudstream/SDK/inventory.json"
            ))
            .map_err(|e| e.to_string())?;
            let files = inventory
                .iter()
                .map(|record| {
                    let name = record["name"].as_str().ok_or("invalid SDK inventory")?;
                    let path = root.join(format!("{name}.dex"));
                    std::fs::read(&path)
                        .map_err(|e| format!("{}: {e}; run 'make sdk-fetch' to download SDK binaries or set CLOUDSTREAM_SDK_DIR", path.display()))
                })
                .collect::<Result<Vec<_>, String>>()?;
            let files = FILES.get_or_init(|| files);
            if !install_sdk(files.iter().map(Vec::as_slice).collect()) {
                return Err("SDK inventory verification failed; run 'make sdk-fetch' or check CLOUDSTREAM_SDK_DIR".into());
            }
            Ok(())
        })
        .clone()
}
