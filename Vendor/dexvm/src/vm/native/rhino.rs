//! Execute sealed Rhino script scopes in the bundled native JavaScript engine.
//! Ordinary Rhino contexts continue to use their Java implementations.
use super::*;
use crate::vm::{execution::ExecutionControl, object::NativeHeapBudget, FieldRef};
use rquickjs::{
    allocator::{Allocator, RustAllocator},
    function::{Args, Rest},
    ArrayBuffer, Context, Ctx, Exception, Function, IntoJs, Persistent, Runtime, Value,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

const CONTEXT: &str = "Lorg/mozilla/javascript/Context;";
const OBJECT: &str = "Lorg/mozilla/javascript/NativeObject;";
const SCRIPTABLE: &str = "Lorg/mozilla/javascript/ScriptableObject;";
const FUNCTION: &str = "Lorg/mozilla/javascript/InterpretedFunction;";
const BUFFER: &str = "Lorg/mozilla/javascript/typedarrays/NativeArrayBuffer;";
const UNDEFINED: &str = "Lorg/mozilla/javascript/Undefined;";
const CALL: &str = "(Lorg/mozilla/javascript/Context;Lorg/mozilla/javascript/Scriptable;Lorg/mozilla/javascript/Scriptable;[Ljava/lang/Object;)Ljava/lang/Object;";
const MAX_SCRIPT_HEAP: usize = 12 * 1024 * 1024;

struct ScriptAllocator {
    execution: ExecutionControl,
    budget: Rc<NativeHeapBudget>,
    since_check: usize,
    denied: Rc<Cell<usize>>,
}

impl ScriptAllocator {
    // RustAllocator aligns to u64 and stores one aligned size header.
    const ALIGNMENT: usize = std::mem::align_of::<u64>();
    const HEADER: usize = if Self::ALIGNMENT > std::mem::size_of::<usize>() {
        Self::ALIGNMENT
    } else {
        std::mem::size_of::<usize>()
    };

    fn admit(&mut self, size: usize, previous: usize) -> bool {
        if size > MAX_SCRIPT_HEAP
            || !self.budget.permits_growth(
                (size.next_multiple_of(Self::ALIGNMENT) + Self::HEADER).saturating_sub(previous),
            )
        {
            self.denied.set(self.denied.get().max(size));
            return false;
        }
        self.since_check += size;
        if self.since_check < 64 * 1024 && size < 16 * 1024 {
            return true;
        }
        let growth = std::mem::take(&mut self.since_check);
        if self.execution.permits_exact_allocation(growth) {
            return true;
        }
        self.denied.set(self.denied.get().max(size));
        false
    }

    unsafe fn charged_size(pointer: *mut u8) -> usize {
        (unsafe { RustAllocator::usable_size(pointer) }) + Self::HEADER
    }

    fn record(&self, pointer: *mut u8, previous: usize) -> *mut u8 {
        if !pointer.is_null() {
            self.budget
                .resize(previous, unsafe { Self::charged_size(pointer) });
        }
        pointer
    }
}

// Every pointer and its allocation metadata come from RustAllocator.
unsafe impl Allocator for ScriptAllocator {
    fn alloc(&mut self, size: usize) -> *mut u8 {
        if !self.admit(size, 0) {
            return std::ptr::null_mut();
        }
        self.record(RustAllocator.alloc(size), 0)
    }

    fn calloc(&mut self, count: usize, size: usize) -> *mut u8 {
        if !count
            .checked_mul(size)
            .is_some_and(|bytes| self.admit(bytes, 0))
        {
            return std::ptr::null_mut();
        }
        self.record(RustAllocator.calloc(count, size), 0)
    }

    unsafe fn dealloc(&mut self, pointer: *mut u8) {
        let previous = unsafe { Self::charged_size(pointer) };
        unsafe { RustAllocator.dealloc(pointer) };
        self.budget.resize(previous, 0);
    }

    unsafe fn realloc(&mut self, pointer: *mut u8, size: usize) -> *mut u8 {
        if pointer.is_null() {
            return self.alloc(size);
        }
        if size == 0 {
            unsafe { self.dealloc(pointer) };
            return std::ptr::null_mut();
        }
        let previous = unsafe { Self::charged_size(pointer) };
        if size > previous - Self::HEADER && !self.admit(size, previous) {
            return std::ptr::null_mut();
        }
        self.record(unsafe { RustAllocator.realloc(pointer, size) }, previous)
    }

    unsafe fn usable_size(pointer: *mut u8) -> usize {
        unsafe { RustAllocator::usable_size(pointer) }
    }
}

#[test]
fn script_realms_share_live_bytes_and_return_freed_capacity() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    vm.arena.enforce_limits = true;
    vm.arena.limits.bytes = 128;
    let budget = vm.arena.native_heap_budget();
    let allocator = || ScriptAllocator {
        execution: ExecutionControl::default(),
        budget: budget.clone(),
        since_check: 0,
        denied: Rc::new(Cell::new(0)),
    };
    let mut first = allocator();
    let mut second = allocator();
    let a = first.alloc(80);
    assert!(!a.is_null());
    assert!(second.calloc(1, 48).is_null());
    let shrunk = unsafe { first.realloc(a, 32) };
    assert!(!shrunk.is_null());
    let b = second.calloc(1, 48);
    assert!(!b.is_null());
    assert!(unsafe { second.realloc(b, 96) }.is_null());
    unsafe {
        first.dealloc(shrunk);
        second.dealloc(b);
    }
    assert_eq!(vm.arena.remaining_charged_bytes(), 128);
}

