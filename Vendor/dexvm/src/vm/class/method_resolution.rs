use crate::vm::*;

impl Vm {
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
    pub(in crate::vm) fn missing_jni(&mut self, name: &str, sig: &str) -> JvmError {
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

    pub(in crate::vm) fn search_interfaces(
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
}
