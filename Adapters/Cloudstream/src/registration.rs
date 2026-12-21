//! Stable identity belongs to the guest registry, independent of discovery and settings.
use crate::jsoncodec;
use extension_runtime_core::Context;
use serde_json::{json, Value};
use std::collections::HashMap;

#[derive(Clone)]
pub(crate) struct ProviderRegistration {
    pub name: Value,
    pub identity: String,
}

#[derive(Default)]
pub(crate) struct Occurrences(HashMap<(u32, Value), usize>);
impl Occurrences {
    pub(crate) fn next(
        &mut self,
        context: &mut Context,
        object: u32,
    ) -> Result<ProviderRegistration, String> {
        let class = provider_class(context, object);
        let name = provider_name(context, object)?;
        let count = self.0.entry((class, name.clone())).or_default();
        let row = registration(context, class, name, *count);
        *count += 1;
        Ok(row)
    }
}
fn provider_class(context: &mut Context, object: u32) -> u32 {
    context.vm().arena.objects[object as usize].class
}

fn provider_name(context: &mut Context, object: u32) -> Result<Value, String> {
    let value = context
        .invoke_on(object, "getName", "()Ljava/lang/String;", &[])
        .map_err(|error| error.to_string())?;
    jsoncodec::encode(context.vm(), value, 0).map_err(|error| format!("{error:?}"))
}

fn registration(
    context: &mut Context,
    class: u32,
    name: Value,
    occurrence: usize,
) -> ProviderRegistration {
    let vm = context.vm();
    let descriptor = vm.str_of(vm.classes[class as usize].descriptor);
    let identity = json!([descriptor, name, occurrence]).to_string();
    ProviderRegistration { name, identity }
}

pub(crate) fn read_provider_registration(
    context: &mut Context,
    providers: &[u32],
    index: usize,
) -> Result<ProviderRegistration, String> {
    // A standalone sources operation does not read other provider classes.
    let object = *providers.get(index).ok_or("provider unavailable")?;
    let class = provider_class(context, object);
    let name = provider_name(context, object)?;
    let mut occurrence = 0;
    for &object in &providers[..index] {
        if provider_class(context, object) == class && provider_name(context, object)? == name {
            occurrence += 1;
        }
    }
    Ok(registration(context, class, name, occurrence))
}
