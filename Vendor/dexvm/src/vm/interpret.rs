//! The interpreter core: stepping through dex bytecode one instruction at a
//! time, with try/catch unwinding and inlined native dispatch.

use std::sync::Arc;

use log::debug;

use crate::dex::insn::{Args, Binop, CmpOp, FillArray, IfOp, Insn, InvokeKind, NumericType, Unop};
use crate::dex::TryItem;
use crate::vm::error::JvmError;
use crate::vm::object::{ArrayData, Native};
use crate::vm::value::JValue;
use crate::vm::{MethodRef, NatErr, Target, Vm};

#[derive(Debug, Clone)]
pub struct Frame {
    pub(crate) class: u32,
    pub(crate) slot: u32,
    /// Dex file (index into `Vm::dexes`) the method's ids refer to.
    dex: u32,
    decoded: Arc<crate::dex::insn::Decoded>,
    tries: Option<Arc<[TryItem]>>,
    regs: Vec<JValue>,
    pc: usize,
    next_index: usize,
    err_pc: usize,
    result: JValue,
    pending_exc: Option<JValue>,
}

#[derive(Debug)]
enum Flow {
    Next(usize),
    Jump(usize),
    Ret(JValue),
    Call(InvokeKind, MethodRef, Target, Args, usize),
}

#[derive(Debug)]
enum StepOutcome {
    Ok(Flow),
    Throw(JValue),
}

/// Roots owned by the current stackful task. Unannotated host code is opaque:
/// nested calls from it continue to protect all older guest handles.
#[derive(Default)]
pub(super) struct NativeStackRoots {
    pub(super) permit: Option<usize>,
    method: Option<(u32, u32, u32)>,
    caller_floor: usize,
    locals: Vec<u32>,
    callers: Vec<Frame>,
    call_sites: Vec<(usize, (u32, u32, u32))>,
}
impl NativeStackRoots {
    pub(super) fn append_roots(&self, out: &mut Vec<u32>) {
        out.extend_from_slice(&self.locals);
        for frame in &self.callers {
            frame.append_roots(out);
        }
    }
}

impl Vm {
    // Native calls temporarily remove the executing frame from the DEX stack.
    // Merge their locations at the saved depths without retaining guest objects.
    pub(crate) fn guest_trace(&self) -> std::rc::Rc<[(u32, u32, u32)]> {
        let mut sites = self.gc_stack.call_sites.iter().rev().peekable();
        let mut frames = self.frames.iter().rev().enumerate();
        let mut depth = self.frames.len();
        std::iter::from_fn(|| {
            if sites.peek().is_some_and(|(level, _)| *level >= depth) {
                return sites.next().map(|(_, site)| *site);
            }
            let (_, frame) = frames.next()?;
            depth -= 1;
            Some((frame.class, frame.slot, frame.err_pc as u32))
        }).take(64).collect()
    }

    /// Signature of the active host call, scoped to this interpreter task.
    pub fn native_method(&self) -> Option<(u32, u32, u32)> { self.gc_stack.method }
    pub(super) fn dispatch_native(
        &mut self,
        key: (u32, u32, u32),
        f: super::NativeFn,
        args: &[JValue],
        floor: usize,
    ) -> Result<JValue, NatErr> {
        let method = self.gc_stack.method.replace(key);
        let previous = std::mem::replace(&mut self.gc_stack.caller_floor, floor);
        let permit = self.gc_stack.permit.take();
        let result = f(self, args);
        self.gc_stack.permit = permit;
        self.gc_stack.caller_floor = previous;
        self.gc_stack.method = method;
        result
    }
    pub(crate) fn retain_native_values(&mut self, values: &[JValue]) {
        if self.arena.root_allocations {
            self.arena
                .native_roots
                .extend(values.iter().filter_map(|v| match v {
                    JValue::Obj(id) => Some(*id),
                    _ => None,
                }));
        }
    }
    /// Opt-in for native bridges whose guest handles across suspension are
    /// arguments, directly allocated temporaries or explicitly rooted values.
    pub(crate) fn with_native_roots<T>(
        &mut self,
        args: &[JValue],
        f: impl FnOnce(&mut Self, &[JValue]) -> Result<T, NatErr>,
    ) -> Result<T, NatErr> {
        if self.fiber.is_none() {
            return f(self, args);
        }
        let previous = self.gc_stack.permit.replace(self.gc_stack.caller_floor);
        let size = self.gc_stack.locals.len();
        self.gc_stack.locals.extend(
            args.iter()
                .chain(self.execution.coroutine_context.iter())
                .filter_map(|v| match v {
                    JValue::Obj(id) => Some(*id),
                    _ => None,
                }),
        );
        let allocations = self.arena.native_roots.len();
        let tracking = std::mem::replace(&mut self.arena.root_allocations, true);
        let result = f(self, args);
        self.arena.root_allocations = tracking;
        self.arena.native_roots.truncate(allocations);
        self.gc_stack.locals.truncate(size);
        self.gc_stack.permit = previous;
        result
    }
}

impl Frame {
    pub(super) fn append_roots(&self, roots: &mut Vec<u32>) {
        for value in self
            .regs
            .iter()
            .chain([&self.result])
            .chain(self.pending_exc.iter())
        {
            if let JValue::Obj(id) = value {
                roots.push(*id);
            }
        }
    }

    /// Dalvik lays out the incoming arguments as the *last* `ins_size`
    /// registers of the frame (vN-ins+1 .. vN), not the first.
    fn make_regs(args: &[JValue], ins_size: u16, registers: u16) -> Vec<JValue> {
        let mut regs = vec![JValue::Null; registers as usize];
        let base = registers as usize - ins_size as usize;
        for (i, a) in args.iter().enumerate() {
            if i < ins_size as usize {
                regs[base + i] = *a;
            }
        }
        regs
    }
}

/// Runs a method with a fresh frame. Used for `<clinit>` and for calls made
/// from native code. Native-backing methods (host APIs) run directly.
pub fn run(vm: &mut Vm, class: u32, slot: u32, args: Vec<JValue>) -> Result<JValue, JvmError> {
    run_method(vm, class, slot, args, true)
}

