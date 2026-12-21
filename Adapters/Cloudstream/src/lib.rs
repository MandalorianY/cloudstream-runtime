mod annotations;
mod bitset;
mod bundled_sdk;
pub mod canonical;
mod continuations;
// Physical ownership folders preserve the Rust paths used by consumers and test selectors.
#[path = "settings/custom_settings/mod.rs"]
mod custom_settings;
pub mod dependency_preflight;
#[path = "catalog/detail_callbacks.rs"]
mod detail_callbacks;
mod discovery_metadata;
mod edit_distance;
#[path = "catalog/home_pages.rs"]
mod home_pages;
mod jsoncodec;
mod kotlin_types;
mod newpipe;
// Keep the generated operation vocabulary independent of the execution dispatcher.
mod operation {
    use serde_json::Value;
    include!("operation.rs");
}
pub mod operations;
pub mod package;
mod playback;
#[path = "settings/plugin_settings.rs"]
mod plugin_settings;
mod presentations;
mod provider_discovery;
mod registration;
mod services;
#[path = "settings/source_settings/mod.rs"]
pub mod source_settings;
mod web_resolver;

mod assets;
mod ktor_urls;
mod runtime_diagnostics;
mod runtime_providers;
use dexvm::vm::error::JvmError;
use dexvm::vm::native::{NatErr, NativeEntry};
use dexvm::vm::value::JValue;
use dexvm::vm::Vm;
use extension_runtime_core::{Context, ExecutionPolicy};
use runtime_diagnostics::initialization_error;
use serde_json::{json, Value};
#[cfg(test)]
use std::panic::{catch_unwind, AssertUnwindSafe};

const ROOT: &str = "Lapp/cloudstream/RuntimeRoots;";
fn root(_vm: &mut Vm, _args: &[JValue]) -> Result<JValue, NatErr> {
    Ok(JValue::Null)
}
fn capture_provider(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let cid = vm.ensure_class_by_desc(ROOT).map_err(NatErr::Fatal)?;
    vm.classes[cid as usize].statics.push(args[1]);
    Ok(JValue::Null)
}
fn capture_extractor(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let cid = vm
        .ensure_class_by_desc("Lapp/cloudstream/ExtractorRoots;")
        .map_err(NatErr::Fatal)?;
    // Keep distinct configured instances, but never dispatch the same object twice.
    let registry = &mut vm.classes[cid as usize].statics;
    if matches!(args[1], JValue::Obj(_)) && !registry.contains(&args[1]) {
        registry.push(args[1]);
    }
    Ok(JValue::Null)
}
fn abstract_function(_vm: &mut Vm, _args: &[JValue]) -> Result<JValue, NatErr> {
    Err(NatErr::Fatal(JvmError::Resolution(
        "abstract Kotlin function invoked".into(),
    )))
}
fn browser_activity(vm: &mut Vm, _: &[JValue]) -> Result<JValue, NatErr> {
    custom_settings::installed_activity(vm)
        .map(Ok)
        .unwrap_or_else(|| dexvm::vm::browser::activity(vm))
}
static NATIVES: &[NativeEntry] = &[
    NativeEntry {
        class: "Lcom/lagradost/api/ContextHelper_jvmKt;",
        name: "getContext",
        sig: "()Ljava/lang/Object;",
        instance: false,
        f: dexvm::vm::browser::application_context,
    },
    NativeEntry {
        class: "Lcom/lagradost/api/ContextHelper_androidKt;",
        name: "getContext",
        sig: "()Ljava/lang/Object;",
        instance: false,
        f: dexvm::vm::browser::application_context,
    },
    NativeEntry { class: "Lcom/lagradost/cloudstream3/CloudStreamApp$Companion;", name: "getContext", sig: "()Landroid/content/Context;", instance: true, f: browser_activity },
    NativeEntry { class: "Lcom/lagradost/cloudstream3/CommonActivity;", name: "getActivity", sig: "()Landroid/app/Activity;", instance: true, f: browser_activity },
    NativeEntry { class: "Lcoil3/SingletonImageLoader$Factory;", name: "newImageLoader", sig: "(Landroid/content/Context;)Lcoil3/ImageLoader;", instance: true, f: abstract_function },
    NativeEntry { class: ROOT, name: "retain", sig: "()V", instance: false, f: root },
    NativeEntry { class: "Lapp/cloudstream/ExtractorRoots;", name: "retain", sig: "()V", instance: false, f: root },
    NativeEntry { class: "Lkotlin/jvm/functions/Function5;", name: "invoke", sig: "(Ljava/lang/Object;Ljava/lang/Object;Ljava/lang/Object;Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;", instance: true, f: abstract_function },
    NativeEntry { class: "Lcom/lagradost/cloudstream3/plugins/BasePlugin;", name: "registerMainAPI", sig: "(Lcom/lagradost/cloudstream3/MainAPI;)V", instance: true, f: capture_provider },
    NativeEntry { class: "Lcom/lagradost/cloudstream3/plugins/BasePlugin;", name: "registerExtractorAPI", sig: "(Lcom/lagradost/cloudstream3/utils/ExtractorApi;)V", instance: true, f: capture_extractor },
];

