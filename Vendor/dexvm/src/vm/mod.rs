//! The VM: class loading/resolution, the object arena, strings, exceptions.
pub mod browser;
pub mod execution;
pub mod scheduler;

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
mod diagnostics;
mod injekt;
mod invocation;
mod native_registry;
pub mod object;
mod throwables;
mod unicode_scripts;
pub mod value;

use std::cell::OnceCell;
use std::collections::{HashMap, VecDeque};
use std::io::Write;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use class::{Class, Method, ShimValue, ACC_NATIVE, ACC_STATIC, SHIM_CLASSES};
use error::JvmError;
use object::{Arena, ClassOrPrim, Native, PreferenceValue};
use value::{default_of, JValue};

use crate::dex::insn::InvokeKind;
use crate::dex::{CodeItem, DexFile, EncodedValue};
use crate::manifest::{ManifestError, ResourceTable};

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
    /// Eager prefix of the program, followed by stable deferred SDK slots. Ids in dex tables (strings,
    /// types, methods, fields) are relative to the file that defines the
    /// referencing class; the class namespace is shared across dexes with
    /// earlier files winning on duplicates.
    pub dexes: Vec<Arc<DexFile>>,
    deferred_libraries: Option<Arc<crate::dex::DeferredLibraries>>,
    pub(crate) application_dex_count: usize,
    /// Non-DEX entries retained from the application and library APKs.
    /// These are package resources, not guest filesystem paths.
    pub(crate) resources: Arc<crate::archive::ArchiveResources>,
    resource_table: OnceCell<Rc<ResourceTable>>,
    pub intern: Vec<Arc<str>>,
    pub intern_map: HashMap<Arc<str>, u32>,
    pub classes: Vec<Class>,
    // Direct-mapped, VM-local cache of positive class hierarchy hits only.
    dispatch_cache: Vec<Option<DispatchHit>>,
    /// Generated proxy class -> ordered interface hierarchy, scoped to this VM.
    proxy_interfaces: HashMap<u32, Vec<u32>>,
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
    native_overrides: Vec<(u32, u32, u32)>,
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
    pub(crate) private_tree_open: bool,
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

    /// Reuse a small decoded table in this VM; transient read errors are not cached.
    pub fn resource_table(&self) -> Result<Option<Rc<ResourceTable>>, ManifestError> {
        if let Some(table) = self.resource_table.get() {
            return Ok(Some(table.clone()));
        }
        let Some(bytes) = self
            .read_resource("resources.arsc")
            .map_err(|error| ManifestError::Parse(error.to_string()))?
        else {
            return Ok(None);
        };
        let table = Rc::new(ResourceTable::parse(&bytes)?);
        if table.cache_weight() <= 256 * 1024 {
            let _ = self.resource_table.set(table.clone());
        }
        Ok(Some(table))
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
        Self::new_with_libraries(dexes, None, out)
    }

    pub(crate) fn new_with_libraries(
        dexes: Vec<Arc<DexFile>>,
        deferred_libraries: Option<Arc<crate::dex::DeferredLibraries>>,
        out: Box<dyn Write>,
    ) -> Result<Vm, JvmError> {
        let mut vm = Self::shell(dexes, out);
        vm.deferred_libraries = deferred_libraries;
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
            deferred_libraries: None,
            dexes,
            resources: Arc::default(),
            resource_table: OnceCell::new(),
            intern: Vec::new(),
            intern_map: HashMap::new(),
            classes: Vec::new(),
            dispatch_cache: Vec::new(),
            proxy_interfaces: HashMap::new(),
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
            private_tree_open: false,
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
            native_overrides: Vec::new(),
            perms: crate::permission::Permissions::new(),
        }
    }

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
#[path = "tests.rs"]
mod tests;
