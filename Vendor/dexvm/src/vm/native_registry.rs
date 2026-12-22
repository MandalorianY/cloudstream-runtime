use super::*;

impl Vm {
    pub(super) fn build_native_method(
        &mut self,
        class: u32,
        slot: u32,
        key: (u32, u32, u32),
        signature: &str,
        instance: bool,
    ) -> Method {
        let (desc, name, sig) = key;
        let (args, ret) = parse_sig(signature);
        Method {
            slot,
            class,
            name,
            sig,
            ret: self.intern(ret),
            args: args.iter().map(|arg| self.intern(arg)).collect(),
            access_flags: class::ACC_PUBLIC | if instance { 0 } else { ACC_STATIC },
            static_method: !instance,
            dex_idx: 0,
            native_key: Some((desc, name, sig)),
            native_decl: false,
            code: None,
        }
    }

    pub fn register_natives(&mut self) {
        native::register(self);
    }

    pub(super) fn native_function(&mut self, key: (u32, u32, u32)) -> Option<NativeFn> {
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
        self.host_natives.push(e);
        if let Some(&cid) = self.class_by_desc.get(&class) {
            self.append_native_dispatch(cid, key, e.sig, e.instance);
        }
        Ok(())
    }

    /// Like registering after class loading, but do not load the owner just
    /// to replace its dispatch. Ordinary native registrations remain fallbacks.
    pub fn register_native_override(&mut self, entry: NativeEntry) -> Result<(), JvmError> {
        self.register_native(entry)?;
        let key = (
            self.intern(entry.class),
            self.intern(entry.name),
            self.intern(entry.sig),
        );
        self.native_overrides.push(key);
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
        self.append_native_dispatch(cid, key, signature, instance);
        Ok(())
    }

    fn append_native_dispatch(
        &mut self,
        class: u32,
        key: (u32, u32, u32),
        signature: &str,
        instance: bool,
    ) {
        let slot = self.classes[class as usize].methods.len() as u32;
        let method = self.build_native_method(class, slot, key, signature, instance);
        let class = &mut self.classes[class as usize];
        class.methods.push(method);
        class.dispatch.insert((key.1, key.2), slot);
        self.dispatch_cache.clear();
    }
}
