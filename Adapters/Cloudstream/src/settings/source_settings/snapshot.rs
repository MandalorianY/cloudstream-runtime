use super::*;
use dexvm::vm::object::Native;

const LIST: &str = "()Ljava/util/List;";
const MAP: &str = "()Ljava/util/Map;";
const STRING: &str = "()Ljava/lang/String;";
const SET_ENABLED: &str = "(Ljava/util/Map;)V";
const SET_PRIMARY: &str = "(Ljava/lang/String;Ljava/lang/String;)Z";
const SET_BACKUPS: &str = "(Ljava/lang/String;Ljava/util/List;)Z";

struct Source {
    id: String,
    name: String,
    backups: Value,
}

struct SnapshotAdapter {
    state: u32,
    sources: Vec<Source>,
}

pub(super) fn discover(
    runtime: &mut Runtime,
    _: usize,
) -> Result<Vec<Box<dyn SourceSettingsAdapter>>, String> {
    let states = candidates(
        runtime,
        &[
            ("snapshot", MAP),
            ("setEnabled", SET_ENABLED),
            ("setPrimaryUrl", SET_PRIMARY),
            ("setBackupUrls", SET_BACKUPS),
        ],
    );
    let registries = candidates(runtime, &[("getSources", LIST)]);
    let mut adapters = Vec::new();
    for state in states {
        let Some((namespace, _)) = state.rsplit_once('/') else {
            continue;
        };
        let state = runtime.settings_singleton(&state)?;
        for registry in registries.iter().filter(|registry| {
            registry
                .rsplit_once('/')
                .is_some_and(|(owner, _)| owner == namespace)
        }) {
            let registry = runtime.settings_singleton(registry)?;
            let Ok(sources) = sources(runtime, registry) else {
                continue;
            };
            let adapter = SnapshotAdapter { state, sources };
            if adapter.read(runtime).is_ok() {
                adapters.push(Box::new(adapter) as Box<dyn SourceSettingsAdapter>);
            }
        }
    }
    // Applying a source ID requires an unambiguous owner.
    Ok(if adapters.len() == 1 {
        adapters
    } else {
        Vec::new()
    })
}

fn call(
    runtime: &mut Runtime,
    object: u32,
    method: &str,
    signature: &str,
    args: &[JValue],
) -> Result<JValue, String> {
    runtime
        .context
        .invoke_on(object, method, signature, args)
        .map_err(|error| error.to_string())
}

fn string(runtime: &mut Runtime, object: u32, method: &str) -> Result<String, String> {
    let value = call(runtime, object, method, STRING, &[])?;
    encoded(runtime, value)?
        .as_str()
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| format!("invalid {method} result"))
}

fn default_backups_getter(runtime: &mut Runtime, object: u32) -> Option<String> {
    let vm = runtime.context.vm();
    let mut class = Some(vm.arena.objects[object as usize].class);
    while let Some(id) = class {
        let definition = &vm.classes[id as usize];
        if let Some(method) = definition.methods.iter().find(|method| {
            let name = vm.str_of(method.name);
            !method.static_method
                && vm.str_of(method.sig) == LIST
                && (name == "getDefaultBackupUrls" || name.starts_with("getDefaultBackupUrls$"))
        }) {
            return Some(vm.str_of(method.name).to_owned());
        }
        class = definition.superclass;
    }
    None
}

fn sources(runtime: &mut Runtime, registry: u32) -> Result<Vec<Source>, String> {
    let JValue::Obj(collection) = call(runtime, registry, "getSources", LIST, &[])? else {
        return Err("invalid source registry".into());
    };
    let Some(Native::List(items)) = &runtime.context.vm().arena.objects[collection as usize].native
    else {
        return Err("invalid source registry".into());
    };
    if items.is_empty() || items.len() > 512 {
        return Err("extension source limit".into());
    }
    let mut seen = std::collections::HashSet::new();
    items
        .clone()
        .into_iter()
        .map(|item| {
            let JValue::Obj(item) = item else {
                return Err("invalid source".into());
            };
            let id = string(runtime, item, "getId")?;
            if !seen.insert(id.clone()) {
                return Err("duplicate extension source".into());
            }
            let name = string(runtime, item, "getName")?;
            let getter =
                default_backups_getter(runtime, item).ok_or("missing source backup getter")?;
            let backups = call(runtime, item, &getter, LIST, &[])?;
            let backups = encoded(runtime, backups)?;
            if !backups.is_array() {
                return Err("invalid source backup defaults".into());
            }
            Ok(Source { id, name, backups })
        })
        .collect()
}

impl SnapshotAdapter {
    fn snapshot(&self, runtime: &mut Runtime) -> Result<Value, String> {
        let snapshot = call(runtime, self.state, "snapshot", MAP, &[])?;
        encoded(runtime, snapshot)
    }
}

impl Source {
    fn settings(&self, snapshot: &Value) -> Result<Value, String> {
        let preference = &snapshot[&self.id];
        let enabled = preference["enabled"]
            .as_bool()
            .ok_or("invalid source state")?;
        let url = &preference["url"];
        let primary = url["resolved"]
            .as_str()
            .or_else(|| url["configured"].as_str())
            .filter(|url| !url.is_empty())
            .ok_or("invalid primary URL")?;
        let backup_override = &preference["backupOverride"];
        let backups = if backup_override.is_null() {
            &self.backups
        } else {
            backup_override
        };
        if !backups.is_array() {
            return Err("invalid backup URLs".into());
        }
        Ok(json!({
            "key": self.id, "name": self.name, "isEnabled": enabled, "primaryURL": primary,
            "backupURLs": backups, "supportsBackupURLs": true, "isRegisteredProvider": false,
        }))
    }
}

