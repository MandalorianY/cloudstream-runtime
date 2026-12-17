//! Capability-based source settings. Adapters contain guest API details; the host editor consumes JSON only.
use super::*;
use dexvm::vm::FieldRef;
mod named_sources;
mod provider;
mod snapshot;

pub trait SourceSettingsAdapter {
    fn read(&self, runtime: &mut Runtime) -> Result<Value, String>;
    fn apply(&self, runtime: &mut Runtime, settings: &Value) -> Result<(), String>;
}

/// Discovery is composed per runtime, and may be replaced or extended without changing the editor.
pub type SourceAdapterFactory =
    fn(&mut Runtime, usize) -> Result<Vec<Box<dyn SourceSettingsAdapter>>, String>;
pub fn default_factories() -> Vec<SourceAdapterFactory> {
    vec![snapshot::discover, named_sources::discover, provider::registered_provider]
}

// Discover initialized singletons by their methods without activating unused guest classes.
fn candidates(runtime: &mut Runtime, contract: &[(&str, &str)]) -> Vec<String> {
    let vm = runtime.context.vm();
    vm.classes
        .iter()
        .enumerate()
        .filter(|(index, class)| class.clinit_state == 2 && matches_contract(vm, *index, contract))
        .map(|(_, class)| vm.str_of(class.descriptor).to_owned())
        .collect()
}

fn matches_contract(vm: &dexvm::vm::Vm, index: usize, contract: &[(&str, &str)]) -> bool {
    let class = &vm.classes[index];
    class.static_fields.keys().any(|(name, ty)| {
        vm.str_of(*name) == "INSTANCE" && *ty == class.descriptor
    }) && contract.iter().all(|(name, sig)| {
        class.methods.iter().any(|m| {
            !m.static_method && vm.str_of(m.name) == *name && vm.str_of(m.sig) == *sig
        })
    })
}

impl Runtime {
    pub fn set_source_adapter_factories(&mut self, factories: Vec<SourceAdapterFactory>) {
        self.source_adapter_factories = factories;
    }
    fn source_adapters(
        &mut self,
        provider: usize,
    ) -> Result<Vec<Box<dyn SourceSettingsAdapter>>, String> {
        for discover in self.source_adapter_factories.clone() {
            let adapters = discover(self, provider)?;
            if !adapters.is_empty() {
                return Ok(adapters);
            }
        }
        Ok(Vec::new())
    }
    fn settings_singleton(&mut self, descriptor: &str) -> Result<u32, String> {
        let vm = self.context.vm();
        let class_desc = vm.intern(descriptor);
        let name = vm.intern("INSTANCE");
        match vm
            .static_field_get(FieldRef {
                class_desc,
                name,
                ty: class_desc,
            })
            .map_err(|e| e.to_string())?
        {
            JValue::Obj(id) => Ok(id),
            _ => Err("extension settings unavailable".into()),
        }
    }
    pub fn extension_sources(&mut self, provider: usize) -> Result<Value, String> {
        let mut sources = Vec::new();
        for adapter in self.source_adapters(provider)? {
            sources.extend(
                adapter
                    .read(self)?
                    .as_array()
                    .ok_or("invalid source schema")?
                    .clone(),
            );
        }
        Ok(json!(sources))
    }
    pub fn configure_extension_sources(
        &mut self,
        provider: usize,
        overrides: &Value,
    ) -> Result<(), String> {
        let overrides = overrides.as_array().ok_or("invalid source settings")?;
        if overrides.is_empty() {
            return Ok(());
        }
        let adapters = self.source_adapters(provider)?;
        let mut descriptors = Vec::new();
        for adapter in &adapters {
            descriptors.push(adapter.read(self)?);
        }
        let mut seen = std::collections::HashSet::new();
        for settings in overrides {
            let key = source_key(settings)?;
            if !seen.insert(key.to_string()) {
                return Err("duplicate extension source".into());
            }
            let matches: Vec<_> = descriptors
                .iter()
                .enumerate()
                .filter(|(_, sources)| {
                    sources.as_array().is_some_and(|items| {
                        items.iter().any(|item| source_key(item).ok() == Some(key))
                    })
                })
                .map(|(index, _)| index)
                .collect();
            if matches.len() != 1 {
                return Err("unknown or ambiguous extension source".into());
            }
            adapters[matches[0]].apply(self, settings)?;
        }
        Ok(())
    }
}
fn source_key(settings: &Value) -> Result<&str, String> {
    settings["key"]
        .as_str()
        .or_else(|| settings["name"].as_str())
        .ok_or_else(|| "missing source identity".into())
}
fn encoded(runtime: &mut Runtime, value: JValue) -> Result<Value, String> {
    jsoncodec::encode(runtime.context.vm(), value, 0).map_err(|e| format!("{e:?}"))
}
