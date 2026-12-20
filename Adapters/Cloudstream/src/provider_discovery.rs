//! Registration identity and capabilities from one initialized plugin, without retaining its VM.
use super::*;
use std::collections::HashMap;

#[derive(Clone)]
pub(crate) struct ProviderRegistration {
    pub name: Value,
    pub identity: String,
}

impl Runtime {
    pub fn discover_providers(&mut self) -> Result<Value, String> {
        let rows = self.provider_descriptors()?;
        let mut providers = Vec::with_capacity(rows.len());
        for (index, (registration, mut provider)) in rows.into_iter().enumerate() {
            // Keep registration order: the host uses this index for later operations.
            // Any source-discovery failure rejects the entire activation.
            provider["sources"] =
                self.extension_sources_with_registration(index, Some(&registration))?;
            providers.push(provider);
        }
        Ok(Value::Array(providers))
    }

    pub fn descriptors(&mut self) -> Result<Value, String> {
        Ok(Value::Array(
            self.provider_descriptors()?
                .into_iter()
                .map(|(_, row)| row)
                .collect(),
        ))
    }

    fn provider_class(&mut self, object: u32) -> u32 {
        self.context.vm().arena.objects[object as usize].class
    }

    fn provider_name(&mut self, object: u32) -> Result<Value, String> {
        let value = self
            .context
            .invoke_on(object, "getName", "()Ljava/lang/String;", &[])
            .map_err(|error| error.to_string())?;
        jsoncodec::encode(self.context.vm(), value, 0).map_err(|error| format!("{error:?}"))
    }

    fn registration(&mut self, class: u32, name: Value, occurrence: usize) -> ProviderRegistration {
        let vm = self.context.vm();
        let descriptor = vm.str_of(vm.classes[class as usize].descriptor);
        let identity = json!([descriptor, name, occurrence]).to_string();
        ProviderRegistration { name, identity }
    }

    pub(crate) fn read_provider_registration(
        &mut self,
        index: usize,
    ) -> Result<ProviderRegistration, String> {
        // A standalone sources operation does not read other provider classes.
        let object = *self.providers.get(index).ok_or("provider unavailable")?;
        let class = self.provider_class(object);
        let name = self.provider_name(object)?;
        let mut occurrence = 0;
        for previous in 0..index {
            let object = self.providers[previous];
            if self.provider_class(object) == class && self.provider_name(object)? == name {
                occurrence += 1;
            }
        }
        Ok(self.registration(class, name, occurrence))
    }

    fn supports_search(&mut self, object: u32) -> bool {
        let vm = self.context.vm();
        let mut current = Some(vm.arena.objects[object as usize].class);
        while let Some(id) = current {
            let class = &vm.classes[id as usize];
            if vm.str_of(class.descriptor) == "Lcom/lagradost/cloudstream3/MainAPI;" {
                return false;
            }
            if class.methods.iter().any(|method| {
                !method.static_method
                    && vm.str_of(method.name) == "search"
                    && (method.code.is_some() || method.native_key.is_some())
                    && matches!(vm.str_of(method.sig),
                    "(Ljava/lang/String;ILkotlin/coroutines/Continuation;)Ljava/lang/Object;" |
                    "(Ljava/lang/String;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;")
            }) {
                return true;
            }
            current = class.superclass;
        }
        false
    }

    fn provider_descriptors(&mut self) -> Result<Vec<(ProviderRegistration, Value)>, String> {
        let mut seen = HashMap::new();
        let mut results = Vec::new();
        for object in self.providers.clone() {
            let class = self.provider_class(object);
            let name = self.provider_name(object)?;
            let occurrence = seen.entry((class, name.clone())).or_insert(0);
            let registration = self.registration(class, name, *occurrence);
            *occurrence += 1;
            let search = self.supports_search(object);
            let language = self
                .context
                .invoke_on(object, "getLang", "()Ljava/lang/String;", &[])
                .map_err(|e| e.to_string())?;
            let language = self
                .context
                .vm()
                .str_ref_of_jvalue(language)
                .unwrap_or_default()
                .to_owned();
            let home = self
                .context
                .invoke_on(object, "getHasMainPage", "()Z", &[])
                .map_err(|e| e.to_string())?
                .as_int()
                != 0;
            let types = self
                .context
                .invoke_on(object, "getSupportedTypes", "()Ljava/util/Set;", &[])
                .map_err(|e| e.to_string())?;
            let types =
                jsoncodec::encode(self.context.vm(), types, 0).map_err(|e| format!("{e:?}"))?;
            let scoped_details = self.supports_scoped_details(object);
            let descriptor = json!({
                "object": object,
                "name": registration.name.as_str().unwrap_or_default(),
                "language": language,
                "supportsHome": home,
                "supportedTypes": types,
                "identity": registration.identity,
                "supportsSearch": search,
                "supportsScopedDetails": scoped_details,
            });
            results.push((registration, descriptor));
        }
        Ok(results)
    }
}

#[cfg(test)]
mod tests;