/// Borrowed guest execution. Calls can mutate the VM but cannot replace registrations,
/// alter provider enablement, initialize extractors or change preference replay state.
struct Guest<'a> {
    context: &'a mut Context,
    providers: &'a [u32],
    plugin: Option<u32>,
    android_context: Option<u32>,
    diagnostics_enabled: bool,
}
impl Guest<'_> {
    fn provider(&self, index: usize) -> Result<u32, String> {
        self.providers
            .get(index)
            .copied()
            .ok_or_else(|| "provider unavailable".into())
    }
    fn begin_provider_operation(&mut self) {
        // Nested interpreters can spend many DEX instructions on ordinary work.
        // The VM checks the host deadline, cancellation, and memory throughout execution.
        let vm = self.context.vm();
        vm.budget = if vm.execution.deadline.is_some() {
            i64::MAX
        } else {
            120_000_000
        };
        vm.execution.denied_http_bodies = 0;
        self.collect_idle();
    }
    /// Begin a top-level provider operation with only host-owned handles and VM
    /// roots retained. In particular, scheduler generations must not protect
    /// temporary objects left by plugin initialization or source discovery.
    fn collect_idle(&mut self) {
        self.collect_retaining(None);
    }
    fn collect_retaining(&mut self, value: Option<JValue>) {
        let mut roots = self.providers.to_vec();
        roots.extend(self.plugin);
        roots.extend(self.android_context);
        roots.extend(self.context.last_instance());
        if let Some(JValue::Obj(id)) = value {
            roots.push(id);
        }
        self.context.vm().gc(&roots);
    }
    fn take_guest_json(&mut self, value: JValue) -> Result<Value, String> {
        // Drop parsing temporaries before encoding, then release the returned
        // guest graph before expanding the compact bytes into host JSON.
        self.collect_retaining(Some(value));
        let bytes = jsoncodec::encode_bytes(self.context.vm(), value, 0)
            .map_err(|error| format!("{error:?}"))?;
        self.collect_idle();
        serde_json::from_slice(&bytes).map_err(|error| error.to_string())
    }
}