struct Scope {
    current: Cell<*mut Vm>,
    root: Cell<JValue>,
    guest_context: JValue,
    callbacks: RefCell<Vec<JValue>>,
    denied: Rc<Cell<usize>>,
    context: Context,
    _runtime: Runtime,
}

#[derive(Clone)]
pub struct RhinoValue(Representation);

#[derive(Clone)]
enum Representation {
    Sealed,
    Scope(Rc<Scope>),
    Script(JValue, JValue, JValue, JValue),
    Value(Persistent<Value<'static>>, Rc<Scope>),
    Buffer(JValue),
}

impl RhinoValue {
    pub(crate) fn roots(&self, out: &mut Vec<u32>) {
        let values = match &self.0 {
            Representation::Scope(scope) | Representation::Value(_, scope) => {
                out.extend(scope.callbacks.borrow().iter().filter_map(object_id));
                [
                    scope.guest_context,
                    scope.root.get(),
                    JValue::Null,
                    JValue::Null,
                ]
            }
            Representation::Script(source, name, line, domain) => [*source, *name, *line, *domain],
            Representation::Buffer(bytes) => [*bytes, JValue::Null, JValue::Null, JValue::Null],
            Representation::Sealed => return,
        };
        out.extend(values.iter().filter_map(object_id));
    }
}

fn object_id(value: &JValue) -> Option<u32> {
    match value {
        JValue::Obj(id) => Some(*id),
        _ => None,
    }
}

fn representation(vm: &Vm, object: JValue) -> Option<Representation> {
    match payload(vm, object) {
        Some(Native::Rhino(value)) => Some(value.0.clone()),
        _ => None,
    }
}

fn stored(vm: &mut Vm, class: &str, value: Representation) -> R {
    vm.alloc_native(class, Native::Rhino(RhinoValue(value)))
        .map_err(nat_fatal)
}

fn scope(vm: &Vm, object: JValue) -> Option<Rc<Scope>> {
    match representation(vm, object)? {
        Representation::Scope(scope) | Representation::Value(_, scope) => Some(scope),
        _ => None,
    }
}

fn original(vm: &mut Vm, args: &[JValue]) -> R {
    let (owner, name, sig) = vm
        .native_method()
        .ok_or_else(|| nat_fatal(JvmError::Fatal("Rhino native dispatch missing".into())))?;
    let class = vm.class_by_desc[&owner];
    let slot = vm.classes[class as usize].dispatch[&(name, sig)];
    bytecode(vm, class, slot, args)
}

fn original_named(vm: &mut Vm, class: &str, name: &str, signature: &str, args: &[JValue]) -> R {
    let class = vm.ensure_class_by_desc(class).map_err(nat_fatal)?;
    let key = (vm.intern(name), vm.intern(signature));
    let slot = vm.classes[class as usize].dispatch[&key];
    bytecode(vm, class, slot, args)
}

fn bytecode(vm: &mut Vm, class: u32, slot: u32, args: &[JValue]) -> R {
    super::super::interpret::run_original(vm, class, slot, args.to_vec()).map_err(|error| {
        match error {
            JvmError::Uncaught(exception) => NatErr::Throw(exception),
            _ => nat_fatal(error),
        }
    })
}

fn initialize(vm: &mut Vm, args: &[JValue]) -> R {
    if args[1].is_null_ref() && args[2].truthy() {
        stored(vm, OBJECT, Representation::Sealed)
    } else {
        original(vm, args)
    }
}

fn new_object(vm: &mut Vm, args: &[JValue]) -> R {
    if matches!(representation(vm, args[1]), Some(Representation::Sealed)) {
        vm.execution.check().map_err(nat_fatal)?;
        if !vm.arena.can_reserve_native_object(0) {
            return Err(guest_exception(
                vm,
                "Ljava/lang/OutOfMemoryError;",
                "guest script heap quota exhausted",
            ));
        }
        let denied = Rc::new(Cell::new(0));
        let runtime = Runtime::new_with_alloc(ScriptAllocator {
            execution: vm.execution.clone(),
            budget: vm.arena.native_heap_budget(),
            since_check: 0,
            denied: denied.clone(),
        })
        .map_err(|_| iae(vm, "cannot initialize native JavaScript runtime"))?;
        runtime.set_memory_limit(MAX_SCRIPT_HEAP);
        runtime.set_max_stack_size(192 * 1024);
        let execution = vm.execution.clone();
        runtime.set_interrupt_handler(Some(Box::new(move || execution.interrupted())));
        let context = Context::full(&runtime)
            .map_err(|_| iae(vm, "cannot initialize native JavaScript scope"))?;
        let scope = Rc::new(Scope {
            current: Cell::new(std::ptr::null_mut()),
            root: Cell::new(JValue::Null),
            guest_context: args[0],
            callbacks: RefCell::new(Vec::new()),
            denied,
            context,
            _runtime: runtime,
        });
        let root = stored(vm, OBJECT, Representation::Scope(scope.clone()))?;
        scope.root.set(root);
        return Ok(root);
    }
    let Some(scope) = scope(vm, args[1]) else {
        return original(vm, args);
    };
    with_scope(vm, &scope, |vm, ctx| {
        let object = rquickjs::Object::new(ctx.clone())
            .map_err(|_| iae(vm, "cannot create script object"))?;
        from_js(vm, &scope, object.into_value())
    })
}

fn buffer(vm: &mut Vm, args: &[JValue]) -> R {
    if scope(vm, args[1]).is_none() {
        return original(vm, args);
    }
    if jstr(vm, args[2])? != "ArrayBuffer" {
        return Err(uoe(vm, "unsupported script constructor"));
    }
    let values = obj_args(vm, args[3]);
    let length = values.first().map_or(0, |value| int_of(vm, *value)) as usize;
    vm.check_array_allocation("B", length).map_err(nat_fatal)?;
    let bytes = alloc_arr(vm, "B", length, || ArrayData::Byte(vec![0; length]))?;
    stored(vm, BUFFER, Representation::Buffer(bytes))
}

fn get_buffer(vm: &mut Vm, args: &[JValue]) -> R {
    match representation(vm, args[0]) {
        Some(Representation::Buffer(bytes)) => Ok(bytes),
        _ => original(vm, args),
    }
}

fn compile(vm: &mut Vm, args: &[JValue]) -> R {
    // Defer script compilation until exec identifies the target realm. The
    // original Rhino compiler still handles scopes without a native realm.
    stored(
        vm,
        FUNCTION,
        Representation::Script(args[1], args[2], args[3], args[4]),
    )
}

fn exec(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(Representation::Script(source, name, line, domain)) = representation(vm, args[0])
    else {
        return original(vm, args);
    };
    if let Some(scope) = scope(vm, args[2]) {
        let source = jstr(vm, source)?;
        return with_scope(vm, &scope, |vm, ctx| {
            let value: Value = enter_js(vm, &scope, || ctx.eval(source))
                .map_err(|error| js_error(vm, ctx, error))?;
            from_js(vm, &scope, value)
        });
    }
    let script = original_named(
        vm,
        CONTEXT,
        "compileString",
        "(Ljava/lang/String;Ljava/lang/String;ILjava/lang/Object;)Lorg/mozilla/javascript/Script;",
        &[args[1], source, name, line, domain],
    )?;
    inv_virt(
        vm,
        script,
        "exec",
        "(Lorg/mozilla/javascript/Context;Lorg/mozilla/javascript/Scriptable;)Ljava/lang/Object;",
        &args[1..],
    )
}

fn call(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(Representation::Value(handle, scope)) = representation(vm, args[0]) else {
        return original(vm, args);
    };
    let values = obj_args(vm, args[4]);
    with_scope(vm, &scope, |vm, ctx| {
        let function = handle
            .restore(ctx)
            .map_err(|error| js_error(vm, ctx, error))?
            .into_function()
            .ok_or_else(|| iae(vm, "script value is not a function"))?;
        let mut arguments = Args::new(ctx.clone(), values.len());
        let receiver = to_js(vm, ctx, &scope, args[3]).map_err(|error| js_error(vm, ctx, error))?;
        arguments
            .this(receiver)
            .map_err(|error| js_error(vm, ctx, error))?;
        for value in values {
            let value = to_js(vm, ctx, &scope, value).map_err(|error| js_error(vm, ctx, error))?;
            arguments
                .push_arg(value)
                .map_err(|error| js_error(vm, ctx, error))?;
        }
        let value = enter_js(vm, &scope, || function.call_arg(arguments))
            .map_err(|error| js_error(vm, ctx, error))?;
        from_js(vm, &scope, value)
    })
}

fn get(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(scope) = scope(vm, args[0]) else {
        return original(vm, args);
    };
    let name = jstr(vm, args[1])?;
    with_scope(vm, &scope, |vm, ctx| {
        let object = js_object(vm, ctx, &scope, args[0])?;
        let value =
            enter_js(vm, &scope, || object.get(name)).map_err(|error| js_error(vm, ctx, error))?;
        from_js(vm, &scope, value)
    })
}

fn put(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(scope) = scope(vm, args[0]) else {
        return original(vm, args);
    };
    let name = jstr(vm, args[1])?;
    with_scope(vm, &scope, |vm, ctx| {
        let object = js_object(vm, ctx, &scope, args[0])?;
        let value = to_js(vm, ctx, &scope, args[2]).map_err(|error| js_error(vm, ctx, error))?;
        enter_js(vm, &scope, || object.set(name, value))
            .map_err(|error| js_error(vm, ctx, error))?;
        Ok(JValue::Null)
    })
}

fn delete(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(scope) = scope(vm, args[0]) else {
        return original(vm, args);
    };
    let name = jstr(vm, args[1])?;
    with_scope(vm, &scope, |vm, ctx| {
        let object = js_object(vm, ctx, &scope, args[0])?;
        enter_js(vm, &scope, || object.remove(name)).map_err(|error| js_error(vm, ctx, error))?;
        Ok(JValue::Int(1))
    })
}

fn prototype(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(scope) = scope(vm, args[0]) else {
        return original(vm, args);
    };
    with_scope(vm, &scope, |vm, ctx| {
        let value = enter_js(vm, &scope, || ctx.eval("Function.prototype"))
            .map_err(|error| js_error(vm, ctx, error))?;
        from_js(vm, &scope, value)
    })
}

fn scope_link(vm: &mut Vm, args: &[JValue]) -> R {
    if matches!(representation(vm, args[0]), Some(Representation::Scope(_))) {
        Ok(JValue::Null)
    } else {
        original(vm, args)
    }
}

fn js_object<'js>(
    vm: &mut Vm,
    ctx: &Ctx<'js>,
    scope: &Rc<Scope>,
    value: JValue,
) -> Result<rquickjs::Object<'js>, NatErr> {
    to_js(vm, ctx, scope, value)
        .map_err(|error| js_error(vm, ctx, error))?
        .into_object()
        .ok_or_else(|| iae(vm, "script value is not an object"))
}

