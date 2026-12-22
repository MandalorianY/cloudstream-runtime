use crate::vm::*;

impl Vm {
    pub(in crate::vm) fn load_dex_class(
        &mut self,
        dex_idx: u32,
        def_idx: usize,
    ) -> Result<u32, JvmError> {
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
            let dex = self.dex_arc(dex_idx).clone();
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

        // A real DEX declaration wins unless explicitly overridden. Native entries only fill API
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
                if (method.native_decl || self.native_overrides.contains(&(desc_id, name, sig)))
                    && method.static_method != entry.instance
                {
                    method.native_key = Some((desc_id, name, sig));
                    method.native_decl = false;
                }
                continue;
            }
            let slot = methods.len() as u32;
            dispatch.insert(key, slot);
            methods.push(self.build_native_method(
                id,
                slot,
                (desc_id, key.0, key.1),
                entry.sig,
                entry.instance,
            ));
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
}
