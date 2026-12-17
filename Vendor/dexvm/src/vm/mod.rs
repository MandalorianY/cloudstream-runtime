//! The VM: class loading/resolution, the object arena, strings, exceptions.
pub mod browser;
pub mod execution;
pub mod scheduler;

#[cfg(vm_crypto)]
#[path = "platform/apple/cipher.rs"]
mod apple_cipher;
#[cfg(vm_crypto)]
#[path = "platform/apple/rsa.rs"]
mod apple_rsa;
pub mod class;
pub mod crypto;
mod decoded_cache;
pub mod error;
mod interface_contracts;
pub mod interpret;
#[cfg(feature = "jsoup")]
mod jsoup_document;
pub mod native;
mod platform;
pub use platform::{system_offset_millis, JPEG_ENCODING, NATIVE_TEXT, SYSTEM_TIMEZONE};
pub mod object;
mod unicode_scripts;
pub mod value;

use std::collections::{HashMap, VecDeque};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;

use class::{Class, Method, ShimValue, ACC_NATIVE, ACC_STATIC, SHIM_CLASSES};
use error::JvmError;
use object::{Arena, ClassOrPrim, Native, PreferenceValue};
use value::{default_of, JValue};

use crate::dex::insn::InvokeKind;
use crate::dex::{CodeItem, DexFile, EncodedValue};

/// What a native bridge can produce.
#[derive(Debug)]
pub enum NatErr {
    /// A Java throwable (interned throwable object id) was raised.
    Throw(u32),
    /// VM-level failure, not a Java exception.
    Fatal(JvmError),
}

/// Native bridge signature. `args` includes the receiver for instance methods.
pub type NativeFn = fn(&mut Vm, &[JValue]) -> Result<JValue, NatErr>;

#[derive(Debug, Clone, Copy)]
pub struct NativeEntry {
    pub class: &'static str,
    pub name: &'static str,
    pub sig: &'static str,
    /// true = instance method (receiver in `args[0]`).
    pub instance: bool,
    pub f: NativeFn,
}

/// Pre-interned ids for classes/names the VM checks frequently.
pub struct Hot {
    pub clinit: u32,
    pub init: u32,
    pub object: u32,
    pub string: u32,
    pub throwable: u32,
    pub npe: u32,
    pub arithmetic: u32,
    pub aioobe: u32,
    pub ioobe: u32,
    pub cce: u32,
    pub nas: u32,
    pub uoe: u32,
    pub iae: u32,
    pub string_builder: u32,
    pub class_: u32,
    pub default_ctor_marker: u32,
}

/// A resolved method reference (signature data pulled from the dex tables).
#[derive(Debug, Clone)]
pub struct MethodRef {
    pub name: u32,
    pub sig: u32,
    pub ret: u32,
    pub args: Vec<u32>,
    /// Interned descriptor of the method ref's class.
    pub class_desc: u32,
}

/// Where a call lands.
#[derive(Debug, Clone)]
pub enum Target {
    Native((u32, u32, u32)),
    Bytecode {
        class: u32,
        slot: u32,
        decoded: Arc<crate::dex::insn::Decoded>,
        code: Option<Arc<CodeItem>>,
        ins_size: u16,
        registers: u16,
        ret: u32,
        static_method: bool,
    },
}

/// A resolved field reference.
#[derive(Debug, Clone, Copy)]
pub struct FieldRef {
    pub name: u32,
    pub ty: u32,
    /// Interned descriptor of the field's declaring class.
    pub class_desc: u32,
}

pub type EventSink = Arc<dyn Fn(&serde_json::Value) + Send + Sync>;

/// Host callback notified whenever the guest changes a `SharedPreferences`
/// value. Receives the preference key and its new value.
pub type SettingsUpdateCallback = std::rc::Rc<dyn Fn(&str, &PreferenceValue)>;

struct DispatchHit {
    start: u32,
    key: (u32, u32),
    owner: u32,
    slot: u32,
}

/// Synthetic identity supplied by the adapter, never read from host hardware.
#[derive(Clone, Copy)]
pub struct GuestIdentity {
    pub brand: &'static str,
    pub model: &'static str,
    pub fingerprint: &'static str,
}

/// Guest-visible features, independent of the platform running the interpreter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DeviceProfile {
    pub television: bool,
    pub touchscreen: bool,
}

pub struct Vm {
    pub device: DeviceProfile,
    pub environment: Option<browser::SharedBrowserCall>,
    pub websocket: Option<browser::SharedBrowserCall>,
    pub guest_media: Option<browser::MediaCall>,
    pub timezone_offset: Option<std::sync::Arc<dyn Fn(i64) -> i32 + Send + Sync>>,
    pub guest_identity: GuestIdentity,
    pub(crate) guest_interfaces: Vec<(String, Vec<(std::net::IpAddr, u8)>)>,
    pub(crate) guest_listeners: Option<HashMap<u16, u32>>,
    /// All dex files of the loaded program. Ids in dex tables (strings,
    /// types, methods, fields) are relative to the file that defines the
    /// referencing class; the class namespace is shared across dexes with
    /// earlier files winning on duplicates.
    pub dexes: Vec<Arc<DexFile>>,
    pub(crate) application_dex_count: usize,
    /// Non-DEX entries retained from the application and library APKs.
    /// These are package resources, not guest filesystem paths.
    pub(crate) resources: Arc<crate::archive::ArchiveResources>,
    pub intern: Vec<Arc<str>>,
    pub intern_map: HashMap<Arc<str>, u32>,
    pub classes: Vec<Class>,
    // Direct-mapped, VM-local cache of positive class hierarchy hits only.
    dispatch_cache: Vec<Option<DispatchHit>>,
    pub class_by_desc: HashMap<u32, u32>,
    primitive_class_objects: HashMap<u8, u32>,
    /// (dex index, dex type id) -> loaded class id.
    pub class_by_type: HashMap<(u32, u32), u32>,
    pub arena: Arena,
    /// (dex index, dex string id) -> String object.
    pub string_objs: HashMap<(u32, u32), u32>,
    /// Weak deduplication cache; only reachable strings survive collection.
    pub runtime_strings: HashMap<u64, Vec<u32>>,
    #[cfg(feature = "jsoup")]
    document_cache: jsoup_document::DocumentCache,
    empty_pattern: std::cell::OnceCell<std::rc::Rc<fancy_regex::Regex>>,
    compiled_patterns: HashMap<String, std::rc::Weak<fancy_regex::Regex>>,
    pub monotonic_origin: std::time::Instant,
    pub natives: HashMap<(u32, u32, u32), NativeFn>,
    pub monitors: HashMap<u32, usize>,
    pub method_refs: HashMap<(u32, u32), MethodRef>,
    pub field_refs: HashMap<(u32, u32), FieldRef>,
    pub out: Box<dyn Write>,
    pub budget: i64,
    pub execution: execution::ExecutionControl,
    pub depth_limit: usize,
    /// Nested VM-entry depth (each entry = one Rust stack level via [`interpret::run`]).
    pub recursion_depth: usize,
    /// Ring of recently entered guest methods (for overflow diagnostics).
    trace_ring: VecDeque<(u32, u32, u32)>,
    /// Uncaught failures from child jobs, enabled only for trusted host diagnostics.
    pub child_failures: Option<Vec<String>>,
    pub http_diagnostics: Option<Vec<String>>,
    /// Bounded guest compatibility diagnostics requested by the trusted host.
    pub caught_failures: Option<Vec<String>>,
    registration_daemons: Option<Vec<u32>>,
    java_threads: Vec<GuestThread>,
    trace_enabled: bool,
    pub hot: Hot,
    pub frames: Vec<crate::vm::interpret::Frame>,
    fiber: Option<scheduler::FiberHandle>,
    parked_generation: usize,
    gc_stack: interpret::NativeStackRoots,
    decoded_cache: decoded_cache::DecodedCache,
    // One bit per arena slot, independent of how many parked frames reference it.
    job_roots: Vec<u64>,
    /// Host-registered natives (see [`Vm::register_native`]).
    pub host_natives: Vec<NativeEntry>,
    /// Sandbox capability grants checked by host natives.
    pub perms: crate::permission::Permissions,
    pub http: Option<native::http::HttpCall>,
    pub browser: Option<browser::BrowserCall>,
    /// One-way, invocation-scoped updates; independent of browser support.
    pub event_sink: Option<EventSink>,
    pub shared_browser: Option<browser::SharedBrowserCall>,
    pub submit: Option<scheduler::Submit>,
    pub suspend: Option<scheduler::Suspend>,
    alarms: Vec<native::timer::Alarm>,
    pub deferred: Vec<browser::DeferredCall>,
    pub browser_views: Vec<u32>,
    pub browser_activity: Option<JValue>,
    pub application_context: Option<JValue>,
    pub(crate) system_properties: Option<JValue>,
    pub coroutine_suspended: Option<JValue>,
    /// Host callback resolving per-host request headers (User-Agent and
    /// Cookie) from a host-owned store. Called right before each HTTP
    /// request with the lowercase host of the request URL (the same string
    /// `reqwest::Url::host_str()` yields); the returned values are injected
    /// as headers only when the request does not already set them.
    pub user_agent: Option<String>,
    pub host_headers: Option<native::http::HostHeaderFn>,
    /// Explicit host opt-in. The VM never opens guest URLs on its own.
    pub activity_launcher: Option<fn(&Vm, JValue) -> bool>,
    /// Real host directory backing `Context.getCacheDir()` (created on first
    /// use so extension cache logic runs against a genuine filesystem).
    pub cache_root: Option<String>,
    pub(crate) private_files_root: Option<String>,
    /// Per-context Android SharedPreferences store.
    pub preferences_dirty: bool,
    pub shared_preferences: HashMap<String, HashMap<String, PreferenceValue>>,
    #[cfg(feature = "android")]
    pub(crate) preference_listeners: HashMap<String, Vec<JValue>>,
    /// Optional host-owned persistence file for `shared_preferences`.
    pub shared_preferences_path: Option<PathBuf>,
    /// Whether the configured preferences file has been loaded.
    pub shared_preferences_loaded: bool,
    /// Host callback notified when the guest updates a `SharedPreferences`
    /// value (either through `SharedPreferences$Editor` or a host-side
    /// setting update). The host uses this to mirror changes back into its
    /// own settings store.
    pub settings_update: Option<SettingsUpdateCallback>,
    /// FullTypeReference subclass descriptor -> concrete type descriptor,
    /// derived from dex bytecode (`getInstance` result check-casts).
    injekt_type_by_subclass: HashMap<u32, u32>,
    /// class count when the injekt registry was last rebuilt; the scan re-runs
    /// whenever new classes have been loaded since.
    injekt_scanned_classes: usize,
    loading: Vec<(u32, usize)>,
}

struct GuestThread {
    object: u32,
    locals: HashMap<u32, JValue>,
}

impl GuestThread {
    fn append_roots(&self, roots: &mut Vec<u32>) {
        roots.push(self.object);
        for (&local, &value) in &self.locals {
            roots.push(local);
            if let JValue::Obj(id) = value {
                roots.push(id);
            }
        }
    }
}

impl Vm {
    /// Stable identity of the coroutine currently executing, or `None` on a
    /// host-initiated call. Mirrors Android's thread identity for code that
    /// must tell recursion apart from another thread already inside a call.
    pub(crate) fn job_token(&self) -> Option<usize> {
        self.fiber.map(scheduler::FiberHandle::token)
    }
    /// All package DEX files, excluding any supplied or bundled libraries.
    /// Optional host features must not be activated by an SDK-only reference.
    pub fn application_dexes(&self) -> impl Iterator<Item = &DexFile> {
        self.dexes
            .iter()
            .take(self.application_dex_count)
            .map(Arc::as_ref)
    }

    #[cfg(feature = "quickjs")]
    pub(crate) fn install_native_rhino(&mut self) -> Result<(), JvmError> {
        native::rhino::install(self, self.application_dex_count)
    }
    pub(crate) fn application_bytes(&self, limit: usize) -> Result<Vec<u8>, JvmError> {
        let (_, snapshot) = self
            .resources
            .application
            .as_ref()
            .ok_or_else(|| JvmError::Resolution("no application archive".into()))?;
        let bytes = snapshot.as_ref();
        if bytes.len() > limit {
            return Err(JvmError::Resolution("archive exceeds file limit".into()));
        }
        self.execution.check_exact_allocation(bytes.len())?;
        Ok(bytes.to_vec())
    }

    pub fn contains_resource(&self, name: &str) -> bool {
        self.resources.contains(name)
    }

    pub fn read_resource(&self, name: &str) -> Result<Option<Vec<u8>>, JvmError> {
        self.resources
            .read(name, |size| {
                // Some callers transfer the inflated bytes to a guest stream.
                self.execution
                    .check_allocation(size.saturating_mul(2))
                    .map_err(Into::into)
            })
            .map_err(|error| match error {
                crate::ContextError::Jvm(error) => error,
                other => JvmError::Resolution(other.to_string()),
            })
    }

    /// Registration runs in a short-lived VM operation. Low-priority daemon
    /// work can be joined while loading, but does not keep registration alive.
    pub fn register_plugin<T>(&mut self, load: impl FnOnce(&mut Self) -> T) -> T {
        self.registration_daemons = Some(Vec::new());
        let result = load(self);
        for id in self.registration_daemons.take().unwrap_or_default() {
            if let Some(Native::Thread { pending, alive, .. }) =
                self.arena.objects[id as usize].native.as_mut()
            {
                if std::mem::take(pending) {
                    *alive = false;
                }
            }
        }
        result
    }

    pub fn new(dexes: Vec<DexFile>, out: Box<dyn Write>) -> Result<Vm, JvmError> {
        Self::new_shared(dexes.into_iter().map(Arc::new).collect(), out)
    }

