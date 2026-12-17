//! Composition root for adapters compiled into this bridge.
use extension_runtime_core::{ExtensionAdapter, HostCapabilities};

struct Binding {
    adapter: &'static dyn ExtensionAdapter,
    request: &'static str,
    response: &'static str,
    playback: &'static str,
}

// One immutable composition table for both invocation and discovery.
const COMPILED: [Binding; 1] = [Binding {
    adapter: &cloudstream_adapter::operations::CloudstreamAdapter,
    request: cloudstream_adapter::operations::REQUEST_SCHEMA,
    playback: include_str!("../../Adapters/Cloudstream/Contracts/v1/playback.schema.json"),
    response: cloudstream_adapter::operations::RESPONSE_SCHEMA,
}];

pub(super) fn contracts() -> Vec<serde_json::Value> {
    COMPILED.iter().map(|binding| {
        serde_json::json!({
            "identifier": binding.adapter.identifier(),
            "request": serde_json::from_str::<serde_json::Value>(binding.request).expect("checked request schema"),
            "playback": serde_json::from_str::<serde_json::Value>(binding.playback).expect("checked playback schema"),
            "response": serde_json::from_str::<serde_json::Value>(binding.response).expect("checked response schema")
        })
    }).collect()
}

pub(super) fn execute(
    identifier: &str,
    package: &[u8],
    libraries: &[&[u8]],
    request: &str,
    host: &HostCapabilities,
) -> Result<String, extension_runtime_core::AdapterFailure> {
    let adapters = COMPILED.map(|binding| binding.adapter);
    #[cfg(test)]
    let adapters = {
        crate::tool_sdk::install().expect("verified SDK test resources");
        let mut list = adapters.to_vec();
        list.push(&EchoAdapter);
        list
    };
    extension_runtime_core::invoke(&adapters, identifier, package, libraries, request, host)
}

#[cfg(test)]
struct EchoAdapter;
#[cfg(test)]
impl ExtensionAdapter for EchoAdapter {
    fn identifier(&self) -> &str {
        "fixture.echo"
    }
    fn execute(
        &self,
        _: &[u8],
        _: &[&[u8]],
        request: &str,
        host: &HostCapabilities,
    ) -> Result<String, extension_runtime_core::AdapterFailure> {
        if let Some(offset) = &host.timezone_offset {
            return Ok(serde_json::json!({"value":offset(1234)}).to_string());
        }
        Ok(serde_json::json!({"value": request}).to_string())
    }
}
