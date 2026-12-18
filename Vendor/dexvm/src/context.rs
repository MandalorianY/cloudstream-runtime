//! Embeddable runtime API: a QuickJS/d4rt-style [`Context`] that owns a
//! loaded extension dex (from a raw `.dex` or an `.apk`/`.zip` container)
//! plus its sandbox permissions and host API registrations.
//!
//! By default a context denies every host capability ([`SandboxOptions`]
//! is deny-first, like `d4rt_rs::SandboxOptions` and Deno's `--allow-*`).

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use crate::archive::ArchiveResources;
use crate::dex::DexFile;
use crate::manifest::{AppManifest, ManifestError, ResourceTable};
use crate::permission::{FilesystemPermission, NetworkPermission, Permission, ProcessPermission};
use crate::vm::error::JvmError;
pub use crate::vm::object::PreferenceValue as SettingValue;
use crate::vm::object::{Native, PreferenceValue};
use crate::vm::value::JValue;
use crate::vm::{interpret, NativeEntry};
use crate::Vm;

mod preferences;
mod program;
pub use preferences::SettingDefinition;
pub use program::PreparedProgram;
/// Errors produced while constructing a [`Context`] from bytes or a file.
#[derive(Debug)]
pub enum ContextError {
    /// The container is not a valid zip/apk (or no `classes*.dex` entry).
    BadArchive(String),
    /// The dex container failed to parse.
    Dex(String),
    /// The virtual machine failed to boot.
    Jvm(JvmError),
    /// Reading the input file failed.
    Io(std::io::Error),
}

impl std::fmt::Display for ContextError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ContextError::BadArchive(m) => write!(f, "bad archive: {m}"),
            ContextError::Dex(m) => write!(f, "dex error: {m}"),
            ContextError::Jvm(e) => write!(f, "vm error: {e}"),
            ContextError::Io(e) => write!(f, "io error: {e}"),
        }
    }
}

impl std::error::Error for ContextError {}

impl From<JvmError> for ContextError {
    fn from(e: JvmError) -> Self {
        ContextError::Jvm(e)
    }
}

/// One-shot sandbox configuration, modeled after `d4rt_rs::SandboxOptions`.
/// `Default` grants nothing.
#[derive(Default, Clone, Debug)]
pub struct SandboxOptions {
    /// Network capability; `None` denies all network access.
    pub network: Option<NetworkPermission>,
    /// Filesystem capability; `None` denies all filesystem access.
    pub filesystem: Option<FilesystemPermission>,
    /// Process capability; `None` denies running any command.
    pub process: Option<ProcessPermission>,
    /// Host environment variable reads.
    pub env: bool,
}

impl SandboxOptions {
    /// Grants every capability (dev-tool behavior).
    pub fn allow_all() -> Self {
        SandboxOptions {
            network: Some(NetworkPermission::Any),
            filesystem: Some(FilesystemPermission::Any),
            process: Some(ProcessPermission::Any),
            env: true,
        }
    }
}

/// An independent DEX runtime: the loaded extension, its sandbox grants and
/// the host API surface. Roughly the equivalent of a QuickJS `Context` or a
/// `d4rt_rs::Context`. Each context owns its own VM state, so nothing leaks
/// between contexts.
pub struct Context {
    vm: Vm,
    /// The instance created by the most recent instance-method call, so
    /// `invoke` can dispatch further methods on it (like
    /// `d4rt_rs::Context::invoke` after `execute`).
    last_instance: Option<u32>,
}

impl Context {
    /// Loads a dex from raw bytes: either a plain `.dex` file or an
    /// `.apk`/`.zip` container (every `classes*.dex` entry, i.e. multidex).
    /// All capabilities are denied by default.
    pub fn new(data: &[u8]) -> Result<Context, ContextError> {
        Context::new_with(data, SandboxOptions::default())
    }

    /// Loads a dex with the given sandbox grants pre-applied.
    pub fn new_with(data: &[u8], options: SandboxOptions) -> Result<Context, ContextError> {
        Context::new_with_libraries(data, &[], options)
    }

    /// Loads an application DEX/APK plus additional DEX/APK libraries.
    ///
    /// Application classes have precedence, followed by libraries in the
    /// supplied order. This acts as a boot classpath for pure Java/Kotlin
    /// dependencies such as jsoup or kotlinx.serialization: their real DEX
    /// bytecode can run in the VM while host shims remain responsible only
    /// for platform operations.
    pub fn new_with_libraries(
        data: &[u8],
        libraries: &[&[u8]],
        options: SandboxOptions,
    ) -> Result<Context, ContextError> {
        let program = PreparedProgram::load(data, libraries)?;
        Self::from_prepared(&program, options)
    }

