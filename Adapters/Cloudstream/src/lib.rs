mod annotations;
mod bitset;
pub mod canonical;
mod continuations;
mod custom_settings;
mod delivery;
pub mod dependency_preflight;
mod detail_callbacks;
mod discovery_metadata;
mod edit_distance;
mod guest_playlists;
mod home_pages;
mod jsoncodec;
mod kotlin_types;
mod newpipe;
pub mod operations;
pub mod package;
mod parallel_sources;
mod plugin_settings;
mod presentations;
mod provider_discovery;
mod services;
pub mod source_settings;
mod stream_callbacks;
mod web_resolver;

mod assets;
mod ktor_urls;
use dexvm::vm::error::JvmError;
use dexvm::vm::native::{NatErr, NativeEntry};
use dexvm::vm::value::JValue;
use dexvm::vm::Vm;
use extension_runtime_core::{Context, ExecutionPolicy};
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
fn diagnostic_log(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let cid = vm
        .ensure_class_by_desc("Lapp/cloudstream/DiagnosticRoots;")
        .map_err(NatErr::Fatal)?;
    if vm.classes[cid as usize].statics.len() < 512 {
        vm.classes[cid as usize].statics.push(args[1]);
    }
    Ok(JValue::Int(0))
}
fn diagnostic_error(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    if let JValue::Obj(id) = args[0] {
        let object = &vm.arena.objects[id as usize];
        let message = match &object.native {
            Some(dexvm::vm::object::Native::Throwable { message, .. }) => {
                message.clone().unwrap_or_default()
            }
            _ => String::new(),
        };
        let text = format!("Exception {}: {message}", vm.class_desc_str(object.class));
        let string = vm.alloc_string(&text);
        diagnostic_log(vm, &[JValue::Null, string])?;
    }
    Ok(JValue::Null)
}
fn diagnostic_print(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    diagnostic_log(vm, args)?;
    Ok(JValue::Null)
}
fn diagnostic_log_throwable(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    diagnostic_log(vm, args)?;
    if let Some(value) = args.get(2).copied() {
        diagnostic_error(vm, &[value])?;
    }
    Ok(JValue::Int(0))
}
fn initialization_error(vm: &mut Vm, error: JvmError, diagnostics: bool) -> String {
    vm.record_failure(&error);
    if diagnostics {
        if let JvmError::Uncaught(id) = error {
            let _ = diagnostic_error(vm, &[JValue::Obj(id)]);
        }
        let trace = format!(
            "Initialization failed; recent methods: {:?}",
            vm.recent_methods()
        );
        let value = vm.alloc_string(&trace);
        let _ = diagnostic_log(vm, &[JValue::Null, value]);
    }
    if let JvmError::Uncaught(id) = error {
        if let Some(object) = vm.arena.get(id) {
            if let Some(dexvm::vm::object::Native::Throwable {
                message: Some(message),
                ..
            }) = &object.native
            {
                let class = vm.str_of(vm.classes[object.class as usize].descriptor);
                match class {
                    "Ljava/lang/NoClassDefFoundError;"
                        if message.starts_with('L') && message.ends_with(';') =>
                    {
                        return JvmError::MissingClass(message.clone()).to_string();
                    }
                    "Ljava/lang/NoSuchMethodError;" if message.starts_with("no ") => {
                        return JvmError::MissingMethod(message.clone()).to_string();
                    }
                    "Ljava/lang/OutOfMemoryError;"
                        if message == "guest JavaScript heap reservation denied" =>
                    {
                        return message.clone();
                    }
                    _ => {}
                }
            }
        }
    }
    error.to_string()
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

pub struct Runtime {
    context: Context,
    providers: Vec<u32>,
    extractors_registered: bool,
    source_adapter_factories: Vec<source_settings::SourceAdapterFactory>,
    disabled_providers: std::collections::HashSet<usize>,
    plugin: Option<u32>,
    android_context: Option<u32>,
    diagnostics_enabled: bool,
    settings_replay_preferences: Option<Value>,
}
impl Runtime {
    /// Begin a top-level provider operation with only host-owned handles and VM
    /// roots retained. In particular, scheduler generations must not protect
    /// temporary objects left by plugin initialization or source discovery.
    fn collect_idle(&mut self) {
        self.collect_retaining(None);
    }
    fn collect_retaining(&mut self, value: Option<JValue>) {
        let mut roots = self.providers.clone();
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
    /// Explicit trusted-host diagnostics; messages can contain private URLs and credentials.
    pub fn enable_diagnostics(&mut self) -> Result<(), String> {
        self.diagnostics_enabled = true;
        self.context.vm().child_failures = Some(Vec::new());
        self.context.vm().caught_failures = Some(Vec::new());
        self.context.vm().http_diagnostics = Some(Vec::new());
        self.context
            .vm()
            .register_native(NativeEntry {
                class: "Lapp/cloudstream/DiagnosticRoots;",
                name: "retain",
                sig: "()V",
                instance: false,
                f: root,
            })
            .map_err(|e| e.to_string())?;
        self.context
            .vm()
            .ensure_class_by_desc("Landroid/util/Log;")
            .map_err(|e| e.to_string())?;
        for signature in ["(Ljava/lang/String;)V", "(Ljava/lang/Object;)V"] {
            self.context
                .vm()
                .register_native(NativeEntry {
                    class: "Ljava/io/PrintStream;",
                    name: "println",
                    sig: signature,
                    instance: true,
                    f: diagnostic_print,
                })
                .map_err(|e| e.to_string())?;
        }
        for name in ["i", "w", "e", "d", "v"] {
            self.context
                .vm()
                .register_native(NativeEntry {
                    class: "Landroid/util/Log;",
                    name,
                    sig: "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/Throwable;)I",
                    instance: false,
                    f: diagnostic_log_throwable,
                })
                .map_err(|e| e.to_string())?;
            self.context
                .vm()
                .register_native(NativeEntry {
                    class: "Landroid/util/Log;",
                    name,
                    sig: "(Ljava/lang/String;Ljava/lang/String;)I",
                    instance: false,
                    f: diagnostic_log,
                })
                .map_err(|e| e.to_string())?;
        }
        self.context
            .vm()
            .ensure_class_by_desc("Lcom/lagradost/cloudstream3/mvvm/ArchComponentExtKt;")
            .map_err(|e| e.to_string())?;
        self.context
            .vm()
            .register_native(NativeEntry {
                class: "Lcom/lagradost/cloudstream3/mvvm/ArchComponentExtKt;",
                name: "logError",
                sig: "(Ljava/lang/Throwable;)V",
                instance: false,
                f: diagnostic_error,
            })
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    pub fn diagnostics(&mut self) -> Result<Vec<String>, String> {
        let cid = self
            .context
            .vm()
            .ensure_class_by_desc("Lapp/cloudstream/DiagnosticRoots;")
            .map_err(|e| e.to_string())?;
        let events = self.context.vm().classes[cid as usize].statics.clone();
        let mut output: Vec<String> = events
            .into_iter()
            .filter_map(|v| match v {
                JValue::Obj(id) => self.context.string_of(id),
                _ => None,
            })
            .collect();
        if self.diagnostics_enabled {
            if let Some(failures) = self.context.vm().child_failures.as_mut() {
                output.extend(
                    failures
                        .drain(..)
                        .map(|error| format!("Guest child failed: {error}")),
                );
            }
            if let Some(failures) = self.context.vm().caught_failures.as_mut() {
                output.extend(
                    failures
                        .drain(..)
                        .map(|error| format!("Guest compatibility failure: {error}")),
                );
            }
            if let Some(events) = self.context.vm().http_diagnostics.as_mut() {
                output.append(events);
            }
            output.push(format!(
                "Recent methods: {:?}",
                self.context.vm().recent_methods()
            ));
        }
        Ok(output)
    }
    /// Host diagnostics contain counts and class descriptors, never guest data.
    pub fn heap_summary(&mut self) -> Vec<(String, usize)> {
        let vm = self.context.vm();
        let mut counts = std::collections::HashMap::new();
        for id in 0..vm.arena.objects.len() {
            if let Some(object) = vm.arena.get(id as u32) {
                *counts
                    .entry(vm.class_desc_str(object.class).to_string())
                    .or_insert(0) += 1;
            }
        }
        let mut counts: Vec<_> = counts.into_iter().collect();
        counts.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
        counts.truncate(12);
        counts
    }
    fn execution_error(&mut self, error: JvmError) -> String {
        self.context.vm().record_failure(&error);
        if self.diagnostics_enabled {
            let vm = self.context.vm();
            let exception = match &error {
                JvmError::Uncaught(id) => {
                    let object = &vm.arena.objects[*id as usize];
                    let message = match &object.native {
                        Some(dexvm::vm::object::Native::Throwable { message, .. }) => {
                            message.as_deref().unwrap_or("")
                        }
                        _ => "",
                    };
                    format!("{}: {message}", vm.class_desc_str(object.class))
                }
                _ => error.to_string(),
            };
            let text = format!(
                "Execution failed: {exception}; recent methods: {:?}",
                vm.recent_methods()
            );
            let string = vm.alloc_string(&text);
            let _ = diagnostic_log(vm, &[JValue::Null, string]);
        }
        if matches!(error, JvmError::Uncaught(_))
            && self.context.vm().execution.denied_http_bodies > 0
        {
            return format!(
                "{}; {error}",
                dexvm::vm::native::http::RESPONSE_MEMORY_PRESSURE
            );
        }
        error.to_string()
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
                stream_callbacks::TABLE,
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
            source_adapter_factories: source_settings::default_factories(),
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
        F: Fn(&dexvm::vm::native::http::HttpData) -> dexvm::vm::native::http::HttpResp + 'static,
    {
        self.context.grant(dexvm::permission::Permission::Network(
            dexvm::permission::NetworkPermission::Any,
        ));
        self.context.set_http(callback);
    }
    pub fn search(&mut self, index: usize, query: &str, page: i32) -> Result<Value, String> {
        self.search_with_transport(index, query, page, None, || {})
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
    fn search_with_transport(
        &mut self,
        index: usize,
        query: &str,
        page: i32,
        transport: Option<dexvm::vm::scheduler::Transport>,
        cancel: impl Fn(),
    ) -> Result<Value, String> {
        let object = *self.providers.get(index).ok_or("provider unavailable")?;
        self.begin_provider_operation();
        let query = self.context.vm().alloc_string(query);
        let args = vec![query, JValue::Int(page), JValue::Null];
        let signature = "(Ljava/lang/String;ILkotlin/coroutines/Continuation;)Ljava/lang/Object;";
        let execution = if let Some(transport) = transport {
            dexvm::vm::scheduler::run(self.context.vm(), transport, cancel, move |vm| {
                vm.invoke_virtual_args(JValue::Obj(object), "search", signature, args)
            })
        } else {
            self.context.invoke_on(object, "search", signature, &args)
        };
        let value = execution.map_err(|error| self.execution_error(error))?;
        let mut response = self.take_guest_json(value)?;
        self.enrich_discovery(object, &mut response);
        Ok(response)
    }
    pub fn details(&mut self, index: usize, url: &str) -> Result<Value, String> {
        self.details_with_transport(index, url, None, false, None, None, || {})
    }
    fn details_with_transport(
        &mut self,
        index: usize,
        url: &str,
        transport: Option<dexvm::vm::scheduler::Transport>,
        report_details: bool,
        preferred_season: Option<i32>,
        scoped_season: Option<i32>,
        cancel: impl Fn(),
    ) -> Result<Value, String> {
        let object = *self.providers.get(index).ok_or("provider unavailable")?;
        self.begin_provider_operation();
        let url = self.context.vm().alloc_string(url);
        let preview = if report_details {
            detail_callbacks::invocation(self.context.vm(), object, url, preferred_season)
                .map_err(|error| format!("{error:?}"))?
        } else {
            None
        };
        let (method, signature, args) = if let Some(season) = scoped_season {
            if !self.supports_scoped_details(object) {
                return Ok(Value::Null);
            }
            (
                detail_callbacks::SCOPED_METHOD,
                detail_callbacks::SCOPED_SIGNATURE,
                vec![url, JValue::Int(season), JValue::Null],
            )
        } else if let Some((signature, args)) = preview {
            (detail_callbacks::METHOD, signature, args)
        } else {
            (
                "load",
                "(Ljava/lang/String;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;",
                vec![url, JValue::Null],
            )
        };
        let execution = if let Some(transport) = transport {
            dexvm::vm::scheduler::run(self.context.vm(), transport, cancel, move |vm| {
                vm.invoke_virtual_args(JValue::Obj(object), method, signature, args)
            })
        } else {
            self.context.invoke_on(object, method, signature, &args)
        };
        let value = execution.map_err(|error| self.execution_error(error))?;
        let mut response = self.take_guest_json(value)?;
        self.enrich_discovery(object, &mut response);
        Ok(response)
    }
    fn supports_scoped_details(&mut self, object: u32) -> bool {
        detail_callbacks::supports(
            self.context.vm(),
            object,
            detail_callbacks::SCOPED_METHOD,
            detail_callbacks::SCOPED_SIGNATURE,
        )
    }
    fn initialize_extractors(&mut self) -> Result<(), String> {
        if self.extractors_registered {
            return Ok(());
        }
        let roots = self
            .context
            .vm()
            .ensure_class_by_desc("Lapp/cloudstream/ExtractorRoots;")
            .map_err(|e| e.to_string())?;
        let custom = self.context.vm().classes[roots as usize].statics.clone();
        if custom.is_empty() {
            // The SDK initializes its defaults on first use. Direct-link
            // providers need no extractor registry or its class graph.
            self.extractors_registered = true;
            return Ok(());
        }
        self.context.vm().budget = 30_000_000;
        // Cloudstream's SDK owns the extraction registry; register guest extractors
        // into that same registry after its defaults have initialized.
        let registry = self
            .context
            .vm()
            .invoke_static(
                "Lcom/lagradost/cloudstream3/utils/ExtractorApiKt;",
                "getExtractorApis",
                "()Lcom/lagradost/cloudstream3/utils/AtomicMutableList;",
                vec![],
            )
            .map_err(|e| match e {
                JvmError::Uncaught(id) => {
                    let vm = self.context.vm();
                    format!(
                        "uncaught {} during extractor registration",
                        vm.class_desc_str(vm.arena.objects[id as usize].class)
                    )
                }
                _ => e.to_string(),
            })?;
        for extractor in custom {
            self.context
                .vm()
                .invoke_virtual_args(registry, "add", "(Ljava/lang/Object;)Z", vec![extractor])
                .map_err(|e| e.to_string())?;
        }
        self.extractors_registered = true;
        Ok(())
    }
    /// Diagnostic CLI entry point: invokes the SDK's genuine registered extractor.
    pub fn extract(&mut self, url: &str, referer: &str) -> Result<Value, String> {
        self.initialize_extractors()?;
        self.context.vm().budget = 30_000_000;
        self.collect_idle();
        let (subtitles, links) =
            stream_callbacks::collectors(self.context.vm(), Default::default())
                .map_err(|e| format!("{e:?}"))?;
        let url = self.context.vm().alloc_string(url);
        let referer = self.context.vm().alloc_string(referer);
        self.context.vm().invoke_static("Lcom/lagradost/cloudstream3/utils/ExtractorApiKt;", "loadExtractor",
            "(Ljava/lang/String;Ljava/lang/String;Lkotlin/jvm/functions/Function1;Lkotlin/jvm/functions/Function1;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;",
            vec![url, referer, subtitles, links, JValue::Null]).map_err(|e|e.to_string())?;
        stream_callbacks::output(self.context.vm()).map_err(|e| format!("{e:?}"))
    }
    pub fn streams(
        &mut self,
        index: usize,
        data: &str,
        transport: dexvm::vm::scheduler::Transport,
    ) -> Result<Value, String> {
        self.streams_with_transport(index, data, Some(transport), Default::default(), || {})
    }
    fn streams_with_transport(
        &mut self,
        index: usize,
        data: &str,
        transport: Option<dexvm::vm::scheduler::Transport>,
        link_options: stream_callbacks::LinkOptions,
        cancel: impl Fn(),
    ) -> Result<Value, String> {
        let object = *self.providers.get(index).ok_or("provider unavailable")?;
        self.initialize_extractors()?;
        // The scheduler protects objects that predate the lookup. Release
        // setup temporaries before its first guest job takes that snapshot.
        self.begin_provider_operation();
        let mode = link_options.guest_mode;
        let (subtitles, links) = stream_callbacks::collectors(self.context.vm(), link_options)
            .map_err(|e| format!("{e:?}"))?;
        let data = self.context.vm().alloc_string(data);
        let args = vec![data, JValue::Int(0), subtitles, links, JValue::Null];
        let signature = "(Ljava/lang/String;ZLkotlin/jvm/functions/Function1;Lkotlin/jvm/functions/Function1;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;";
        let execution = if let Some(transport) = transport {
            let vm = self.context.vm();
            vm.enable_guest_loopback();
            dexvm::vm::scheduler::run(vm, transport, cancel, move |vm| {
                let result =
                    vm.invoke_virtual_args(JValue::Obj(object), "loadLinks", signature, args);
                if matches!(
                    mode,
                    guest_playlists::Mode::Serve { .. } | guest_playlists::Mode::Probe
                ) && result.is_ok()
                {
                    stream_callbacks::serve_after_load(vm, mode);
                }
                result
            })
        } else {
            self.context
                .invoke_on(object, "loadLinks", signature, &args)
        };
        let error = execution.err().map(|error| self.execution_error(error));
        self.collect_idle();
        let mut output =
            stream_callbacks::output(self.context.vm()).map_err(|e| format!("{e:?}"))?;
        if let Some(error) = error {
            if output["links"]
                .as_array()
                .is_some_and(|links| !links.is_empty())
            {
                // Preserve genuine callback results when a later source is incompatible.
                output["partial"] = json!(true);
            } else {
                return Err(format!(
                    "{}; recent methods: {:?}",
                    error,
                    self.context.vm().recent_methods()
                ));
            }
        }
        Ok(output)
    }
    pub fn provider_identity(&mut self, index: usize) -> Result<String, String> {
        let object = *self.providers.get(index).ok_or("provider unavailable")?;
        let class = self.context.vm().arena.objects[object as usize].class;
        let descriptor = self.context.vm().classes[class as usize].descriptor;
        let class_name = self.context.vm().str_of(descriptor).to_string();
        let name = self
            .context
            .invoke_on(object, "getName", "()Ljava/lang/String;", &[])
            .map_err(|e| e.to_string())?;
        let name = jsoncodec::encode(self.context.vm(), name, 0).map_err(|e| format!("{e:?}"))?;
        let mut occurrence = 0;
        for previous in 0..index {
            let other = self.providers[previous];
            let other_class = self.context.vm().arena.objects[other as usize].class;
            if other_class != class {
                continue;
            }
            let other_name = self
                .context
                .invoke_on(other, "getName", "()Ljava/lang/String;", &[])
                .map_err(|e| e.to_string())?;
            let other_name = jsoncodec::encode(self.context.vm(), other_name, 0)
                .map_err(|e| format!("{e:?}"))?;
            if other_name == name {
                occurrence += 1;
            }
        }
        Ok(json!([class_name, name, occurrence]).to_string())
    }
    fn supports_search(&mut self, object: u32) -> bool {
        let vm = self.context.vm();
        let mut current = Some(vm.arena.objects[object as usize].class);
        while let Some(id) = current {
            let class = &vm.classes[id as usize];
            if vm.str_of(class.descriptor) == "Lcom/lagradost/cloudstream3/MainAPI;" {
                return false;
            }
            if class.methods.iter().any(|method| {
                !method.static_method
                    && vm.str_of(method.name) == "search"
                    && (method.code.is_some() || method.native_key.is_some())
                    && matches!(vm.str_of(method.sig),
                    "(Ljava/lang/String;ILkotlin/coroutines/Continuation;)Ljava/lang/Object;" |
                    "(Ljava/lang/String;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;")
            }) {
                return true;
            }
            current = class.superclass;
        }
        false
    }
    pub fn descriptors(&mut self) -> Result<Value, String> {
        let mut results = Vec::new();
        for (index, object) in self.providers.clone().into_iter().enumerate() {
            let identity = self.provider_identity(index)?;
            let search = self.supports_search(object);
            let name = self
                .context
                .invoke_on(object, "getName", "()Ljava/lang/String;", &[])
                .map_err(|e| e.to_string())?;
            let name = match name {
                JValue::Obj(id) => self.context.string_of(id).unwrap_or_default(),
                _ => String::new(),
            };
            let language = self
                .context
                .invoke_on(object, "getLang", "()Ljava/lang/String;", &[])
                .map_err(|e| e.to_string())?;
            let language = match language {
                JValue::Obj(id) => self.context.string_of(id).unwrap_or_default(),
                _ => String::new(),
            };
            let home = self
                .context
                .invoke_on(object, "getHasMainPage", "()Z", &[])
                .map_err(|e| e.to_string())?
                .as_int()
                != 0;
            let types = self
                .context
                .invoke_on(object, "getSupportedTypes", "()Ljava/util/Set;", &[])
                .map_err(|e| e.to_string())?;
            let types =
                jsoncodec::encode(self.context.vm(), types, 0).map_err(|e| format!("{e:?}"))?;
            let scoped_details = self.supports_scoped_details(object);
            results.push(json!({ "object": object, "name": name, "language": language, "supportsHome":home, "supportedTypes": types, "identity": identity, "supportsSearch": search, "supportsScopedDetails": scoped_details }));
        }
        Ok(json!(results))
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
