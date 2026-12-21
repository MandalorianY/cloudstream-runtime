//! Capability-based source settings. Adapters contain guest API details; the host editor consumes JSON only.
use super::*;
use crate::registration::ProviderRegistration;
use dexvm::vm::FieldRef;
use std::collections::HashMap;
mod named_sources;
mod provider;
mod snapshot;

trait SourceSettingsAdapter {
    fn read(&self, runtime: &mut SourceGuest<'_>) -> Result<Value, String>;
    fn apply(&self, runtime: &mut SourceGuest<'_>, edit: &SourceEdit<'_>) -> Result<(), String>;
}

struct SourceEdit<'a> {
    key: &'a str,
    name: Option<&'a str>,
    enabled: bool,
    primary_url: Option<&'a str>,
    backup_urls: Option<Vec<&'a str>>,
}

impl<'a> SourceEdit<'a> {
    fn parse(settings: &'a Value) -> Result<Self, String> {
        let key = source_key(settings)?;
        let enabled = settings["isEnabled"]
            .as_bool()
            .ok_or("missing source state")?;
        let primary_url = match &settings["primaryURL"] {
            Value::Null => None,
            Value::String(url) => Some(url.as_str()).filter(|url| !url.is_empty()),
            _ => return Err("invalid source URL".into()),
        };
        let backup_urls = settings
            .get("backupURLs")
            .map(|urls| {
                urls.as_array()
                    .filter(|urls| urls.len() <= 128)
                    .ok_or("invalid backup URLs")?
                    .iter()
                    .map(|url| url.as_str().ok_or("invalid backup URLs"))
                    .collect::<Result<Vec<_>, _>>()
            })
            .transpose()?;
        Ok(Self {
            key,
            name: settings["name"].as_str(),
            enabled,
            primary_url,
            backup_urls,
        })
    }

    fn matches(&self, source: &Value) -> bool {
        source["isEnabled"].as_bool() == Some(self.enabled)
            && self
                .primary_url
                .is_none_or(|url| source["primaryURL"].as_str() == Some(url))
            && self
                .backup_urls
                .as_deref()
                .is_none_or(|urls| same_backups(&source["backupURLs"], urls))
    }
}

fn same_backups(actual: &Value, urls: &[&str]) -> bool {
    actual.as_array().is_some_and(|actual| {
        actual
            .iter()
            .map(Value::as_str)
            .eq(urls.iter().copied().map(Some))
    })
}

fn guest_backups(runtime: &mut SourceGuest<'_>, urls: &[&str]) -> Result<JValue, String> {
    let vm = runtime.context.vm();
    let values = urls.iter().map(|url| vm.alloc_string(url)).collect();
    let class = vm
        .ensure_class_by_desc("Ljava/util/ArrayList;")
        .map_err(|error| error.to_string())?;
    Ok(JValue::Obj(vm.arena.alloc(
        class,
        vec![],
        Some(dexvm::vm::object::Native::List(values)),
    )))
}

// Discover initialized singletons by their methods without activating unused guest classes.
fn candidates(runtime: &mut SourceGuest<'_>, contract: &[(&str, &str)]) -> Vec<String> {
    let vm = runtime.context.vm();
    vm.classes
        .iter()
        .enumerate()
        .filter(|(index, class)| class.clinit_state == 2 && matches_contract(vm, *index, contract))
        .map(|(_, class)| vm.str_of(class.descriptor).to_owned())
        .collect()
}

fn matches_contract(vm: &dexvm::vm::Vm, index: usize, contract: &[(&str, &str)]) -> bool {
    let class = &vm.classes[index];
    class
        .static_fields
        .keys()
        .any(|(name, ty)| vm.str_of(*name) == "INSTANCE" && *ty == class.descriptor)
        && contract.iter().all(|(name, sig)| {
            class
                .methods
                .iter()
                .any(|m| !m.static_method && vm.str_of(m.name) == *name && vm.str_of(m.sig) == *sig)
        })
}

impl Runtime {
    fn source_guest(&mut self) -> SourceGuest<'_> {
        SourceGuest {
            context: &mut self.context,
            providers: &self.providers,
            disabled_providers: &mut self.disabled_providers,
        }
    }
    pub fn extension_sources(&mut self, provider: usize) -> Result<Value, String> {
        self.extension_sources_with_registration(provider, None)
    }
    pub(crate) fn extension_sources_with_registration(
        &mut self,
        provider: usize,
        registration: Option<&ProviderRegistration>,
    ) -> Result<Value, String> {
        let mut guest = self.source_guest();
        let mut sources = Vec::new();
        for adapter in guest.source_adapters(provider, registration)? {
            let Value::Array(rows) = adapter.read(&mut guest)? else {
                return Err("invalid source schema".into());
            };
            sources.extend(rows);
        }
        Ok(Value::Array(sources))
    }
    pub fn configure_extension_sources(
        &mut self,
        provider: usize,
        overrides: &Value,
    ) -> Result<(), String> {
        self.configure_extension_sources_with_registration(provider, overrides, None)
    }

    pub(crate) fn configure_extension_sources_with_registration(
        &mut self,
        provider: usize,
        overrides: &Value,
        registration: Option<&ProviderRegistration>,
    ) -> Result<(), String> {
        let overrides = overrides.as_array().ok_or("invalid source settings")?;
        if overrides.is_empty() {
            return Ok(());
        }
        let mut guest = self.source_guest();
        let adapters = guest.source_adapters(provider, registration)?;
        guest.apply_source_overrides(&adapters, overrides)
    }
}

