//! app.cash.quickjs.QuickJs host implementation backed by a real QuickJS
//! engine via `rquickjs`. `evaluate` executes JavaScript and converts the
//! result to VM values; `compile`/`execute` round-trip a compiled-script token
//! (QuickJS bytecode export is not exposed by rquickjs, so the source stays
//! embedded and the returned byte array just identifies it).

use super::*;

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use rquickjs::{Context, Runtime, Value};

use crate::vm::object::QuickJsHost;

fn quickjs_payload(vm: &mut Vm, v: JValue) -> Result<Rc<QuickJsHost>, NatErr> {
    let npe = npe(vm);
    match payload(vm, v) {
        Some(Native::QuickJs(host)) => Ok(Rc::clone(host)),
        _ => Err(npe),
    }
}

fn quickjs_create(vm: &mut Vm, _args: &[JValue]) -> R {
    vm.execution.check().map_err(nat_fatal)?;
    // Reserve each live engine's maximum heap alongside the guest objects.
    const MIB: usize = 1024 * 1024;
    let heap_limits: &[usize] = if vm.execution.memory_pressure.is_some() {
        &[4 * MIB, 2 * MIB, MIB, MIB / 2]
    } else {
        &[32 * MIB]
    };
    let Some(heap_limit) = heap_limits.iter().copied().find(|&bytes| {
        vm.arena.can_reserve_native_object(bytes) && vm.execution.check_allocation(bytes).is_ok()
    }) else {
        return Err(guest_exception(
            vm,
            "Ljava/lang/OutOfMemoryError;",
            "guest JavaScript heap reservation denied",
        ));
    };
    log::debug!("quickjs: creating engine");
    let rt = Runtime::new().map_err(|e| iae(vm, format!("quickjs runtime: {e}")))?;
    rt.set_memory_limit(heap_limit);
    rt.set_max_stack_size(256 * 1024);
    let control = vm.execution.clone();
    rt.set_interrupt_handler(Some(Box::new(move || control.interrupted())));
    let ctx = Context::full(&rt).map_err(|e| iae(vm, format!("quickjs context: {e}")))?;
    let host = Rc::new(QuickJsHost {
        heap_limit,
        rt: Rc::new(rt),
        ctx: Rc::new(ctx),
        next: RefCell::new(1),
        scripts: RefCell::new(HashMap::new()),
    });
    alloc(vm, "Lapp/cash/quickjs/QuickJs;", Native::QuickJs(host))
}

#[test]
fn quickjs_uses_a_smaller_heap_when_headroom_is_limited() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    vm.execution.memory_pressure = Some(Rc::new(|bytes| bytes > 1024 * 1024));
    let engine = quickjs_create(&mut vm, &[]).unwrap();
    let script = new_str(&mut vm, "2 + 3");
    let result = quickjs_evaluate(&mut vm, &[engine, script]).unwrap();
    assert_eq!(double_of(&vm, result), 5.0);
}

#[test]
fn quickjs_releases_the_heap_reservation_when_the_engine_is_reclaimed() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    vm.arena.limits.bytes = 34 * 1024 * 1024;
    vm.arena.enforce_limits = true;
    let engine = quickjs_create(&mut vm, &[]).unwrap();
    assert!(matches!(
        quickjs_create(&mut vm, &[]),
        Err(NatErr::Throw(_))
    ));
    assert!(vm.arena.reclaim(engine.as_obj()));
    assert!(quickjs_create(&mut vm, &[]).is_ok());
}

fn js_to_jvalue(vm: &mut Vm, v: &Value) -> Result<JValue, NatErr> {
    if v.is_null() || v.is_undefined() {
        return Ok(JValue::Null);
    }
    if let Some(b) = v.as_bool() {
        return Ok(JValue::Int(i32::from(b)));
    }
    if let Some(n) = v.as_number() {
        return Ok(JValue::Double(n));
    }
    if let Some(s) = v.as_string() {
        let s = s
            .to_string()
            .map_err(|e| nat_fatal(JvmError::Resolution(format!("quickjs string: {e}"))))?;
        return Ok(new_str(vm, &s));
    }
    log::warn!("quickjs: non-primitive result downgraded to null");
    Ok(JValue::Null)
}

fn quickjs_evaluate(vm: &mut Vm, args: &[JValue]) -> R {
    let src = jstr(vm, args[1])?;
    let host = quickjs_payload(vm, args[0])?;
    host.ctx.with(|ctx| match ctx.eval::<Value, _>(src) {
        Ok(value) => js_to_jvalue(vm, &value),
        Err(e) => {
            log::warn!("quickjs: evaluate failed: {e}");
            Err(nat_fatal(JvmError::Fatal(
                "guest JavaScript execution failed or exceeded its limits".into(),
            )))
        }
    })
}

fn quickjs_close(vm: &mut Vm, args: &[JValue]) -> R {
    let host = quickjs_payload(vm, args[0])?;
    *host.scripts.borrow_mut() = HashMap::new();
    vm.arena.update_payload_size(args[0].as_obj());
    Ok(JValue::Null)
}

fn quickjs_compile(vm: &mut Vm, args: &[JValue]) -> R {
    let src = jstr(vm, args[1])?;
    let name = match args[2] {
        JValue::Null => String::new(),
        _ => jstr(vm, args[2]).unwrap_or_default(),
    };
    let host = quickjs_payload(vm, args[0])?;
    vm.execution
        .check_allocation(src.capacity().saturating_add(name.capacity()))
        .map_err(nat_fatal)?;
    let mut next = host.next.borrow_mut();
    let token = *next;
    *next += 1;
    let token = token.to_le_bytes().to_vec();
    host.scripts.borrow_mut().insert(token.clone(), (src, name));
    vm.arena.update_payload_size(args[0].as_obj());
    alloc_arr(vm, "B", token.len(), move || {
        ArrayData::Byte(token.iter().map(|&b| b as i8).collect())
    })
}

fn quickjs_execute(vm: &mut Vm, args: &[JValue]) -> R {
    let bytes = bytes_of(vm, args[1]).ok_or_else(|| npe(vm))?;
    let host = quickjs_payload(vm, args[0])?;
    let script = host
        .scripts
        .borrow()
        .get(&bytes)
        .cloned()
        .ok_or_else(|| iae(vm, "quickjs: unknown script token"))?;
    host.ctx.with(|ctx| match ctx.eval::<Value, _>(script.0) {
        Ok(value) => js_to_jvalue(vm, &value),
        Err(e) => {
            log::warn!("quickjs: execute failed: {e}");
            Err(nat_fatal(JvmError::Fatal(
                "guest JavaScript execution failed or exceeded its limits".into(),
            )))
        }
    })
}

pub(crate) const QUICKJS_TABLE: &[NativeEntry] = binding_table! {
    ["Lapp/cash/quickjs/QuickJs;"]
        static "create" "()Lapp/cash/quickjs/QuickJs;" => quickjs_create;
        instance "evaluate" "(Ljava/lang/String;)Ljava/lang/Object;" => quickjs_evaluate;
        instance "close" "()V" => quickjs_close;
        instance "compile" "(Ljava/lang/String;Ljava/lang/String;)[B" => quickjs_compile;
        instance "execute" "([B)Ljava/lang/Object;" => quickjs_execute;
};
