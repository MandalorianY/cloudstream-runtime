use super::*;

/// Host-visible definition of an AndroidX preference declared by an extension.
#[derive(Clone, Debug)]
pub struct SettingDefinition {
    pub key: Option<String>,
    pub title: Option<String>,
    pub summary: Option<String>,
    pub default_value: JValue,
    pub enabled: bool,
    pub visible: bool,
    pub children: Vec<SettingDefinition>,
    /// Dotted class name of the AndroidX preference, e.g.
    /// `androidx.preference.ListPreference` (None for preference screens).
    pub kind: Option<String>,
    /// `ListPreference` entry display names.
    pub entries: Vec<String>,
    /// `ListPreference` entry values.
    pub entry_values: Vec<String>,
    /// String-typed default value (single-value preferences).
    pub default_text: Option<String>,
    /// Set-typed default value (`MultiSelectListPreference`).
    pub default_values: Vec<String>,
}

impl Context {
    /// Returns all AndroidX preference definitions currently materialized by
    /// the extension, including nested preference screens.
    pub fn get_all_setting_definitions(&self) -> Vec<SettingDefinition> {
        fn text(vm: &Vm, v: Option<JValue>) -> Option<String> {
            let JValue::Obj(id) = v? else { return None };
            match vm
                .arena
                .objects
                .get(id as usize)
                .and_then(|o| o.native.as_ref())
            {
                Some(Native::Str(s)) => Some(s.clone()),
                _ => None,
            }
        }
        fn walk(vm: &Vm, v: JValue) -> Option<SettingDefinition> {
            let id = v.as_obj() as usize;
            match vm.arena.objects.get(id).and_then(|o| o.native.as_ref()) {
                Some(Native::Preference {
                    key,
                    title,
                    summary,
                    default_value,
                    enabled,
                    visible,
                    options,
                    ..
                }) => Some(SettingDefinition {
                    key: text(vm, *key),
                    title: text(vm, *title),
                    summary: text(vm, *summary),
                    // An explicit edit value takes precedence over its initial default.
                    default_value: options.text.unwrap_or(*default_value),
                    enabled: *enabled,
                    visible: *visible,
                    children: Vec::new(),
                    kind: vm.arena.objects.get(id).map(|o| vm.class_desc_str(o.class)),
                    entries: options
                        .entries
                        .iter()
                        .filter_map(|e| text(vm, Some(*e)))
                        .collect(),
                    entry_values: options
                        .entry_values
                        .iter()
                        .filter_map(|e| text(vm, Some(*e)))
                        .collect(),
                    default_text: text(vm, Some(*default_value)),
                    default_values: match default_value {
                        JValue::Obj(id) => match vm
                            .arena
                            .objects
                            .get(*id as usize)
                            .and_then(|o| o.native.as_ref())
                        {
                            Some(Native::Set(items)) => {
                                items.iter().filter_map(|e| text(vm, Some(*e))).collect()
                            }
                            _ => Vec::new(),
                        },
                        _ => Vec::new(),
                    },
                }),
                Some(Native::PreferenceScreen { children, title }) => Some(SettingDefinition {
                    key: None,
                    title: text(vm, *title),
                    summary: None,
                    default_value: JValue::Null,
                    enabled: true,
                    visible: true,
                    children: children.iter().filter_map(|c| walk(vm, *c)).collect(),
                    kind: None,
                    entries: Vec::new(),
                    entry_values: Vec::new(),
                    default_text: None,
                    default_values: Vec::new(),
                }),
                _ => None,
            }
        }
        let mut child_ids = std::collections::HashSet::new();
        for object in self.vm.arena.objects.iter() {
            if let Some(Native::PreferenceScreen { children, .. }) = object.native.as_ref() {
                child_ids.extend(children.iter().filter_map(|v| match v {
                    JValue::Obj(id) => Some(*id),
                    _ => None,
                }));
            }
        }
        self.vm
            .arena
            .objects
            .iter()
            .enumerate()
            .filter(|(id, object)| {
                !child_ids.contains(&(*id as u32))
                    && matches!(
                        object.native,
                        Some(Native::PreferenceScreen { .. }) | Some(Native::Preference { .. })
                    )
            })
            .filter_map(|(id, _)| walk(&self.vm, JValue::Obj(id as u32)))
            .collect()
    }

