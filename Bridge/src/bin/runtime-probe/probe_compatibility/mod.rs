//! Repository preflight using the production adapter. Outbound transport is opt-in.

mod live;
mod phase;
mod providers;
mod replay;
mod selection;

use cloudstream_runtime::host::MAX_PACKAGE_BYTES;
use phase::probe;
use providers::{inspect_provider, inspect_providers};
pub(super) use selection::{episodes, first_episode};
use selection::{target_episode, text};
use serde_json::{json, Value};
use std::io::Read;
use std::sync::Arc;

pub fn run(
    args: &[String],
    live: Option<(&str, &str)>,
    observations_only: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let (args, resolve_only) = match args.split_last() {
        Some((last, args)) if last == "--resolve-only" => (args, true),
        _ => (args, false),
    };
    let (args, preflight_only) = match args.split_last() {
        Some((last, args)) if last == "--preflight-only" => (args, true),
        _ => (args, false),
    };
    let (args, fixture) = match args {
        [_, _, _, flag, path] if flag == "--replay" && !preflight_only => (&args[..3], Some(path)),
        _ => (args, None),
    };
    let [path, plugin_class, fingerprint] = args else {
        return Err(
            "Usage: runtime-probe --compatibility-offline PACKAGE PLUGIN_DESCRIPTOR SHA256 [--replay FIXTURE.json]".into(),
        );
    };
    if live.is_some() && (fixture.is_some() || preflight_only) {
        return Err("live transport cannot be combined with replay or static scan".into());
    }
    if observations_only && (live.is_some() || fixture.is_some() || preflight_only || resolve_only)
    {
        return Err("public observations require a fresh offline probe".into());
    }
    let targets: Option<serde_json::Map<String, Value>> = if resolve_only {
        if live.is_some() == fixture.is_some() || preflight_only {
            return Err("resolution requires exactly one transport or replay fixture".into());
        }
        if live.is_some()
            && !std::env::var("CLOUDSTREAM_SCREEN_ALLOWED_HOSTS")
                .ok()
                .and_then(|value| serde_json::from_str::<Vec<String>>(&value).ok())
                .is_some_and(|hosts| !hosts.is_empty())
        {
            return Err("resolution requires an explicit HTTPS host allowlist".into());
        }
        let targets: serde_json::Map<String, Value> =
            serde_json::from_str(&std::env::var("CLOUDSTREAM_SCREEN_QUERIES")?)?;
        if targets.is_empty()
            || targets.iter().any(|(name, sample)| {
                name.trim().is_empty()
                    || (!sample.is_null()
                        && text(sample).is_none()
                        && target_episode(sample).is_none())
            })
        {
            return Err("resolution requires explicit provider samples".into());
        }
        Some(targets)
    } else {
        None
    };
    crate::tool_sdk::install()?;
    let mut package = Vec::new();
    std::fs::File::open(path)?
        .take(MAX_PACKAGE_BYTES as u64 + 1)
        .read_to_end(&mut package)?;
    if package.len() > MAX_PACKAGE_BYTES {
        return Err("package exceeds size limit".into());
    }
    let snapshot = dexvm::PackageSnapshot::new(package)
        .verified(fingerprint)
        .ok_or("package integrity mismatch")?;
    let package = snapshot.as_ref();
    // The dependency audit is a separate pass; source resolution only uses observed operations.
    let preflight = (!resolve_only).then(|| {
        if observations_only {
            // The public gate uses actual VM observations, not static candidates.
            return json!({});
        }
        cloudstream_adapter::dependency_preflight::scan(package)
            .unwrap_or_else(|error| json!({"error": error.chars().take(500).collect::<String>()}))
    });
    if preflight_only {
        println!("{}", json!({"dependency_preflight": preflight}));
        return Ok(());
    }

    let mut storage = ProbeStorage::new()?;
    storage.package_snapshot = Some(snapshot.clone());
    storage.resolve_only = resolve_only;
    let replay_sha256 = if let Some(path) = fixture {
        let (replay, sha256) = replay::Replay::load(path, fingerprint)?;
        storage.replay = Some(Arc::new(replay));
        Some(sha256)
    } else {
        None
    };
    if let Some((python, worker)) = live {
        storage.live = Some(Arc::new(live::Transport::new(python, worker)));
    }
    let directory = storage.private_files();
    let (discovery, descriptors) = probe(
        package,
        plugin_class,
        "discover",
        &directory,
        0,
        None,
        &storage,
    );
    let providers = descriptors
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let settings = if !resolve_only
        && (discovery.get("error").is_none()
            || discovery["error"] == "plugin registered no providers")
    {
        probe(
            package,
            plugin_class,
            "preferences",
            &directory,
            0,
            None,
            &storage,
        )
        .0
    } else {
        json!({"status": "not_run"})
    };
    let mut phases = vec![discovery];
    let mut playback = Vec::new();
    let mut inventory = Vec::new();
    for (index, provider) in providers.iter().enumerate() {
        inventory.push(json!({"index":index, "name":provider["name"],
            "supports_home":provider["supportsHome"], "supports_search":provider["supportsSearch"]}));
    }
    let targets_valid = targets.as_ref().is_none_or(|targets| {
        targets.keys().all(|name| {
            inventory
                .iter()
                .filter(|row| row["name"].as_str() == Some(name.as_str()))
                .count()
                == 1
        })
    });
    let empty_targets = serde_json::Map::new();
    let targets = if targets_valid {
        targets.as_ref()
    } else {
        Some(&empty_targets)
    };
    // Packages run concurrently in the scanner. Keep each provider's files and samples isolated.
    for (catalog, extraction) in inspect_providers(inventory.len(), |index| {
        inspect_provider(package, plugin_class, &inventory[index], &storage, targets)
    })? {
        phases.extend(catalog);
        playback.extend(extraction);
    }
    let mut report = json!({"dependency_preflight": preflight, "phases": phases, "settings": settings,
        "transport": if live.is_some() {"headless_https"} else if fixture.is_some() {"fixture_replay"} else {"offline"},
        "providers":inventory, "playback_probes":playback});
    if let Some(sha256) = replay_sha256 {
        report["replay_sha256"] = json!(sha256);
    }
    if resolve_only {
        report
            .as_object_mut()
            .unwrap()
            .remove("dependency_preflight");
        report["resolve_only"] = json!(true);
        report["targets_valid"] = json!(targets_valid);
    }
    println!("{report}");
    Ok(())
}

pub(super) struct ProbeStorage {
    path: std::path::PathBuf,
    replay: Option<Arc<replay::Replay>>,
    live: Option<Arc<live::Transport>>,
    resolve_only: bool,
    programs: Arc<extension_runtime_core::ProgramCache>,
    package_snapshot: Option<dexvm::PackageSnapshot>,
}

impl ProbeStorage {
    pub(super) fn new() -> std::io::Result<Self> {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |time| time.as_nanos());
        let path =
            std::env::temp_dir().join(format!("cloudstream-probe-{}-{nonce}", std::process::id()));
        std::fs::create_dir(&path)?;
        Ok(Self {
            path,
            replay: None,
            live: None,
            resolve_only: false,
            programs: Arc::default(),
            package_snapshot: None,
        })
    }

    pub(super) fn private_files(&self) -> String {
        self.path.join("files").to_string_lossy().into_owned()
    }
}

impl Drop for ProbeStorage {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

#[cfg(test)]
mod tests;