    pub fn from_prepared(
        program: &PreparedProgram,
        options: SandboxOptions,
    ) -> Result<Context, ContextError> {
        let mut vm = Vm::new_shared(program.dexes.clone(), Box::new(std::io::sink()))?;
        vm.application_dex_count = program.application_dex_count;
        vm.resources = program.resources.clone();
        if let Some(p) = options.network {
            vm.perms.grant(Permission::Network(p));
        }
        if let Some(p) = options.filesystem {
            vm.perms.grant(Permission::Filesystem(p));
        }
        if let Some(p) = options.process {
            vm.perms.grant(Permission::Process(p));
        }
        if options.env {
            vm.perms.grant(Permission::Env);
        }
        Ok(Context {
            vm,
            last_instance: None,
        })
    }

    /// Opens a `.dex` or `.apk` file from disk.
    pub fn open(path: &str) -> Result<Context, ContextError> {
        let data = std::fs::read(path).map_err(ContextError::Io)?;
        Context::new(&data)
    }
}

impl Context {
    #[cfg(feature = "quickjs")]
    pub fn install_native_rhino(&mut self) -> Result<(), JvmError> {
        self.vm.install_native_rhino()
    }

    /// Grants a capability to this context. Matches `d4rt_rs`'s
    /// `Context::grant`. By default nothing is granted: host APIs that
    /// check permissions throw until explicitly allowed.
    pub fn grant(&mut self, p: Permission) {
        self.vm.perms.grant(p);
    }

    /// Withdraws every grant that covers this permission. This includes a
    /// broader grant such as `Any`, so the revoked capability is actually
    /// denied afterwards.
    pub fn revoke(&mut self, p: &Permission) {
        self.vm.perms.revoke(p);
    }

    /// Resolves an arena object id to its string payload, if the object is a
    /// java String (used e.g. to read a preference's `default_value`).
    pub fn string_of(&mut self, id: u32) -> Option<String> {
        match self
            .vm()
            .arena
            .objects
            .get(id as usize)
            .and_then(|o| o.native.as_ref())
        {
            Some(Native::Str(s)) => Some(s.clone()),
            _ => None,
        }
    }

    /// Parsed `AndroidManifest.xml` metadata: package id, app name, icon
    /// resource id and sdk levels of the loaded APK. Fails with
    /// [`ManifestError::Missing`] for plain dex input.
    pub fn manifest(&mut self) -> Result<AppManifest, ManifestError> {
        let bytes = self
            .vm()
            .read_resource("AndroidManifest.xml")
            .map_err(|error| ManifestError::Parse(error.to_string()))?
            .ok_or_else(|| ManifestError::Missing("AndroidManifest.xml".into()))?;
        let table = self
            .vm()
            .read_resource("resources.arsc")
            .map_err(|error| ManifestError::Parse(error.to_string()))?
            .map(|bytes| ResourceTable::parse(&bytes))
            .transpose()?;
        crate::manifest::parse_manifest(&bytes, table.as_ref())
    }

    /// Maps a resource id to its APK entry path via `resources.arsc`, e.g.
    /// the icon `0x7f010000` → `res/9w.png` in obfuscated builds.
    pub fn resource_path(&mut self, resource_id: u32) -> Option<String> {
        let table = ResourceTable::parse(&self.resource_bytes("resources.arsc")?).ok()?;
        table.path(resource_id)
    }

    /// Maps a resource id to its string value via `resources.arsc`, e.g. a
    /// `@string/app_name` label.
    pub fn resource_string(&mut self, resource_id: u32) -> Option<String> {
        let table = ResourceTable::parse(&self.resource_bytes("resources.arsc")?).ok()?;
        table.string(resource_id)
    }

    /// The raw bytes of an APK entry (e.g. an icon path from
    /// [`Context::resource_path`]).
    pub fn resource_bytes(&mut self, path: &str) -> Option<Vec<u8>> {
        self.vm().read_resource(path).ok().flatten()
    }

    /// The decoded icon of the loaded APK: resolves the manifest
    /// `android:icon` through the resource table and returns the PNG bytes.
    pub fn icon_bytes(&mut self) -> Option<Vec<u8>> {
        let id = self.manifest().ok()?.icon_resource_id?;
        let path = self.resource_path(id)?;
        self.resource_bytes(&path)
    }

