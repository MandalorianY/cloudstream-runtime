//! Startup metadata is collected from one initialized plugin, without retaining its VM.
use super::*;

impl Runtime {
    pub fn discover_providers(&mut self) -> Result<Value, String> {
        let mut descriptors = self.descriptors()?;
        let providers = descriptors
            .as_array_mut()
            .ok_or("invalid provider schema")?;
        for (index, provider) in providers.iter_mut().enumerate() {
            // Keep registration order: the host uses this index for later operations.
            // Any source-discovery failure rejects the entire activation.
            provider["sources"] = self.extension_sources(index)?;
        }
        Ok(descriptors)
    }
}

#[cfg(test)]
mod tests;
