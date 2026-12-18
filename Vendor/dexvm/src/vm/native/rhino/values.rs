//! Conversion between the sealed guest script realm and JVM values.

use super::*;
use rquickjs::{function::Rest, IntoJs};

pub(super) fn js_object<'js>(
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

pub(super) fn obj_args(vm: &Vm, value: JValue) -> Vec<JValue> {
    match payload(vm, value) {
        Some(Native::Array(ArrayData::Obj(values))) => values.clone(),
        _ => Vec::new(),
    }
}

pub(super) fn from_js(vm: &mut Vm, scope: &Rc<Scope>, value: Value<'_>) -> R {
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

pub(super) fn to_js<'js>(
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