/// Source adapters can change guest values and enablement, not the plugin's
/// registration order, diagnostics, playback state or preference replay.
struct SourceGuest<'a> {
    context: &'a mut Context,
    providers: &'a [u32],
    disabled_providers: &'a mut std::collections::HashSet<usize>,
}
impl SourceGuest<'_> {
    fn source_adapters(
        &mut self,
        provider: usize,
        registration: Option<&ProviderRegistration>,
    ) -> Result<Vec<Box<dyn SourceSettingsAdapter>>, String> {
        for discover in [snapshot::discover, named_sources::discover] {
            let adapters = discover(self)?;
            if !adapters.is_empty() {
                return Ok(adapters);
            }
        }
        Ok(vec![provider::registered_provider(
            self,
            provider,
            registration,
        )?])
    }
    fn settings_singleton(&mut self, descriptor: &str) -> Result<u32, String> {
        let vm = self.context.vm();
        let class_desc = vm.intern(descriptor);
        let name = vm.intern("INSTANCE");
        match vm
            .static_field_get(FieldRef {
                class_desc,
                name,
                ty: class_desc,
            })
            .map_err(|e| e.to_string())?
        {
            JValue::Obj(id) => Ok(id),
            _ => Err("extension settings unavailable".into()),
        }
    }
    fn apply_source_overrides(
        &mut self,
        adapters: &[Box<dyn SourceSettingsAdapter>],
        overrides: &[Value],
    ) -> Result<(), String> {
        enum Owner {
            Missing,
            Unique(usize),
            Ambiguous,
        }
        let edits = overrides
            .iter()
            .map(SourceEdit::parse)
            .collect::<Result<Vec<_>, _>>()?;
        let mut owners: HashMap<_, _> = edits
            .iter()
            .map(|edit| (edit.key, Owner::Missing))
            .collect();
        for (index, adapter) in adapters.iter().enumerate() {
            let sources = adapter.read(self)?;
            for row in sources.as_array().into_iter().flatten() {
                let Some(owner) = source_key(row).ok().and_then(|key| owners.get_mut(key)) else {
                    continue;
                };
                match *owner {
                    Owner::Missing => *owner = Owner::Unique(index),
                    Owner::Unique(previous) if previous != index => *owner = Owner::Ambiguous,
                    _ => {}
                }
            }
        }
        // Check and apply in request order, after reading all owners. Removing a
        // key lets repeated overrides fail without a second set of identities.
        for edit in edits {
            let index = match owners.remove(edit.key) {
                Some(Owner::Unique(index)) => index,
                Some(_) => return Err("unknown or ambiguous extension source".into()),
                None => return Err("duplicate extension source".into()),
            };
            adapters[index].apply(self, &edit)?;
        }
        Ok(())
    }
}

fn source_descriptor(
    key: impl Into<String>,
    name: impl Into<Value>,
    enabled: bool,
    primary_url: impl Into<Value>,
    backup_urls: Value,
    supports_backups: bool,
    registered_provider: bool,
) -> Value {
    Value::Object(
        [
            ("key".into(), Value::String(key.into())),
            ("name".into(), name.into()),
            ("isEnabled".into(), enabled.into()),
            ("primaryURL".into(), primary_url.into()),
            ("backupURLs".into(), backup_urls),
            ("supportsBackupURLs".into(), supports_backups.into()),
            ("isRegisteredProvider".into(), registered_provider.into()),
        ]
        .into_iter()
        .collect(),
    )
}

fn source_key(settings: &Value) -> Result<&str, String> {
    settings["key"]
        .as_str()
        .or_else(|| settings["name"].as_str())
        .ok_or_else(|| "missing source identity".into())
}

/// A guest can acknowledge a setter without making the requested edit.
pub(super) fn confirm_overrides(sources: Value, overrides: &Value) -> Result<Value, String> {
    let Some(overrides) = overrides.as_array().filter(|items| !items.is_empty()) else {
        return Ok(sources);
    };
    let actual = sources.as_array().ok_or("invalid source schema")?;
    for edit in overrides {
        let edit = SourceEdit::parse(edit)?;
        let matches = actual
            .iter()
            .find(|source| source_key(source).ok() == Some(edit.key))
            .is_some_and(|source| edit.matches(source));
        if !matches {
            return Err("extension rejected source settings".into());
        }
    }
    Ok(sources)
}

