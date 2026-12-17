//! Offline consumer using an original fixture. No app, network, UI or filesystem grants.
use cloudstream_runtime::host::{HostCapabilities, Invocation};
use serde_json::Value;

#[path = "../src/tool_sdk.rs"]
mod tool_sdk;

fn main() -> Result<(), String> {
    tool_sdk::install()?;
    let invocation = Invocation {
        adapter: "cloudstream",
        package: include_bytes!("../../Tests/Fixtures/custom-settings.cs3"),
        libraries: &[],
        request: include_str!("../../Adapters/Cloudstream/Contracts/v1/example.json"),
    };
    let reply = invocation.execute(&HostCapabilities::default())?;
    let result: Value = serde_json::from_str(&reply).map_err(|e| e.to_string())?;
    if result.get("error").is_some() || result["value"]["interface"]["preferences"].is_null() {
        return Err("fixture did not return its settings interface".into());
    }
    println!("Headless settings fixture passed");
    Ok(())
}
