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
        })
        .take(64)
        .collect()
    }

    /// Signature of the active host call, scoped to this interpreter task.
    pub fn native_method(&self) -> Option<(u32, u32, u32)> {
        self.gc_stack.method
    }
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
pub(super) fn run_original(
    vm: &mut Vm,
    class: u32,
    slot: u32,
    args: Vec<JValue>,
) -> Result<JValue, JvmError> {
    run_method(vm, class, slot, args, false)
}

fn run_method(
    vm: &mut Vm,
    class: u32,
    slot: u32,
    args: Vec<JValue>,
    use_native: bool,
) -> Result<JValue, JvmError> {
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
        let f = vm
            .native_function(key)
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

mod dispatch;
mod loop_driver;

fn is_wide_desc(d: &str) -> bool {
    matches!(d, "J" | "D")
}