#[cfg(feature = "quickjs")]
pub(super) fn run_original(vm: &mut Vm, class: u32, slot: u32, args: Vec<JValue>) -> Result<JValue, JvmError> {
    run_method(vm, class, slot, args, false)
}

fn run_method(vm: &mut Vm, class: u32, slot: u32, args: Vec<JValue>, use_native: bool) -> Result<JValue, JvmError> {
    vm.execution.check()?;
    let m = &vm.classes[class as usize].methods[slot as usize];
    if vm.recursion_depth >= vm.depth_limit {
        let chain = vm.recent_methods().join("\n  ");
        return Err(JvmError::Fatal(format!(
            "vm re-entry stack overflow (recur_depth {} above limit {}):\n  {}",
            vm.recursion_depth, vm.depth_limit, chain
        )));
    }

    if vm.trace_ring.len() >= 24 {
        vm.trace_ring.pop_front();
    }
    vm.trace_ring
        .push_back((vm.classes[class as usize].descriptor, m.name, m.sig));
    if vm.trace_enabled {
        eprintln!(
            "DEXVM_TRACE enter {}.{}{}",
            vm.class_desc_str(class),
            vm.str_of(m.name),
            vm.str_of(m.sig)
        );
    }
    if m.native_decl {
        let name = vm.str_of(m.name).to_owned();
        let sig = vm.str_of(m.sig).to_owned();
        return Err(vm.missing_jni(&name, &sig));
    }
    let native_key = m.native_key.filter(|_| use_native);
    if let Some(key) = native_key {
        let f = vm.native_function(key)
            .ok_or_else(|| JvmError::Fatal(format!("no native for {key:?}")))?;
        vm.recursion_depth += 1;

        let floor = vm.gc_stack.permit.unwrap_or(vm.arena.generation);
        let outcome = vm.dispatch_native(key, f, &args, floor);
        vm.recursion_depth -= 1;
        return match outcome {
            Ok(v) => Ok(v),
            Err(NatErr::Throw(ex)) => Err(JvmError::Uncaught(ex)),
            Err(NatErr::Fatal(e)) => Err(e),
        };
    }
    vm.recursion_depth += 1;
    let permit = vm.gc_stack.permit.take();
    let protected_generation = permit.unwrap_or(vm.arena.generation);
    let tracking = std::mem::take(&mut vm.arena.root_allocations);
    let root_count = vm.gc_stack.locals.len();
    if vm.fiber.is_some() {
        for frame in &vm.frames {
            frame.append_roots(&mut vm.gc_stack.locals);
        }
    }
    let saved = std::mem::take(&mut vm.frames);
    let r = (|| {
        push_frame(vm, class, slot, args)?;
        vm.run_loop(protected_generation)
    })();
    vm.frames = saved;
    vm.gc_stack.locals.truncate(root_count);
    vm.gc_stack.permit = permit;
    vm.arena.root_allocations = tracking;
    vm.recursion_depth -= 1;
    r
}