    /// Grants scoped access to the package-private directory chosen by the host.
    pub fn set_private_files_directory(&mut self, root: &str) -> Result<(), JvmError> {
        let path = Path::new(root);
        if !path.is_absolute() || path.parent().and_then(Path::parent).is_none() {
            return Err(JvmError::Fatal(
                "invalid extension private files directory".into(),
            ));
        }
        let root = crate::permission::resolved_path(root);
        if root.parent().and_then(Path::parent).is_none() {
            return Err(JvmError::Fatal(
                "invalid extension private files directory".into(),
            ));
        }
        let root = root
            .to_str()
            .ok_or_else(|| JvmError::Fatal("invalid private files path".into()))?;
        if let Some(previous) = self.vm.private_files_root.as_deref() {
            self.revoke(&Permission::Filesystem(FilesystemPermission::Path(
                previous.to_owned(),
            )));
        }
        self.grant(Permission::Filesystem(FilesystemPermission::Path(
            root.into(),
        )));
        self.vm.private_files_root = Some(root.into());
        Ok(())
    }

    /// Does the current grant set cover `p`?
    pub fn has_permission(&self, p: &Permission) -> bool {
        self.vm.perms.has(p)
    }

    /// Registers a host API: a native method for the shim class `e.class`,
    /// callable from dex code. The class is loaded on demand with this
    /// native (plus any statically registered ones). Natives may consult
    /// [`Vm::has_permission`]/[`Vm::check_permission`] through
    /// [`Context::vm`].
    pub fn register_native(&mut self, e: NativeEntry) -> Result<(), JvmError> {
        self.vm.register_native(e)
    }