fn obj_args(vm: &Vm, value: JValue) -> Vec<JValue> {
    match payload(vm, value) {
        Some(Native::Array(ArrayData::Obj(values))) => values.clone(),
        _ => Vec::new(),
    }
}

fn from_js(vm: &mut Vm, scope: &Rc<Scope>, value: Value<'_>) -> R {
    if value.is_null() {
        return Ok(JValue::Null);
    }
    if value.is_undefined() {
        let owner = vm.intern(UNDEFINED);
        let name = vm.intern("instance");
        let ty = vm.intern("Ljava/lang/Object;");
        return vm
            .static_field_get(FieldRef {
                class_desc: owner,
                name,
                ty,
            })
            .map_err(nat_fatal);
    }
    if let Some(string) = value.as_string() {
        let text = string
            .to_string()
            .map_err(|_| iae(vm, "invalid script string"))?;
        return Ok(vm.alloc_owned_string(text));
    }
    if let Some(boolean) = value.as_bool() {
        return box_value::<bool>(vm, boolean);
    }
    if let Some(number) = value.as_number() {
        return box_value::<f64>(vm, number);
    }
    if let Some(buffer) = ArrayBuffer::from_value(value.clone()) {
        // SAFETY: only check the allocation budget and copy while borrowing JS memory.
        // Neither operation can execute JS or detach the buffer.
        let bytes =
            unsafe { buffer.as_bytes() }.ok_or_else(|| iae(vm, "detached script buffer"))?;
        vm.check_array_allocation("B", bytes.len())
            .map_err(nat_fatal)?;
        let bytes = bytes.iter().map(|&byte| byte as i8).collect::<Vec<_>>();
        let value = alloc_arr(vm, "B", bytes.len(), || ArrayData::Byte(bytes))?;
        return stored(vm, BUFFER, Representation::Buffer(value));
    }
    let class = if value.is_function() {
        FUNCTION
    } else {
        OBJECT
    };
    let ctx = value.ctx().clone();
    stored(
        vm,
        class,
        Representation::Value(Persistent::save(&ctx, value), scope.clone()),
    )
}

