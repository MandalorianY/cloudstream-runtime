//! CS3 inspection is independent of VM activation and host storage.
use serde_json::{json, Value};

pub fn manifest(bytes: &[u8]) -> Result<Value, &'static str> {
    let (raw, files) = dexvm::archive_metadata(bytes, "manifest.json", 128 * 1024)?;
    if files.get("classes.dex").copied().unwrap_or_default() <= 8 {
        return Err("invalidArchive");
    }
    let invalid = "invalidManifest";
    let value: Value = serde_json::from_slice(&raw).map_err(|_| invalid)?;
    let name = value["name"].as_str().ok_or(invalid)?;
    let class = value["pluginClassName"].as_str().ok_or(invalid)?;
    let version = value["version"].as_i64().ok_or(invalid)?;
    let resources = match &value["requiresResources"] {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        _ => return Err(invalid),
    };
    if name.is_empty()
        || class.is_empty()
        || class.contains('\0')
        || version < -1
        || (resources && !files.contains_key("resources.arsc"))
    {
        return Err(invalid);
    }
    Ok(json!({"name":name,"version":version,"pluginClassName":class,"requiresResources":resources}))
}

pub fn descriptor(manifest: &Value) -> Result<String, &'static str> {
    let class = manifest["pluginClassName"]
        .as_str()
        .ok_or("invalidManifest")?;
    Ok(format!("L{};", class.replace('.', "/")))
}
