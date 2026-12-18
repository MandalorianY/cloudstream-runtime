use super::*;

impl Vm {
    // A handler may implement several methods. The dispatch key, unlike
    // the function pointer, identifies the exact overload being executed.
    fn native_label(&self, (class, name, sig): (u32, u32, u32)) -> String {
        format!(
            "{}::{}{}",
            self.str_of(class),
            self.str_of(name),
            self.str_of(sig)
        )
    }

    pub(super) fn run_loop(&mut self, protected_generation: usize) -> Result<JValue, JvmError> {
        let mut f = match self.frames.pop() {
            Some(f) => f,
            None => return Err(JvmError::Fatal("run_loop with no frames".into())),
        };
        let allocation_interval = if self.execution.memory_pressure.is_some() {
            256
        } else {
            1024
        };
        let mut collect_at = self.arena.live_count().saturating_add(allocation_interval);
        loop {
            let checkpoint = self.budget & 1023 == 0;
            if self.arena.live_count() >= collect_at
                || (checkpoint && self.execution.check_allocation(0).is_err())
            {
                let mut roots = Vec::new();
                f.append_roots(&mut roots);
                for frame in &self.frames {
                    frame.append_roots(&mut roots);
                }
                self.collect_since(protected_generation, &roots);
                let live = self.arena.live_count();
                // Large retained catalogs must not grant proportionally larger
                // temporary heaps: the isolated host's memory budget is fixed.
                collect_at = live.saturating_add(allocation_interval);
            }
            if checkpoint {
                self.execution.check()?;
                if self.suspend.is_some() {
                    crate::vm::scheduler::checkpoint(self)?;
                }
            }
            if self.budget <= 0 {
                return Err(JvmError::Fatal(format!(
                    "interpreter budget exhausted (possible infinite loop) at {}.{} pc={:#x}: {:?}",
                    self.class_desc_str(f.class),
                    self.str_of(self.classes[f.class as usize].methods[f.slot as usize].name),
                    f.pc,
                    f.decoded.insns.get(f.pc),
                )));
            }
            self.budget -= 1;
            let step = match self.step(&mut f) {
                Ok(s) => s,
                Err(JvmError::MissingMethod(name)) if self.fiber.is_some() => StepOutcome::Throw(
                    JValue::Obj(self.throwable_of("Ljava/lang/NoSuchMethodError;", &name)),
                ),
                Err(JvmError::MissingClass(name)) if self.fiber.is_some() => StepOutcome::Throw(
                    JValue::Obj(self.throwable_of("Ljava/lang/NoClassDefFoundError;", &name)),
                ),
                Err(e) => {
                    if self.trace_enabled {
                        eprintln!(
                            "DEXVM_TRACE error in {}.{} pc={} : {}",
                            self.class_desc_str(f.class),
                            self.str_of(
                                self.classes[f.class as usize].methods[f.slot as usize].name
                            ),
                            f.pc,
                            e
                        );
                        eprintln!("DEXVM_TRACE instruction {:?}", f.decoded.insns.get(f.pc));
                    }
                    debug!(
                        "ERR {} pc={:#06x} class={} method={}: {e}",
                        self.str_of(self.classes[f.class as usize].descriptor),
                        f.pc,
                        self.class_desc_str(f.class),
                        self.str_of(self.classes[f.class as usize].methods[f.slot as usize].name),
                    );
                    return Err(match e {
                        JvmError::Fatal(message) => JvmError::Fatal(format!(
                            "{message} at {} pc={:#x}",
                            self.method_desc_str(f.class, f.slot),
                            f.pc
                        )),
                        other => other,
                    });
                }
            };
            match step {
                StepOutcome::Ok(flow) => match flow {
                    Flow::Next(pc) => f.pc = pc,
                    Flow::Jump(t) => f.pc = t,
                    Flow::Ret(v) => match self.frames.last_mut() {
                        Some(top) => {
                            top.result = v;
                            f = self.frames.pop().ok_or_else(|| {
                                JvmError::Fatal("empty frame stack on return".into())
                            })?;
                        }
                        None => return Ok(v),
                    },
                    Flow::Call(kind, mref, target, args, ret_pc) => {
                        let receiver = if kind == InvokeKind::Static {
                            None
                        } else {
                            Some(f.regs[args.reg_at(0) as usize])
                        };
                        if self.trace_enabled {
                            let recv = receiver
                                .and_then(|v| match v {
                                    JValue::Obj(o) => self
                                        .object_class(JValue::Obj(o))
                                        .map(|c| self.class_desc_str(c)),
                                    _ => None,
                                })
                                .unwrap_or_else(|| format!("{:?}", receiver));
                            let tgt = match &target {
                                Target::Native(key) => {
                                    format!("NAT {}.{}", self.str_of(key.0), self.str_of(key.1))
                                }
                                Target::Bytecode { class, slot, .. } => {
                                    format!(
                                        "VM {}.{}",
                                        self.class_desc_str(*class),
                                        self.str_of(
                                            self.classes[*class as usize].methods[*slot as usize]
                                                .name
                                        )
                                    )
                                }
                            };
                            if let Target::Bytecode {
                                class,
                                slot,
                                registers,
                                ins_size,
                                ..
                            } = &target
                            {
                                eprintln!(
                                    "DEXVM_TRACE   target {}.{}.{} regs={} ins={} callcount={}",
                                    self.class_desc_str(*class),
                                    self.str_of(
                                        self.classes[*class as usize].methods[*slot as usize].name
                                    ),
                                    self.str_of(
                                        self.classes[*class as usize].methods[*slot as usize].sig
                                    ),
                                    registers,
                                    ins_size,
                                    args.count
                                );
                            }
                            eprintln!(
                                "DEXVM_TRACE call {} in {} -> {tgt} recv={recv}",
                                self.str_of(mref.name),
                                self.class_desc_str(f.class),
                            );
                        }
                        match &target {
                            Target::Native(key) => {
                                if self.str_of(mref.name) == "<init>" {
                                    let (kc, _, ks) = *key;
                                    debug!(
                                        "INV native <init> sig={} class={} args={}",
                                        self.str_of(ks),
                                        self.str_of(kc),
                                        args.count
                                    );
                                }
                                let nf = self.native_function(*key).ok_or_else(|| {
                                    JvmError::Fatal(format!("no native for {key:?}"))
                                })?;
                                let mut call_args = Vec::with_capacity(
                                    args.count as usize + usize::from(receiver.is_some()),
                                );
                                if let Some(r) = receiver {
                                    call_args.push(r);
                                }
                                let mut ri = if kind == InvokeKind::Static { 0 } else { 1 };
                                for &arg_desc in &mref.args {
                                    call_args.push(f.regs[args.reg_at(ri) as usize]);
                                    ri += 1;
                                    if is_wide_desc(self.str_of(arg_desc)) {
                                        ri += 1;
                                    }
                                }

                                self.gc_stack
                                    .call_sites
                                    .push((self.frames.len(), (f.class, f.slot, f.err_pc as u32)));
                                let outcome = if self.fiber.is_some() {
                                    self.gc_stack.callers.push(f);
                                    let result = self.dispatch_native(
                                        *key,
                                        nf,
                                        &call_args,
                                        protected_generation,
                                    );
                                    f = self
                                        .gc_stack
                                        .callers
                                        .pop()
                                        .expect("native caller restored");
                                    result
                                } else {
                                    self.dispatch_native(*key, nf, &call_args, protected_generation)
                                };
                                self.gc_stack.call_sites.pop();
                                match outcome {
                                    Ok(v) => {
                                        // <init> natives conventionally
                                        // return a freshly allocated object;
                                        // the bytecode keeps the pre-allocated
                                        // receiver, so carry the payload over.
                                        if self.str_of(mref.name) == "<init>" {
                                            if let (Some(JValue::Obj(r)), JValue::Obj(res)) =
                                                (receiver, v)
                                            {
                                                let payload = self
                                                    .arena
                                                    .objects
                                                    .get(res as usize)
                                                    .and_then(|o| o.native.clone());
                                                if payload.is_some() {
                                                    if let Some(o) =
                                                        self.arena.objects.get_mut(r as usize)
                                                    {
                                                        o.native = payload;
                                                    }
                                                }
                                            }
                                        }
                                        f.result = v;
                                        f.pc = ret_pc;
                                    }
                                    Err(NatErr::Throw(ex)) => {
                                        let (dbg_c, dbg_s) = (f.class, f.slot);
                                        f.pc = ret_pc;
                                        f.pending_exc = Some(JValue::Obj(ex));
                                        self.frames.push(f);
                                        match self.unwind()? {
                                            true => {
                                                f = self.frames.pop().ok_or_else(|| {
                                                    JvmError::Fatal(
                                                        "empty frame stack after unwind".into(),
                                                    )
                                                })?
                                            }
                                            false => {
                                                let exc_cls = self
                                                    .arena
                                                    .objects
                                                    .get(ex as usize)
                                                    .map(|o| self.class_desc_str(o.class))
                                                    .unwrap_or_default();
                                                if self.trace_enabled {
                                                    eprintln!(
                                                        "DEXVM_TRACE uncaught native-throw at {}::{} from native {} exc-class={}",
                                                        self.class_desc_str(dbg_c),
                                                        self.str_of(self.classes[dbg_c as usize].methods[dbg_s as usize].name),
                                                        self.native_label(*key),
                                                        exc_cls,
                                                    );
                                                }
                                                debug!(
                                                    "DBG uncaught native-throw at {}::{} from native {} exc-class={}",
                                                    self.class_desc_str(dbg_c),
                                                    self.str_of(self.classes[dbg_c as usize].methods[dbg_s as usize].name),
                                                    self.native_label(*key),
                                                    exc_cls,
                                                );
                                                return Err(JvmError::Uncaught(ex));
                                            }
                                        }
                                    }
                                    Err(NatErr::Fatal(e)) => return Err(e),
                                }
                            }
                            Target::Bytecode {
                                class,
                                slot,
                                decoded,
                                code,
                                ins_size,
                                registers,
                                ..
                            } => {
                                let mut regs = vec![JValue::Null; *registers as usize];
                                let mut incoming =
                                    regs[(*registers - *ins_size) as usize..].iter_mut();
                                if let Some(value) = receiver {
                                    if let Some(register) = incoming.next() {
                                        *register = value;
                                    }
                                }
                                let mut source = u8::from(receiver.is_some());
                                for &descriptor in
                                    &self.classes[*class as usize].methods[*slot as usize].args
                                {
                                    let value = f.regs[args.reg_at(source) as usize];
                                    source += 1;
                                    if let Some(register) = incoming.next() {
                                        *register = value;
                                    }
                                    if is_wide_desc(self.str_of(descriptor)) {
                                        // Wide arguments occupy two DEX register slots.
                                        if let Some(register) = incoming.next() {
                                            *register = value;
                                        }
                                        source += 1;
                                    }
                                }
                                let code = code.as_ref().ok_or_else(|| {
                                    JvmError::Resolution("callee has no code item".into())
                                })?;
                                let tries = code.tries.clone();
                                let callee_dex =
                                    self.classes[*class as usize].methods[*slot as usize].dex_idx;
                                f.pc = ret_pc;
                                let caller = std::mem::replace(
                                    &mut f,
                                    Frame {
                                        class: *class,
                                        slot: *slot,
                                        dex: callee_dex,
                                        decoded: decoded.clone(),
                                        tries,
                                        regs,
                                        pc: 0,
                                        next_index: 0,
                                        err_pc: 0,
                                        result: JValue::Null,
                                        pending_exc: None,
                                    },
                                );
                                self.frames.push(caller);
                            }
                        }
                    }
                },
                StepOutcome::Throw(ex) => {
                    if let JValue::Obj(o) = ex {
                        let message = || match self.arena.get(o).and_then(|obj| obj.native.as_ref())
                        {
                            Some(Native::Throwable { message, .. }) => {
                                message.as_deref().unwrap_or("")
                            }
                            _ => "",
                        };
                        if self.trace_enabled {
                            eprintln!(
                                "DEXVM_TRACE throw pc={:04x} cls={} m={} msg={:?}",
                                f.pc,
                                self.class_desc_str(f.class),
                                self.method_desc_str(f.class, f.slot),
                                message()
                            );
                        }
                        debug!(
                            "DBG throw pc={:04x} cls={} msg={:?}",
                            f.pc,
                            self.class_desc_str(f.class),
                            message()
                        );
                    }
                    let (dbg_c, dbg_s) = (f.class, f.slot);
                    f.pending_exc = Some(ex);
                    self.frames.push(f);
                    match self.unwind()? {
                        true => {
                            f = self.frames.pop().ok_or_else(|| {
                                JvmError::Fatal("empty frame stack after unwind".into())
                            })?
                        }
                        false => {
                            let o = match ex {
                                JValue::Obj(o) => o,
                                _ => 0,
                            };
                            debug!(
                                "DBG uncaught throw at {}::{}",
                                self.class_desc_str(dbg_c),
                                self.str_of(
                                    self.classes[dbg_c as usize].methods[dbg_s as usize].name
                                ),
                            );
                            return Err(JvmError::Uncaught(o));
                        }
                    }
                }
            }
        }
    }
}