fn to_js<'js>(
    vm: &mut Vm,
    ctx: &Ctx<'js>,
    scope: &Rc<Scope>,
    value: JValue,
) -> rquickjs::Result<Value<'js>> {
    match value {
        JValue::Null => return Ok(Value::new_null(ctx.clone())),
        JValue::Int(value) => return value.into_js(ctx),
        JValue::Long(value) => return (value as f64).into_js(ctx),
        JValue::Float(value) => return value.into_js(ctx),
        JValue::Double(value) => return value.into_js(ctx),
        JValue::Obj(_) => {}
    }
    match payload(vm, value) {
        Some(Native::Str(text)) => return text.as_str().into_js(ctx),
        Some(Native::IntBox(n)) => return n.into_js(ctx),
        Some(Native::LongBox(n)) => return (*n as f64).into_js(ctx),
        Some(Native::FloatBox(n)) => return n.into_js(ctx),
        Some(Native::DoubleBox(n)) => return n.into_js(ctx),
        Some(Native::BoolBox(n)) => return n.into_js(ctx),
        Some(Native::Rhino(RhinoValue(Representation::Scope(other))))
            if Rc::ptr_eq(scope, other) =>
        {
            return Ok(ctx.globals().into_value());
        }
        Some(Native::Rhino(RhinoValue(Representation::Value(handle, other))))
            if Rc::ptr_eq(scope, other) =>
        {
            return handle.clone().restore(ctx);
        }
        Some(Native::Rhino(RhinoValue(Representation::Buffer(bytes)))) => {
            return ArrayBuffer::new(ctx.clone(), bytes_of(vm, *bytes).unwrap_or_default())
                .map(ArrayBuffer::into_value);
        }
        _ => {}
    }
    let class = vm.arena.objects[value.as_obj() as usize].class;
    let descriptor = vm.str_of(vm.classes[class as usize].descriptor);
    if descriptor == UNDEFINED {
        return Ok(Value::new_undefined(ctx.clone()));
    }
    let base_function = vm
        .ensure_class_by_desc("Lorg/mozilla/javascript/BaseFunction;")
        .map_err(|_| Exception::throw_type(ctx, "unsupported guest callback"))?;
    if !vm.is_assignable(class, base_function).unwrap_or(false) {
        return Err(Exception::throw_type(
            ctx,
            "unsupported Java object in script scope",
        ));
    }
    {
        let mut callbacks = scope.callbacks.borrow_mut();
        if !callbacks.contains(&value) {
            if callbacks.len() >= 256 {
                return Err(Exception::throw_range(ctx, "too many script callbacks"));
            }
            callbacks.push(value);
        }
    }
    let weak = Rc::downgrade(scope);
    Function::new(
        ctx.clone(),
        move |ctx: Ctx<'js>, Rest(values): Rest<Value<'js>>| {
            let scope = weak
                .upgrade()
                .ok_or_else(|| Exception::throw_message(&ctx, "script scope expired"))?;
            let active = scope.current.get();
            if active.is_null() {
                return Err(Exception::throw_message(
                    &ctx,
                    "script execution is inactive",
                ));
            }
            // JavaScript invokes callbacks synchronously on the thread executing
            // the realm. The outer Rust borrow is suspended for the C call.
            let vm = unsafe { &mut *active };
            let result =
                vm.with_native_roots(&[value, scope.root.get(), scope.guest_context], |vm, _| {
                    let values = values
                        .into_iter()
                        .map(|value| from_js(vm, &scope, value))
                        .collect::<Result<Vec<_>, _>>()?;
                    let values = object_array(vm, "Ljava/lang/Object;", values)?;
                    inv_virt(
                        vm,
                        value,
                        "call",
                        CALL,
                        &[
                            scope.guest_context,
                            scope.root.get(),
                            scope.root.get(),
                            values,
                        ],
                    )
                });
            let value = result
                .map_err(|_| Exception::throw_message(&ctx, "guest script callback failed"))?;
            to_js(vm, &ctx, &scope, value)
        },
    )
    .map(Function::into_value)
}

