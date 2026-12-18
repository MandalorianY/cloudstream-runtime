//! Older source collections use individual getters and setters instead of a snapshot.
use super::*;
use dexvm::vm::object::Native;

struct SourceCollectionAdapter {
    state: u32,
    backups: Option<u32>,
    namespace: Option<String>,
}
impl SourceCollectionAdapter {
    fn key(&self, name: &str) -> String {
        self.namespace
            .as_ref()
            .map(|prefix| format!("{prefix}:{name}"))
            .unwrap_or_else(|| name.into())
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
            .map_err(|e| e.to_string())
    }
}
impl SourceSettingsAdapter for SourceCollectionAdapter {
    fn read(&self, runtime: &mut Runtime) -> Result<Value, String> {
        let names = Self::call(
            runtime,
            self.state,
            "sourceNames",
            "()Ljava/util/List;",
            &[],
        )?;
        let names = encoded(runtime, names)?;
        let names = names.as_array().ok_or("invalid extension sources")?;
        if names.len() > 512 {
            return Err("extension source limit".into());
        }
        let mut result = Vec::new();
        for name in names {
            let name = name.as_str().ok_or("invalid source name")?;
            let argument = runtime.context.vm().alloc_string(name);
            let enabled = Self::call(
                runtime,
                self.state,
                "isSourceEnabled",
                "(Ljava/lang/String;)Z",
                &[argument],
            )?
            .as_int()
                != 0;
            let url = Self::call(
                runtime,
                self.state,
                "getSourceMainUrl",
                "(Ljava/lang/String;)Ljava/lang/String;",
                &[argument],
            )?;
            let url = encoded(runtime, url)?;
            let urls = if let Some(backups) = self.backups {
                let value = Self::call(
                    runtime,
                    backups,
                    "urls",
                    "(Ljava/lang/String;)Ljava/util/List;",
                    &[argument],
                )?;
                encoded(runtime, value)?
            } else {
                json!([])
            };
            result.push(
                json!({"key": self.key(name), "name": name, "isEnabled": enabled,
                "primaryURL": url.as_str().unwrap_or(""), "backupURLs": urls,
                "supportsBackupURLs": self.backups.is_some(), "isRegisteredProvider": false}),
            );
        }
        Ok(json!(result))
    }
    fn apply(&self, runtime: &mut Runtime, settings: &Value) -> Result<(), String> {
        let name = settings["name"].as_str().ok_or("missing source name")?;
        if self.key(name) != source_key(settings)? {
            return Err("source identity mismatch".into());
        }
        let argument = runtime.context.vm().alloc_string(name);
        let enabled = settings["isEnabled"]
            .as_bool()
            .ok_or("missing source state")?;
        Self::call(
            runtime,
            self.state,
            "setEnabled",
            "(Ljava/lang/String;Z)V",
            &[argument, JValue::Int(i32::from(enabled))],
        )?;
        let url = settings["primaryURL"]
            .as_str()
            .ok_or("missing source URL")?;
        if !url.is_empty() {
            let value = runtime.context.vm().alloc_string(url);
            Self::call(
                runtime,
                self.state,
                "setSourceUrl",
                "(Ljava/lang/String;Ljava/lang/String;)V",
                &[argument, value],
            )?;
        }
        let urls = settings["backupURLs"]
            .as_array()
            .ok_or("invalid backup URLs")?;
        if let Some(backups) = self.backups {
            // Runtime safety bound only; the extension owns and validates its actual backup limit.
            if urls.len() > 128 {
                return Err("source settings input limit".into());
            }
            let mut values = Vec::new();
            for url in urls {
                values.push(
                    runtime
                        .context
                        .vm()
                        .alloc_string(url.as_str().ok_or("invalid backup URL")?),
                );
            }
            let vm = runtime.context.vm();
            let class = vm
                .ensure_class_by_desc("Ljava/util/ArrayList;")
                .map_err(|e| e.to_string())?;
            let list = JValue::Obj(vm.arena.alloc(class, vec![], Some(Native::List(values))));
            let accepted = Self::call(
                runtime,
                backups,
                "setUrls",
                "(Ljava/lang/String;Ljava/util/List;)Z",
                &[argument, list],
            )?;
            if accepted.as_int() == 0 {
                return Err("extension rejected backup URLs".into());
            }
        } else if !urls.is_empty() {
            return Err("source does not support backup URLs".into());
        }
        Ok(())
    }
}

pub(super) fn discover(
    runtime: &mut Runtime,
    _provider: usize,
) -> Result<Vec<Box<dyn SourceSettingsAdapter>>, String> {
    let state_classes = candidates(
        runtime,
        &[
            ("sourceNames", "()Ljava/util/List;"),
            ("isSourceEnabled", "(Ljava/lang/String;)Z"),
            ("getSourceMainUrl", "(Ljava/lang/String;)Ljava/lang/String;"),
            ("setEnabled", "(Ljava/lang/String;Z)V"),
            ("setSourceUrl", "(Ljava/lang/String;Ljava/lang/String;)V"),
        ],
    );
    if state_classes.is_empty() {
        return Ok(Vec::new());
    }
    let contract = [
        ("urls", "(Ljava/lang/String;)Ljava/util/List;"),
        ("setUrls", "(Ljava/lang/String;Ljava/util/List;)Z"),
    ];
    let mut backup_classes = candidates(runtime, &contract);
    if state_classes.len() == 1 && backup_classes.is_empty() {
        backup_classes = lazy_backup_owners(runtime, &state_classes[0], &contract);
    }
    // An ambiguous backup owner is not advertised. An injected adapter can provide an explicit association.
    let backups = if state_classes.len() == 1 && backup_classes.len() == 1 {
        Some(runtime.settings_singleton(&backup_classes[0])?)
    } else {
        None
    };
    let namespaced = state_classes.len() > 1;
    let mut adapters: Vec<Box<dyn SourceSettingsAdapter>> = Vec::new();
    for class in state_classes {
        let state = runtime.settings_singleton(&class)?;
        adapters.push(Box::new(SourceCollectionAdapter {
            state,
            backups,
            namespace: namespaced.then_some(class),
        }));
    }
    Ok(adapters)
}

// Restored preferences can skip first-run initialization. Inspect only the
// state owner's DEX, without running initializers until ownership is unique.
fn lazy_backup_owners(
    runtime: &mut Runtime,
    state: &str,
    contract: &[(&str, &str)],
) -> Vec<String> {
    let vm = runtime.context.vm();
    let Some((index, _)) = vm.class_location(state) else {
        return Vec::new();
    };
    let dex = vm.dexes[index as usize].clone();
    let mut owners = Vec::new();
    for method in dex.methods.iter() {
        if dex.strings.get(method.name as usize) != Some("setUrls") {
            continue;
        }
        let descriptor = dex.type_descriptor(method.class);
        if vm.class_location(descriptor).map(|location| location.0) != Some(index) {
            continue;
        }
        let Ok(id) = vm.ensure_class_by_desc(descriptor) else {
            continue;
        };
        if matches_contract(vm, id as usize, contract)
            && !owners.iter().any(|owner| owner == descriptor)
        {
            owners.push(descriptor.to_owned());
        }
    }
    owners
}