impl Vm {
    /// Finds the nearest enclosing handler for the top frame's `pending_exc`
    /// and jumps there. Returns false when the exception escapes everything.
    fn unwind(&mut self) -> Result<bool, JvmError> {
        self.record_compatibility_failure();
        let mut carried: Option<JValue> = None;
        loop {
            let (dex, insn_addr, tries, exc) = {
                let f = match self.frames.last_mut() {
                    Some(f) => f,
                    None => return Ok(false),
                };
                let exc = match f.pending_exc.take().or_else(|| carried.take()) {
                    Some(e) => e,
                    None => return Err(JvmError::Fatal("unwind without pending exception".into())),
                };
                // err_pc is a code-unit offset; find the exact instruction
                // address to match against try-region spans.
                let idx = f
                    .decoded
                    .units
                    .binary_search(&(f.err_pc as u32))
                    .unwrap_or_else(|i| i.saturating_sub(1));
                let insn_addr = f.decoded.units.get(idx).copied().unwrap_or(0);
                (f.dex, insn_addr, f.tries.clone(), exc)
            };
            let catch_addr = {
                for t in tries.as_deref().unwrap_or_default() {
                    let end = t.start_addr + u32::from(t.insn_count);
                    debug!(
                        "DBG try [{:04x},{:04x}) handlers={:?} catchall={:?}",
                        t.start_addr, end, t.handlers, t.catch_all
                    );
                }
                let mut found = None;
                for t in tries.as_deref().unwrap_or_default() {
                    let end = t.start_addr + u32::from(t.insn_count);
                    if insn_addr < t.start_addr || insn_addr >= end {
                        continue;
                    }
                    for &(type_idx, addr) in &t.handlers {
                        let matches = {
                            let catch_class = self.ensure_class_by_type(dex, type_idx)?;
                            let obj_class = match exc {
                                JValue::Obj(o) => Some(self.arena.objects[o as usize].class),
                                _ => None,
                            };
                            match obj_class {
                                Some(oc) => self.is_assignable(oc, catch_class)?,
                                None => false,
                            }
                        };
                        if matches {
                            found = Some(addr);
                            break;
                        }
                    }
                    if found.is_none() {
                        found = t.catch_all;
                    }
                    if found.is_some() {
                        break;
                    }
                }
                found
            };
            match catch_addr {
                Some(addr) => {
                    debug!("DBG unwind catch @ {:04x}", addr);
                    let Some(f) = self.frames.last_mut() else {
                        return Err(JvmError::Fatal(
                            "empty frame stack while installing catch".into(),
                        ));
                    };
                    // f.pc is a code-unit address, not an instruction index;
                    // jump to the handler's exact address.
                    f.pc = addr as usize;
                    // The exception belongs to move-exception, if present.
                    // Writing register 0 corrupts catch handlers that simply
                    // return a value they placed there before the try block.
                    f.pending_exc = Some(exc);
                    return Ok(true);
                }
                None => {
                    carried = Some(exc);
                    self.frames.pop();
                }
            }
        }
    }