fn with_scope<T>(
    vm: &mut Vm,
    scope: &Scope,
    run: impl FnOnce(&mut Vm, &Ctx<'_>) -> Result<T, NatErr>,
) -> Result<T, NatErr> {
    vm.execution.check().map_err(nat_fatal)?;
    if !scope.current.get().is_null() {
        return Err(uoe(vm, "reentrant script execution"));
    }
    let result = scope.context.with(|ctx| {
        let value = run(vm, &ctx)?;
        let jobs = enter_js(vm, scope, || ctx.drain_jobs());
        vm.execution.check().map_err(nat_fatal)?;
        jobs.map_err(|_| iae(vm, "script job failed"))?;
        Ok(value)
    });
    let denied = scope.denied.replace(0);
    if denied != 0 {
        if let Some(diagnostics) = vm
            .caught_failures
            .as_mut()
            .filter(|entries| entries.len() < 32)
        {
            let message = format!("Native script allocation denied for {denied} bytes");
            if !diagnostics.contains(&message) {
                diagnostics.push(message);
            }
        }
    }
    result
}

fn enter_js<T>(vm: &mut Vm, scope: &Scope, run: impl FnOnce() -> T) -> T {
    struct Active<'a>(&'a Cell<*mut Vm>);
    impl Drop for Active<'_> {
        fn drop(&mut self) {
            self.0.set(std::ptr::null_mut());
        }
    }
    scope.current.set(std::ptr::from_mut(vm));
    let _active = Active(&scope.current);
    run()
}