    /// Only immutable bytecode is shared. Heap, class state and capabilities belong to this VM.
    pub fn new_shared(dexes: Vec<Arc<DexFile>>, out: Box<dyn Write>) -> Result<Vm, JvmError> {
        let mut vm = Self::shell(dexes, out);
        vm.trace_enabled = std::env::var("DEXVM_TRACE").is_ok();
        vm.hot.clinit = vm.intern("<clinit>");
        vm.hot.init = vm.intern("<init>");
        vm.hot.object = vm.intern("Ljava/lang/Object;");
        let string_desc = vm.intern("Ljava/lang/String;");
        vm.hot.string = vm.ensure_class_by_desc_id(string_desc)?;
        vm.hot.throwable = vm.intern("Ljava/lang/Throwable;");
        vm.hot.npe = vm.intern("Ljava/lang/NullPointerException;");
        vm.hot.arithmetic = vm.intern("Ljava/lang/ArithmeticException;");
        vm.hot.aioobe = vm.intern("Ljava/lang/ArrayIndexOutOfBoundsException;");
        vm.hot.ioobe = vm.intern("Ljava/lang/IndexOutOfBoundsException;");
        vm.hot.cce = vm.intern("Ljava/lang/ClassCastException;");
        vm.hot.nas = vm.intern("Ljava/lang/NegativeArraySizeException;");
        vm.hot.uoe = vm.intern("Ljava/lang/UnsupportedOperationException;");
        vm.hot.iae = vm.intern("Ljava/lang/IllegalArgumentException;");
        vm.hot.string_builder = vm.intern("Ljava/lang/StringBuilder;");
        vm.hot.class_ = vm.intern("Ljava/lang/Class;");
        vm.hot.default_ctor_marker = vm.intern("Lkotlin/jvm/internal/DefaultConstructorMarker;");
        // bootstrap shim classes so that `Object` always exists (class id 0)
        vm.ensure_class_by_desc_id(vm.hot.object)?;
        Ok(vm)
    }

    fn shell(dexes: Vec<Arc<DexFile>>, out: Box<dyn Write>) -> Vm {
        Vm {
            application_dex_count: dexes.len(),
            dexes,
            resources: Arc::default(),
            intern: Vec::new(),
            intern_map: HashMap::new(),
            classes: Vec::new(),
            dispatch_cache: Vec::new(),
            class_by_desc: HashMap::new(),
            primitive_class_objects: HashMap::new(),
            class_by_type: HashMap::new(),
            arena: Arena::default(),
            string_objs: HashMap::new(),
            runtime_strings: HashMap::new(),
            compiled_patterns: HashMap::new(),
            #[cfg(feature = "jsoup")]
            document_cache: Default::default(),
            empty_pattern: Default::default(),
            monotonic_origin: std::time::Instant::now(),
            natives: HashMap::new(),
            monitors: HashMap::new(),
            method_refs: HashMap::new(),
            field_refs: HashMap::new(),
            out,
            budget: 50_000_000,
            execution: execution::ExecutionControl::default(),
            depth_limit: 700,
            recursion_depth: 0,
            device: DeviceProfile::default(),
            environment: None,
            websocket: None,
            guest_media: None,
            timezone_offset: None,
            guest_identity: GuestIdentity {
                brand: "Android",
                model: "Headless Runtime",
                fingerprint: "android/runtime/headless:7.0/SDK-24/bridge:userdebug/test-keys",
            },
            trace_ring: VecDeque::with_capacity(24),
            child_failures: None,
            http_diagnostics: None,
            caught_failures: None,
            registration_daemons: None,
            java_threads: Vec::new(),
            trace_enabled: false,
            frames: Vec::new(),
            fiber: None,
            parked_generation: 0,
            gc_stack: Default::default(),
            decoded_cache: Default::default(),
            guest_interfaces: Vec::new(),
            guest_listeners: None,
            job_roots: Vec::new(),
            hot: Hot {
                clinit: 0,
                init: 0,
                object: 0,
                string: 0,
                throwable: 0,
                npe: 0,
                arithmetic: 0,
                aioobe: 0,
                ioobe: 0,
                cce: 0,
                nas: 0,
                uoe: 0,
                iae: 0,
                string_builder: 0,
                class_: 0,
                default_ctor_marker: 0,
            },
            loading: Vec::new(),
            injekt_type_by_subclass: HashMap::new(),
            injekt_scanned_classes: 0,
            cache_root: None,
            private_files_root: None,
            preferences_dirty: false,
            shared_preferences: HashMap::new(),
            #[cfg(feature = "android")]
            preference_listeners: HashMap::new(),
            shared_preferences_path: None,
            shared_preferences_loaded: false,
            settings_update: None,
            http: None,
            browser: None,
            event_sink: None,
            shared_browser: None,
            submit: None,
            suspend: None,
            alarms: Vec::new(),
            deferred: Vec::new(),
            browser_views: Vec::new(),
            browser_activity: None,
            application_context: None,
            system_properties: None,
            coroutine_suspended: None,
            user_agent: None,
            host_headers: None,
            activity_launcher: None,
            host_natives: Vec::new(),
            perms: crate::permission::Permissions::new(),
        }
    }

    // ---- interning ----

    pub fn intern(&mut self, s: &str) -> u32 {
        if let Some(&id) = self.intern_map.get(s) {
            return id;
        }
        let id = self.intern.len() as u32;
        let arc: Arc<str> = Arc::from(s);
        self.intern_map.insert(arc.clone(), id);
        self.intern.push(arc);
        id
    }

    pub fn str_of(&self, id: u32) -> &str {
        &self.intern[id as usize]
    }

    /// Render interned method identities only when a diagnostic needs them.
    pub fn recent_methods(&self) -> Vec<String> {
        self.trace_ring
            .iter()
            .map(|&(descriptor, name, sig)| {
                format!(
                    "{}.{}{}",
                    crate::vm::value::dotted_name(self.str_of(descriptor)),
                    self.str_of(name),
                    self.str_of(sig)
                )
            })
            .collect()
    }

    /// Dotted class name for a class id, e.g. `a.b.Main`.
    pub fn class_desc_str(&self, class: u32) -> String {
        crate::vm::value::dotted_name(self.str_of(self.classes[class as usize].descriptor))
    }

    /// `Class.methodName(args)ret` for a class id + method slot.
    pub fn method_desc_str(&self, class: u32, slot: u32) -> String {
        let cls = &self.classes[class as usize];
        let m = &cls.methods[slot as usize];
        format!(
            "{}.{}{}",
            crate::vm::value::dotted_name(self.str_of(cls.descriptor)),
            self.str_of(m.name),
            self.str_of(m.sig)
        )
    }

    /// Runtime generic signature of a loaded class (from its dex
    /// `Ldalvik/annotation/Signature;` annotation), if any.
    pub fn generic_signature(&self, class: u32) -> Option<String> {
        let desc = self.str_of(self.classes[class as usize].descriptor);
        let (dex_idx, def_idx) = self.class_location(desc)?;
        let dex = self.dex_at(dex_idx);
        dex.generic_signature(&dex.classes[def_idx]).ok().flatten()
    }

    /// Concrete type of an injekt `FullTypeReference` subclass, derived from
    /// bytecode: the subclass is `new`-ed, passed through `getType()` into
    /// `InjektFactory.getInstance(...)`, whose result is `check-cast` to the
    /// concrete type. Used when the dex carries no generic `Signature`
    /// annotation (obfuscated/minified APKs).
    pub fn injekt_type_of(&mut self, subclass_desc: u32) -> Option<u32> {
        if self.injekt_scanned_classes != self.classes.len() {
            self.scan_injekt_types();
        }
        self.injekt_type_by_subclass.get(&subclass_desc).copied()
    }

