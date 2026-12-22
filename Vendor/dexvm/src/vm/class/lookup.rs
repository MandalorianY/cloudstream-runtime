use crate::vm::*;

impl Vm {
    /// The dex file whose id tables the given index refers to.
    pub fn dex_at(&self, dex_idx: u32) -> &DexFile {
        self.dex_arc(dex_idx)
    }

    /// Only indices returned by successful resolution may be used here.
    pub fn dex_arc(&self, dex_idx: u32) -> &Arc<DexFile> {
        let i = dex_idx as usize;
        self.dexes.get(i).unwrap_or_else(|| {
            self.deferred_libraries
                .as_ref()
                .expect("invalid DEX index")
                .get(i - self.dexes.len())
                .expect("DEX already resolved")
        })
    }

    /// Locates a class descriptor across all dex files, earlier dexes win.
    pub fn class_location(&self, desc: &str) -> Option<(u32, usize)> {
        self.resolve_location(desc).ok().flatten()
    }

    fn resolve_location(&self, desc: &str) -> Result<Option<(u32, usize)>, JvmError> {
        let key = DexFile::descriptor_key(desc);
        for (i, dex) in self.dexes.iter().enumerate() {
            if let Some(def_idx) = dex.lookup_class(desc, key) {
                return Ok(Some((i as u32, def_idx)));
            }
        }
        let Some(libraries) = &self.deferred_libraries else {
            return Ok(None);
        };
        libraries
            .lookup(desc, key)
            .map(|pair| pair.map(|(slot, index)| (self.dexes.len() as u32 + slot, index)))
            .map_err(|error| JvmError::Resolution(format!("SDK DEX: {error}")))
    }

    pub(in crate::vm) fn class_source_file(&self, desc: &str) -> Option<&str> {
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
    pub(in crate::vm) fn dispatch_slot(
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

    pub(in crate::vm) fn hierarchy_slot(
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
        if let Some((dx, def_idx)) = self.resolve_location(desc)? {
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
}
