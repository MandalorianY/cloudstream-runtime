//! Package-scoped preferences are seeded before load and returned to the host after execution.
//! AndroidX definitions are adapted only when their preference file can be identified unambiguously.
use super::*;
use dexvm::context::SettingDefinition;
use dexvm::vm::object::PreferenceValue;
use std::collections::HashMap;

pub(crate) struct Preferences<'a> {
    current: &'a Value,
    editing: bool,
    overlays: Option<(Value, Value)>,
}

impl<'a> Preferences<'a> {
    pub(crate) fn seed(
        runtime: &mut Runtime,
        editing: bool,
        settings: &Value,
        current: &'a Value,
    ) -> Result<Self, String> {
        if editing {
            custom_settings::install(runtime.context.vm())?;
        } else {
            custom_settings::install_prompt_styles(runtime.context.vm())?;
        }
        let replay = settings.get("interaction");
        runtime.seed_plugin_preferences(
            replay
                .map(|interaction| &interaction["preferences"])
                .unwrap_or(current),
        )?;

        Ok(Self {
            current,
            editing,
            overlays: None,
        })
    }
    pub(crate) fn apply(
        mut self,
        runtime: &mut Runtime,
        provider: usize,
        registration: Option<&crate::registration::ProviderRegistration>,
        overrides: Option<&Value>,
    ) -> Result<Self, String> {
        self.overlays = if let Some(settings) =
            overrides.filter(|s| s.as_array().is_none_or(|a| !a.is_empty()))
        {
            let before = runtime.plugin_preferences();
            runtime.configure_extension_sources_with_registration(
                provider,
                settings,
                registration,
            )?;
            Some((before, runtime.plugin_preferences()))
        } else {
            None
        };

        Ok(self)
    }
    pub(crate) fn finish(self, runtime: &mut Runtime) -> Option<Value> {
        if !self.editing && !runtime.context.vm().preferences_dirty {
            return None;
        }
        let preferences = runtime.settings_result_preferences(self.current);
        Some(match self.overlays {
            Some((before, after)) => without_source_overrides(before, after, preferences),
            None => preferences,
        })
    }
}

/// Native source overrides are per-call overlays, not generic plugin preference edits.
pub fn without_source_overrides(before: Value, overlay: Value, mut result: Value) -> Value {
    let mut files = std::collections::HashSet::new();
    for value in [&before, &overlay] {
        if let Some(map) = value.as_object() {
            files.extend(map.keys().cloned());
        }
    }
    for file in files {
        let mut keys = std::collections::HashSet::new();
        for value in [&before[&file], &overlay[&file]] {
            if let Some(map) = value.as_object() {
                keys.extend(map.keys().cloned());
            }
        }
        for key in keys {
            if before[&file][&key] != overlay[&file][&key]
                && result[&file][&key] == overlay[&file][&key]
            {
                if result[&file].is_null() {
                    result[&file] = json!({});
                }
                if let Some(current) = result[&file].as_object_mut() {
                    if before[&file][&key].is_null() {
                        current.remove(&key);
                    } else {
                        current.insert(key.clone(), before[&file][&key].clone());
                    }
                }
            }
        }
    }
    result
}

