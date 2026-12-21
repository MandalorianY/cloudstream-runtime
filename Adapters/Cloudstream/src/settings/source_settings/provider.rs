use super::*;

struct RegisteredProviderAdapter {
    index: usize,
    object: u32,
    registration: ProviderRegistration,
}
pub(super) fn registered_provider(
    runtime: &mut SourceGuest<'_>,
    index: usize,
    registration: Option<&ProviderRegistration>,
) -> Result<Box<dyn SourceSettingsAdapter>, String> {
    let object = *runtime.providers.get(index).ok_or("provider unavailable")?;
    let registration = match registration {
        Some(registration) => registration.clone(),
        None => crate::registration::read_provider_registration(
            runtime.context,
            runtime.providers,
            index,
        )?,
    };
    Ok(Box::new(RegisteredProviderAdapter {
        index,
        object,
        registration,
    }))
}
impl SourceSettingsAdapter for RegisteredProviderAdapter {
    fn read(&self, runtime: &mut SourceGuest<'_>) -> Result<Value, String> {
        let url = runtime
            .context
            .invoke_on(self.object, "getMainUrl", "()Ljava/lang/String;", &[])
            .map_err(|e| e.to_string())?;
        let url = encoded(runtime, url)?;
        Ok(Value::Array(vec![source_descriptor(
            format!("provider:{}", self.registration.identity),
            self.registration.name.clone(),
            !runtime.disabled_providers.contains(&self.index),
            url,
            Value::Array(Vec::new()),
            false,
            true,
        )]))
    }
    fn apply(&self, runtime: &mut SourceGuest<'_>, edit: &SourceEdit<'_>) -> Result<(), String> {
        if edit
            .backup_urls
            .as_ref()
            .is_some_and(|urls| !urls.is_empty())
        {
            return Err("source does not support backup URLs".into());
        }
        if edit.enabled {
            runtime.disabled_providers.remove(&self.index);
        } else {
            runtime.disabled_providers.insert(self.index);
        }
        if let Some(url) = edit.primary_url {
            let url = runtime.context.vm().alloc_string(url);
            runtime
                .context
                .invoke_on(self.object, "setMainUrl", "(Ljava/lang/String;)V", &[url])
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}