fn push_frame(vm: &mut Vm, class: u32, slot: u32, args: Vec<JValue>) -> Result<(), JvmError> {
    if vm.frames.len() >= vm.depth_limit {
        let mut dump = Vec::new();
        for f in vm.frames.iter().rev().take(20) {
            let m = &vm.classes[f.class as usize].methods[f.slot as usize];
            dump.push(format!(
                "  {} . {}",
                vm.class_desc_str(f.class),
                vm.str_of(m.name)
            ));
        }
        let m = &vm.classes[class as usize].methods[slot as usize];
        dump.push(format!(
            "  {} . {}",
            vm.class_desc_str(class),
            vm.str_of(m.name)
        ));
        return Err(JvmError::Fatal(format!(
            "guest stack overflow (depth {}):\n{}",
            vm.depth_limit,
            dump.join("\n")
        )));
    }
    if vm.trace_enabled {
        let m = &vm.classes[class as usize].methods[slot as usize];
        eprintln!(
            "DEXVM_TRACE push {}.{} argscount={} args={:?}",
            vm.class_desc_str(class),
            vm.str_of(m.name),
            args.len(),
            args.iter()
                .map(|a| match a {
                    JValue::Obj(o) => vm
                        .object_class(JValue::Obj(*o))
                        .map(|c| vm.class_desc_str(c))
                        .unwrap_or_else(|| "?".into()),
                    JValue::Null => "Null".into(),
                    JValue::Int(v) => format!("Int({v})"),
                    JValue::Long(v) => format!("Long({v})"),
                    other => format!("{other:?}"),
                })
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    let (dex, ins_size, registers, decoded, tries) = {
        let m = &vm.classes[class as usize].methods[slot as usize];
        if vm.trace_enabled {
            if let Some(code) = &m.code {
                eprintln!(
                    "DEXVM_TRACE codeitem {}.{} ins={} regs={}",
                    vm.class_desc_str(class),
                    vm.str_of(m.name),
                    code.ins_size,
                    code.registers_size
                );
            }
        }
        let code = m
            .code
            .as_ref()
            .ok_or_else(|| JvmError::Resolution("no code item".into()))?;
        let decoded = vm.decoded_cache.get(class, slot, code)?;
        let tries = code.tries.clone();
        (
            m.dex_idx,
            code.ins_size,
            code.registers_size,
            decoded,
            tries,
        )
    };
    vm.frames.push(Frame {
        class,
        slot,
        dex,
        decoded,
        tries,
        regs: Frame::make_regs(&args, ins_size, registers),
        pc: 0,
        next_index: 0,
        err_pc: 0,
        result: JValue::Null,
        pending_exc: None,
    });
    Ok(())
}

impl Vm {
    // A handler may implement several methods. The dispatch key, unlike
    // the function pointer, identifies the exact overload being executed.
    fn native_label(&self, (class, name, sig): (u32, u32, u32)) -> String {
        format!("{}::{}{}", self.str_of(class), self.str_of(name), self.str_of(sig))
    }

    fn run_loop(&mut self, protected_generation: usize) -> Result<JValue, JvmError> {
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
                    super::scheduler::checkpoint(self)?;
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
                            self.method_desc_str(f.class, f.slot), f.pc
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
                                        self.classes[*class as usize].methods[*slot as usize]
                                            .name
                                    ),
                                    self.str_of(
                                        self.classes[*class as usize].methods[*slot as usize]
                                            .sig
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

                                self.gc_stack.call_sites.push((self.frames.len(), (f.class, f.slot, f.err_pc as u32)));
                                let outcome = if self.fiber.is_some() {
                                    self.gc_stack.callers.push(f);
                                    let result =
                                        self.dispatch_native(*key, nf, &call_args, protected_generation);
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
                                let mut incoming = regs[(*registers - *ins_size) as usize..].iter_mut();
                                if let Some(value) = receiver {
                                    if let Some(register) = incoming.next() {
                                        *register = value;
                                    }
                                }
                                let mut source = u8::from(receiver.is_some());
                                for &descriptor in &self.classes[*class as usize].methods[*slot as usize].args {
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
                        let m = match self.payload_of(JValue::Obj(o)) {
                            Some(Native::Throwable { message, .. }) => {
                                message.clone().unwrap_or_default()
                            }
                            _ => String::new(),
                        };
                        if self.trace_enabled {
                            eprintln!(
                                "DEXVM_TRACE throw pc={:04x} cls={} m={} msg={:?}",
                                f.pc,
                                self.class_desc_str(f.class),
                                self.method_desc_str(f.class, f.slot),
                                m
                            );
                        }
                        debug!(
                            "DBG throw pc={:04x} cls={} msg={:?}",
                            f.pc,
                            self.class_desc_str(f.class),
                            m
                        );
                        if m.is_empty() {
                            let mut acc = 0usize;
                            let mut iv: Option<&crate::dex::insn::Insn> = None;
                            for (i, s) in f.decoded.sizes.iter().enumerate() {
                                if acc + *s as usize > f.pc {
                                    iv = Some(&f.decoded.insns[i]);
                                    break;
                                }
                                acc += *s as usize;
                            }
                            let r6 = f.regs.get(6).copied().unwrap_or(JValue::Null);
                            let r6cls = match r6 {
                                JValue::Obj(o) => Some(self.class_desc_str(
                                    self.object_class(JValue::Obj(o)).unwrap_or(0),
                                )),
                                _ => None,
                            };
                            debug!(
                                "DBG NPE-throw pc={:04x} cls={} insn={:?} v6={:?}",
                                f.pc,
                                self.class_desc_str(f.class),
                                iv,
                                r6cls
                            );
                            for &ninst in &[
                                f.regs.len().saturating_sub(2),
                                f.regs.len().saturating_sub(1),
                                f.regs.len().saturating_sub(3),
                            ] {
                                let Some(JValue::Obj(fo)) = f.regs.get(ninst).copied() else {
                                    continue;
                                };
                                let fcls = self.class_desc_str(
                                    self.object_class(JValue::Obj(fo)).unwrap_or(0),
                                );
                                for name in ["a", "b", "c"] {
                                    let field_value = self.instance_field(fo, name);
                                    let Some(JValue::Obj(lo)) = field_value else {
                                        continue;
                                    };
                                    if let Native::List(l) =
                                        self.payload_of(JValue::Obj(lo)).unwrap_or(Native::Opaque)
                                    {
                                        debug!("DBG {fcls}#{name} list len={}", l.len());
                                        for (i, it) in l.iter().enumerate() {
                                            let c = match *it {
                                                JValue::Obj(o) => self.class_desc_str(
                                                    self.object_class(JValue::Obj(o)).unwrap_or(0),
                                                ),
                                                _ => format!("{it:?}"),
                                            };
                                            debug!("DBG rules[{i}] = {c}");
                                            if let JValue::Obj(ro) = *it {
                                                for (n, _) in [("a", ""), ("b", ""), ("c", "")] {
                                                    let (idx, val) = match self
                                                        .instance_field_id(ro, n)
                                                    {
                                                        Some((i, val)) => (i, format!("{val:?}")),
                                                        None => (usize::MAX, "none".into()),
                                                    };
                                                    debug!("DBG   c1.{n}[{idx}] = {val}");
                                                }
                                                let o = self.arena.objects.get(ro as usize);
                                                match o {
                                                    Some(o) => {
                                                        debug!(
                                                            "DBG   c1-cid={} fields-len={}",
                                                            o.class,
                                                            o.fields.len()
                                                        );
                                                        for (i, fv) in o.fields.iter().enumerate() {
                                                            debug!("DBG   c1.F[{i}] = {fv:?}");
                                                        }
                                                        let Some(ccls) =
                                                            self.classes.get(o.class as usize)
                                                        else {
                                                            debug!("DBG   c1-class-missing");
                                                            continue;
                                                        };
                                                        let names: Vec<&str> = ccls
                                                            .instance_fields
                                                            .iter()
                                                            .map(|(n, ..)| self.str_of(*n))
                                                            .collect();
                                                        debug!("DBG   c1-i-field-names={names:?}");
                                                    }
                                                    None => debug!("DBG   c1-not-found"),
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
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
        let Some(failures) = self.caught_failures.as_ref() else { return; };
        if failures.len() >= 16 { return; }
        let Some(frame) = self.frames.last() else { return; };
        let Some(JValue::Obj(id)) = frame.pending_exc else { return; };
        let Some(object) = self.arena.get(id) else { return; };
        let descriptor = self.str_of(self.classes[object.class as usize].descriptor);
        if !matches!(descriptor, "Ljava/lang/NoSuchMethodError;" | "Ljava/lang/NoClassDefFoundError;"
            | "Ljava/lang/UnsatisfiedLinkError;"
            | "Ljava/lang/UnsupportedOperationException;" | "Ljava/lang/NullPointerException;") {
            return;
        }
        let message = match &object.native {
            Some(Native::Throwable { message, .. }) => message.as_deref().unwrap_or_default(),
            _ => "",
        }.chars().take(384).collect::<String>();
        let failure = format!("{} pc={:#x}: {} {message}", self.method_desc_str(frame.class, frame.slot),
            frame.err_pc, self.class_desc_str(object.class));
        if let Some(failures) = self.caught_failures.as_mut() {
            if !failures.contains(&failure) {
                failures.push(failure);
            }
        }
    }

    fn step(&mut self, f: &mut Frame) -> Result<StepOutcome, JvmError> {
        let decoded = &f.decoded;
        let insns = &decoded.insns;
        let pc = f.pc;
        if pc >= decoded.words as usize {
            return Err(JvmError::Fatal(format!(
                "pc {pc} past end of method {}/{}",
                self.str_of(self.classes[f.class as usize].descriptor),
                self.str_of(self.classes[f.class as usize].methods[f.slot as usize].name)
            )));
        }
        f.err_pc = pc;
        let idx = if decoded.units.get(f.next_index) == Some(&(pc as u32)) {
            f.next_index
        } else {
            decoded.units.binary_search(&(pc as u32)).unwrap_or_else(|i| i.saturating_sub(1))
        };
        f.next_index = idx + 1;
        let next_pc = pc + decoded.sizes[idx] as usize;
        let insn = &insns[idx];
        if log::log_enabled!(log::Level::Debug)
            && matches!(
                self.class_desc_str(f.class).as_str(),
                "e1" | "a0" | "f1" | "m"
            )
        {
            let mut rs = String::new();
            if self.class_desc_str(f.class) == "m" && pc == 0 {
                for (_i, r) in f.regs.iter().enumerate().take(6) {
                    if let JValue::Obj(o) = r {
                        if let Some(obj) = self.arena.objects.get(*o as usize) {
                            rs.push_str(&format!("\nDBG   o{o} fields={:?}", obj.fields));
                        }
                    }
                }
            }
            debug!(
                "DBG step {} @ {:04x} {:?}{}",
                self.class_desc_str(f.class),
                pc,
                insns[idx],
                rs
            );
        }
        let out = match insn {
            Insn::Nop => Flow::Next(0),
            Insn::Move(d, s) => {
                f.regs[*d as usize] = f.regs[*s as usize];
                Flow::Next(0)
            }
            Insn::MoveWide(d, s) => {
                f.regs[*d as usize] = f.regs[*s as usize];
                f.regs[*d as usize + 1] = f.regs[*s as usize + 1];
                Flow::Next(0)
            }
            Insn::Const4(d, lit) => {
                f.regs[*d as usize] = JValue::Int(i32::from(*lit));
                Flow::Next(0)
            }
            Insn::Const16(d, lit) => {
                f.regs[*d as usize] = JValue::Int(i32::from(*lit));
                Flow::Next(0)
            }
            Insn::Const(d, lit) => {
                f.regs[*d as usize] = JValue::Int(*lit);
                Flow::Next(0)
            }
            Insn::ConstHigh16(d, lit) => {
                f.regs[*d as usize] = JValue::Int(*lit);
                Flow::Next(0)
            }
            Insn::ConstWide16(d, lit) | Insn::ConstWide32(d, lit) => {
                f.regs[*d as usize] = JValue::Long(*lit);
                Flow::Next(0)
            }
            Insn::ConstWide(d, lit) => {
                f.regs[*d as usize] = JValue::Long(*lit);
                Flow::Next(0)
            }
            Insn::ConstWideHigh16(d, lit) => {
                f.regs[*d as usize] = JValue::Long(*lit);
                Flow::Next(0)
            }
            Insn::ConstString(d, str_idx) | Insn::ConstStringJumbo(d, str_idx) => {
                let s = self.dex_at(f.dex).strings[*str_idx as usize].to_owned();
                f.regs[*d as usize] = self.alloc_string(&s);
                Flow::Next(0)
            }
            Insn::ConstClass(d, type_idx) => {
                let c = self.ensure_class_by_type(f.dex, *type_idx)?;
                f.regs[*d as usize] = self.class_obj(c)?;
                Flow::Next(0)
            }
            Insn::MoveResult(d) | Insn::MoveResultWide(d) => {
                f.regs[*d as usize] = f.result;
                Flow::Next(0)
            }
            Insn::MoveException(d) => {
                f.regs[*d as usize] = f.pending_exc.take().unwrap_or(JValue::Null);
                Flow::Next(0)
            }
            Insn::ConstMethodHandle(..) | Insn::ConstMethodType(..) => {
                return Err(JvmError::Fatal(
                    "const-method-handle/type unsupported".into(),
                ));
            }
            Insn::MonitorEnter(d) | Insn::MonitorExit(d) => {
                let o = match f.regs[*d as usize] {
                    JValue::Obj(o) => o,
                    _ => return Ok(StepOutcome::Throw(JValue::Obj(self.err_npe()))),
                };
                let is_enter = matches!(insn, Insn::MonitorEnter(_));
                if is_enter {
                    *self.monitors.entry(o).or_insert(0) += 1;
                } else {
                    let n = self.monitors.entry(o).or_insert(0);
                    *n = n.saturating_sub(1);
                    let done = *n == 0;
                    if done {
                        self.monitors.remove(&o);
                    }
                }
                Flow::Next(0)
            }
            Insn::CheckCast(d, type_idx) => {
                let target = self.ensure_class_by_type(f.dex, *type_idx)?;
                if let JValue::Obj(o) = f.regs[*d as usize] {
                    let oc = self.arena.objects[o as usize].class;
                    if !self.is_assignable(oc, target)? {
                        return Ok(StepOutcome::Throw(JValue::Obj(self.err_cce(format!(
                            "{} cannot be cast to {}",
                            self.class_desc_str(oc),
                            self.dex_at(f.dex).type_descriptor(*type_idx)
                        )))));
                    }
                }
                Flow::Next(0)
            }
            Insn::InstanceOf(d, src, type_idx) => {
                let target = self.ensure_class_by_type(f.dex, *type_idx)?;
                let r = match f.regs[*src as usize] {
                    JValue::Obj(o) => {
                        self.is_assignable(self.arena.objects[o as usize].class, target)?
                    }
                    // untyped register zero in a reference slot behaves as null
                    _ => false,
                };
                f.regs[*d as usize] = JValue::Int(i32::from(r));
                Flow::Next(0)
            }
            Insn::ArrayLength(d, src) => {
                let o = match f.regs[*src as usize] {
                    JValue::Obj(o) => o,
                    _ => return Ok(StepOutcome::Throw(JValue::Obj(self.err_npe()))),
                };
                let len = match &self.arena.objects[o as usize].native {
                    Some(Native::Array(a)) => a.len(),
                    _ => return Err(JvmError::Fatal("array-length on non-array".into())),
                };
                f.regs[*d as usize] = JValue::Int(len as i32);
                Flow::Next(0)
            }
            Insn::NewInstance(d, type_idx) => {
                let class_id = self.ensure_class_by_type(f.dex, *type_idx)?;
                self.ensure_class_initialized(class_id)?;
                f.regs[*d as usize] = JValue::Obj(self.alloc_instance(class_id)?);
                Flow::Next(0)
            }
            Insn::NewArray(d, size_reg, type_idx) => {
                let n = f.regs[*size_reg as usize].as_int();
                if n < 0 {
                    return Ok(StepOutcome::Throw(JValue::Obj(self.err_neg_arr_size())));
                }
                let arr_class = self.ensure_class_by_type(f.dex, *type_idx)?;
                let elem_desc = self
                    .dex_at(f.dex)
                    .type_descriptor(*type_idx)
                    .strip_prefix('[')
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| self.dex_at(f.dex).type_descriptor(*type_idx).to_string());
                self.check_array_allocation(&elem_desc, n as usize)?;
                let data = ArrayData::new(&elem_desc, n as usize);
                f.regs[*d as usize] = JValue::Obj(self.arena.alloc(
                    arr_class,
                    Vec::new(),
                    Some(Native::Array(data)),
                ));
                Flow::Next(0)
            }
            Insn::FilledNewArray(args, type_idx) => {
                let desc = self.dex_at(f.dex).type_descriptor(*type_idx).to_string();
                let elem_desc = desc
                    .strip_prefix('[')
                    .map(|s| s.to_string())
                    .unwrap_or(desc);
                let count = args.count as usize;
                let mut data = ArrayData::new(&elem_desc, count);
                let mut ri = 0u8;

                for i in 0..count {
                    data.set(i, f.regs[args.reg_at(ri) as usize]);
                    ri += 1;
                    if is_wide_desc(&elem_desc) {
                        ri += 1;
                    }
                }
                let arr_class = self.ensure_class_by_type(f.dex, *type_idx)?;
                let o = self
                    .arena
                    .alloc(arr_class, Vec::new(), Some(Native::Array(data)));
                f.result = JValue::Obj(o);
                Flow::Next(0)
            }
            Insn::FillArrayData(d, _, data) => {
                let o = match f.regs[*d as usize] {
                    JValue::Obj(o) => o,
                    _ => return Ok(StepOutcome::Throw(JValue::Obj(self.err_npe()))),
                };
                self.fill_array(o, data)?;
                Flow::Next(0)
            }
            Insn::Throw(d) => {
                let v = f.regs[*d as usize];
                if v.is_null_ref() {
                    return Ok(StepOutcome::Throw(JValue::Obj(self.err_npe())));
                }
                return Ok(StepOutcome::Throw(v));
            }
            Insn::Goto(t) => Flow::Jump(*t as usize),
            Insn::PackedSwitch(d, _, first, targets) => {
                let v = f.regs[*d as usize].as_int();
                let idx = v.wrapping_sub(*first);
                if idx >= 0 && (idx as usize) < targets.len() {
                    Flow::Jump(targets[idx as usize] as usize)
                } else {
                    Flow::Next(0)
                }
            }
            Insn::SparseSwitch(d, _, table) => {
                let v = f.regs[*d as usize].as_int();
                match table.keys.binary_search(&v) {
                    Ok(i) => Flow::Jump(table.targets[i] as usize),
                    Err(_) => Flow::Next(0),
                }
            }
            Insn::Cmp(kind, d, a, b) => {
                let (va, vb) = (f.regs[*a as usize], f.regs[*b as usize]);
                // DEX constants are untyped register bits. The comparison opcode
                // determines whether those bits mean float, double, or long.
                let c = match *kind {
                    CmpOp::CmpLong => va.as_long().cmp(&vb.as_long()) as i32,
                    CmpOp::CmpgFloat | CmpOp::CmplFloat => {
                        let float = |value| match value {
                            JValue::Float(value) => Ok(value),
                            JValue::Int(bits) => Ok(f32::from_bits(bits as u32)),
                            _ => Err(JvmError::Fatal("invalid float comparison operands".into())),
                        };
                        fcmp(float(va)?, float(vb)?, *kind == CmpOp::CmpgFloat)
                    }
                    CmpOp::CmpgDouble | CmpOp::CmplDouble => {
                        let double = |value| match value {
                            JValue::Double(value) => Ok(value),
                            JValue::Long(bits) => Ok(f64::from_bits(bits as u64)),
                            _ => Err(JvmError::Fatal("invalid double comparison operands".into())),
                        };
                        fcmp(double(va)?, double(vb)?, *kind == CmpOp::CmpgDouble)
                    }
                };
                f.regs[*d as usize] = JValue::Int(c);
                Flow::Next(0)
            }
            Insn::If(op, a, b, t) => {
                let (va, vb) = (f.regs[*a as usize], f.regs[*b as usize]);
                let cond = match *op {
                    IfOp::Eq => jval_eq(&va, &vb),
                    IfOp::Ne => !jval_eq(&va, &vb),
                    IfOp::Lt | IfOp::Ge | IfOp::Gt | IfOp::Le => match (va, vb) {
                        (JValue::Int(x), JValue::Int(y)) => ordered_branch(*op, x, y),
                        (JValue::Float(x), JValue::Float(y)) => ordered_branch(*op, x, y),
                        (JValue::Double(x), JValue::Double(y)) => ordered_branch(*op, x, y),
                        _ => false,
                    },
                    _ => false,
                };
                if cond {
                    Flow::Jump(*t as usize)
                } else {
                    Flow::Next(0)
                }
            }
            Insn::IfZ(op, a, t) => {
                let va = f.regs[*a as usize];
                let cond = match *op {
                    IfOp::Ez => va.is_zero(),
                    IfOp::Nz => !va.is_zero(),
                    IfOp::Ltz | IfOp::Gez | IfOp::Gtz | IfOp::Lez => match va {
                        JValue::Int(x) => ordered_branch(*op, x, 0),
                        JValue::Float(x) => ordered_branch(*op, x, 0.0),
                        JValue::Double(x) => ordered_branch(*op, x, 0.0),
                        _ => false,
                    },
                    _ => false,
                };
                if cond {
                    Flow::Jump(*t as usize)
                } else {
                    Flow::Next(0)
                }
            }
            Insn::AGet(_, d, arr, idx) => match self.array_get(f, *arr, *idx) {
                Ok(v) => {
                    f.regs[*d as usize] = v;
                    Flow::Next(0)
                }
                Err(ex) => return Ok(StepOutcome::Throw(ex)),
            },
            Insn::APut(_, src, arr, idx) => match self.array_put(f, *src, *arr, *idx) {
                Ok(()) => Flow::Next(0),
                Err(ex) => return Ok(StepOutcome::Throw(ex)),
            },
            Insn::SGet(d, field_idx)
            | Insn::SGetWide(d, field_idx)
            | Insn::SGetObj(d, field_idx) => {
                let fr = self.field_ref(f.dex, *field_idx)?;
                f.regs[*d as usize] = self.static_field_get(fr)?;
                Flow::Next(0)
            }
            Insn::SPut(src, field_idx)
            | Insn::SPutWide(src, field_idx)
            | Insn::SPutObj(src, field_idx) => {
                let fr = self.field_ref(f.dex, *field_idx)?;
                let v = f.regs[*src as usize];
                match self.static_field_put(fr, v) {
                    Ok(()) => Flow::Next(0),
                    Err(e) => return Err(e),
                }
            }
            Insn::IGet(reg, obj, field_idx)
            | Insn::IGetWide(reg, obj, field_idx)
            | Insn::IGetObj(reg, obj, field_idx)
            | Insn::IPut(reg, obj, field_idx)
            | Insn::IPutWide(reg, obj, field_idx)
            | Insn::IPutObj(reg, obj, field_idx) => {
                let JValue::Obj(id) = f.regs[*obj as usize] else {
                    return Ok(StepOutcome::Throw(JValue::Obj(self.err_npe())));
                };
                let object = id as usize;
                let class = self.arena.objects[object].class;
                let field = self.field_ref(f.dex, *field_idx)?;
                let owner = self.ensure_class_by_desc_id(field.class_desc)?;
                let offset = self.field_offset(owner, field.name, field.ty).ok_or_else(|| {
                    JvmError::Resolution(format!(
                        "no field {} in {}", self.str_of(field.name), self.class_desc_str(class)
                    ))
                })? as usize;
                let count = self.arena.objects[object].fields.len();
                if offset >= count {
                    return Err(JvmError::Resolution(format!(
                        "field layout mismatch {}.{} offset={offset} object-fields={count} class-fields={}",
                        self.class_desc_str(class), self.str_of(field.name),
                        self.classes[class as usize].instance_fields.len()
                    )));
                }
                let register = &mut f.regs[*reg as usize];
                if matches!(insn, Insn::IGet(..) | Insn::IGetWide(..) | Insn::IGetObj(..)) {
                    *register = self.arena.objects[object].fields[offset];
                } else {
                    let stored = if matches!(insn, Insn::IPutObj(..)) {
                        self.object_field_value(field.ty, *register)?
                    } else {
                        *register
                    };
                    self.arena.objects[object].fields[offset] = stored;
                }
                Flow::Next(0)
            }
            Insn::Invoke(kind, method_idx, args) => {
                let mref = self.method_ref(f.dex, *method_idx)?;
                let receiver = if *kind == InvokeKind::Static {
                    None
                } else {
                    let r = f.regs[args.reg_at(0) as usize];
                    if self.trace_enabled
                        && !matches!(r, JValue::Obj(_) | JValue::Null)
                    {
                        eprintln!(
                            "DEXTRACE bad-recv {} {} kind={kind:?} reg={:?} regs={:?}",
                            self.class_desc_str(f.class),
                            self.str_of(mref.name),
                            r,
                            &f.regs[..f.regs.len().min(8)]
                        );
                    }
                    if r.is_null_ref() {
                        if self.trace_enabled {
                            eprintln!(
                                "DEXVM_TRACE nullrecv {}.{} on {} reg0={:?}",
                                self.class_desc_str(f.class),
                                self.str_of(mref.name),
                                self.class_desc_str(f.class),
                                r
                            );
                        }
                        return Ok(StepOutcome::Throw(JValue::Obj(self.err_npe())));
                    }
                    Some(r.as_obj())
                };
                let target = match self.resolve_target(*kind, &mref, receiver, f.class) {
                    Err(JvmError::Uncaught(id)) => return Ok(StepOutcome::Throw(JValue::Obj(id))),
                    result => result?,
                };
                if log::log_enabled!(log::Level::Debug) {
                    let tcls = match &target {
                        Target::Bytecode { class, .. } => Some(self.class_desc_str(*class)),
                        _ => None,
                    };
                    if matches!(tcls.as_deref(), Some("m" | "a0" | "c" | "b" | "y2")) {
                        debug!("DBG inv {tcls:?} {}", self.str_of(mref.name));
                    }
                    if *kind == InvokeKind::Direct && self.str_of(mref.name) == "<init>" {
                        let a0 = f.regs[args.reg_at(0) as usize];
                        if let JValue::Obj(a0) = a0 {
                            let cdesc =
                                self.class_desc_str(self.object_class(JValue::Obj(a0)).unwrap_or(0));
                            debug!("DBG CTOR {cdesc} argc={}", args.count);
                            if cdesc == "c1" || cdesc == "g1" || cdesc == "f1" {
                                for ai in 1..7 {
                                    if ai >= args.count as usize {
                                        break;
                                    }
                                    let av = f.regs[args.reg_at(ai as u8) as usize];
                                    let s = match av {
                                        JValue::Obj(o) => self.class_desc_str(
                                            self.object_class(JValue::Obj(o)).unwrap_or(0),
                                        ),
                                        _ => format!("{av:?}"),
                                    };
                                    debug!("DBG   {cdesc} arg{ai}: {s}");
                                }
                            }
                        }
                    }
                }
                if *kind == InvokeKind::Static {
                    if let Target::Bytecode { class, .. } = &target {
                        self.ensure_class_initialized(*class)?;
                    }
                }
                Flow::Call(*kind, mref, target, *args, next_pc)
            }
            Insn::Unop(op, d, s) => {
                f.regs[*d as usize] = unary(*op, f.regs[*s as usize])?;
                Flow::Next(0)
            }
            Insn::Binop(op, numeric_type, d, a, b) => {
                let right_type = if matches!(op, Binop::Shl | Binop::Shr | Binop::Ushr) {
                    NumericType::Int
                } else {
                    *numeric_type
                };
                let va = numeric_register(f.regs[*a as usize], *numeric_type)?;
                let vb = numeric_register(f.regs[*b as usize], right_type)?;
                match binop(self, *op, va, vb) {
                    Ok(v) => {
                        f.regs[*d as usize] = v;
                        Flow::Next(0)
                    }
                    Err(ex) => return Ok(StepOutcome::Throw(JValue::Obj(ex))),
                }
            }
            Insn::BinopLit(op, d, a, lit) => {
                // rsub-int computes `lit - src`
                let (va, vb) = if *op == crate::dex::insn::LitOp::Rsub {
                    (JValue::Int(*lit), f.regs[*a as usize])
                } else {
                    (f.regs[*a as usize], JValue::Int(*lit))
                };
                match binop(self, op.to_binop(), va, vb) {
                    Ok(v) => {
                        f.regs[*d as usize] = v;
                        Flow::Next(0)
                    }
                    Err(ex) => return Ok(StepOutcome::Throw(JValue::Obj(ex))),
                }
            }
            Insn::Return(v) | Insn::ReturnWide(v) => {
                let method = &self.classes[f.class as usize].methods[f.slot as usize];
                let numeric_type = match self.str_of(method.ret) {
                    "F" => Some(NumericType::Float),
                    "D" => Some(NumericType::Double),
                    "J" => Some(NumericType::Long),
                    "I" | "Z" | "B" | "S" | "C" => Some(NumericType::Int),
                    _ => None,
                };
                let value = f.regs[*v as usize];
                let value = match numeric_type {
                    Some(numeric_type) => numeric_register(value, numeric_type)?,
                    None if value.is_null_ref() => JValue::Null,
                    None => value,
                };
                return Ok(StepOutcome::Ok(Flow::Ret(value)));
            }
            Insn::ReturnVoid => return Ok(StepOutcome::Ok(Flow::Ret(JValue::Null))),
        };
        Ok(StepOutcome::Ok(match out {
            Flow::Next(_) => Flow::Next(next_pc),
            Flow::Call(kind, mref, target, args, _) => {
                Flow::Call(kind, mref, target, args, next_pc)
            }
            other => other,
        }))
    }

    fn object_field_value(&mut self, ty: u32, value: JValue) -> Result<JValue, JvmError> {
        if value.is_null_ref() {
            return Ok(JValue::Null);
        }
        use crate::vm::native::box_value;
        Ok(match (self.str_of(ty), value) {
            ("Ljava/lang/Integer;", JValue::Int(i)) => box_value(self, i)?,
            ("Ljava/lang/Long;", JValue::Long(l)) => box_value(self, l)?,
            ("Ljava/lang/Float;", JValue::Float(f)) => box_value(self, f)?,
            ("Ljava/lang/Double;", JValue::Float(f)) => box_value(self, f64::from(f))?,
            ("Ljava/lang/Boolean;", JValue::Int(i)) => box_value(self, i != 0)?,
            ("Ljava/lang/Character;", JValue::Int(i)) => box_value(self, i as u16)?,
            ("Ljava/lang/Byte;", JValue::Int(i)) => box_value(self, i as i8)?,
            ("Ljava/lang/Short;", JValue::Int(i)) => box_value(self, i as i16)?,
            _ => value,
        })
    }

    fn fill_array(&mut self, obj: u32, data: &FillArray) -> Result<(), JvmError> {
        let values: Vec<JValue> = match data {
            FillArray::Byte(raw) => raw
                .iter()
                .map(|x| JValue::Int(i32::from(*x as i8)))
                .collect(),
            FillArray::Short(v) => v.iter().map(|x| JValue::Int(i32::from(*x))).collect(),
            FillArray::Char(v) => v.iter().map(|x| JValue::Int(i32::from(*x))).collect(),
            FillArray::Int(v) => v.iter().map(|x| JValue::Int(*x as i32)).collect(),
            FillArray::Wide(v) => v.iter().map(|x| JValue::Long(*x as i64)).collect(),
        };
        let len = match &self.arena.objects[obj as usize].native {
            Some(Native::Array(a)) => a.len(),
            _ => return Err(JvmError::Fatal("fill-array on non-array".into())),
        };
        if values.len() > len {
            return Err(JvmError::Fatal("fill-array too long".into()));
        }
        for (i, v) in values.iter().enumerate() {
            if let Some(Native::Array(a)) = self.arena.objects[obj as usize].native.as_mut() {
                a.set(i, *v);
            }
        }
        Ok(())
    }

    fn array_slot(&mut self, f: &Frame, array: u8, index: u8) -> Result<(usize, usize), JValue> {
        let JValue::Obj(id) = f.regs[array as usize] else {
            return Err(JValue::Obj(self.err_npe()));
        };
        let idx = f.regs[index as usize].as_int();
        let Some(Native::Array(data)) = &self.arena.objects[id as usize].native else {
            return Err(JValue::Obj(self.err_npe()));
        };
        let len = data.len();
        if idx < 0 || idx as usize >= len {
            return Err(JValue::Obj(self.err_aioobe(idx, len as i32)));
        }
        Ok((id as usize, idx as usize))
    }

    fn array_get(&mut self, f: &Frame, array: u8, index: u8) -> Result<JValue, JValue> {
        let (id, idx) = self.array_slot(f, array, index)?;
        match &self.arena.objects[id].native {
            Some(Native::Array(data)) => Ok(data.get(idx)),
            _ => Err(JValue::Obj(self.err_npe())),
        }
    }

    fn array_put(&mut self, f: &Frame, src: u8, array: u8, index: u8) -> Result<(), JValue> {
        let (id, idx) = self.array_slot(f, array, index)?;
        let mut value = f.regs[src as usize];
        if let Some(Native::Array(data)) = self.arena.objects[id].native.as_mut() {
            if matches!(data, ArrayData::Obj(_)) && value.is_null_ref() {
                value = JValue::Null;
            }
            data.set(idx, value);
        }
        Ok(())
    }
}

fn is_wide_desc(d: &str) -> bool {
    matches!(d, "J" | "D")
}

fn fcmp<T: PartialOrd + PartialEq>(a: T, b: T, nan_is_gt: bool) -> i32 {
    if a < b {
        -1
    } else if a > b {
        1
    } else if a == b {
        0
    } else if nan_is_gt {
        1
    } else {
        -1
    }
}

fn ordered_branch<T: PartialOrd>(op: IfOp, left: T, right: T) -> bool {
    match op {
        IfOp::Lt | IfOp::Ltz => left < right,
        IfOp::Ge | IfOp::Gez => left >= right,
        IfOp::Gt | IfOp::Gtz => left > right,
        IfOp::Le | IfOp::Lez => left <= right,
        IfOp::Eq | IfOp::Ne | IfOp::Ez | IfOp::Nz => false,
    }
}

fn jval_eq(a: &JValue, b: &JValue) -> bool {
    match (a, b) {
        (JValue::Int(x), JValue::Int(y)) => x == y,
        (JValue::Long(x), JValue::Long(y)) => x == y,
        (JValue::Float(x), JValue::Float(y)) => x.to_bits() == y.to_bits(),
        (JValue::Double(x), JValue::Double(y)) => x.to_bits() == y.to_bits(),
        (JValue::Obj(x), JValue::Obj(y)) => x == y,
        (JValue::Null, JValue::Null) => true,
        _ => false,
    }
}

// The decoder and evaluator expand the same operand/operation schema.
macro_rules! unary_evaluator {
    ($($code:literal $op:ident $from:ident($x:ident) => $to:ident($value:expr);)+) => {
        fn unary(op: Unop, raw: JValue) -> Result<JValue, JvmError> {
            let kind = match op { $(Unop::$op => NumericType::$from,)+ };
            match (op, numeric_register(raw, kind)?) {
                $((Unop::$op, JValue::$from($x)) => Ok(JValue::$to($value)),)+
                _ => Err(JvmError::Fatal("invalid unary operands".into())),
            }
        }
    };
}
crate::dex::insn::unary_ops!(unary_evaluator);

/// Interpret register bits according to the opcode, without numeric conversion.
fn numeric_register(value: JValue, numeric_type: NumericType) -> Result<JValue, JvmError> {
    match (numeric_type, value) {
        (NumericType::Int, JValue::Int(_))
        | (NumericType::Long, JValue::Long(_))
        | (NumericType::Float, JValue::Float(_))
        | (NumericType::Double, JValue::Double(_)) => Ok(value),
        (NumericType::Float, JValue::Int(bits)) => Ok(JValue::Float(f32::from_bits(bits as u32))),
        (NumericType::Double, JValue::Long(bits)) => {
            Ok(JValue::Double(f64::from_bits(bits as u64)))
        }
        (NumericType::Int, JValue::Float(value)) => Ok(JValue::Int(value.to_bits() as i32)),
        (NumericType::Long, JValue::Double(value)) => Ok(JValue::Long(value.to_bits() as i64)),
        _ => Err(JvmError::Fatal(format!(
            "invalid {numeric_type:?} register: {}",
            value.ty_tag()
        ))),
    }
}

// Generate both integer widths and both IEEE widths without dynamic dispatch.
// Long shifts use an int distance, including shifts by negative distances.
macro_rules! binary_evaluator {
    (integer: $($int:ident => $uint:ty),+; float: $($float:ident),+) => {
        fn binop(vm: &mut Vm, op: Binop, a: JValue, b: JValue) -> Result<JValue, u32> {
            let b = match (op, a, b) {
                (Binop::Shl | Binop::Shr | Binop::Ushr, JValue::Long(_), JValue::Int(n)) => JValue::Long(i64::from(n)),
                _ => b,
            };
            match (a, b) {
                $((JValue::$int(x), JValue::$int(y)) => Ok(JValue::$int(match op {
                    Binop::Add => x.wrapping_add(y),
                    Binop::Sub => x.wrapping_sub(y),
                    Binop::Mul => x.wrapping_mul(y),
                    Binop::Div | Binop::Rem if y == 0 => return Err(vm.err_arithmetic("/ by zero")),
                    Binop::Div => x.wrapping_div(y),
                    Binop::Rem => x.wrapping_rem(y),
                    Binop::And => x & y,
                    Binop::Or => x | y,
                    Binop::Xor => x ^ y,
                    Binop::Shl => x.wrapping_shl(y as u32),
                    Binop::Shr => x.wrapping_shr(y as u32),
                    Binop::Ushr => (x as $uint).wrapping_shr(y as u32) as _,
                })),)+
                $((JValue::$float(x), JValue::$float(y)) => Ok(JValue::$float(match op {
                    Binop::Add => x + y,
                    Binop::Sub => x - y,
                    Binop::Mul => x * y,
                    Binop::Div => x / y,
                    Binop::Rem => x % y,
                    _ => return Err(vm.err_arithmetic("bad binop operands")),
                })),)+
                _ => Err(vm.err_arithmetic("bad binop operands")),
            }
        }
    };
}
binary_evaluator!(integer: Int => u32, Long => u64; float: Float, Double);

#[test]
fn arithmetic_boundaries() {
    let (Insn::Unop(op, _, _), _) = crate::dex::insn::decode(&[0x87], 0).unwrap() else {
        panic!("expected float-to-int");
    };
    for (x, expected) in [(f32::NAN, 0), (f32::INFINITY, i32::MAX), (f32::NEG_INFINITY, i32::MIN)] {
        assert_eq!(unary(op, JValue::Int(x.to_bits() as i32)).unwrap(), JValue::Int(expected));
    }
    use JValue::{Int, Long};
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    assert_eq!(binop(&mut vm, Binop::Ushr, Long(-1), Int(-1)), Ok(Long(1)));
    assert_eq!(binop(&mut vm, Binop::Div, Int(i32::MIN), Int(-1)), Ok(Int(i32::MIN)));
    assert!(binop(&mut vm, Binop::Div, Int(1), Int(0)).is_err());
}