fn encode(value: &PreferenceValue) -> Value {
    match value {
        PreferenceValue::Bool(v) => json!({"kind":"boolean", "boolean":v}),
        PreferenceValue::String(v) => json!({"kind":"string", "text":v}),
        PreferenceValue::StringSet(v) => json!({"kind":"stringSet","strings":v}),
        PreferenceValue::Int(v) => json!({"kind":"integer", "integer":v}),
        PreferenceValue::Long(v) => json!({"kind":"long", "integer":v}),
        PreferenceValue::Float(v) => json!({"kind":"float", "decimal":v}),
    }
}
fn decode(value: &Value) -> Result<PreferenceValue, String> {
    let invalid = || "invalid preference value".to_string();
    Ok(match value["kind"].as_str() {
        Some("boolean") => PreferenceValue::Bool(value["boolean"].as_bool().ok_or_else(invalid)?),
        Some("string") => {
            let text = value["text"].as_str().ok_or_else(invalid)?;
            if text.len() > 65536 {
                return Err(invalid());
            }
            PreferenceValue::String(text.to_string())
        }
        Some("stringSet") => {
            let items = value["strings"].as_array().ok_or_else(invalid)?;
            let mut values = std::collections::BTreeSet::new();
            let mut remaining = 65536usize;
            for item in items {
                let text = item.as_str().ok_or_else(invalid)?;
                remaining = remaining.checked_sub(text.len()).ok_or_else(invalid)?;
                if !values.insert(text.to_owned()) {
                    return Err(invalid());
                }
            }
            PreferenceValue::StringSet(values)
        }
        Some("integer") => PreferenceValue::Int(
            i32::try_from(value["integer"].as_i64().ok_or_else(invalid)?).map_err(|_| invalid())?,
        ),
        Some("long") => PreferenceValue::Long(value["integer"].as_i64().ok_or_else(invalid)?),
        Some("float") => {
            let number = value["decimal"].as_f64().ok_or_else(invalid)? as f32;
            if !number.is_finite() {
                return Err(invalid());
            }
            PreferenceValue::Float(number)
        }
        _ => return Err(invalid()),
    })
}

impl Runtime {
    pub fn seed_plugin_preferences(&mut self, value: &Value) -> Result<(), String> {
        if value.is_null() {
            return Ok(());
        }
        let files = value.as_object().ok_or("invalid preference files")?;
        if files.len() > 128 {
            return Err("preference file limit".into());
        }
        for (file, values) in files {
            let values = values.as_object().ok_or("invalid preferences")?;
            if file.len() > 1024 || values.len() > 2048 {
                return Err("preference limit".into());
            }
            let mut settings = HashMap::new();
            for (key, value) in values {
                if key.len() > 1024 {
                    return Err("preference key limit".into());
                }
                settings.insert(key.clone(), decode(value)?);
            }
            self.context.seed_preferences(file, &settings);
        }
        Ok(())
    }
    pub fn plugin_preferences(&mut self) -> Value {
        let mut result = serde_json::Map::new();
        for file in self.context.preference_file_names() {
            result.insert(
                file.clone(),
                Value::Object(
                    self.context
                        .get_settings(&file)
                        .iter()
                        .map(|(key, value)| (key.clone(), encode(value)))
                        .collect(),
                ),
            );
        }
        Value::Object(result)
    }
    pub(super) fn plugin_settings_callback(&mut self) -> Result<Option<u32>, String> {
        let Some(plugin) = self.plugin else {
            return Ok(None);
        };
        let vm = self.context.vm();
        let name = vm.intern("getOpenSettings");
        let signature = vm.intern("()Lkotlin/jvm/functions/Function1;");
        let mut class = Some(vm.arena.objects[plugin as usize].class);
        let mut declares_settings = false;
        while let Some(id) = class {
            if vm.classes[id as usize]
                .methods
                .iter()
                .any(|method| method.name == name && method.sig == signature)
            {
                declares_settings = true;
                break;
            }
            class = vm.classes[id as usize].superclass;
        }
        if !declares_settings {
            return Ok(None);
        }
        let callback = self
            .context
            .invoke_on(
                plugin,
                "getOpenSettings",
                "()Lkotlin/jvm/functions/Function1;",
                &[],
            )
            .map_err(|error| self.guest().execution_error(error))?;
        let JValue::Obj(callback) = callback else {
            return Ok(None);
        };
        Ok(Some(callback))
    }
    fn open_plugin_settings(
        &mut self,
        transport: Option<dexvm::vm::scheduler::Transport>,
        cancel: impl Fn(),
    ) -> Result<bool, String> {
        let Some(callback) = self.plugin_settings_callback()? else {
            return Ok(false);
        };
        let context = self.android_context.ok_or("missing settings context")?;
        self.context.vm().budget = 5_000_000;
        let signature = "(Ljava/lang/Object;)Ljava/lang/Object;";
        let args = [JValue::Obj(context)];
        let open = move |vm: &mut dexvm::vm::Vm| {
            let result =
                vm.invoke_virtual_args(JValue::Obj(callback), "invoke", signature, args.to_vec())?;
            custom_settings::refresh_spinners(vm)?;
            Ok(result)
        };
        let execution = if let Some(transport) = transport {
            dexvm::vm::scheduler::run(self.context.vm(), transport, cancel, open)
        } else {
            open(self.context.vm())
        };
        execution.map_err(|error| self.guest().execution_error(error))?;
        Ok(true)
    }
    pub fn plugin_settings(
        &mut self,
        edits: Option<&str>,
        transport: Option<dexvm::vm::scheduler::Transport>,
        cancel: impl Fn(),
    ) -> Result<Value, String> {
        let request: Value = edits
            .map(serde_json::from_str)
            .transpose()
            .map_err(|_| "invalid settings request")?
            .unwrap_or(Value::Null);
        self.plugin_settings_parsed(&request, transport, cancel)
    }