fn encoded(runtime: &mut SourceGuest<'_>, value: JValue) -> Result<Value, String> {
    jsoncodec::encode(runtime.context.vm(), value, 0).map_err(|e| format!("{e:?}"))
}

#[test]
fn routes_overrides_to_unique_owners_in_request_order() {
    struct Adapter(Value);
    impl SourceSettingsAdapter for Adapter {
        fn read(&self, _: &mut SourceGuest<'_>) -> Result<Value, String> {
            Ok(self.0.clone())
        }

        fn apply(&self, _: &mut SourceGuest<'_>, edit: &SourceEdit<'_>) -> Result<(), String> {
            assert!(self
                .0
                .as_array()
                .unwrap()
                .iter()
                .any(|row| source_key(row) == Ok(edit.key)));
            if edit.enabled {
                Ok(())
            } else {
                Err("setter failed".into())
            }
        }
    }

    let mut runtime = Runtime::prepare(
        include_bytes!("../../../../../Tests/Fixtures/runtime-fixture.dex"),
        &[],
    )
    .unwrap();
    let mut guest = runtime.source_guest();
    let adapters: Vec<Box<dyn SourceSettingsAdapter>> = vec![
        Box::new(Adapter(
            json!([{"key":"one","name":"Not a key"}, {"key":"one"},
                      {"name":"Legacy"}, {"key":"shared"}, {}]),
        )),
        Box::new(Adapter(
            json!([{"key":"shared"}, {"key":"two"}, {"key":"shared"}]),
        )),
    ];

    assert_eq!(
        guest.apply_source_overrides(
            &adapters,
            json!([{"key":"two","isEnabled":true}, {"key":"one","isEnabled":true},
                    {"key":null,"name":"Legacy","isEnabled":true}])
            .as_array()
            .unwrap(),
        ),
        Ok(())
    );
    for (overrides, error) in [
        (
            json!([{"key":"shared","isEnabled":true}]),
            "unknown or ambiguous extension source",
        ),
        (
            json!([{"name":"Not a key","isEnabled":true}]),
            "unknown or ambiguous extension source",
        ),
        (json!([{"key":null}]), "missing source identity"),
        (
            json!([{"name":"Legacy","isEnabled":true}, {"key":"Legacy","isEnabled":true}]),
            "duplicate extension source",
        ),
        (
            json!([{"key":"two","isEnabled":false}, {"key":"shared","isEnabled":true}]),
            "setter failed",
        ),
    ] {
        assert_eq!(
            guest
                .apply_source_overrides(&adapters, overrides.as_array().unwrap())
                .unwrap_err(),
            error
        );
    }
}

#[test]
fn source_descriptors_preserve_null_and_empty_urls_and_backup_order() {
    let backups = json!(["https://first.example", "https://second.example"]);
    assert_eq!(
        source_descriptor("one", "One", false, "", backups.clone(), true, false),
        json!({"key":"one","name":"One","isEnabled":false,"primaryURL":"",
               "backupURLs":backups,"supportsBackupURLs":true,"isRegisteredProvider":false})
    );
    assert_eq!(
        source_descriptor(
            "provider:one",
            "One",
            true,
            Value::Null,
            json!([]),
            false,
            true,
        ),
        json!({"key":"provider:one","name":"One","isEnabled":true,"primaryURL":null,
               "backupURLs":[],"supportsBackupURLs":false,"isRegisteredProvider":true})
    );
}

#[test]
fn read_back_uses_identity_and_checks_only_requested_values() {
    let sources = json!([
        {"key":"one","name":"Renamed","isEnabled":true,"primaryURL":"https://one.example",
         "backupURLs":["https://first.example","https://second.example"]},
        {"name":"Legacy","isEnabled":false,"primaryURL":"https://legacy.example","backupURLs":[]}
    ]);
    let requested = json!([
        {"key":"one","name":"Old name","isEnabled":true,"primaryURL":"",
         "backupURLs":["https://first.example","https://second.example"]},
        {"name":"Legacy","isEnabled":false}
    ]);
    assert_eq!(
        confirm_overrides(sources.clone(), &requested).unwrap(),
        sources
    );
    assert_eq!(
        confirm_overrides(sources.clone(), &Value::Null).unwrap(),
        sources
    );

    for (field, value) in [
        ("key", json!("missing")),
        ("isEnabled", json!(false)),
        ("primaryURL", json!("https://ignored.example")),
        (
            "backupURLs",
            json!(["https://second.example", "https://first.example"]),
        ),
    ] {
        let mut changed = requested.clone();
        changed[0][field] = value;
        assert_eq!(
            confirm_overrides(sources.clone(), &changed).unwrap_err(),
            "extension rejected source settings",
        );
    }
}