    /// Returns persisted/in-memory values for named settings. Mirrors the
    /// Android lazy load: values on disk are picked up on the first read.
    pub fn get_settings(
        &mut self,
        preference_file: &str,
    ) -> std::collections::HashMap<String, PreferenceValue> {
        #[cfg(feature = "android")]
        let _ = crate::vm::native::android::load_shared_preferences(self.vm());
        self.vm
            .shared_preferences
            .get(preference_file)
            .cloned()
            .unwrap_or_default()
    }

    /// The names of the Android `SharedPreferences` files the guest has
    /// requested so far, scoped to this package. Hosts must persist settings under these names, not
    /// hardcoded ones, for the extension to see them.
    pub fn preference_file_names(&self) -> Vec<String> {
        self.vm.shared_preferences.keys().cloned().collect()
    }

    /// Registers the host callback invoked whenever the guest (or the host
    /// itself via [`Context::update_setting`]) changes a `SharedPreferences`
    /// value. The callback receives the preference key and its new value.
    pub fn on_update_settings<F>(&mut self, callback: F)
    where
        F: Fn(&str, &PreferenceValue) + 'static,
    {
        self.vm.settings_update = Some(std::rc::Rc::new(callback));
    }

    /// Updates one setting through the same persistence path as Android
    /// SharedPreferences and notifies the host callback.
    pub fn update_setting(
        &mut self,
        preference_file: &str,
        key: &str,
        value: PreferenceValue,
    ) -> std::io::Result<()> {
        self.vm.preferences_dirty = true;
        self.vm
            .shared_preferences
            .entry(preference_file.to_string())
            .or_default()
            .insert(key.to_string(), value);
        #[cfg(feature = "android")]
        if let Some(path) = self.vm.shared_preferences_path.clone() {
            crate::vm::native::android::persist_shared_preferences(
                &path,
                &self.vm.shared_preferences,
            )?;
        }
        if let Some(cb) = &self.vm.settings_update {
            if let Some(value) = self
                .vm
                .shared_preferences
                .get(preference_file)
                .and_then(|m| m.get(key))
            {
                cb(key, value);
            }
        }
        Ok(())
    }

    /// Replaces the in-memory values of one `SharedPreferences` file with
    /// the host's stored settings. No disk I/O happens and the host
    /// callback is not notified, so this is safe to call at engine startup
    /// (e.g. when seeding RakuYomi's `settings.source_settings` into a
    /// freshly created engine before the extension reads them).
    pub fn seed_preferences(
        &mut self,
        preference_file: &str,
        values: &HashMap<String, PreferenceValue>,
    ) {
        let entry = self
            .vm
            .shared_preferences
            .entry(preference_file.to_string())
            .or_default();
        entry.clear();
        entry.extend(
            values
                .iter()
                .map(|(key, value)| (key.clone(), value.clone())),
        );
    }

    /// Selects a host-owned persistence file for Android `SharedPreferences`.
    ///
    /// The file is loaded lazily on the next `getSharedPreferences` call. This
    /// storage is deliberately separate from guest [`FilesystemPermission`]
    /// grants: setting the path is the host's explicit authorization to use
    /// this one internal file.
    pub fn set_shared_preferences_path(&mut self, path: impl AsRef<Path>) {
        self.vm.shared_preferences_path = Some(path.as_ref().to_path_buf());
        self.vm.shared_preferences.clear();
        self.vm.shared_preferences_loaded = false;
    }

    /// Disables on-disk `SharedPreferences`, retaining the current values in
    /// memory for the remainder of this context's lifetime.
    pub fn disable_shared_preferences_persistence(&mut self) {
        self.vm.shared_preferences_path = None;
        self.vm.shared_preferences_loaded = true;
    }
}