    fn record_compatibility_failure(&mut self) {
        let Some(failures) = self.caught_failures.as_ref() else {
            return;
        };
        if failures.len() >= 16 {
            return;
        }
        let Some(frame) = self.frames.last() else {
            return;
        };
        let Some(JValue::Obj(id)) = frame.pending_exc else {
            return;
        };
        let Some(object) = self.arena.get(id) else {
            return;
        };
        let descriptor = self.str_of(self.classes[object.class as usize].descriptor);
        if !matches!(
            descriptor,
            "Ljava/lang/NoSuchMethodError;"
                | "Ljava/lang/NoClassDefFoundError;"
                | "Ljava/lang/UnsatisfiedLinkError;"
                | "Ljava/lang/UnsupportedOperationException;"
                | "Ljava/lang/NullPointerException;"
        ) {
            return;
        }
        let message = match &object.native {
            Some(Native::Throwable { message, .. }) => message.as_deref().unwrap_or_default(),
            _ => "",
        }
        .chars()
        .take(384)
        .collect::<String>();
        let failure = format!(
            "{} pc={:#x}: {} {message}",
            self.method_desc_str(frame.class, frame.slot),
            frame.err_pc,
            self.class_desc_str(object.class)
        );
        if let Some(failures) = self.caught_failures.as_mut() {
            if !failures.contains(&failure) {
                failures.push(failure);
            }
        }
    }
}
