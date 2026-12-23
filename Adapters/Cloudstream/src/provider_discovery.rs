//! Registration identity and capabilities from one initialized plugin, without retaining its VM.
use super::*;
use crate::registration::ProviderRegistration;

pub(crate) fn supports(vm: &mut Vm, provider: u32, name: &str, signature: &str) -> bool {
    let name = vm.intern(name);
    let signature = vm.intern(signature);
    let mut class = Some(vm.arena.objects[provider as usize].class);
    while let Some(id) = class {
        let resolved = &vm.classes[id as usize];
        if resolved.dispatch.contains_key(&(name, signature)) {
            return true;
        }
        class = resolved.superclass;
    }
    false
}

impl Runtime {
    pub fn descriptors(&mut self) -> Result<Value, String> {
        self.guest().descriptors()
    }
}
impl Guest<'_> {
    pub(crate) fn descriptors(&mut self) -> Result<Value, String> {
        Ok(Value::Array(
            self.provider_descriptors()?
                .into_iter()
                .map(|(_, row)| row)
                .collect(),
        ))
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

    pub(crate) fn provider_descriptors(
        &mut self,
    ) -> Result<Vec<(ProviderRegistration, Value)>, String> {
        let mut results = Vec::new();
        let mut seen = crate::registration::Occurrences::default();
        for &object in self.providers {
            let registration = seen.next(self.context, object)?;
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
            let downloads = self
                .context
                .invoke_on(object, "getHasDownloadSupport", "()Z", &[])
                .map(|value| value.as_int() != 0)
                .unwrap_or(true);
            let descriptor = json!({
                "object": object,
                "name": registration.name.as_str().unwrap_or_default(),
                "language": language,
                "supportsHome": home,
                "supportedTypes": types,
                "identity": registration.identity,
                "supportsSearch": search,
                "supportsDownloads": downloads,
                "supportsScopedDetails": scoped_details,
            });
            results.push((registration, descriptor));
        }
        Ok(results)
    }
}

#[cfg(test)]
mod tests;
