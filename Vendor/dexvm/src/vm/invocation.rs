use super::*;

impl Vm {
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

    pub(super) fn invoke_instance_slice(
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
        let deferred = self
            .deferred_libraries
            .iter()
            .flat_map(|libs| (0..libs.len()).map(|slot| libs.get(slot)));
        for dex in self.dexes.iter().map(Ok).chain(deferred) {
            let dex = dex.map_err(|error| JvmError::Resolution(error.to_string()))?;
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

    /// Owned string payload of a java.lang.String value, if any.
    pub fn str_of_jvalue(&self, v: JValue) -> Option<String> {
        self.str_ref_of_jvalue(v).map(str::to_owned)
    }

    /// Borrow the string payload without copying it from the guest heap.
    pub fn str_ref_of_jvalue(&self, v: JValue) -> Option<&str> {
        let JValue::Obj(id) = v else {
            return None;
        };
        match self.arena.objects.get(id as usize)?.native.as_ref()? {
            object::Native::Str(text) => Some(text.as_str()),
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
}
