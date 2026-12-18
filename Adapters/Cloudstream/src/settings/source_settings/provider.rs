use super::*;

struct RegisteredProviderAdapter {
    index: usize,
    object: u32,
}
pub fn registered_provider(
    runtime: &mut Runtime,
    index: usize,
) -> Result<Vec<Box<dyn SourceSettingsAdapter>>, String> {
    let object = *runtime.providers.get(index).ok_or("provider unavailable")?;
    Ok(vec![Box::new(RegisteredProviderAdapter { index, object })])
}
impl SourceSettingsAdapter for RegisteredProviderAdapter {
    fn read(&self, runtime: &mut Runtime) -> Result<Value, String> {
        let name = runtime
            .context
            .invoke_on(self.object, "getName", "()Ljava/lang/String;", &[])
            .map_err(|e| e.to_string())?;
        let name = encoded(runtime, name)?;
        let identity = runtime.provider_identity(self.index)?;
        let url = runtime
            .context
            .invoke_on(self.object, "getMainUrl", "()Ljava/lang/String;", &[])
            .map_err(|e| e.to_string())?;
        let url = encoded(runtime, url)?;
        Ok(json!([{"key": format!("provider:{identity}"), "name": name,
            "isEnabled": !runtime.disabled_providers.contains(&self.index), "primaryURL": url,
            "backupURLs": [], "supportsBackupURLs": false, "isRegisteredProvider": true}]))
    }
    fn apply(&self, runtime: &mut Runtime, settings: &Value) -> Result<(), String> {
        let enabled = settings["isEnabled"]
            .as_bool()
            .ok_or("missing source state")?;
        if enabled {
            runtime.disabled_providers.remove(&self.index);
        } else {
            runtime.disabled_providers.insert(self.index);
        }
        let url = settings["primaryURL"]
            .as_str()
            .ok_or("missing source URL")?;
        if !url.is_empty() {
            let url = runtime.context.vm().alloc_string(url);
            runtime
                .context
                .invoke_on(self.object, "setMainUrl", "(Ljava/lang/String;)V", &[url])
                .map_err(|e| e.to_string())?;
        }
        if settings["backupURLs"]
            .as_array()
            .is_some_and(|urls| !urls.is_empty())
        {
            return Err("source does not support backup URLs".into());
        }
        Ok(())
    }
}