    pub(crate) fn plugin_settings_parsed(
        &mut self,
        request: &Value,
        transport: Option<dexvm::vm::scheduler::Transport>,
        cancel: impl Fn(),
    ) -> Result<Value, String> {
        let interaction = request.get("interaction");
        let replay = interaction.map(settings_actions).transpose()?;
        let initial_preferences = interaction
            .map(|value| value["preferences"].clone())
            .unwrap_or_else(|| self.plugin_preferences());
        let has_interface = self.open_plugin_settings(transport.clone(), &cancel)?;
        let mut unsupported = false;
        if let Some((actions, previous)) = replay {
            for (index, action) in actions.iter().enumerate() {
                if index == previous {
                    self.settings_replay_preferences = Some(self.plugin_preferences());
                }
                let vm = self.context.vm();
                if let Some(transport) = transport.clone() {
                    let action = action.clone();
                    dexvm::vm::scheduler::run(vm, transport, &cancel, move |vm| {
                        custom_settings::act(vm, &action)
                            .map(|_| JValue::Null)
                            .map_err(dexvm::vm::error::JvmError::Resolution)
                    })
                    .map_err(|error| self.guest().execution_error(error))?;
                } else {
                    custom_settings::act(vm, action)?;
                }
            }
        }
        let definitions = self.context.get_all_setting_definitions();
        let mut settings = Vec::new();
        for definition in definitions {
            self.adapt_preference(&definition, &mut settings, &mut unsupported)?;
        }
        if settings.len() > 2048 {
            return Err("settings limit".into());
        }
        if !request.is_null() && interaction.is_none() {
            let edits = request;
            let edits = edits.as_array().ok_or("invalid preference edits")?;
            if edits.len() > settings.len() {
                return Err("unknown preference".into());
            }
            let mut seen = std::collections::HashSet::new();
            for edit in edits {
                let file = edit["file"].as_str().ok_or("missing preference file")?;
                let key = edit["key"].as_str().ok_or("missing preference key")?;
                if !seen.insert((file, key)) {
                    return Err("duplicate preference".into());
                }
                let setting = settings
                    .iter()
                    .find(|s| s["file"] == file && s["key"] == key)
                    .ok_or("unknown preference")?;
                if setting["isEnabled"] != true || setting["value"]["kind"] != edit["value"]["kind"]
                {
                    return Err("preference is not editable".into());
                }
                let value = decode(&edit["value"])?;
                let options = setting["options"]
                    .as_array()
                    .ok_or("missing preference choices")?;
                if !options.is_empty() {
                    let allowed = |text: &String| options.iter().any(|o| o["value"] == *text);
                    let valid = match &value {
                        PreferenceValue::String(text) => allowed(text),
                        PreferenceValue::StringSet(values) => values.iter().all(allowed),
                        _ => false,
                    };
                    if !valid {
                        return Err("invalid preference choice".into());
                    }
                }
                self.context
                    .update_setting(file, key, value)
                    .map_err(|_| "preference update failed")?;
            }
            // Re-read values rather than reflecting unvalidated request metadata to the UI.
            for setting in &mut settings {
                let file = setting["file"].as_str().ok_or("missing preference file")?;
                let key = setting["key"].as_str().ok_or("missing preference key")?;
                if let Some(value) = self.context.get_settings(file).get(key) {
                    setting["value"] = encode(value);
                }
            }
        }
        let root = custom_settings::snapshot(self.context.vm())?;
        let interface = root
            .is_object()
            .then(|| json!({"root":root,"preferences":initial_preferences}));
        let restart = interface.is_some()
            && replay.is_some_and(|(actions, _)| {
                actions
                    .last()
                    .is_some_and(|action| action["kind"] == "browser")
            });
        Ok(json!({
            "settings": settings, "interface": interface, "restartRequired": restart,
            "requiresAndroidInterface": interface.is_none() && (unsupported || (has_interface && settings.is_empty()))
        }))
    }
    pub fn settings_result_preferences(&mut self, current: &Value) -> Value {
        let after = self.plugin_preferences();
        let Some(before) = &self.settings_replay_preferences else {
            return after;
        };
        merge_changes(current, before, &after)
    }

