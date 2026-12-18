use super::*;

impl Vm {
    pub(super) fn build_native_method(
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
}
