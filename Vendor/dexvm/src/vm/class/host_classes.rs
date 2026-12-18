use crate::vm::*;

impl Vm {
    pub(in crate::vm) fn shim_or_native(&self, desc: &str) -> bool {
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

    pub(in crate::vm) fn load_shim_class(&mut self, desc_id: u32) -> Result<u32, JvmError> {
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
            methods.push(self.build_native_method(
                id,
                slot,
                (desc_id, name, sig),
                ne.sig,
                ne.instance,
            ));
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

    pub(in crate::vm) fn load_array_class(&mut self, desc_id: u32) -> Result<u32, JvmError> {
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
}