    fn adapt_preference(
        &mut self,
        definition: &SettingDefinition,
        settings: &mut Vec<Value>,
        unsupported: &mut bool,
    ) -> Result<(), String> {
        if !definition.visible {
            return Ok(());
        }
        for child in &definition.children {
            self.adapt_preference(child, settings, unsupported)?;
        }
        let (Some(key), Some(title), Some(kind)) =
            (&definition.key, &definition.title, &definition.kind)
        else {
            if definition.key.is_some() {
                *unsupported = true;
            }
            return Ok(());
        };
        let files = self.context.preference_file_names();
        let matches: Vec<_> = files
            .iter()
            .filter(|file| self.context.get_settings(file).contains_key(key))
            .cloned()
            .collect();
        let file = match matches.as_slice() {
            [file] => file.clone(),
            [] if files.len() == 1 => files[0].clone(),
            _ => {
                *unsupported = true;
                return Ok(());
            }
        };
        let multiple = kind.contains("MultiSelectListPreference");
        let default = if kind.contains("SwitchPreference") || kind.contains("CheckBoxPreference") {
            PreferenceValue::Bool(definition.default_value.as_int() != 0)
        } else if multiple {
            PreferenceValue::StringSet(definition.default_values.iter().cloned().collect())
        } else if kind.contains("EditTextPreference") || kind.contains("ListPreference") {
            PreferenceValue::String(definition.default_text.clone().unwrap_or_default())
        } else {
            *unsupported = true;
            return Ok(());
        };
        if kind.contains("ListPreference")
            && (definition.entries.is_empty()
                || definition.entries.len() != definition.entry_values.len())
        {
            *unsupported = true;
            return Ok(());
        }
        let saved = self.context.get_settings(&file);
        let value = saved.get(key).unwrap_or(&default);
        if std::mem::discriminant(value) != std::mem::discriminant(&default) {
            *unsupported = true;
            return Ok(());
        }
        let options: Vec<_> = definition
            .entries
            .iter()
            .zip(&definition.entry_values)
            .map(|(title, value)| json!({"title":title,"value":value}))
            .collect();
        if settings
            .iter()
            .any(|s| s["file"] == file && s["key"] == *key)
        {
            return Err("ambiguous preference definition".into());
        }
        settings.push(json!({"file":file,"key":key,"title":title,"summary":definition.summary,"isEnabled":definition.enabled,"options":options,"isMultiple":multiple,"value":encode(value)}));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn string_set_wire_values_preserve_empty_and_multiline_entries() {
        let wire = json!({"kind":"stringSet","strings":["","first\nsecond","third"]});
        assert_eq!(encode(&decode(&wire).unwrap()), wire);
        for invalid in [
            json!({"kind":"stringSet","text":"old"}),
            json!({"kind":"stringSet","strings":["a","a"]}),
            json!({"kind":"stringSet","strings":[false]}),
        ] {
            assert!(decode(&invalid).is_err());
        }
    }

    #[test]
    fn source_overlays_do_not_become_plugin_preferences() {
        let before = json!({"prefs":{"enabled":true,"removed":"original"}});
        let overlay = json!({"prefs":{"enabled":false,"url":"override"}});
        let final_state = json!({"prefs":{"enabled":false,"url":"override","guest":"saved"}});
        assert_eq!(
            without_source_overrides(before, overlay, final_state),
            json!({"prefs":{"enabled":true,"removed":"original","guest":"saved"}})
        );
    }
}

/// Validate the complete action list before opening the guest screen.
fn settings_actions(interaction: &Value) -> Result<(&[Value], usize), String> {
    let actions = interaction["actions"]
        .as_array()
        .ok_or("invalid settings actions")?;
    if actions.len() > 128 {
        return Err("settings action limit".into());
    }
    let previous = interaction["previousActionCount"].as_u64().unwrap_or(0) as usize;
    if previous >= actions.len() {
        return Err("missing new settings action".into());
    }
    if actions.iter().enumerate().any(|(index, action)| {
        action["kind"] == "browser" && (index < previous || index + 1 != actions.len())
    }) {
        return Err("browser actions cannot be replayed".into());
    }
    Ok((actions, previous))
}

#[test]
fn rejects_browser_replay_before_opening_the_guest_screen() {
    for replay in [
        json!({"actions":[{"kind":"browser"},{"kind":"click"}],"previousActionCount":1}),
        json!({"actions":[{"kind":"browser"},{"kind":"click"}],"previousActionCount":0}),
    ] {
        assert_eq!(
            settings_actions(&replay).unwrap_err(),
            "browser actions cannot be replayed"
        );
    }
    let fresh = json!({"actions":[{"kind":"click"},{"kind":"browser"}],"previousActionCount":1});
    assert_eq!(settings_actions(&fresh).unwrap().1, 1);
}

/// Apply only the new callback's writes; replayed actions must not overwrite newer host edits.
fn merge_changes(current: &Value, before: &Value, after: &Value) -> Value {
    let mut result = current.as_object().cloned().unwrap_or_default();
    let mut files = std::collections::BTreeSet::new();
    for value in [before, after] {
        if let Some(map) = value.as_object() {
            files.extend(map.keys());
        }
    }
    for file in files {
        let mut keys = std::collections::BTreeSet::new();
        for value in [&before[file], &after[file]] {
            if let Some(map) = value.as_object() {
                keys.extend(map.keys());
            }
        }
        for key in keys {
            if before[file][key] == after[file][key] {
                continue;
            }
            let target = result.entry(file.clone()).or_insert_with(|| json!({}));
            if let Some(target) = target.as_object_mut() {
                if after[file][key].is_null() {
                    target.remove(key);
                } else {
                    target.insert(key.clone(), after[file][key].clone());
                }
            }
        }
    }
    Value::Object(result)
}

#[test]
fn deletion_preserves_concurrent_edits() {
    let input: Value = serde_json::from_str(include_str!(
        "../../../../Tests/Conformance/Fixtures/host.json"
    ))
    .unwrap();
    let expected: Value = serde_json::from_str(include_str!(
        "../../../../Tests/Conformance/Expected/host.json"
    ))
    .unwrap();
    let case = &input["settings"];
    assert_eq!(
        merge_changes(&case["current"], &case["before"], &case["after"]),
        expected["settings"]
    );
}
