//! Offline consumer. No sockets, UI, native browser or persistent filesystem grants.
use cloudstream_adapter::package;
use cloudstream_runtime::host::{HostCapabilities, HttpResp, Invocation};
use dexvm::PackageSnapshot;
use serde_json::{json, Value};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

struct Session {
    snapshot: PackageSnapshot,
    manifest: Value,
    preferences: Value,
    host: HostCapabilities,
}

impl Session {
    fn open(bytes: &'static [u8], pinned: &str, host: HostCapabilities) -> Result<Self, String> {
        let snapshot = PackageSnapshot::new(bytes)
            .verified(pinned)
            .ok_or("fingerprint mismatch")?;
        let manifest = package::manifest(snapshot.as_ref())?;
        Ok(Self {
            snapshot,
            manifest,
            preferences: json!({}),
            host,
        })
    }

    // Sequential walkthrough. A real store merges changed keys against the submitted
    // snapshot in one transaction per package and user, not across unrelated jobs.
    fn call(
        &mut self,
        operation: &str,
        provider: usize,
        query: Option<&str>,
        cancel: Arc<AtomicBool>,
    ) -> Result<Value, String> {
        let mut request = json!({"schemaVersion":1,"operation":operation,"provider":provider,
            "pluginClass":package::descriptor(&self.manifest)?,"expectedFingerprint":self.snapshot.fingerprint(),
            "preferences":self.preferences,"useBundledSDK":true,"page":1,"query":query});
        if operation == "discover" {
            request["discoveryManifest"] = self.manifest.clone();
        }
        let mut host = self.host.clone();
        host.package_snapshot = Some(self.snapshot.clone());
        host.cancelled = Some(Arc::new(move || cancel.load(Ordering::Acquire)));
        let reply = Invocation {
            adapter: "cloudstream",
            package: self.snapshot.as_ref(),
            libraries: &[],
            request: &request.to_string(),
        }
        .execute(&host)?;
        let mut response: Value = serde_json::from_str(&reply).map_err(|e| e.to_string())?;
        if response.get("error").is_some() || response.get("value").is_none() {
            return Err("adapter rejected operation".into());
        }
        if let Some(update) = response.get_mut("preferences") {
            self.preferences = update.take();
        }
        Ok(response["value"].take())
    }
    fn run(&mut self, operation: &str, query: Option<&str>) -> Result<Value, String> {
        self.call(operation, 0, query, Arc::default())
    }
}

#[path = "../../Bridge/src/tool_sdk.rs"]
mod tool_sdk;

fn main() -> Result<(), String> {
    tool_sdk::install()?;
    let bytes = include_bytes!("../../Tests/Fixtures/concurrent-lookup.cs3");
    let host = HostCapabilities {
        http: Some(Arc::new(|request| {
            // Return only deterministic fixture replies. Never follow guest-provided URLs.
            let index = request
                .url
                .strip_prefix("https://fixture.example/source/0/")
                .and_then(|n| n.parse::<u8>().ok())
                .filter(|n| *n < 8)
                .ok_or(cloudstream_runtime::host::TransportFailure::Network)?;
            Ok(HttpResp {
                code: 200 + i32::from(index),
                body: Some(vec![index + 1]),
                media_prefix: None,
                redirect: None,
                headers: vec![],
                message: String::new(),
            })
        })),
        ..Default::default()
    };
    if std::env::args().nth(1).as_deref() == Some("--probe") {
        let cases: Vec<Value> =
            serde_json::from_reader(std::io::stdin()).map_err(|e| e.to_string())?;
        let mut results = Vec::new();
        for mut case in cases {
            if let Some(capture) = case.get_mut("capture") {
                results.push(cloudstream_adapter::canonical::replay(capture.take())?);
                continue;
            }
            let bytes = std::fs::read(case["archive"].as_str().ok_or("archive")?)
                .map_err(|e| e.to_string())?;
            let mut context = host.clone();
            if case["cancelled"] == true {
                context.cancelled = Some(Arc::new(|| true));
            }
            let result = Invocation {
                adapter: "cloudstream",
                package: &bytes,
                libraries: &[],
                request: &case["request"].to_string(),
            }
            .execute(&context);
            let envelope: Value = match result {
                Ok(data) => serde_json::from_str(&data).map_err(|e| e.to_string())?,
                Err(error) => error.envelope(),
            };
            results.push(envelope);
        }
        println!("{}", Value::Array(results));
        return Ok(());
    }
    let receipt: Value =
        serde_json::from_str(include_str!("../../Tests/Fixtures/.built-fixtures.json"))
            .map_err(|e| format!("invalid fixture build receipt: {e}"))?;
    let fingerprint = |file: &str| {
        receipt["files"][file]
            .as_str()
            .ok_or_else(|| format!("fixture build receipt has no fingerprint for {file}"))
    };
    let mut session = Session::open(bytes, fingerprint("concurrent-lookup.cs3")?, host)?;
    assert_eq!(session.run("discover", None)?.as_array().unwrap().len(), 1);
    assert!(session.run("search", Some("fixture"))?["items"].is_array());
    // This fixture returns no catalog rows. Real consumers pass item.url to details,
    // then the exact episode.data or details.dataUrl to streams without rewriting.
    let _ = session.run("details", Some("fixture"))?;
    let streams = session.run("streams", Some("fixture"))?;
    assert!(streams["links"].is_array());
    assert!(session
        .call("describe", 0, None, Arc::new(AtomicBool::new(true)))
        .is_err());
    session.run("describe", None)?;
    let mut settings = Session::open(
        include_bytes!("../../Tests/Fixtures/custom-settings.cs3"),
        fingerprint("custom-settings.cs3")?,
        HostCapabilities::default(),
    )?;
    assert!(settings.run("preferences", None)?["interface"].is_object());
    assert!(settings.preferences.is_object());
    println!(
        "Reference host: verified discovery, search, details, streams, cancellation and settings"
    );
    Ok(())
}