impl SourceSettingsAdapter for SnapshotAdapter {
    fn read(&self, runtime: &mut Runtime) -> Result<Value, String> {
        let snapshot = self.snapshot(runtime)?;
        if snapshot.as_object().map(serde_json::Map::len) != Some(self.sources.len()) {
            return Err("source registry differs from settings snapshot".into());
        }
        self.sources
            .iter()
            .map(|source| source.settings(&snapshot))
            .collect::<Result<Vec<_>, _>>()
            .map(Value::Array)
    }

    fn apply(&self, runtime: &mut Runtime, settings: &Value) -> Result<(), String> {
        let key = source_key(settings)?;
        let source = self
            .sources
            .iter()
            .find(|source| source.id == key)
            .ok_or("unknown source")?;
        let snapshot = self.snapshot(runtime)?;
        let current = source.settings(&snapshot)?;
        let enabled = settings["isEnabled"]
            .as_bool()
            .ok_or("missing source state")?;
        let url = settings["primaryURL"]
            .as_str()
            .ok_or("missing source URL")?;
        let backups = settings["backupURLs"]
            .as_array()
            .ok_or("invalid backup URLs")?;
        if backups.len() > 128 || backups.iter().any(|url| !url.is_string()) {
            return Err("invalid backup URLs".into());
        }

        let id = runtime.context.vm().alloc_string(key);
        if !url.is_empty() && settings["primaryURL"] != current["primaryURL"] {
            let url = runtime.context.vm().alloc_string(url);
            if !call(
                runtime,
                self.state,
                "setPrimaryUrl",
                SET_PRIMARY,
                &[id, url],
            )?
            .truthy()
            {
                return Err("extension rejected primary URL".into());
            }
        }
        if settings["backupURLs"] != current["backupURLs"] {
            let vm = runtime.context.vm();
            let values = backups
                .iter()
                .filter_map(Value::as_str)
                .map(|url| vm.alloc_string(url))
                .collect();
            let class = vm
                .ensure_class_by_desc("Ljava/util/ArrayList;")
                .map_err(|e| e.to_string())?;
            let list = JValue::Obj(vm.arena.alloc(class, vec![], Some(Native::List(values))));
            if !call(
                runtime,
                self.state,
                "setBackupUrls",
                SET_BACKUPS,
                &[id, list],
            )?
            .truthy()
            {
                return Err("extension rejected backup URLs".into());
            }
        }
        if settings["isEnabled"] != current["isEnabled"] {
            let vm = runtime.context.vm();
            let class = vm
                .ensure_class_by_desc("Ljava/lang/Boolean;")
                .map_err(|e| e.to_string())?;
            let enabled = JValue::Obj(vm.arena.alloc(
                class,
                vec![],
                Some(Native::BoolBox(enabled)),
            ));
            let class = vm
                .ensure_class_by_desc("Ljava/util/LinkedHashMap;")
                .map_err(|e| e.to_string())?;
            let edits = JValue::Obj(vm.arena.alloc(
                class,
                vec![],
                Some(Native::Map(vec![(id, enabled)])),
            ));
            call(runtime, self.state, "setEnabled", SET_ENABLED, &[edits])?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use extension_runtime_core::HostCapabilities;

    #[test]
    fn snapshot_sources_can_be_discovered_and_configured_by_stable_id() {
        let package = include_bytes!("../../../../../Tests/Fixtures/extension-settings-fixture.dex");
        let host = HostCapabilities::default();
        let mut request = json!({
            "pluginClass": "Lapp/cloudstream/GenericSettingsFixture$SnapshotPlugin;",
            "operation": "sources",
            "useBundledSDK": true,
        });
        let discovered = crate::operations::execute(package, &[], &request, &host).unwrap();
        let first = &discovered["value"][0];
        assert_eq!(first["key"], "one");
        assert_eq!(first["name"], "First Source");
        assert_eq!(first["primaryURL"], "https://current.example");
        assert_eq!(first["backupURLs"], json!(["https://mirror.example"]));

        let mut edited = first.clone();
        edited["isEnabled"] = json!(false);
        edited["primaryURL"] = json!("https://custom.example");
        edited["backupURLs"] = json!([]);
        request["sourceOverrides"] = json!([edited.clone()]);
        let configured = crate::operations::execute(package, &[], &request, &host).unwrap();
        assert_eq!(configured["value"][0], edited);
        assert_eq!(configured["value"][1], discovered["value"][1]);
    }

    #[test]
    fn sources_rejects_an_acknowledged_but_ignored_override() {
        use extension_runtime_core::{status::Status, ExtensionAdapter};

        let package = include_bytes!("../../../../../Tests/Fixtures/extension-settings-fixture.dex");
        let host = HostCapabilities::default();
        let mut request = json!({
            "pluginClass": "Lapp/cloudstream/GenericSettingsFixture$SnapshotPlugin;",
            "operation": "sources",
            "sourceOverrides": [{"key":"one","name":"First Source","isEnabled":true,
                "primaryURL":"https://ignored.example","backupURLs":["https://mirror.example"]}],
            "useBundledSDK": true,
        });
        let failure = crate::operations::CloudstreamAdapter
            .execute(package, &[], &request.to_string(), &host)
            .unwrap_err();
        assert_eq!(failure.code, Status::ProviderFailure);
        assert_eq!(failure.message, "extension rejected source settings");

        request["operation"] = json!("describe");
        assert!(crate::operations::execute(package, &[], &request, &host).is_ok());
    }
}