    /// Convenience for [`Context::register_native`] over a whole table.
    pub fn register_natives(&mut self, tables: &[&'static [NativeEntry]]) -> Result<(), JvmError> {
        for t in tables {
            for e in t.iter() {
                self.register_native(*e)?;
            }
        }
        Ok(())
    }

    /// Collects the heap: reclaims every object unreachable from the roots
    /// (DEX string constants, class statics, monitor keys, and the
    /// instance retained by the last call). Object handles never move; the
    /// reclaimed slots are reused by later allocations. Returns the number
    /// of objects freed. Also called automatically before each top-level
    /// [`Context::call`]/[`Context::invoke`].
    pub fn gc(&mut self) -> usize {
        let last = self.last_instance.unwrap_or(u32::MAX);
        self.vm.gc(&[last])
    }

    /// Calls a method (by dex name) on `class` with the given arguments.
    /// Instance methods get a fresh instance unless one was already created
    /// by a previous call (see [`Context::invoke`]).
    ///
    /// This is a *top-level* call: when the VM is idle the heap is collected
    /// first (see [`Context::gc`]), so objects created by earlier calls are
    /// reclaimed unless reachable from class statics or the last retained
    /// instance. JValues returned by a call must not be kept across later
    /// top-level calls unless they were stored where the collector can see
    /// them (a static field, or returned as part of [`Context::invoke`]).
    pub fn call(&mut self, class: &str, method: &str, args: &[JValue]) -> Result<JValue, JvmError> {
        let class = if class.ends_with(';') {
            class.to_string()
        } else {
            format!("{class};")
        };
        let cid = self.vm.ensure_class_by_desc(&class)?;
        let slot = self.vm.classes[cid as usize]
            .methods
            .iter()
            .position(|m| self.vm.str_of(m.name) == method)
            .ok_or_else(|| JvmError::Resolution(format!("no method {method} in {class}")))?;
        let is_static = self.vm.classes[cid as usize].methods[slot].static_method;
        if self.vm.frames.is_empty() {
            let mut roots = vec![self.last_instance.unwrap_or(u32::MAX)];
            roots.extend(args.iter().filter_map(|value| match value {
                JValue::Obj(id) => Some(*id),
                _ => None,
            }));
            self.vm.gc(&roots);
        }
        let mut call_args = Vec::with_capacity(args.len() + 1);
        if !is_static {
            let obj = match self.last_instance {
                Some(o)
                    if self.vm.classes[self.vm.arena.objects[o as usize].class as usize]
                        .descriptor
                        == self.vm.intern(&class) =>
                {
                    o
                }
                _ => self.vm.alloc_instance(cid)?,
            };
            call_args.push(JValue::Obj(obj));
            self.last_instance = Some(obj);
        }
        call_args.extend_from_slice(args);
        let v = interpret::run(&mut self.vm, cid, slot as u32, call_args)?;
        Ok(v)
    }

    /// Dispatches `method` on the object returned by the most recent
    /// [`Context::call`], mirroring `d4rt_rs::Context::invoke`.
    pub fn invoke(&mut self, method: &str, args: &[JValue]) -> Result<JValue, JvmError> {
        let obj = self.last_instance.ok_or_else(|| {
            JvmError::Resolution(
                "no instance from a previous call; call an instance method first".into(),
            )
        })?;
        let cid = self.vm.arena.objects[obj as usize].class;
        let slot = self.vm.classes[cid as usize]
            .methods
            .iter()
            .position(|m| self.vm.str_of(m.name) == method)
            .ok_or_else(|| JvmError::Resolution(format!("no method {method}")))?;
        let mut call_args = vec![JValue::Obj(obj)];
        call_args.extend_from_slice(args);
        let v = interpret::run(&mut self.vm, cid, slot as u32, call_args)?;
        if let JValue::Obj(o) = v {
            if self.vm.arena.objects[o as usize].class != self.vm.hot.string {
                self.last_instance = Some(o);
            }
        }
        Ok(v)
    }

    /// Read-only access to the primary loaded dex file.
    pub fn dex(&self) -> &DexFile {
        &self.vm.dexes[0]
    }

    /// The object retained by the most recent instance call ([`Context::call`]
    /// or [`Context::invoke`]), if any.
    pub fn last_instance(&self) -> Option<u32> {
        self.last_instance
    }

    /// Dispatches `method` (by dex name and signature) on a specific object,
    /// resolving through the receiver's vtable including inherited natives.
    ///
    /// Unlike [`Context::call`]/[`Context::invoke`] this does *not* run a GC
    /// first: intermediate objects handed to later calls inside one bridge
    /// transaction stay alive. The receiver becomes the `last_instance`, so
    /// a following [`Context::invoke`] keeps working on it.
    pub fn invoke_on(
        &mut self,
        obj: u32,
        name: &str,
        sig: &str,
        args: &[JValue],
    ) -> Result<JValue, JvmError> {
        use crate::dex::insn::InvokeKind;
        use crate::vm::MethodRef;
        let mref = MethodRef {
            name: self.vm.intern(name),
            sig: self.vm.intern(sig),
            ret: 0,
            args: Vec::new(),
            class_desc: 0,
        };
        let recv = JValue::Obj(obj);
        let target = self
            .vm
            .resolve_target(InvokeKind::Virtual, &mref, Some(obj), 0)
            .map_err(|e| JvmError::Resolution(format!("invoke_on {name}{sig}: {e}")))?;
        let mut call_args = Vec::with_capacity(args.len() + 1);
        call_args.push(recv);
        call_args.extend_from_slice(args);
        let v = self.vm.call_target(target, call_args)?;
        self.last_instance = Some(obj);
        Ok(v)
    }

    /// Registers the host HTTP client used by Java and OkHttp backends. Without one, request
    /// execution throws an IllegalStateException. Executing a request also
    /// requires a matching [`NetworkPermission::Connect`] grant.
    pub fn set_http<F>(&mut self, f: F)
    where
        F: Fn(&crate::vm::native::http::HttpData) -> crate::vm::native::http::HttpResp + 'static,
    {
        self.vm.http = Some(std::rc::Rc::new(f));
    }

    /// Registers a host-owned per-host header resolver, e.g. one backed by
    /// a global cookie/User-Agent store:
    ///
    /// ```
    /// use dexvm::Context;
    /// # fn register(mut ctx: Context) {
    /// ctx.set_host_headers(|host| {
    ///     let cookie = format!("session=abc"); // store.get_cookies_for_domain(host)
    ///     (Some("dexvm/0.1".into()), Some(cookie))
    /// });
    /// # }
    /// ```
    ///
    /// The callback receives the lowercase host of the request URL (the
    /// same value `reqwest::Url::host_str()` yields) and returns an optional
    /// User-Agent and Cookie header value. Headers are injected into the
    /// outgoing request only when it does not already set them itself.
    pub fn set_host_headers<F>(&mut self, f: F)
    where
        F: Fn(&str) -> (Option<String>, Option<String>) + 'static,
    {
        self.vm.host_headers = Some(std::rc::Rc::new(f));
    }

    /// Access to the underlying VM for advanced use (registering natives
    /// that need to call back into dex code, checking permissions, etc.).
    pub fn vm(&mut self) -> &mut Vm {
        &mut self.vm
    }
}

#[cfg(test)]
mod tests;