pub struct Runtime {
    context: Context,
    providers: Vec<u32>,
    extractors_registered: bool,
    disabled_providers: std::collections::HashSet<usize>,
    plugin: Option<u32>,
    android_context: Option<u32>,
    diagnostics_enabled: bool,
    settings_replay_preferences: Option<Value>,
}
impl Runtime {
    fn guest(&mut self) -> Guest<'_> {
        Guest {
            context: &mut self.context,
            providers: &self.providers,
            plugin: self.plugin,
            android_context: self.android_context,
            diagnostics_enabled: self.diagnostics_enabled,
        }
    }

    pub fn open(package: &[u8], sdk: &[u8], plugin_class: &str) -> Result<Self, String> {
        Self::open_with_libraries(package, &[sdk], plugin_class)
    }
    pub fn open_with_libraries(
        package: &[u8],
        libraries: &[&[u8]],
        plugin_class: &str,
    ) -> Result<Self, String> {
        let mut runtime = Self::prepare(package, libraries)?;
        runtime.initialize_plugin(plugin_class)?;
        Ok(runtime)
    }
    pub fn prepare(package: &[u8], libraries: &[&[u8]]) -> Result<Self, String> {
        let context =
            extension_runtime_core::prepare(package, libraries, ExecutionPolicy::default())?;
        Self::from_context(context)
    }
    pub fn prepare_program(
        program: &extension_runtime_core::PreparedProgram,
    ) -> Result<Self, String> {
        Self::prepare_program_with_policy(program, ExecutionPolicy::default())
    }
    pub fn prepare_program_with_policy(
        program: &extension_runtime_core::PreparedProgram,
        policy: ExecutionPolicy,
    ) -> Result<Self, String> {
        let context = extension_runtime_core::prepare_program(program, policy)?;
        Self::from_context(context)
    }
    fn from_context(mut context: Context) -> Result<Self, String> {
        context.vm().guest_identity = dexvm::vm::GuestIdentity {
            brand: "Cloudstream",
            model: "Cloudstream Runtime",
            fingerprint: "cloudstream/runtime/headless:7.0/SDK-24/bridge:userdebug/test-keys",
        };
        context
            .install_native_rhino()
            .map_err(|error| error.to_string())?;
        context
            .register_natives(&[
                NATIVES,
                bitset::TABLE,
                jsoncodec::TABLE,
                kotlin_types::TABLE,
                continuations::TABLE,
                playback::TABLE,
                detail_callbacks::TABLE,
                services::TABLE,
                assets::TABLE,
                ktor_urls::TABLE,
                edit_distance::TABLE,
                web_resolver::TABLE,
                newpipe::TABLE,
            ])
            .map_err(|e| e.to_string())?;
        newpipe::install(context.vm())?;
        newpipe::kind(context.vm(), "VIDEO_STREAM").map_err(|e| format!("{e:?}"))?;
        for entry in NATIVES
            .iter()
            .filter(|entry| {
                matches!(
                    entry.class,
                    "Lcom/lagradost/cloudstream3/plugins/BasePlugin;"
                        | "Lcom/lagradost/api/ContextHelper_jvmKt;"
                        | "Lcom/lagradost/api/ContextHelper_androidKt;"
                        | "Lcom/lagradost/cloudstream3/CommonActivity;"
                        | "Lcom/lagradost/cloudstream3/CloudStreamApp$Companion;"
                )
            })
            .chain(edit_distance::TABLE.iter())
            .chain(web_resolver::TABLE.iter())
        {
            let vm = context.vm();
            let cid = vm
                .ensure_class_by_desc(entry.class)
                .map_err(|e| e.to_string())?;
            let class = vm.intern(entry.class);
            let name = vm.intern(entry.name);
            let sig = vm.intern(entry.sig);
            for method in &mut vm.classes[cid as usize].methods {
                if method.name == name && method.sig == sig {
                    method.native_key = Some((class, name, sig));
                }
            }
        }
        for entry in jsoncodec::TABLE {
            context
                .vm()
                .ensure_class_by_desc(entry.class)
                .map_err(|e| e.to_string())?;
            context
                .vm()
                .register_native(*entry)
                .map_err(|e| e.to_string())?;
        }
        Ok(Self {
            context,
            providers: Vec::new(),
            extractors_registered: false,
            disabled_providers: Default::default(),
            plugin: None,
            android_context: None,
            diagnostics_enabled: false,
            settings_replay_preferences: None,
        })
    }
    pub fn initialize_plugin(&mut self, plugin_class: &str) -> Result<(), String> {
        self.initialize_plugin_with_transport(plugin_class, None, || {})
    }
    fn initialize_plugin_with_transport(
        &mut self,
        plugin_class: &str,
        transport: Option<dexvm::vm::scheduler::Transport>,
        cancel: impl Fn(),
    ) -> Result<(), String> {
        let diagnostics = self.diagnostics_enabled;
        let context = &mut self.context;
        context.vm().budget = 5_000_000;
        context.vm().depth_limit = 128;
        context
            .call(plugin_class, "<init>", &[])
            .map_err(|error| initialization_error(context.vm(), error, diagnostics))?;
        let plugin = context.last_instance().ok_or("missing plugin instance")?;
        self.plugin = Some(plugin);
        let facade = custom_settings::installed_activity(context.vm())
            .map(Ok)
            .unwrap_or_else(|| dexvm::vm::browser::activity(context.vm()))
            .map_err(|error| format!("browser context: {error:?}"))?;
        let android = if let JValue::Obj(id) = facade {
            id
        } else {
            let class = context
                .vm()
                .ensure_class_by_desc("Landroid/content/Context;")
                .map_err(|e| e.to_string())?;
            context
                .vm()
                .alloc_instance(class)
                .map_err(|e| e.to_string())?
        };
        self.android_context = Some(android);
        // Android Plugin and cross-platform BasePlugin have different entry points.
        // Select from the guest hierarchy, exactly as the official host does.
        let mut class = Some(context.vm().arena.objects[plugin as usize].class);
        let mut android_plugin = false;
        while let Some(id) = class {
            let vm = context.vm();
            if vm.str_of(vm.classes[id as usize].descriptor)
                == "Lcom/lagradost/cloudstream3/plugins/Plugin;"
            {
                android_plugin = true;
                break;
            }
            class = vm.classes[id as usize].superclass;
        }
        let (signature, arguments) = if android_plugin {
            assets::attach_plugin_resources(context.vm(), plugin)
                .map_err(|error| initialization_error(context.vm(), error, diagnostics))?;
            ("(Landroid/content/Context;)V", vec![JValue::Obj(android)])
        } else {
            ("()V", vec![])
        };
        let loaded = context.vm().register_plugin(|vm| {
            if let Some(transport) = transport {
                dexvm::vm::scheduler::run(vm, transport, cancel, move |vm| {
                    vm.invoke_virtual_args(JValue::Obj(plugin), "load", signature, arguments)
                })
            } else {
                vm.invoke_virtual_args(JValue::Obj(plugin), "load", signature, arguments)
            }
        });
        loaded.map_err(|error| initialization_error(context.vm(), error, diagnostics))?;
        let root = context
            .vm()
            .ensure_class_by_desc(ROOT)
            .map_err(|e| e.to_string())?;
        let providers = context.vm().classes[root as usize]
            .statics
            .iter()
            .filter_map(|v| {
                if let JValue::Obj(id) = v {
                    Some(*id)
                } else {
                    None
                }
            })
            .collect::<Vec<_>>();
        // Some packages register providers only after their settings collect user input.
        // Keep those packages configurable without inventing a placeholder provider.
        if providers.is_empty() && self.plugin_settings_callback()?.is_none() {
            return Err("plugin registered no providers".into());
        }
        self.providers = providers;
        Ok(())
    }
    pub fn set_browser<F>(&mut self, callback: F)
    where
        F: Fn(&Value) -> Result<Value, String> + 'static,
    {
        self.context.vm().browser = Some(std::rc::Rc::new(callback));
    }
    pub fn set_http<F>(&mut self, callback: F)
    where
        F: Fn(&dexvm::vm::native::http::HttpData) -> dexvm::vm::native::http::HttpResult + 'static,
    {
        extension_runtime_core::grant_http(&mut self.context, callback);
    }
}

#[cfg(test)]
mod security_tests;

#[cfg(test)]
#[test]
fn reading_diagnostics_keeps_collecting_later_guest_failures() {
    let package = include_bytes!("../../../Tests/Fixtures/extension-settings-fixture.dex");
    let sdk = include_bytes!("../../../Resources/Cloudstream/cloudstream.dex");
    let mut runtime = Runtime::prepare(package, &[sdk]).unwrap();
    runtime.enable_diagnostics().unwrap();
    let _ = runtime.diagnostics().unwrap();
    runtime
        .context
        .vm()
        .caught_failures
        .as_mut()
        .unwrap()
        .push("later failure".into());
    runtime
        .context
        .vm()
        .child_failures
        .as_mut()
        .unwrap()
        .push("later child failure".into());
    let diagnostics = runtime.diagnostics().unwrap();
    assert!(diagnostics
        .iter()
        .any(|entry| entry == "Guest compatibility failure: later failure"));
    assert!(diagnostics
        .iter()
        .any(|entry| entry == "Guest child failed: later child failure"));
    assert!(!runtime
        .diagnostics()
        .unwrap()
        .iter()
        .any(|entry| entry.contains("later")));
}

#[cfg(test)]
mod serialization_tests;