fn js_error(vm: &mut Vm, ctx: &Ctx<'_>, error: rquickjs::Error) -> NatErr {
    if let Err(limit) = vm.execution.check() {
        return nat_fatal(limit);
    }
    let message = if error.is_exception() {
        let _exception = ctx.catch();
        "JavaScript exception".into()
    } else {
        error.to_string()
    };
    NatErr::Throw(vm.throwable_of(
        "Lorg/mozilla/javascript/EvaluatorException;",
        message.chars().take(240).collect::<String>(),
    ))
}

pub(crate) fn install(vm: &mut Vm, application_dex_count: usize) -> Result<(), JvmError> {
    let Some((library, _)) = vm.class_location(CONTEXT) else {
        return Ok(());
    };
    if !uses_script_host_contract(vm, application_dex_count, library) {
        return Ok(());
    }
    for (class, name, sig, function) in [
        (CONTEXT, "initSafeStandardObjects", "(Lorg/mozilla/javascript/ScriptableObject;Z)Lorg/mozilla/javascript/ScriptableObject;", initialize as NativeFn),
        (CONTEXT, "newObject", "(Lorg/mozilla/javascript/Scriptable;)Lorg/mozilla/javascript/Scriptable;", new_object),
        (CONTEXT, "newObject", "(Lorg/mozilla/javascript/Scriptable;Ljava/lang/String;[Ljava/lang/Object;)Lorg/mozilla/javascript/Scriptable;", buffer),
        (CONTEXT, "compileString", "(Ljava/lang/String;Ljava/lang/String;ILjava/lang/Object;)Lorg/mozilla/javascript/Script;", compile),
        (FUNCTION, "exec", "(Lorg/mozilla/javascript/Context;Lorg/mozilla/javascript/Scriptable;)Ljava/lang/Object;", exec),
        (FUNCTION, "call", CALL, call),
        (BUFFER, "getBuffer", "()[B", get_buffer),
        (SCRIPTABLE, "getProperty", "(Lorg/mozilla/javascript/Scriptable;Ljava/lang/String;)Ljava/lang/Object;", get),
        (SCRIPTABLE, "putProperty", "(Lorg/mozilla/javascript/Scriptable;Ljava/lang/String;Ljava/lang/Object;)V", put),
        (SCRIPTABLE, "deleteProperty", "(Lorg/mozilla/javascript/Scriptable;Ljava/lang/String;)Z", delete),
        (SCRIPTABLE, "getFunctionPrototype", "(Lorg/mozilla/javascript/Scriptable;)Lorg/mozilla/javascript/Scriptable;", prototype),
        (SCRIPTABLE, "setPrototype", "(Lorg/mozilla/javascript/Scriptable;)V", scope_link),
        (SCRIPTABLE, "setParentScope", "(Lorg/mozilla/javascript/Scriptable;)V", scope_link),
    ] {
        let class_id = vm.ensure_class_by_desc(class)?;
        let key = (vm.intern(class), vm.intern(name), vm.intern(sig));
        if let Some(method) = vm.classes[class_id as usize].methods.iter_mut()
            .find(|method| method.name == key.1 && method.sig == key.2)
        {
            method.native_key = Some(key);
            vm.natives.insert(key, function);
        }
    }
    Ok(())
}

fn uses_script_host_contract(vm: &Vm, application_dex_count: usize, library: u32) -> bool {
    let mut initializes_safe_scope = false;
    let mut compiles_scripts = false;
    for (index, dex) in vm.dexes.iter().take(application_dex_count).enumerate() {
        if index == library as usize {
            continue;
        }
        for index in 0..dex.methods.len() {
            let method = dex.methods.at(index);
            if dex.type_descriptor(method.class) != CONTEXT {
                continue;
            }
            match dex.strings[method.name as usize].as_ref() {
                "initSafeStandardObjects" => initializes_safe_scope = true,
                "compileString" => compiles_scripts = true,
                "getCurrentContext"
                | "enter"
                | "exit"
                | "newObject"
                | "processMicrotasks"
                | "setLanguageVersion"
                | "setClassShutter"
                | "setOptimizationLevel"
                | "setInstructionObserverThreshold"
                | "setMaximumInterpreterStackDepth"
                | "setWrapFactory"
                | "toBoolean"
                | "toNumber"
                | "toString" => {}
                _ => return false,
            }
        }
    }
    initializes_safe_scope && compiles_scripts
}
