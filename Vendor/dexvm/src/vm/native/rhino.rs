//! Execute sealed Rhino script scopes in the bundled native JavaScript engine.
//! Ordinary Rhino contexts continue to use their Java implementations.
use super::*;
use crate::vm::FieldRef;
use rquickjs::{
    function::Args, ArrayBuffer, Context, Ctx, Exception, Function, Persistent, Runtime, Value,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

mod allocator;
use allocator::*;
mod values;
use values::*;

const CONTEXT: &str = "Lorg/mozilla/javascript/Context;";
const OBJECT: &str = "Lorg/mozilla/javascript/NativeObject;";
const SCRIPTABLE: &str = "Lorg/mozilla/javascript/ScriptableObject;";
const FUNCTION: &str = "Lorg/mozilla/javascript/InterpretedFunction;";
const BUFFER: &str = "Lorg/mozilla/javascript/typedarrays/NativeArrayBuffer;";
const UNDEFINED: &str = "Lorg/mozilla/javascript/Undefined;";
const CALL: &str = "(Lorg/mozilla/javascript/Context;Lorg/mozilla/javascript/Scriptable;Lorg/mozilla/javascript/Scriptable;[Ljava/lang/Object;)Ljava/lang/Object;";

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
    // A package that never calls Rhino must not resolve the SDK's Context.
    let library = vm
        .application_dexes()
        .position(|dex| dex.class_by_descriptor(CONTEXT).is_some());
    if !uses_script_host_contract(vm, application_dex_count, library)
        || vm.class_location(CONTEXT).is_none()
    {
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

fn uses_script_host_contract(
    vm: &Vm,
    application_dex_count: usize,
    library: Option<usize>,
) -> bool {
    let mut initializes_safe_scope = false;
    let mut compiles_scripts = false;
    for (index, dex) in vm.dexes.iter().take(application_dex_count).enumerate() {
        if Some(index) == library {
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