    fn scan_injekt_types(&mut self) {
        self.injekt_scanned_classes = self.classes.len();
        use crate::dex::insn::Insn;
        // Phase 1 (immutable): collect (subclass desc, type desc) pairs.
        let mut pairs: Vec<(String, String)> = Vec::new();
        let get_type_cls = "Luy/kohesive/injekt/api/FullTypeReference;";
        let factory_cls = "Luy/kohesive/injekt/api/InjektFactory;";
        for class in 0..self.classes.len() as u32 {
            for m in &self.classes[class as usize].methods {
                let Some(code) = &m.code else {
                    continue;
                };
                let Ok(decoded) = code.decoded() else {
                    continue;
                };
                let dex = self.dex_at(m.dex_idx);
                // register -> dex type id of the last `new-instance`.
                let mut last_new: Vec<Option<u32>> = vec![None; code.registers_size as usize];
                // register -> subclass descriptor of the last getType result.
                let mut type_reg: Vec<Option<String>> = vec![None; code.registers_size as usize];
                // set by getType; the next move-result carries its value.
                let mut pending_get_type: Option<String> = None;
                // set by getInstance; the next move-result carries its value.
                let mut want_result: Option<String> = None;
                // (result reg, subclass) awaiting the immediate check-cast.
                let mut pending_inst: Option<(u8, String)> = None;
                for insn in decoded.insns.iter() {
                    match insn {
                        Insn::NewInstance(reg, type_idx) => {
                            if let Some(slot) = last_new.get_mut(*reg as usize) {
                                *slot = Some(*type_idx);
                            }
                        }
                        Insn::MoveResult(reg) | Insn::MoveResultWide(reg) => {
                            if let Some(sub) = pending_get_type.take() {
                                if let Some(slot) = type_reg.get_mut(*reg as usize) {
                                    *slot = Some(sub);
                                }
                            }
                            if let Some(sub) = want_result.take() {
                                pending_inst = Some((*reg, sub));
                            }
                            if let Some(slot) = last_new.get_mut(*reg as usize) {
                                *slot = None;
                            }
                        }
                        Insn::Invoke(_, method_idx, args) => {
                            let Some(mref) = dex.methods.get(*method_idx as usize) else {
                                continue;
                            };
                            let name = dex
                                .strings
                                .get(mref.name as usize)
                                .map(|s| s.as_ref())
                                .unwrap_or("");
                            let owner = dex
                                .strings
                                .get(dex.types.get(mref.class as usize).copied().unwrap_or(0)
                                    as usize)
                                .map(|s| s.as_ref())
                                .unwrap_or("");
                            match name {
                                "getType" if owner == get_type_cls => {
                                    let recv = args.reg_at(0) as usize;
                                    if let Some(Some(sid)) = last_new.get(recv) {
                                        pending_get_type =
                                            Some(dex.type_descriptor(*sid).to_string());
                                    }
                                }
                                "getInstance" if owner == factory_cls => {
                                    let targ = args.reg_at(1) as usize;
                                    if let Some(Some(sub)) = type_reg.get(targ) {
                                        want_result = Some(sub.clone());
                                    }
                                }
                                _ => {}
                            }
                        }
                        Insn::CheckCast(reg, type_idx) => {
                            if let Some((r, sub)) = pending_inst.take() {
                                if r == *reg {
                                    let t = dex.type_descriptor(*type_idx);
                                    pairs.push((sub, t.to_string()));
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        // Phase 2 (mutable): intern and record.
        for (sub, t) in pairs {
            let sub_id = self.intern(&sub);
            let t_id = self.intern(&t);
            self.injekt_type_by_subclass.insert(sub_id, t_id);
        }
    }

    // ---- class loading ----

    /// The dex file whose id tables the given index refers to.
    pub fn dex_at(&self, dex_idx: u32) -> &DexFile {
        &self.dexes[dex_idx as usize]
    }

    /// Locates a class descriptor across all dex files, earlier dexes win.
    pub fn class_location(&self, desc: &str) -> Option<(u32, usize)> {
        let key = DexFile::descriptor_key(desc);
        for (i, dex) in self.dexes.iter().enumerate() {
            if let Some(def_idx) = dex.lookup_class(desc, key) {
                return Some((i as u32, def_idx));
            }
        }
        None
    }

    fn class_source_file(&self, desc: &str) -> Option<&str> {
        let (dex_idx, def_idx) = self.class_location(desc)?;
        let dex = self.dex_at(dex_idx);
        let source = dex.classes.get(def_idx)?.source_file_idx;
        dex.strings.get(source as usize)
    }

    pub fn ensure_class_by_type(&mut self, dex_idx: u32, type_id: u32) -> Result<u32, JvmError> {
        if let Some(&c) = self.class_by_type.get(&(dex_idx, type_id)) {
            return Ok(c);
        }
        let desc = self.dex_at(dex_idx).type_descriptor(type_id).to_string();
        let class = self.ensure_class_by_desc(&desc)?;
        self.class_by_type.insert((dex_idx, type_id), class);
        Ok(class)
    }

    pub fn ensure_class_by_desc(&mut self, desc: &str) -> Result<u32, JvmError> {
        let id = self.intern(desc);
        self.ensure_class_by_desc_id(id)
    }

    /// Resolve a diagnostic reference without initializing a class or retaining
    /// the in-progress stack of a previous failed class load.
    pub fn check_class_linkage(&mut self, desc: &str) -> Result<u32, JvmError> {
        let depth = self.loading.len();
        let result = self.ensure_class_by_desc(desc);
        self.loading.truncate(depth);
        result
    }

    /// Inspect a symbolic reference without executing guest code or requiring a receiver.
    pub fn inspect_method_linkage(&self, class: u32, method: &MethodRef) -> Option<&Method> {
        self.inspect_target(class, method, true)
    }

    /// Check a known allocation without initializing the class. Interface declarations
    /// alone cannot satisfy virtual dispatch; executable defaults can.
    pub fn inspect_receiver_target(&self, class: u32, method: &MethodRef) -> Option<&Method> {
        self.inspect_target(class, method, false)
            .filter(|m| !m.static_method && !m.native_decl && (m.is_native() || m.code.is_some()))
    }

    /// Return the declaring class and slot, or the terminal class on a miss.
    /// Callers own interface fallback: inspection must never load Object.
    fn dispatch_slot(
        &mut self,
        class: u32,
        key: &(u32, u32),
    ) -> Result<(u32, Option<u32>), JvmError> {
        const SIZE: usize = 512;
        if !self.loading.is_empty() {
            return self.hierarchy_slot(class, key);
        }
        if self.dispatch_cache.is_empty() {
            self.dispatch_cache.resize_with(SIZE, || None);
        }
        let (name, sig) = *key;
        let index = (class.wrapping_mul(31) ^ name.wrapping_mul(137) ^ sig) as usize % SIZE;
        if let Some(hit) = &self.dispatch_cache[index] {
            if hit.start == class && hit.key == *key {
                return Ok((hit.owner, Some(hit.slot)));
            }
        }
        let result = self.hierarchy_slot(class, key)?;
        if let (owner, Some(slot)) = result {
            self.dispatch_cache[index] = Some(DispatchHit {
                start: class,
                key: *key,
                owner,
                slot,
            });
        }
        Ok(result)
    }

    fn hierarchy_slot(
        &self,
        mut class: u32,
        key: &(u32, u32),
    ) -> Result<(u32, Option<u32>), JvmError> {
        loop {
            let current = self
                .classes
                .get(class as usize)
                .ok_or_else(|| JvmError::Resolution(format!("missing class id {class}")))?;
            if let Some(&slot) = current.dispatch.get(key) {
                return Ok((class, Some(slot)));
            }
            let Some(parent) = current.superclass else {
                return Ok((class, None));
            };
            class = parent;
        }
    }

    fn inspect_target(
        &self,
        class: u32,
        method: &MethodRef,
        declarations: bool,
    ) -> Option<&Method> {
        let key = (method.name, method.sig);
        if matches!(self.str_of(method.name), "<init>" | "<clinit>") {
            let owner = self.classes.get(class as usize)?;
            return owner.methods.get(*owner.dispatch.get(&key)? as usize);
        }
        let (owner, slot) = self.hierarchy_slot(class, &key).ok()?;
        let (owner, slot) = slot
            .map(|slot| (owner, slot))
            .or_else(|| self.search_interfaces(class, &key, declarations))?;
        self.classes[owner as usize].methods.get(slot as usize)
    }

    pub fn has_field_linkage(&mut self, class: u32, field: FieldRef) -> bool {
        self.field_offset(class, field.name, field.ty).is_some()
            || self.static_field_owner(class, field).is_ok()
    }

    pub fn ensure_class_by_desc_id(&mut self, desc_id: u32) -> Result<u32, JvmError> {
        if let Some(&c) = self.class_by_desc.get(&desc_id) {
            return Ok(c);
        }
        let desc = self.str_of(desc_id);
        if desc.starts_with('[') {
            return self.load_array_class(desc_id);
        }
        if Self::host_browser_class(desc) {
            return self.load_shim_class(desc_id);
        }
        if let Some((dx, def_idx)) = self.class_location(desc) {
            return self.load_dex_class(dx, def_idx);
        }
        if self.shim_or_native(desc) {
            return self.load_shim_class(desc_id);
        }
        Err(JvmError::MissingClass(desc.to_owned()))
    }

    /// These public platform facades use the injected renderer. Bundled AndroidX
    /// glue cannot discover an Android WebView provider on a non-Android host.
    /// Pure Java/Kotlin dependencies continue to prefer their DEX declarations.
    fn host_browser_class(desc: &str) -> bool {
        cfg!(feature = "android")
            && matches!(
                desc,
                "Landroidx/webkit/WebViewFeature;"
                    | "Landroidx/webkit/WebViewCompat;"
                    | "Landroidx/webkit/ScriptHandler;"
            )
    }

    fn load_dex_class(&mut self, dex_idx: u32, def_idx: usize) -> Result<u32, JvmError> {
        let def = self.dex_at(dex_idx).classes[def_idx].clone();
        if let Some(&c) = self.class_by_type.get(&(dex_idx, def.class_idx)) {
            return Ok(c);
        }
        let desc = self
            .dex_at(dex_idx)
            .type_descriptor(def.class_idx)
            .to_string();
        let desc_id = self.intern(&desc);
        if let Some(&c) = self.class_by_desc.get(&desc_id) {
            self.class_by_type.insert((dex_idx, def.class_idx), c);
            return Ok(c);
        }
        if self.loading.contains(&(dex_idx, def_idx)) {
            return Err(JvmError::Resolution("cyclic class hierarchy".into()));
        }
        self.loading.push((dex_idx, def_idx));

        let is_object = desc_id == self.hot.object;
        let superclass = if def.superclass_idx == u32::MAX {
            if is_object {
                None
            } else {
                Some(self.ensure_class_by_desc_id(self.hot.object)?)
            }
        } else {
            Some(self.ensure_class_by_type(dex_idx, def.superclass_idx)?)
        };
        let mut interfaces = Vec::new();
        for t in self
            .dex_at(dex_idx)
            .interfaces(&def)
            .map_err(|e| JvmError::Resolution(e.to_string()))?
        {
            interfaces.push(self.ensure_class_by_type(dex_idx, t)?);
        }

        let id = self.classes.len() as u32;
        self.classes.push(Class {
            id,
            descriptor: desc_id,
            superclass,
            interfaces: interfaces.clone(),
            access_flags: def.access_flags,
            is_interface: def.access_flags & class::ACC_INTERFACE != 0,
            is_abstract: def.access_flags & class::ACC_ABSTRACT != 0,
            ..Default::default()
        });
        self.class_by_desc.insert(desc_id, id);
        self.class_by_type.insert((dex_idx, def.class_idx), id);

        // Keep the flattened object layout. Field lookup walks superclasses,
        // so each class only needs an index of the fields it declares.
        let mut field_offsets = HashMap::new();
        let mut instance_fields = superclass
            .map(|s| self.classes[s as usize].instance_fields.clone())
            .unwrap_or_default();
        let mut static_fields = superclass
            .map(|s| self.classes[s as usize].static_fields.clone())
            .unwrap_or_default();

        let mut statics: Vec<JValue> = Vec::new();
        let mut statics_lazy: Vec<Option<class::ShimLazy>> = Vec::new();
        let mut methods: Vec<Method> = Vec::new();
        let mut dispatch: HashMap<(u32, u32), u32> = HashMap::new();

        // Reuse only immutable DEX metadata, never VM-local symbols or static values.
        let dex = self.dex_at(dex_idx);
        let data = if self.execution.memory_pressure.is_some() {
            dex.class_data(&def)
                .map(|data| data.map(std::sync::Arc::new))
        } else {
            dex.loaded_class_data(def_idx)
        };
        if let Some(cd) = data.map_err(|error| JvmError::Resolution(error.to_string()))? {
            // Borrow descriptor text from the immutable DEX while mutating the VM's
            // intern table. Only new symbols need an owned copy.
            let dex = self.dexes[dex_idx as usize].clone();
            for ef in &cd.static_fields {
                let f = dex.fields.at(ef.field_idx as usize);
                let name = self.intern(&dex.strings[f.name as usize]);
                let ty_desc = dex.type_descriptor(f.ty);
                let ty = self.intern(ty_desc);
                let off = statics.len() as u32;
                statics.push(default_of(ty_desc));
                statics_lazy.push(None);
                static_fields.insert((name, ty), (id, off));
            }
            for ef in &cd.instance_fields {
                let f = dex.fields.at(ef.field_idx as usize);
                let name = self.intern(&dex.strings[f.name as usize]);
                let ty_desc = dex.type_descriptor(f.ty);
                let ty = self.intern(ty_desc);
                let off = instance_fields.len() as u32;
                field_offsets.insert((name, ty), off);
                instance_fields.push((name, ty, ef.access_flags));
            }
            // encoded static values (in declaration order)
            let values = dex
                .static_values(&def)
                .map_err(|e| JvmError::Resolution(e.to_string()))?;
            for (i, ev) in values.iter().enumerate() {
                let ty = dex.fields.at(cd.static_fields[i].field_idx as usize).ty;
                let ty_desc = dex.type_descriptor(ty);
                let ty_id = self.intern(ty_desc);
                statics[i] = self.enc_to_value(ev, dex_idx, ty_id)?;
            }
            let mut signature = String::new();
            for em in cd.direct_methods.iter().chain(&cd.virtual_methods) {
                let m = dex.methods.at(em.method_idx as usize);
                let name = self.intern(&dex.strings[m.name as usize]);
                let proto = dex.protos.at(m.proto as usize);
                signature.clear();
                signature.push('(');
                let mut args = Vec::with_capacity(proto.params.len());
                for &ty in &proto.params {
                    let desc = dex.type_descriptor(ty);
                    signature.push_str(desc);
                    args.push(self.intern(desc));
                }
                let result = dex.type_descriptor(proto.return_type);
                signature.push(')');
                signature.push_str(result);
                let sig = self.intern(&signature);
                let ret = self.intern(result);
                let static_method = em.access_flags & ACC_STATIC != 0;
                let native_decl = em.access_flags & ACC_NATIVE != 0;
                let slot = methods.len() as u32;
                dispatch.insert((name, sig), slot);
                methods.push(Method {
                    slot,
                    class: id,
                    name,
                    sig,
                    ret,
                    args,
                    access_flags: em.access_flags,
                    static_method,
                    dex_idx,
                    native_key: None,
                    native_decl,
                    code: em.code.clone(),
                });
            }
        }

        // A real DEX declaration always wins. Native entries only fill API
        // holes in a partially supplied class, or provide the implementation
        // for a DEX method explicitly declared `native` (JNI itself is not
        // available). Later entries win, preserving per-context host override
        // precedence over built-in fallbacks.
        let mut native_fallbacks: Vec<NativeEntry> = Vec::new();
        let mut candidates: Vec<NativeEntry> = native::entries_for_class(&desc)
            .iter()
            .map(|entry| **entry)
            .collect();
        candidates.extend(
            self.host_natives
                .iter()
                .filter(|entry| entry.class == desc)
                .copied(),
        );
        for entry in candidates {
            if let Some(existing) = native_fallbacks
                .iter_mut()
                .find(|existing| existing.name == entry.name && existing.sig == entry.sig)
            {
                *existing = entry;
            } else {
                native_fallbacks.push(entry);
            }
        }
        for entry in native_fallbacks {
            let name = self.intern(entry.name);
            let sig = self.intern(entry.sig);
            let key = (name, sig);
            if let Some(&slot) = dispatch.get(&key) {
                let method = &mut methods[slot as usize];
                if method.native_decl && method.static_method == !entry.instance {
                    method.native_key = Some((desc_id, name, sig));
                    method.native_decl = false;
                }
                continue;
            }
            let slot = methods.len() as u32;
            dispatch.insert(key, slot);
            methods.push(self.build_native_method(id, desc_id, slot, key, entry));
        }

        let cl = &mut self.classes[id as usize];
        cl.instance_fields = instance_fields;
        cl.field_offsets = field_offsets;
        cl.static_fields = static_fields;
        cl.statics = statics;
        cl.statics_lazy = statics_lazy;
        cl.methods = methods;
        cl.dispatch = dispatch;
        self.loading.pop();
        Ok(id)
    }

    fn shim_or_native(&self, desc: &str) -> bool {
        if class::SHIM_CLASSES.iter().any(|d| d.desc == desc) {
            return true;
        }
        if self.host_natives.iter().any(|e| e.class == desc) {
            return true;
        }
        !native::entries_for_class(desc).is_empty()
    }

    /// Define an injected platform facade before resolving its bundled implementation.
    /// Adapters own the API and register its methods; ordinary guest classes still load from DEX.
    pub fn define_host_class(&mut self, descriptor: &str) -> Result<u32, JvmError> {
        let id = self.intern(descriptor);
        if let Some(class) = self.class_by_desc.get(&id) {
            return Ok(*class);
        }
        self.load_shim_class(id)
    }

    fn load_shim_class(&mut self, desc_id: u32) -> Result<u32, JvmError> {
        let desc = self.str_of(desc_id).to_string();
        let def = SHIM_CLASSES
            .iter()
            .find(|d| d.desc == desc)
            .copied()
            .unwrap_or(class::ShimDef {
                desc: "",
                super_desc: Some("Ljava/lang/Object;"),
                interfaces: &[],
                flags: class::ACC_PUBLIC,
                statics: &[],
                instance_fields: &[],
            });
        let superclass = match def.super_desc {
            Some(s) => Some(self.ensure_class_by_desc(s)?),
            None => None,
        };
        let mut interfaces = Vec::new();
        for &s in def.interfaces {
            interfaces.push(self.ensure_class_by_desc(s)?);
        }
        let id = self.classes.len() as u32;
        self.classes.push(Class {
            id,
            descriptor: desc_id,
            superclass,
            interfaces,
            access_flags: def.flags,
            is_interface: def.flags & class::ACC_INTERFACE != 0,
            is_abstract: def.flags & class::ACC_ABSTRACT != 0,
            ..Default::default()
        });
        self.class_by_desc.insert(desc_id, id);

        // methods from the native table (statics + host-registered APIs)
        let mut methods: Vec<Method> = Vec::new();
        let mut dispatch: HashMap<(u32, u32), u32> = HashMap::new();
        let shims: Vec<NativeEntry> = native::entries_for_class(&desc)
            .iter()
            .map(|entry| **entry)
            .chain(
                self.host_natives
                    .iter()
                    .filter(|entry| entry.class == desc)
                    .copied(),
            )
            .collect();
        for ne in shims {
            let name = self.intern(ne.name);
            let sig = self.intern(ne.sig);
            let slot = methods.len() as u32;
            dispatch.insert((name, sig), slot);
            methods.push(self.build_native_method(id, desc_id, slot, (name, sig), ne));
        }

        // A linkage query can target an interface before a receiver exists.
        // Keep declarations abstract: search_interfaces(false) skips them.
        if def.flags & class::ACC_INTERFACE != 0 {
            for &(method, signature) in interface_contracts::declarations(&desc) {
                let name = self.intern(method);
                let sig = self.intern(signature);
                if dispatch.contains_key(&(name, sig)) {
                    continue;
                }
                let (args, ret) = parse_sig(signature);
                let slot = methods.len() as u32;
                dispatch.insert((name, sig), slot);
                methods.push(Method {
                    slot,
                    class: id,
                    name,
                    sig,
                    ret: self.intern(ret),
                    args: args.iter().map(|arg| self.intern(arg)).collect(),
                    access_flags: class::ACC_PUBLIC | class::ACC_ABSTRACT,
                    static_method: false,
                    dex_idx: 0,
                    native_key: None,
                    native_decl: false,
                    code: None,
                });
            }
        }

        // Some DEX converters escape Kotlin's value-class separator. Alias only
        // known hashes on host Kotlin shims. Never guess a unit from the base name.
        if desc.starts_with("Lkotlin/") || desc.starts_with("Lkotlinx/coroutines/") {
            for method in &methods {
                let Some((base, suffix)) = self.str_of(method.name).split_once('-') else {
                    continue;
                };
                if suffix.len() == 7
                    && suffix
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
                {
                    let alias = self.intern(&format!("{base}_{suffix}"));
                    dispatch.entry((alias, method.sig)).or_insert(method.slot);
                }
            }
        }

        // static fields
        let mut statics = Vec::new();
        let mut statics_lazy: Vec<Option<class::ShimLazy>> = Vec::new();
        let mut static_fields: HashMap<(u32, u32), (u32, u32)> = HashMap::new();
        for sd in def.statics {
            let name = self.intern(sd.name);
            let ty = self.intern(sd.ty);
            let off = statics.len() as u32;
            match sd.value {
                ShimValue::EnumOrdinal(ordinal) => {
                    let value = self.alloc_with_payload(
                        id,
                        Some(object::Native::Enum {
                            name: sd.name.into(),
                            ordinal,
                        }),
                    );
                    statics.push(JValue::Obj(value));
                    statics_lazy.push(None);
                }
                ShimValue::Const(v) => {
                    statics.push(v);
                    statics_lazy.push(None);
                }
                ShimValue::Lazy(f) => {
                    statics.push(JValue::Null);
                    statics_lazy.push(Some(f));
                }
            }
            static_fields.insert((name, ty), (id, off));
        }

        // instance fields declared on the shim; offsets continue after the
        // superclass's so `iget`/`iput` resolve like dex-declared fields.
        let mut field_offsets = HashMap::new();
        let mut instance_fields = superclass
            .map(|s| self.classes[s as usize].instance_fields.clone())
            .unwrap_or_default();
        for (fname, fty) in def.instance_fields {
            let name = self.intern(fname);
            let ty = self.intern(fty);
            let off = instance_fields.len() as u32;
            field_offsets.insert((name, ty), off);
            instance_fields.push((name, ty, class::ACC_PUBLIC));
        }

        let cl = &mut self.classes[id as usize];
        cl.methods = methods;
        cl.dispatch = dispatch;
        cl.statics = statics;
        cl.statics_lazy = statics_lazy;
        cl.static_fields = static_fields;
        cl.field_offsets = field_offsets;
        cl.instance_fields = instance_fields;
        Ok(id)
    }

    fn load_array_class(&mut self, desc_id: u32) -> Result<u32, JvmError> {
        let object = self.ensure_class_by_desc_id(self.hot.object)?;
        let cloneable = self.ensure_class_by_desc("Ljava/lang/Cloneable;")?;
        let serializable = self.ensure_class_by_desc("Ljava/io/Serializable;")?;
        let id = self.classes.len() as u32;
        self.classes.push(Class {
            id,
            descriptor: desc_id,
            superclass: Some(object),
            interfaces: vec![cloneable, serializable],
            ..Default::default()
        });
        self.class_by_desc.insert(desc_id, id);
        Ok(id)
    }

    // ---- field resolution ----

    pub fn field_ref(&mut self, dex_idx: u32, field_idx: u32) -> Result<FieldRef, JvmError> {
        if let Some(fr) = self.field_refs.get(&(dex_idx, field_idx)) {
            return Ok(*fr);
        }
        let f = self
            .dex_at(dex_idx)
            .fields
            .get(field_idx as usize)
            .ok_or_else(|| JvmError::Resolution(format!("bad field idx {field_idx}")))?;
        let f_name = self.dex_at(dex_idx).strings[f.name as usize].to_owned();
        let name = self.intern(&f_name);
        let ty_desc = self.dex_at(dex_idx).type_descriptor(f.ty).to_owned();
        let ty = self.intern(&ty_desc);
        let class_desc_s = self.dex_at(dex_idx).type_descriptor(f.class).to_owned();
        let class_desc = self.intern(&class_desc_s);
        let fr = FieldRef {
            name,
            ty,
            class_desc,
        };
        self.field_refs.insert((dex_idx, field_idx), fr);
        Ok(fr)
    }

    /// Instance field offset for `(name, ty)` on `class_id` or any superclass.
    pub fn field_offset(&self, class_id: u32, name: u32, ty: u32) -> Option<u32> {
        let mut c = Some(class_id);
        while let Some(cc) = c {
            if let Some(&off) = self.classes[cc as usize].field_offsets.get(&(name, ty)) {
                return Some(off);
            }
            c = self.classes[cc as usize].superclass;
        }
        None
    }

    /// Static field read (triggers `<clinit>`, materializes lazy shim fields).
    pub fn static_field_get(&mut self, fr: FieldRef) -> Result<JValue, JvmError> {
        let start = self.ensure_class_by_desc_id(fr.class_desc)?;
        let (owner, off) = self.static_field_owner(start, fr)?;
        self.ensure_class_initialized(owner)?;
        if let Some(lazy) = self.classes[owner as usize].statics_lazy[off as usize] {
            let v = lazy(self);
            self.classes[owner as usize].statics[off as usize] = v;
            self.classes[owner as usize].statics_lazy[off as usize] = None;
        }
        Ok(self.classes[owner as usize].statics[off as usize])
    }

    pub fn static_field_put(&mut self, fr: FieldRef, v: JValue) -> Result<(), JvmError> {
        let start = self.ensure_class_by_desc_id(fr.class_desc)?;
        let (owner, off) = self.static_field_owner(start, fr)?;
        self.ensure_class_initialized(owner)?;
        if self.classes[owner as usize].statics_lazy[off as usize].is_some() {
            self.classes[owner as usize].statics_lazy[off as usize] = None;
        }
        self.classes[owner as usize].statics[off as usize] = v;
        Ok(())
    }

    fn static_field_owner(&mut self, start: u32, fr: FieldRef) -> Result<(u32, u32), JvmError> {
        if let Some(&(owner, off)) = self.classes[start as usize]
            .static_fields
            .get(&(fr.name, fr.ty))
        {
            if owner == start {
                return Ok((owner, off));
            }
        }
        let mut pending = vec![start];
        let mut visited = std::collections::HashSet::new();
        while let Some(cc) = pending.pop() {
            if !visited.insert(cc) {
                continue;
            }
            let class = &self.classes[cc as usize];
            if let Some(&(owner, off)) = class.static_fields.get(&(fr.name, fr.ty)) {
                if owner == cc {
                    return Ok((owner, off));
                }
            }
            if let Some(parent) = class.superclass {
                pending.push(parent);
            }
            pending.extend(class.interfaces.iter().rev().copied());
        }
        Err(JvmError::Resolution(format!(
            "no static field {} {} in {}",
            self.str_of(fr.name),
            self.str_of(fr.ty),
            self.str_of(self.classes[start as usize].descriptor)
        )))
    }

    pub fn ensure_class_initialized(&mut self, class_id: u32) -> Result<(), JvmError> {
        let state = self.classes[class_id as usize].clinit_state;
        if state != 0 {
            return Ok(());
        }
        let clinit = self.classes[class_id as usize].clinit_slot(self.hot.clinit);
        match clinit {
            Some(slot) => {
                self.classes[class_id as usize].clinit_state = 1;
                match interpret::run(self, class_id, slot, Vec::new()) {
                    Ok(_) => {
                        self.classes[class_id as usize].clinit_state = 2;
                        Ok(())
                    }
                    Err(e) => {
                        self.classes[class_id as usize].clinit_state = 0;
                        Err(e)
                    }
                }
            }
            None => {
                self.classes[class_id as usize].clinit_state = 2;
                Ok(())
            }
        }
    }

    // ---- garbage collection ----

    /// Mark-sweep heap reclamation. Called between top-level calls (see
    /// [`Context::call`](crate::Context::call)); the frame stack must be empty.
    ///
    /// Roots: DEX string constants, class static fields, monitor keys, and
    /// `extra` (the context's `last_instance`). Objects reachable from those
    /// are kept; everything else is returned to the arena free list and its
    /// slots get reused by later allocations. Handles never move, and any
    /// JValue the host keeps *outside* the roots is a documented use-after-
    /// reuse hazard: do not retain values across top-level calls.
    ///
    /// Returns the number of objects reclaimed.
    pub fn gc(&mut self, extra: &[u32]) -> usize {
        debug_assert!(self.frames.is_empty(), "gc while executing");
        self.collect_since(0, extra)
    }

    /// Callers outside the current interpreter entry can hold opaque handles in native
    /// locals. Preserve every older slot and its outgoing edges until that entry returns.
    fn collect_since(&mut self, protected_generation: usize, extra: &[u32]) -> usize {
        let n = self.arena.objects.len();
        if n == 0 {
            return 0;
        }
        let mut marks = vec![false; n];
        let mut stack: Vec<u32> = Vec::new();
        let seed = |id: u32, marks: &mut Vec<bool>, stack: &mut Vec<u32>| {
            if self.arena.is_allocated(id) && !marks[id as usize] {
                marks[id as usize] = true;
                stack.push(id);
            }
        };
        for id in self
            .arena
            .allocated_before(protected_generation.max(self.parked_generation))
        {
            seed(id, &mut marks, &mut stack);
        }
        for &s in self.string_objs.values() {
            seed(s, &mut marks, &mut stack);
        }
        for &class in self.primitive_class_objects.values() {
            seed(class, &mut marks, &mut stack);
        }
        for c in &self.classes {
            // class_obj is a cached strong VM reference, just like a static.
            // Reclaiming it leaves a stale handle that may be reused by a list
            // or another object at the next top-level provider invocation.
            if let Some(o) = c.class_obj {
                seed(o, &mut marks, &mut stack);
            }
            for v in &c.statics {
                if let JValue::Obj(o) = v {
                    seed(*o, &mut marks, &mut stack);
                }
            }
        }
        for &m in self.monitors.keys() {
            seed(m, &mut marks, &mut stack);
        }
        for alarm in &self.alarms {
            seed(alarm.timer.as_obj(), &mut marks, &mut stack);
            seed(alarm.task.as_obj(), &mut marks, &mut stack);
        }
        for call in &self.deferred {
            if let JValue::Obj(id) = call.receiver {
                seed(id, &mut marks, &mut stack);
            }
            if let JValue::Obj(id) = call.runnable {
                seed(id, &mut marks, &mut stack);
            }
        }
        for &id in &self.browser_views {
            seed(id, &mut marks, &mut stack);
        }
        for value in [
            self.browser_activity,
            self.application_context,
            self.system_properties,
            self.execution.coroutine_context,
        ]
        .into_iter()
        .flatten()
        {
            if let JValue::Obj(id) = value {
                seed(id, &mut marks, &mut stack);
            }
        }
        if let Some(JValue::Obj(id)) = self.coroutine_suspended {
            seed(id, &mut marks, &mut stack);
        }
        let mut caller_roots = Vec::new();
        self.gc_stack.append_roots(&mut caller_roots);
        for thread in &self.java_threads {
            thread.append_roots(&mut caller_roots);
        }
        for &e in extra
            .iter()
            .chain(&caller_roots)
            .chain(&self.arena.native_roots)
        {
            seed(e, &mut marks, &mut stack);
        }
        for (index, &word) in self.job_roots.iter().enumerate() {
            let mut pending = word;
            while pending != 0 {
                let id = (index * u64::BITS as usize + pending.trailing_zeros() as usize) as u32;
                seed(id, &mut marks, &mut stack);
                pending &= pending - 1;
            }
        }
        for &id in self.registration_daemons.iter().flatten() {
            seed(id, &mut marks, &mut stack);
        }
        for &id in self.guest_listeners.iter().flat_map(HashMap::values) {
            seed(id, &mut marks, &mut stack);
        }
        let mut refs: Vec<u32> = Vec::new();
        while let Some(id) = stack.pop() {
            refs.clear();
            {
                let obj = &self.arena.objects[id as usize];
                obj.collect_refs(&mut refs);
            }
            for r in &refs {
                seed(*r, &mut marks, &mut stack);
            }
        }
        // Clear weak handles before slots are reclaimed and reused. Weak references never seed the mark graph.
        let collected = |value| match value {
            JValue::Obj(id) => !marks.get(id as usize).copied().unwrap_or(false),
            _ => false,
        };
        let mut pending = Vec::new();
        for (index, object) in self.arena.objects.iter_mut().enumerate() {
            match object.native.as_mut() {
                Some(Native::WeakReference {
                    referent,
                    queue,
                    enqueued,
                }) if referent.is_some_and(collected) => {
                    *referent = None;
                    if marks.get(index) == Some(&true) {
                        if let Some(JValue::Obj(id)) = queue.take() {
                            *enqueued = true;
                            pending.push((id, JValue::Obj(index as u32)));
                        }
                    }
                }
                Some(Native::WeakMap(entries)) => entries.retain(|(key, _)| !collected(*key)),
                _ => {}
            }
        }
        for (queue, reference) in pending {
            if let Some(Native::ReferenceQueue(entries)) =
                self.arena.get_mut(queue).and_then(|o| o.native.as_mut())
            {
                entries.push_back(reference);
            }
        }
        #[cfg(feature = "android")]
        self.preference_listeners.retain(|_, listeners| {
            listeners.retain(|&listener| !collected(listener));
            !listeners.is_empty()
        });
        let mut freed = 0;
        // Reuse earlier vacant handles first so trailing chunks can be freed.
        for (id, &marked) in marks.iter().enumerate().rev() {
            if !marked && self.arena.reclaim(id as u32) {
                freed += 1;
            }
        }
        self.runtime_strings.retain(|_, ids| {
            ids.retain(|id| marks[*id as usize]);
            !ids.is_empty()
        });
        self.monitors.retain(|id, _| marks[*id as usize]);
        self.arena.release_trailing_chunks(freed);
        freed
    }

    fn build_native_method(
        &mut self,
        class: u32,
        desc: u32,
        slot: u32,
        (name, sig): (u32, u32),
        entry: NativeEntry,
    ) -> Method {
        let (args, ret) = parse_sig(entry.sig);
        Method {
            slot,
            class,
            name,
            sig,
            ret: self.intern(ret),
            args: args.iter().map(|arg| self.intern(arg)).collect(),
            access_flags: class::ACC_PUBLIC | if entry.instance { 0 } else { ACC_STATIC },
            static_method: !entry.instance,
            dex_idx: 0,
            native_key: Some((desc, name, sig)),
            native_decl: false,
            code: None,
        }
    }

    fn named_method(&mut self, name: &str, sig: &str, owner: Option<&str>) -> MethodRef {
        MethodRef {
            name: self.intern(name),
            sig: self.intern(sig),
            ret: 0,
            args: Vec::new(),
            class_desc: owner.map_or(0, |desc| self.intern(desc)),
        }
    }

    // ---- invocation helpers (used by natives) ----

    pub fn invoke_virtual(
        &mut self,
        receiver: JValue,
        name: &str,
        sig: &str,
    ) -> Result<JValue, JvmError> {
        self.invoke_virtual_args(receiver, name, sig, Vec::new())
    }

    pub fn invoke_virtual_args(
        &mut self,
        receiver: JValue,
        name: &str,
        sig: &str,
        args: Vec<JValue>,
    ) -> Result<JValue, JvmError> {
        self.invoke_instance_slice(InvokeKind::Virtual, receiver, name, sig, &args)
    }

    fn invoke_instance_slice(
        &mut self,
        kind: InvokeKind,
        receiver: JValue,
        name: &str,
        sig: &str,
        args: &[JValue],
    ) -> Result<JValue, JvmError> {
        let mref = self.named_method(name, sig, None);
        if receiver.is_null() {
            return Err(JvmError::Fatal("invoke_virtual on null".into()));
        }
        let recv = receiver.as_obj();
        let target = self.resolve_target(kind, &mref, Some(recv), 0)?;
        let mut all = Vec::with_capacity(1 + args.len());
        all.push(receiver);
        all.extend_from_slice(args);
        self.call_target(target, all)
    }

    pub fn invoke_static(
        &mut self,
        class_desc: &str,
        name: &str,
        sig: &str,
        args: Vec<JValue>,
    ) -> Result<JValue, JvmError> {
        let mref = self.named_method(name, sig, Some(class_desc));
        let target = self.resolve_target(InvokeKind::Static, &mref, None, 0)?;
        self.call_target(target, args)
    }

    /// Finds any loaded class declaring an instance or static method called
    /// `name`; returns its full descriptor (e.g. `Lcom/foo/Ext;`).
    pub fn find_class_with_method(&self, name: &str) -> Option<String> {
        for c in &self.classes {
            for m in &c.methods {
                if self.str_of(m.name) == name {
                    return Some(self.str_of(c.descriptor).to_string());
                }
            }
        }
        None
    }

    /// Scans the raw dex (not just already-loaded classes) for a class
    /// declaring a method named `name`, loading it on the way.
    pub fn find_factory_class(&mut self, name: &str) -> Result<String, JvmError> {
        for dex in &self.dexes {
            for cd in &dex.classes {
                let type_str = dex
                    .types
                    .get(cd.class_idx as usize)
                    .and_then(|&s| dex.strings.get(s as usize).map(str::to_owned))
                    .unwrap_or_default();
                let has = match dex
                    .class_data(cd)
                    .map_err(|error| JvmError::Resolution(error.to_string()))?
                {
                    Some(data) => data
                        .direct_methods
                        .iter()
                        .chain(data.virtual_methods.iter())
                        .any(|m| {
                            dex.strings
                                .get(dex.methods.at(m.method_idx as usize).name as usize)
                                .map(|s| s == name)
                                .unwrap_or(false)
                        }),
                    None => false,
                };
                if has {
                    let cid = self.ensure_class_by_desc(&type_str)?;
                    return Ok(self
                        .str_of(self.classes[cid as usize].descriptor)
                        .to_string());
                }
            }
        }
        Err(JvmError::Resolution(format!(
            "no class with method {name} in dex"
        )))
    }

    /// String payload of a java.lang.String value, if any.
    pub fn str_of_jvalue(&self, v: JValue) -> Option<String> {
        if v.is_null() {
            return None;
        }
        let id = v.as_obj();
        match &self.arena.objects[id as usize].native {
            Some(object::Native::Str(s)) => Some(s.clone()),
            _ => None,
        }
    }

    /// Owned payload for a non-null object value.
    pub fn payload_of(&self, v: JValue) -> Option<object::Native> {
        if v.is_null() {
            return None;
        }
        let id = v.as_obj();
        self.arena.objects[id as usize].native.clone()
    }

    /// Resolved class id for a non-null object value.
    pub fn object_class(&self, v: JValue) -> Option<u32> {
        if v.is_null() {
            return None;
        }
        let id = v.as_obj();
        Some(self.arena.objects[id as usize].class)
    }

    /// Calls a resolved target with a fresh frame (native or bytecode).
    pub fn call_target(&mut self, target: Target, args: Vec<JValue>) -> Result<JValue, JvmError> {
        match target {
            Target::Native(key) => {
                if self.trace_enabled {
                    eprintln!(
                        "DEXVM_TRACE native {}.{}{}",
                        crate::vm::value::dotted_name(self.str_of(key.0)),
                        self.str_of(key.1),
                        self.str_of(key.2)
                    );
                }
                let f = self
                    .native_function(key)
                    .ok_or_else(|| JvmError::Fatal(format!("no native for {key:?}")))?;
                let floor = self.gc_stack.permit.unwrap_or(self.arena.generation);
                match self.dispatch_native(key, f, &args, floor) {
                    Ok(v) => Ok(v),
                    Err(NatErr::Throw(ex)) => Err(JvmError::Uncaught(ex)),
                    Err(NatErr::Fatal(e)) => Err(e),
                }
            }
            Target::Bytecode {
                class,
                slot,
                static_method,
                ..
            } => {
                let parameters = &self.classes[class as usize].methods[slot as usize].args;
                // Host calls carry one value per parameter; DEX frames reserve
                // two registers for long/double parameters, including callbacks.
                let receiver_count = usize::from(!static_method);
                if args.len() != parameters.len() + receiver_count {
                    return Err(JvmError::Resolution(
                        "invalid host call argument count".into(),
                    ));
                }
                let mut registers = Vec::with_capacity(args.len() + parameters.len());
                registers.extend_from_slice(&args[..receiver_count]);
                for (&descriptor, &value) in parameters.iter().zip(&args[receiver_count..]) {
                    registers.push(value);
                    if matches!(self.str_of(descriptor), "J" | "D") {
                        registers.push(value);
                    }
                }
                if self.trace_enabled {
                    let name = self
                        .classes
                        .get(class as usize)
                        .and_then(|c| c.methods.get(slot as usize))
                        .map(|m| format!("{}.{}", self.class_desc_str(class), self.str_of(m.name)));
                    if let Some(name) = name {
                        let recv = args.first().copied().and_then(|v| match v {
                            JValue::Obj(o) => Some(
                                self.class_desc_str(self.object_class(JValue::Obj(o)).unwrap_or(0)),
                            ),
                            _ => None,
                        });
                        eprintln!(
                            "DEXVM_TRACE call {name} recv={}",
                            recv.unwrap_or_else(|| format!("{args:?}"))
                        );
                    }
                }
                interpret::run(self, class, slot, registers)
            }
        }
    }

    // ---- prototypes/signatures ----

    pub fn proto_sig(&self, dex_idx: u32, proto_id: u32) -> String {
        let dex = self.dex_at(dex_idx);
        Self::prototype_signature(dex, &dex.protos.at(proto_id as usize))
    }

    fn prototype_signature(dex: &DexFile, p: &crate::dex::ProtoId) -> String {
        let mut s = String::from("(");
        for &t in &p.params {
            s.push_str(dex.type_descriptor(t));
        }
        s.push(')');
        s.push_str(dex.type_descriptor(p.return_type));
        s
    }

    pub fn method_ref(&mut self, dex_idx: u32, method_idx: u32) -> Result<MethodRef, JvmError> {
        if let Some(mr) = self.method_refs.get(&(dex_idx, method_idx)) {
            return Ok(mr.clone());
        }
        let dex = self.dexes[dex_idx as usize].clone();
        let m = dex
            .methods
            .get(method_idx as usize)
            .ok_or_else(|| JvmError::Resolution(format!("bad method idx {method_idx}")))?;
        let name = self.intern(&dex.strings[m.name as usize]);
        let proto = dex.protos.at(m.proto as usize);
        let sig = self.intern(&Self::prototype_signature(&dex, &proto));
        let ret = self.intern(dex.type_descriptor(proto.return_type));
        let args = proto
            .params
            .iter()
            .map(|&ty| self.intern(dex.type_descriptor(ty)))
            .collect();
        let class_desc = self.intern(dex.type_descriptor(m.class));
        let mr = MethodRef {
            name,
            sig,
            ret,
            args,
            class_desc,
        };
        self.method_refs.insert((dex_idx, method_idx), mr.clone());
        Ok(mr)
    }

    // ---- call target resolution ----

    // No host dynamic loading. Let the guest catch linkage failures and
    // choose its own fallback, without marking the method as implemented.
    fn missing_jni(&mut self, name: &str, sig: &str) -> JvmError {
        let message = format!("native method {name} {sig} has no JNI bridge (JNI unsupported)");
        JvmError::Uncaught(self.throwable_of("Ljava/lang/UnsatisfiedLinkError;", message))
    }

    pub fn resolve_target(
        &mut self,
        kind: InvokeKind,
        mref: &MethodRef,
        receiver: Option<u32>,
        current_class: u32,
    ) -> Result<Target, JvmError> {
        let key = (mref.name, mref.sig);
        // The first class to search depends on the invoke kind.
        let c0 = match kind {
            InvokeKind::Virtual | InvokeKind::Interface => receiver
                .and_then(|o| self.arena.objects.get(o as usize))
                .map(|o| o.class)
                .ok_or_else(|| JvmError::Resolution("null receiver for virtual call".into()))?,
            InvokeKind::Static | InvokeKind::Direct => {
                self.ensure_class_by_desc_id(mref.class_desc)?
            }
            InvokeKind::Super => {
                // Dalvik: resolve against the correct superclass start point.
                // The ref class names the declaring class, but the search
                // starts at the superclass of the currently executing method's
                // class and walks up (resolves to the nearest override, which
                // is at or above the ref class).
                let sc = self
                    .classes
                    .get(current_class as usize)
                    .and_then(|pc| pc.superclass);
                match sc {
                    Some(s) => s,
                    None => self.ensure_class_by_desc_id(self.hot.object)?,
                }
            }
        };
        let (mut c, mut slot) = self.dispatch_slot(c0, &key)?;
        // A DEX interface can inherit Object methods without declaring a superclass.
        if slot.is_none() && self.classes[c as usize].is_interface {
            let object = self.ensure_class_by_desc_id(self.hot.object)?;
            (c, slot) = self.hierarchy_slot(object, &key)?;
        }
        let slot = slot
            .map(|slot| (c, slot))
            .or_else(|| self.search_interfaces(c0, &key, false));
        let (found_class, slot) = slot.ok_or_else(|| {
            JvmError::MissingMethod(format!(
                "no method {} {} found (on {} starting from {})",
                self.str_of(mref.name),
                self.str_of(mref.sig),
                self.str_of(self.classes[c0 as usize].descriptor),
                self.str_of(self.classes[c as usize].descriptor)
            ))
        })?;
        let method = &self.classes[found_class as usize].methods[slot as usize];
        if method.native_decl {
            let name = self.str_of(method.name).to_owned();
            let sig = self.str_of(method.sig).to_owned();
            return Err(self.missing_jni(&name, &sig));
        }
        if let Some(key) = method.native_key {
            return Ok(Target::Native(key));
        }
        let code = method.code.as_ref().ok_or_else(|| {
            JvmError::Resolution(format!(
                "method has no code: {}.{}{}",
                self.class_desc_str(found_class),
                self.str_of(method.name),
                self.str_of(method.sig)
            ))
        })?;
        let decoded = self.decoded_cache.get(found_class, slot, code)?;
        Ok(Target::Bytecode {
            class: found_class,
            slot,
            decoded,
            code: Some(code.clone()),
            ins_size: code.ins_size,
            registers: code.registers_size,
            ret: method.ret,
            static_method: method.static_method,
        })
    }

    fn search_interfaces(
        &self,
        class_id: u32,
        key: &(u32, u32),
        allow_declarations: bool,
    ) -> Option<(u32, u32)> {
        let mut queue = self.classes[class_id as usize].interfaces.clone();
        let mut seen: Vec<u32> = Vec::new();
        while let Some(iface) = queue.pop() {
            if seen.contains(&iface) {
                continue;
            }
            seen.push(iface);
            if let Some(&s) = self.classes[iface as usize].dispatch.get(key) {
                let method = &self.classes[iface as usize].methods[s as usize];
                if allow_declarations || method.code.is_some() || method.native_key.is_some() {
                    return Some((iface, s));
                }
            }
            queue.extend(self.classes[iface as usize].interfaces.iter().copied());
        }
        None
    }

    // ---- objects ----

    /// Allocates a host-backed object of a shim class (resolved on demand)
    /// with the given native payload. Useful to feed interceptor chains and
    /// other host objects from tests and embedders.
    pub fn alloc_native(&mut self, desc: &str, native: object::Native) -> Result<JValue, JvmError> {
        let class = self.ensure_class_by_desc(desc)?;
        // A host-created instance must have the same slots as a guest allocation.
        Ok(JValue::Obj(self.alloc_with_payload(class, Some(native))))
    }

    /// Host schemas and DEX classes use the same inherited field slot order.
    pub fn instance_field(&self, obj: u32, name: &str) -> Option<JValue> {
        let object = self.arena.get(obj)?;
        let slot = self.class_field_offset(object.class, name)?;
        object.fields.get(slot as usize).copied()
    }

    pub fn instance_field_id(&self, obj: u32, name: &str) -> Option<(usize, JValue)> {
        let object = self.arena.get(obj)?;
        let slot = self.class_field_offset(object.class, name)? as usize;
        Some((
            slot,
            object.fields.get(slot).copied().unwrap_or(JValue::Null),
        ))
    }

    pub fn instance_field_set(&mut self, obj: u32, name: &str, v: JValue) -> bool {
        let Some((index, _)) = self.instance_field_id(obj, name) else {
            return false;
        };
        let Some(slot) = self
            .arena
            .get_mut(obj)
            .and_then(|o| o.fields.get_mut(index))
        else {
            return false;
        };
        *slot = v;
        true
    }

    /// Whether the class has declared or inherited instance fields.
    pub fn class_has_instance_fields(&self, class: u32) -> bool {
        self.classes
            .get(class as usize)
            .is_some_and(|c| !c.instance_fields.is_empty())
    }

    /// Slot index of the named instance field on `class`, or `None`.
    pub fn class_field_offset(&self, class: u32, name: &str) -> Option<u32> {
        let c = self.classes.get(class as usize)?;
        c.instance_fields
            .iter()
            .position(|f| self.str_of(f.0) == name)
            .map(|i| i as u32)
    }

    /// Depth-first search for the `[B` byte array held somewhere inside an
    /// in-dex object graph (e.g. an okhttp `ResponseBody` subclass wrapping
    /// a byte container like MoeTruyen's `Lc`).
    pub fn object_bytes(&self, v: JValue) -> Option<Vec<u8>> {
        fn walk(vm: &Vm, v: JValue, depth: usize) -> Option<Vec<u8>> {
            if depth > 4 {
                return None;
            }
            if let Some(n) = crate::vm::native::payload(vm, v) {
                if let object::Native::Array(object::ArrayData::Byte(bs)) = n {
                    return Some(bs.iter().map(|&b| b as u8).collect());
                }
                return None;
            }
            let JValue::Obj(id) = v else {
                return None;
            };
            let o = vm.arena.get(id)?;
            for f in &o.fields {
                if let Some(bytes) = walk(vm, *f, depth + 1) {
                    return Some(bytes);
                }
            }
            None
        }
        walk(self, v, 0)
    }

    pub fn alloc_instance(&mut self, class_id: u32) -> Result<u32, JvmError> {
        Ok(self.alloc_with_payload(class_id, None))
    }

    pub(crate) fn alloc_with_payload(&mut self, class_id: u32, native: Option<Native>) -> u32 {
        let fields: Vec<JValue> = {
            let c = &self.classes[class_id as usize];
            c.instance_fields
                .iter()
                .map(|&(_, ty, _)| default_of(self.str_of(ty)))
                .collect()
        };
        self.arena.alloc(class_id, fields, native)
    }

    pub fn alloc_string(&mut self, s: &str) -> JValue {
        self.alloc_text(std::borrow::Cow::Borrowed(s))
    }

    /// Transfer parsed host text into the guest heap without a second string buffer.
    pub fn alloc_owned_string(&mut self, text: String) -> JValue {
        self.alloc_text(std::borrow::Cow::Owned(text))
    }

    pub fn alloc_text(&mut self, text: std::borrow::Cow<'_, str>) -> JValue {
        let s = text.as_ref();
        assert!(
            !self.arena.enforce_limits || s.len() <= 8 * 1024 * 1024,
            "guest string allocation limit exceeded"
        );
        // Store handles in the weak index. The guest already owns the string's
        // bytes, which can include an entire HTTP response.
        use std::hash::{BuildHasher, RandomState};
        let key = <RandomState as BuildHasher>::hash_one(self.runtime_strings.hasher(), s);
        if let Some(ids) = self.runtime_strings.get(&key) {
            for &id in ids {
                if matches!(&self.arena.objects[id as usize].native, Some(Native::Str(text)) if text == s)
                {
                    if self.arena.root_allocations {
                        self.arena.native_roots.push(id);
                    }
                    return JValue::Obj(id);
                }
            }
        }
        let id = self.arena.alloc(
            self.hot.string,
            Vec::new(),
            Some(Native::Str(text.into_owned())),
        );
        self.runtime_strings.entry(key).or_default().push(id);
        JValue::Obj(id)
    }

    pub fn dex_string(&mut self, dex_idx: u32, string_id: u32) -> Result<JValue, JvmError> {
        if let Some(&o) = self.string_objs.get(&(dex_idx, string_id)) {
            return Ok(JValue::Obj(o));
        }
        let s = self
            .dex_at(dex_idx)
            .strings
            .get(string_id as usize)
            .ok_or_else(|| JvmError::Resolution(format!("bad string idx {string_id}")))?;
        let o = self.arena.alloc(
            self.hot.string,
            Vec::new(),
            Some(Native::Str(s.to_string())),
        );
        self.string_objs.insert((dex_idx, string_id), o);
        Ok(JValue::Obj(o))
    }

    pub fn class_obj(&mut self, class_id: u32) -> Result<JValue, JvmError> {
        let desc = self.str_of(self.classes[class_id as usize].descriptor);
        if let [code @ (b'B' | b'C' | b'D' | b'F' | b'I' | b'J' | b'S' | b'V' | b'Z')] =
            desc.as_bytes()
        {
            return self.primitive_class_obj(*code);
        }
        if let Some(o) = self.classes[class_id as usize].class_obj {
            return Ok(JValue::Obj(o));
        }
        let class_class = self.ensure_class_by_desc("Ljava/lang/Class;")?;
        let native = Native::ClassObj(ClassOrPrim::Class(class_id));
        let o = self.arena.alloc(class_class, Vec::new(), Some(native));
        self.classes[class_id as usize].class_obj = Some(o);
        Ok(JValue::Obj(o))
    }

    fn primitive_class_obj(&mut self, code: u8) -> Result<JValue, JvmError> {
        if let Some(&object) = self.primitive_class_objects.get(&code) {
            return Ok(JValue::Obj(object));
        }
        let class = self.ensure_class_by_desc("Ljava/lang/Class;")?;
        let object = self.arena.alloc(
            class,
            Vec::new(),
            Some(Native::ClassObj(ClassOrPrim::Primitive(code))),
        );
        self.primitive_class_objects.insert(code, object);
        Ok(JValue::Obj(object))
    }

    // ---- throwables ----

    /// Real host directory backing `Context.getCacheDir()`: a fresh
    /// `<tmp>/dexvm-cache-<pid>-<n>` created on first use, so extension
    /// cache logic runs against a genuine filesystem.
    pub fn cache_root_path(&mut self) -> &str {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static SEQ: AtomicUsize = AtomicUsize::new(0);
        if self.cache_root.is_none() {
            let n = SEQ.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!("dexvm-cache-{}-{n}", std::process::id()));
            self.cache_root = Some(dir.to_string_lossy().into_owned());
        }
        self.cache_root.as_deref().unwrap_or("")
    }

    pub fn throwable_of(&mut self, class_desc: &str, message: impl Into<String>) -> u32 {
        let class = self.ensure_class_by_desc(class_desc).unwrap_or(0);
        self.alloc_with_payload(
            class,
            Some(Native::Throwable {
                trace: self.guest_trace(),
                message: Some(message.into()),
                cause: JValue::Null,
            }),
        )
    }

    pub fn err_npe(&mut self) -> u32 {
        if self.trace_enabled {
            eprintln!("NPE@created");
        }
        self.throwable_of("Ljava/lang/NullPointerException;", "")
    }
    pub fn err_npe_msg(&mut self, msg: impl Into<String>) -> u32 {
        self.throwable_of("Ljava/lang/NullPointerException;", msg)
    }
    pub fn err_arithmetic(&mut self, msg: impl Into<String>) -> u32 {
        self.throwable_of("Ljava/lang/ArithmeticException;", msg)
    }
    pub fn err_aioobe(&mut self, idx: i32, len: i32) -> u32 {
        self.throwable_of(
            "Ljava/lang/ArrayIndexOutOfBoundsException;",
            format!("Index {idx} out of bounds for length {len}"),
        )
    }
    pub fn err_ioobe(&mut self, idx: i32) -> u32 {
        self.throwable_of(
            "Ljava/lang/IndexOutOfBoundsException;",
            format!("Index {idx}"),
        )
    }
    pub fn err_cce(&mut self, msg: impl Into<String>) -> u32 {
        self.throwable_of("Ljava/lang/ClassCastException;", msg)
    }
    pub fn err_neg_arr_size(&mut self) -> u32 {
        self.throwable_of("Ljava/lang/NegativeArraySizeException;", "")
    }
    pub fn err_uoe(&mut self, msg: impl Into<String>) -> u32 {
        self.throwable_of("Ljava/lang/UnsupportedOperationException;", msg)
    }
    pub fn err_iae(&mut self, msg: impl Into<String>) -> u32 {
        self.throwable_of("Ljava/lang/IllegalArgumentException;", msg)
    }
    pub fn err_ise(&mut self, msg: impl Into<String>) -> u32 {
        self.throwable_of("Ljava/lang/IllegalStateException;", msg)
    }
    pub fn err_nfe(&mut self, msg: impl Into<String>) -> u32 {
        self.throwable_of("Ljava/lang/NumberFormatException;", msg)
    }
    pub fn err_fnf(&mut self, msg: impl Into<String>) -> u32 {
        self.throwable_of("Ljava/io/FileNotFoundException;", msg)
    }
    pub fn err_ioe(&mut self, msg: impl Into<String>) -> u32 {
        self.throwable_of("Ljava/io/IOException;", msg)
    }
    pub fn err_sioobe(&mut self, msg: impl Into<String>) -> u32 {
        self.throwable_of("Ljava/lang/StringIndexOutOfBoundsException;", msg)
    }

    // ---- assignability ----

    pub fn is_assignable(&mut self, obj_class: u32, target: u32) -> Result<bool, JvmError> {
        self.is_assignable_inner(obj_class, target, 0)
    }

    fn is_assignable_inner(
        &mut self,
        obj_class: u32,
        target: u32,
        depth: usize,
    ) -> Result<bool, JvmError> {
        if obj_class == target {
            return Ok(true);
        }
        if depth > 64 {
            return Err(JvmError::Resolution(format!(
                "type graph cycle or too deep in assignability check (class {obj_class} -> {target})"
            )));
        }
        let source = self.str_of(self.classes[obj_class as usize].descriptor);
        let destination = self.str_of(self.classes[target as usize].descriptor);
        // A reference interface has no superclass, but is assignable to Object.
        // Array covariance reaches the same check for reference component types.
        if destination == "Ljava/lang/Object;" && (source.starts_with('L') || source.starts_with('[')) {
            return Ok(true);
        }
        if let Some(target_component) = destination.strip_prefix('[') {
            let Some(source_component) = source.strip_prefix('[') else {
                return Ok(false);
            };
            if source_component.len() == 1 || target_component.len() == 1 {
                return Ok(source_component == target_component);
            }
            let source_component = source_component.to_owned();
            let target_component = target_component.to_owned();
            let source_class = self.ensure_class_by_desc(&source_component)?;
            let target_class = self.ensure_class_by_desc(&target_component)?;
            return self.is_assignable_inner(source_class, target_class, depth + 1);
        }

        let mut c = Some(obj_class);
        let mut level = 0usize;
        while let Some(cc) = c {
            if cc == target {
                return Ok(true);
            }
            if level > 64 {
                return Err(JvmError::Resolution("class hierarchy too deep".into()));
            }
            level += 1;
            let cl = &self.classes[cc as usize];
            let interfaces = cl.interfaces.clone();
            let superclass = cl.superclass;
            let mut match_interface = false;
            for &i in &interfaces {
                if i == target {
                    match_interface = true;
                    break;
                }
                if self.is_assignable_inner(i, target, depth + 1)? {
                    match_interface = true;
                    break;
                }
            }
            if match_interface {
                return Ok(true);
            }
            c = superclass;
        }
        Ok(false)
    }

    // ---- encoded values ----

    fn enc_to_value(
        &mut self,
        ev: &EncodedValue,
        dex_idx: u32,
        _ty: u32,
    ) -> Result<JValue, JvmError> {
        Ok(match ev {
            EncodedValue::Byte(v) => JValue::Int(i32::from(*v)),
            EncodedValue::Short(v) => JValue::Int(i32::from(*v)),
            EncodedValue::Char(v) => JValue::Int(i32::from(*v)),
            EncodedValue::Int(v) => JValue::Int(*v),
            EncodedValue::Long(v) => JValue::Long(*v),
            EncodedValue::Float(v) => JValue::Float(*v),
            EncodedValue::Double(v) => JValue::Double(*v),
            EncodedValue::Bool(v) => JValue::Int(i32::from(*v)),
            EncodedValue::Null => JValue::Null,
            EncodedValue::String(s) => self.dex_string(dex_idx, *s)?,
            EncodedValue::Type(t) => {
                let c = self.ensure_class_by_type(dex_idx, *t)?;
                self.class_obj(c)?
            }
            _ => JValue::Null,
        })
    }

    pub fn register_natives(&mut self) {
        native::register(self);
    }

    fn native_function(&mut self, key: (u32, u32, u32)) -> Option<NativeFn> {
        if let Some(function) = self.natives.get(&key) {
            return Some(*function);
        }
        let (class, name, signature) = key;
        // Overrides are already in the VM map. Among built-ins the last entry wins.
        let function = native::entries_for_class(self.str_of(class))
            .iter()
            .rev()
            .find(|entry| entry.name == self.str_of(name) && entry.sig == self.str_of(signature))?
            .f;
        self.natives.insert(key, function);
        Some(function)
    }

    // ---- sandbox permissions ----

    /// Does the current grant set cover `p`?
    pub fn has_permission(&self, p: &crate::permission::Permission) -> bool {
        self.perms.has(p)
    }

    /// Fails with `JvmError::Resolution("permission denied: ...")` when the
    /// capability `p` is not granted. Host-registered natives call this
    /// before performing host side effects.
    pub fn check_permission(&self, p: &crate::permission::Permission) -> Result<(), JvmError> {
        if self.perms.has(p) {
            Ok(())
        } else {
            Err(JvmError::Resolution(format!("permission denied: {p:?}")))
        }
    }

    /// Registers a host API: a native method for the shim class `e.class`
    /// (e.g. `Lcom/example/host/Http;`), callable from dex code with
    /// `invoke-static`/`invoke-virtual`. The class is loaded on demand with
    /// this native as its only method.
    pub fn register_native(&mut self, e: NativeEntry) -> Result<(), JvmError> {
        let (class, name, sig) = (
            self.intern(e.class),
            self.intern(e.name),
            self.intern(e.sig),
        );
        let key = (class, name, sig);
        self.natives.insert(key, e.f);
        let already = self.class_by_desc.contains_key(&class);
        self.host_natives.push(e);
        if already {
            self.dispatch_cache.clear();
            // Patch the loaded class's dispatch so resolution finds the method.
            let cid = self.class_by_desc[&class];
            let slot = self.classes[cid as usize].methods.len() as u32;
            let (args, ret) = parse_sig(e.sig);
            let static_method = !e.instance;
            let ret_id = self.intern(ret);
            let args: Vec<u32> = args.iter().map(|a| self.intern(a)).collect();
            self.classes[cid as usize].methods.push(Method {
                slot,
                class: cid,
                name,
                sig,
                ret: ret_id,
                args,
                access_flags: class::ACC_PUBLIC | if static_method { ACC_STATIC } else { 0 },
                static_method,
                dex_idx: 0,
                native_key: Some((class, name, sig)),
                native_decl: false,
                code: None,
            });
            self.classes[cid as usize]
                .dispatch
                .insert((name, sig), slot);
        }
        Ok(())
    }

    /// Register a package-referenced platform method without leaking its
    /// descriptor strings. The class must already be defined by the host.
    pub fn register_platform_method(
        &mut self,
        descriptor: &str,
        name: &str,
        signature: &str,
        instance: bool,
        function: NativeFn,
    ) -> Result<(), JvmError> {
        let cid = self.ensure_class_by_desc(descriptor)?;
        let class = self.intern(descriptor);
        let name = self.intern(name);
        let sig = self.intern(signature);
        let key = (class, name, sig);
        self.natives.insert(key, function);
        let (parameters, ret) = parse_sig(signature);
        let ret = self.intern(ret);
        let args = parameters.iter().map(|value| self.intern(value)).collect();
        let slot = self.classes[cid as usize].methods.len() as u32;
        self.classes[cid as usize].methods.push(Method {
            slot,
            class: cid,
            name,
            sig,
            ret,
            args,
            access_flags: class::ACC_PUBLIC | if instance { 0 } else { ACC_STATIC },
            static_method: !instance,
            dex_idx: 0,
            native_key: Some(key),
            native_decl: false,
            code: None,
        });
        self.dispatch_cache.clear();
        self.classes[cid as usize]
            .dispatch
            .insert((name, sig), slot);
        Ok(())
    }

    pub fn write_out(&mut self, s: &str) {
        let _ = self.out.write_all(s.as_bytes());
        let _ = self.out.flush();
    }
}

/// Parse `(args)ret` into (arg descriptors, return descriptor).
pub fn parse_sig(sig: &str) -> (Vec<&str>, &str) {
    let open = sig.find('(').unwrap_or(0);
    let close = sig.find(')').unwrap_or(sig.len());
    let args = &sig[open + 1..close];
    let ret = &sig[close + 1..];
    let mut out = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let c = args.as_bytes()[i] as char;
        if c == 'L' {
            let end = args[i..].find(';').map(|p| i + p + 1).unwrap_or(args.len());
            out.push(&args[i..end]);
            i = end;
        } else if c == '[' {
            let mut j = i;
            while args.as_bytes()[j] == b'[' {
                j += 1;
            }
            let end = if args.as_bytes()[j] == b'L' {
                args[j..].find(';').map(|p| j + p + 1).unwrap_or(args.len())
            } else {
                j + 1
            };
            out.push(&args[i..end]);
            i = end;
        } else {
            out.push(&args[i..i + 1]);
            i += 1;
        }
    }
    (out, ret)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dex::DexFile;

    #[test]
    fn dispatch_cache_respects_collisions_and_late_registration() {
        let dex = DexFile::parse(&hello_dex()).unwrap();
        let mut vm = Vm::new(vec![dex], Box::new(std::io::sink())).unwrap();
        let class = vm.ensure_class_by_desc("Ljava/lang/Object;").unwrap();
        let key = (vm.intern("fixtureMethod"), vm.intern("()V"));
        for _ in 0..2 {
            vm.register_platform_method(
                "Ljava/lang/Object;",
                "fixtureMethod",
                "()V",
                true,
                |_, _| Ok(JValue::Null),
            )
            .unwrap();
            let expected = vm.hierarchy_slot(class, &key).unwrap();
            assert!(expected.1.is_some());
            assert_eq!(vm.dispatch_slot(class, &key).unwrap(), expected);
            assert_eq!(vm.dispatch_slot(class, &key).unwrap(), expected);
            assert_eq!(
                vm.dispatch_slot(class, &(key.0, key.1 ^ (1 << 30)))
                    .unwrap()
                    .1,
                None
            );
        }
    }

    #[test]
    fn method_ref_preserves_dex_descriptors_on_cold_and_cached_lookups() {
        let dex = Arc::new(DexFile::parse(&crate::test_fixture()).unwrap());
        let mut vm = Vm::new_shared(vec![dex.clone()], Box::new(std::io::sink())).unwrap();
        for (index, method) in dex.methods.iter().enumerate() {
            let proto = dex.protos.at(method.proto as usize);
            let args: Vec<_> = proto
                .params
                .iter()
                .map(|&ty| dex.type_descriptor(ty))
                .collect();
            let ret = dex.type_descriptor(proto.return_type);
            let sig = format!("({}){ret}", args.concat());
            for _ in 0..2 {
                let reference = vm.method_ref(0, index as u32).unwrap();
                assert_eq!(
                    vm.str_of(reference.name),
                    &dex.strings[method.name as usize]
                );
                assert_eq!(
                    vm.str_of(reference.class_desc),
                    dex.type_descriptor(method.class)
                );
                assert_eq!(vm.str_of(reference.sig), sig);
                assert_eq!(vm.str_of(reference.ret), ret);
                assert!(reference
                    .args
                    .iter()
                    .map(|&id| vm.str_of(id))
                    .eq(args.iter().copied()));
            }
        }
        let past_end = dex.methods.len() as u32;
        assert!(
            matches!(vm.method_ref(0, past_end), Err(JvmError::Resolution(message)) if message == format!("bad method idx {past_end}"))
        );
    }

    #[test]
    fn array_assignability_uses_component_descriptors_without_dex_type_ids() {
        let mut dex = DexFile::parse(&hello_dex()).unwrap();
        assert!(dex.type_id_of("[B").is_none());
        let nested_bytes = dex.types.len() as u32;
        dex.types.push(dex.strings.len() as u32);
        dex.strings.push("[[B".into());

        let mut vm = Vm::new(vec![dex], Box::new(std::io::sink())).unwrap();
        let byte_rows = vm.ensure_class_by_type(0, nested_bytes).unwrap();
        assert_eq!(byte_rows, vm.ensure_class_by_desc("[[B").unwrap());

        for (from, to, expected) in [
            ("[[B", "[Ljava/lang/Object;", true),
            ("[[B", "[Ljava/lang/Cloneable;", true),
            ("[[B", "[Ljava/io/Serializable;", true),
            ("[B", "Ljava/lang/Object;", true),
            ("[B", "[Ljava/lang/Object;", false),
            ("[[B", "[[Ljava/lang/Object;", false),
            ("[[B", "[[I", false),
            ("[[Ljava/lang/String;", "[[Ljava/lang/Object;", true),
            ("[Ljava/lang/Object;", "[[B", false),
        ] {
            let source = vm.ensure_class_by_desc(from).unwrap();
            let target = vm.ensure_class_by_desc(to).unwrap();
            assert_eq!(
                vm.is_assignable(source, target).unwrap(),
                expected,
                "{from} -> {to}"
            );
        }
    }

    #[cfg(feature = "java")]
    #[test]
    fn iv_parameter_spec_is_an_algorithm_parameter_not_a_key() {
        let dex = DexFile::parse(&hello_dex()).unwrap();
        let mut vm = Vm::new(vec![dex], Box::new(std::io::sink())).unwrap();
        let iv = vm
            .ensure_class_by_desc("Ljavax/crypto/spec/IvParameterSpec;")
            .unwrap();
        let spec = vm
            .ensure_class_by_desc("Ljava/security/spec/AlgorithmParameterSpec;")
            .unwrap();
        let key = vm.ensure_class_by_desc("Ljava/security/Key;").unwrap();
        assert!(vm.is_assignable(iv, spec).unwrap());
        assert!(!vm.is_assignable(iv, key).unwrap());
    }

    #[cfg(feature = "java")]
    #[test]
    fn host_shims_support_platform_casts_used_by_package_code() {
        let dex = DexFile::parse(&hello_dex()).unwrap();
        let mut vm = Vm::new(vec![dex], Box::new(std::io::sink())).unwrap();
        for (from, to) in [
            ("Ljava/io/FileOutputStream;", "Ljava/io/OutputStream;"),
            ("Ljava/io/FileOutputStream;", "Ljava/io/Closeable;"),
            ("Ljava/util/zip/GZIPInputStream;", "Ljava/io/InputStream;"),
            ("Ljava/util/zip/ZipInputStream;", "Ljava/io/Closeable;"),
            ("Ljava/net/ServerSocket;", "Ljava/io/Closeable;"),
            (
                "Ljavax/crypto/spec/PBEKeySpec;",
                "Ljava/security/spec/KeySpec;",
            ),
            (
                "Ljava/security/spec/X509EncodedKeySpec;",
                "Ljava/security/spec/KeySpec;",
            ),
            #[cfg(feature = "android")]
            ("Landroid/util/JsonReader;", "Ljava/io/Closeable;"),
            #[cfg(feature = "android")]
            ("Landroid/text/SpannableString;", "Ljava/lang/CharSequence;"),
            #[cfg(feature = "okhttp")]
            ("Lokio/Buffer;", "Lokio/BufferedSink;"),
        ] {
            let source = vm.ensure_class_by_desc(from).unwrap();
            let target = vm.ensure_class_by_desc(to).unwrap();
            assert!(vm.is_assignable(source, target).unwrap(), "{from} -> {to}");
        }
    }

    #[cfg(feature = "java")]
    #[test]
    fn built_in_native_dispatch_is_lazy_and_respects_host_overrides() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let descriptor = "Ljava/lang/Math;";
        let key = (vm.intern(descriptor), vm.intern("abs"), vm.intern("(I)I"));
        assert!(vm.natives.is_empty());
        assert_eq!(
            vm.invoke_static(descriptor, "abs", "(I)I", vec![JValue::Int(-7)])
                .unwrap(),
            JValue::Int(7)
        );
        assert!(vm.natives.contains_key(&key));
        vm.register_native(NativeEntry {
            class: descriptor,
            name: "abs",
            sig: "(I)I",
            instance: false,
            f: |_, _| Ok(JValue::Int(42)),
        })
        .unwrap();
        assert_eq!(
            vm.invoke_static(descriptor, "abs", "(I)I", vec![JValue::Int(-7)])
                .unwrap(),
            JValue::Int(42)
        );
    }

    #[test]
    fn repeated_gc_keeps_class_objects_and_does_not_duplicate_free_slots() {
        let dex = DexFile::parse(&hello_dex()).unwrap();
        let mut vm = Vm::new(vec![dex], Box::new(Vec::new())).unwrap();
        let cid = vm.ensure_class_by_desc("Ljava/lang/Object;").unwrap();
        let class = vm.class_obj(cid).unwrap();
        let dead = vm.alloc_instance(cid).unwrap();
        assert!(vm.gc(&[]) > 0);
        assert_eq!(vm.gc(&[]), 0);
        assert_eq!(vm.class_obj(cid).unwrap(), class);
        let first = vm.alloc_instance(cid).unwrap();
        let second = vm.alloc_instance(cid).unwrap();
        assert_ne!(first, second);
        assert!(vm.arena.is_allocated(first));
        assert!(vm.arena.is_allocated(second));
        assert_eq!(first, dead);
    }

    fn uleb(d: &mut Vec<u8>, mut v: u32) {
        loop {
            let mut b = (v & 0x7f) as u8;
            v >>= 7;
            if v != 0 {
                b |= 0x80;
            }
            d.push(b);
            if v == 0 {
                break;
            }
        }
    }

    fn pad4(d: &mut Vec<u8>) {
        while !d.len().is_multiple_of(4) {
            d.push(0);
        }
    }

    // Hand-assembled dex containing:
    //   class LHello; : Ljava/lang/Object;
    //     static int f(int a, int b) { return a + b; }  // add-int, return
    //     static int g() { return f(1, 2); }            // const/16, invoke-static, return
    fn hello_dex() -> Vec<u8> {
        let mut d = Vec::new();
        let push4 = |d: &mut Vec<u8>, v: u32| d.extend_from_slice(&v.to_le_bytes());

        // header placeholder: 20 u32 fields, remember their offsets for patching
        d.extend_from_slice(b"dex\n035\0");
        d.extend_from_slice(&[0u8; 4]); // checksum
        d.extend_from_slice(&[0u8; 20]); // signature
        let mut hdr = Vec::new();
        for _ in 0..20 {
            hdr.push(d.len());
            push4(&mut d, 0);
        }
        assert_eq!(d.len(), 0x70);

        // string_data
        let strings: [&[u8]; 6] = [b"LHello;", b"Ljava/lang/Object;", b"f", b"g", b"I", b"II"];
        let mut str_off = [0u32; 6];
        for (i, s) in strings.iter().enumerate() {
            str_off[i] = d.len() as u32;
            uleb(&mut d, s.len() as u32);
            d.extend_from_slice(s);
            d.push(0);
        }
        let string_data_off = str_off[0];

        // string_ids
        pad4(&mut d);
        let string_ids_off = d.len() as u32;
        for o in str_off {
            push4(&mut d, o);
        }

        // type_ids: 0 = LHello;, 1 = Ljava/lang/Object;, 2 = I
        let type_ids_off = d.len() as u32;
        push4(&mut d, 0);
        push4(&mut d, 1);
        push4(&mut d, 4); // "I"

        // type_list: params (I, I)
        let type_list_off = d.len() as u32;
        push4(&mut d, 2);
        d.extend_from_slice(&2u16.to_le_bytes());
        d.extend_from_slice(&2u16.to_le_bytes());
        pad4(&mut d);

        // proto_ids: p0 = (II)I, p1 = ()I
        let proto_ids_off = d.len() as u32;
        push4(&mut d, 5); // shorty "II"
        push4(&mut d, 2); // return "I"
        push4(&mut d, type_list_off);
        push4(&mut d, 4); // shorty "I"
        push4(&mut d, 2); // return "I"
        push4(&mut d, 0); // no params

        // method_ids: m0 = LHello;.f(II)I, m1 = LHello;.g()I
        let method_ids_off = d.len() as u32;
        push4(&mut d, 0); // class 0, proto 0
        push4(&mut d, 2); // name "f"
        push4(&mut d, 1u32 << 16); // class 0, proto 1
        push4(&mut d, 3); // name "g"

        // class_defs: one class
        let class_defs_off = d.len() as u32;
        push4(&mut d, 0); // class_idx
        push4(&mut d, 0x1); // access_flags: public
        push4(&mut d, 1); // superclass_idx = Ljava/lang/Object;
        push4(&mut d, 0); // interfaces_off
        push4(&mut d, u32::MAX); // source_file_idx
        push4(&mut d, 0); // annotations_off
        let class_data_off_pos = d.len();
        push4(&mut d, 0); // class_data_off (patched)
        push4(&mut d, 0); // static_values_off

        // code_item f: add-int v0,v0,v1; return v0
        let code_f_off = d.len() as u32;
        d.extend_from_slice(&2u16.to_le_bytes()); // registers
        d.extend_from_slice(&2u16.to_le_bytes()); // ins
        d.extend_from_slice(&0u16.to_le_bytes()); // outs
        d.extend_from_slice(&0u16.to_le_bytes()); // tries
        push4(&mut d, 0); // debug_info_off
        push4(&mut d, 3); // insns_size
        d.extend_from_slice(&0x0090u16.to_le_bytes()); // add-int v0,v0,v1
        d.extend_from_slice(&0x0100u16.to_le_bytes());
        d.extend_from_slice(&0x000fu16.to_le_bytes()); // return v0

        // code_item g: const/16 v0,#1; const/16 v1,#2;
        //               invoke-static {v0,v1} m0; move-result v0; return v0
        pad4(&mut d);
        let code_g_off = d.len() as u32;
        d.extend_from_slice(&2u16.to_le_bytes()); // registers
        d.extend_from_slice(&0u16.to_le_bytes()); // ins
        d.extend_from_slice(&2u16.to_le_bytes()); // outs
        d.extend_from_slice(&0u16.to_le_bytes()); // tries
        push4(&mut d, 0); // debug_info_off
        push4(&mut d, 9); // insns_size
        d.extend_from_slice(&0x0013u16.to_le_bytes()); // const/16 v0, #1
        d.extend_from_slice(&0x0001u16.to_le_bytes());
        d.extend_from_slice(&0x0113u16.to_le_bytes()); // const/16 v1, #2
        d.extend_from_slice(&0x0002u16.to_le_bytes());
        d.extend_from_slice(&0x1271u16.to_le_bytes()); // invoke-static {v0,v1}, m0 (A=2)
        d.extend_from_slice(&0x0000u16.to_le_bytes()); // BBBB=m0
        d.extend_from_slice(&0x0010u16.to_le_bytes()); // C=0, D=1
        d.extend_from_slice(&0x000au16.to_le_bytes()); // move-result v0
        d.extend_from_slice(&0x000fu16.to_le_bytes()); // return v0

        // class_data: 2 direct (static) methods
        pad4(&mut d);
        let class_data_off = d.len() as u32;
        uleb(&mut d, 0); // static_fields
        uleb(&mut d, 0); // instance_fields
        uleb(&mut d, 2); // direct_methods
        uleb(&mut d, 0); // virtual_methods
        uleb(&mut d, 0); // m0 idx diff
        uleb(&mut d, 0x8); // access_flags: static
        uleb(&mut d, code_f_off);
        uleb(&mut d, 1); // m1 idx diff
        uleb(&mut d, 0x8); // access_flags: static
        uleb(&mut d, code_g_off);

        // map_list
        pad4(&mut d);
        let map_off = d.len() as u32;
        let map_entries: [(u16, u32, u32); 10] = [
            (0x0000, 1, 0), // header
            (0x0001, 6, string_ids_off),
            (0x0002, 2, type_ids_off),
            (0x0003, 2, proto_ids_off),
            (0x0005, 2, method_ids_off),
            (0x0006, 1, class_defs_off),
            (0x1000, 1, map_off),
            (0x1001, 1, type_list_off),
            (0x2001, 2, code_f_off),
            (0x2002, 6, string_data_off),
        ];
        push4(&mut d, map_entries.len() as u32);
        for (ty, size, off) in map_entries {
            push4(&mut d, u32::from(ty));
            push4(&mut d, size);
            push4(&mut d, off);
        }

        // patch header
        let file_size = d.len() as u32;
        let patch = |d: &mut Vec<u8>, off: usize, v: u32| {
            d[off..off + 4].copy_from_slice(&v.to_le_bytes());
        };
        let mut it = hdr.into_iter();
        let mut f = |d: &mut Vec<u8>, v: u32| patch(d, it.next().unwrap(), v);
        f(&mut d, file_size); // file_size
        f(&mut d, 0x70); // header_size
        f(&mut d, 0x1234_5678); // endian
        f(&mut d, 0); // link_size
        f(&mut d, 0); // link_off
        f(&mut d, map_off);
        f(&mut d, 6); // string_ids_size
        f(&mut d, string_ids_off);
        f(&mut d, 2); // type_ids_size
        f(&mut d, type_ids_off);
        f(&mut d, 2); // proto_ids_size
        f(&mut d, proto_ids_off);
        f(&mut d, 0); // field_ids_size
        f(&mut d, 0); // field_ids_off
        f(&mut d, 2); // method_ids_size
        f(&mut d, method_ids_off);
        f(&mut d, 1); // class_defs_size
        f(&mut d, class_defs_off);
        f(&mut d, 0); // data_size
        f(&mut d, 0); // data_off
        patch(&mut d, class_data_off_pos, class_data_off);
        d
    }

    #[test]
    fn trace_source_uses_the_defining_dex_and_handles_stripped_metadata() {
        for (index, expected) in [(2, Some("f")), (u32::MAX, None), (99, None)] {
            let mut dex = DexFile::parse(&hello_dex()).unwrap();
            dex.classes[0].source_file_idx = index;
            let vm = Vm::new(vec![dex], Box::new(Vec::new())).unwrap();
            assert_eq!(vm.class_source_file("LHello;"), expected);
            assert_eq!(vm.class_source_file("LUnknown;"), None);
        }
    }

    #[test]
    fn runs_hello_dex() {
        let dex = DexFile::parse(&hello_dex()).expect("parse dex");
        let mut vm = Vm::new(vec![dex], Box::new(Vec::new())).expect("vm");
        let cid = vm.ensure_class_by_desc("LHello;").expect("load LHello;");
        let f_slot = vm.classes[cid as usize]
            .methods
            .iter()
            .position(|m| vm.str_of(m.name) == "f")
            .expect("method f") as u32;
        let r = interpret::run(&mut vm, cid, f_slot, vec![JValue::Int(2), JValue::Int(3)])
            .expect("run f");
        assert_eq!(r, JValue::Int(5));
        let g_slot = vm.classes[cid as usize]
            .methods
            .iter()
            .position(|m| vm.str_of(m.name) == "g")
            .expect("method g") as u32;
        let r = interpret::run(&mut vm, cid, g_slot, vec![]).expect("run g");
        assert_eq!(r, JValue::Int(3));
    }

    // Hand-assembled dex containing just class LHello; whose only method
    // `static int g()` is declared `native` (access_flags 0x100 | 0x8) with
    // no code item.
    fn native_dex() -> Vec<u8> {
        let mut d = Vec::new();
        let push4 = |d: &mut Vec<u8>, v: u32| d.extend_from_slice(&v.to_le_bytes());
        d.extend_from_slice(b"dex\n035\0");
        d.extend_from_slice(&[0u8; 4]);
        d.extend_from_slice(&[0u8; 20]);
        let mut hdr = Vec::new();
        for _ in 0..20 {
            hdr.push(d.len());
            push4(&mut d, 0);
        }
        assert_eq!(d.len(), 0x70);

        let strings: [&[u8]; 4] = [b"LHello;", b"Ljava/lang/Object;", b"g", b"I"];
        let mut str_off = [0u32; 4];
        for (i, s) in strings.iter().enumerate() {
            str_off[i] = d.len() as u32;
            uleb(&mut d, s.len() as u32);
            d.extend_from_slice(s);
            d.push(0);
        }
        let string_data_off = str_off[0];

        pad4(&mut d);
        let string_ids_off = d.len() as u32;
        for o in str_off {
            push4(&mut d, o);
        }

        let type_ids_off = d.len() as u32;
        push4(&mut d, 0); // "LHello;"
        push4(&mut d, 1); // "Ljava/lang/Object;"
        push4(&mut d, 3); // "I"

        let proto_ids_off = d.len() as u32;
        push4(&mut d, 3); // shorty "I"
        push4(&mut d, 2); // return "I"
        push4(&mut d, 0); // no params

        let method_ids_off = d.len() as u32;
        push4(&mut d, 0); // class 0, proto 0
        push4(&mut d, 2); // name "g"

        let class_defs_off = d.len() as u32;
        push4(&mut d, 0); // class_idx
        push4(&mut d, 0x1); // access_flags: public
        push4(&mut d, 1); // superclass_idx
        push4(&mut d, 0); // interfaces_off
        push4(&mut d, u32::MAX); // source_file_idx
        push4(&mut d, 0); // annotations_off
        let class_data_off_pos = d.len();
        push4(&mut d, 0); // class_data_off (patched)
        push4(&mut d, 0); // static_values_off

        // class_data: 1 direct (static) native method, no code
        pad4(&mut d);
        let class_data_off = d.len() as u32;
        uleb(&mut d, 0); // static_fields
        uleb(&mut d, 0); // instance_fields
        uleb(&mut d, 1); // direct_methods
        uleb(&mut d, 0); // virtual_methods
        uleb(&mut d, 0); // m0 idx diff
        uleb(&mut d, 0x108); // access_flags: static | native
        uleb(&mut d, 0); // code_off = 0 (native: no code item)

        pad4(&mut d);
        let map_off = d.len() as u32;
        let map_entries: [(u16, u32, u32); 8] = [
            (0x0000, 1, 0), // header
            (0x0001, 4, string_ids_off),
            (0x0002, 3, type_ids_off),
            (0x0003, 1, proto_ids_off),
            (0x0005, 1, method_ids_off),
            (0x0006, 1, class_defs_off),
            (0x1000, 1, map_off),
            (0x2002, 4, string_data_off),
        ];
        push4(&mut d, map_entries.len() as u32);
        for (ty, size, off) in map_entries {
            push4(&mut d, u32::from(ty));
            push4(&mut d, size);
            push4(&mut d, off);
        }

        let file_size = d.len() as u32;
        let patch = |d: &mut Vec<u8>, off: usize, v: u32| {
            d[off..off + 4].copy_from_slice(&v.to_le_bytes());
        };
        let mut it = hdr.into_iter();
        let mut f = |d: &mut Vec<u8>, v: u32| patch(d, it.next().unwrap(), v);
        f(&mut d, file_size); // file_size
        f(&mut d, 0x70); // header_size
        f(&mut d, 0x1234_5678); // endian
        f(&mut d, 0); // link_size
        f(&mut d, 0); // link_off
        f(&mut d, map_off);
        f(&mut d, 4); // string_ids_size
        f(&mut d, string_ids_off);
        f(&mut d, 3); // type_ids_size
        f(&mut d, type_ids_off);
        f(&mut d, 1); // proto_ids_size
        f(&mut d, proto_ids_off);
        f(&mut d, 0); // field_ids_size
        f(&mut d, 0); // field_ids_off
        f(&mut d, 1); // method_ids_size
        f(&mut d, method_ids_off);
        f(&mut d, 1); // class_defs_size
        f(&mut d, class_defs_off);
        f(&mut d, 0); // data_size
        f(&mut d, 0); // data_off
        patch(&mut d, class_data_off_pos, class_data_off);
        d
    }

    #[test]
    fn native_method_reports_missing_jni_bridge() {
        let dex = DexFile::parse(&native_dex()).expect("parse dex");
        let mut vm = Vm::new(vec![dex], Box::new(Vec::new())).expect("vm");
        let cid = vm.ensure_class_by_desc("LHello;").expect("load LHello;");
        let g_slot = vm.classes[cid as usize]
            .methods
            .iter()
            .position(|m| vm.str_of(m.name) == "g")
            .expect("method g") as u32;
        assert!(vm.classes[cid as usize].methods[g_slot as usize].native_decl);
        let reference = vm.method_ref(0, 0).unwrap();
        let linkage = vm.ensure_class_by_desc("Ljava/lang/LinkageError;").unwrap();
        let missing = vm
            .ensure_class_by_desc("Ljava/lang/UnsatisfiedLinkError;")
            .unwrap();
        for err in [
            interpret::run(&mut vm, cid, g_slot, vec![]).unwrap_err(),
            vm.resolve_target(InvokeKind::Static, &reference, None, cid)
                .err()
                .unwrap(),
        ] {
            let JvmError::Uncaught(id) = err else {
                panic!("unexpected error: {err}")
            };
            assert_eq!(vm.arena.get(id).unwrap().class, missing);
            assert!(vm.is_assignable(missing, linkage).unwrap());
            assert!(matches!(vm.payload_of(JValue::Obj(id)),
                Some(Native::Throwable { message: Some(message), .. })
                    if message.contains("has no JNI bridge")));
        }
    }
}
