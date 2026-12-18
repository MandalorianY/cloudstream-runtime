//! Headless Compose execution. Guest state and callbacks are retained by the VM;
//! layout and controls are emitted through the same tree as Android Views.
mod containers;
mod registration;
mod runtime;
mod semantics;
mod slots;
mod text_fields;
mod widgets;
use super::*;
use dexvm::vm::parse_sig;
const COMPOSER: &str = "Landroidx/compose/runtime/Composer;";
const VIEW: &str = "Landroidx/compose/ui/platform/ComposeView;";

pub(super) fn install(vm: &mut Vm) -> Result<(), String> {
    registration::install(vm)
}
fn composer(vm: &mut Vm) -> R {
    let host = activity(vm, &[])?;
    let current = get(vm, host, "composer");
    if !current.is_null_ref() {
        return Ok(current);
    }
    let value = new(vm, COMPOSER)?;
    set(vm, host, "composer", value);
    Ok(value)
}
fn opaque(vm: &mut Vm, class: &str) -> R {
    if class == "Ljava/lang/String;" {
        return Ok(vm.alloc_string(""));
    }
    vm.define_host_class(class).map_err(NatErr::Fatal)?;
    let cid = vm.ensure_class_by_desc(class).map_err(NatErr::Fatal)?;
    let value = JValue::Obj(vm.alloc_instance(cid).map_err(NatErr::Fatal)?);
    vm.arena.objects[value.as_obj() as usize].native = Some(Native::Map(vec![]));
    Ok(value)
}
fn boxed_int(vm: &mut Vm, value: i32) -> R {
    let value_object = opaque(vm, "Ljava/lang/Integer;")?;
    vm.arena.objects[value_object.as_obj() as usize].native = Some(Native::IntBox(value));
    Ok(value_object)
}
fn callback(vm: &mut Vm, value: JValue, args: Vec<JValue>) -> R {
    if value.is_null_ref() {
        return Ok(JValue::Null);
    }
    let signature = format!(
        "({})Ljava/lang/Object;",
        "Ljava/lang/Object;".repeat(args.len())
    );
    invoke(vm, value, "invoke", &signature, args)
}
fn compose_callback(vm: &mut Vm, value: JValue) -> R {
    let composer = composer(vm)?;
    let changed = boxed_int(vm, 1)?;
    callback(vm, value, vec![composer, changed])
}
fn dispatch(vm: &mut Vm, a: &[JValue]) -> R {
    let (class, name, sig) = vm
        .native_method()
        .ok_or_else(|| failure(vm, "missing Compose call context"))?;
    let class = vm.str_of(class).to_string();
    let name = vm.str_of(name).to_string();
    let signature = vm.str_of(sig).to_string();
    runtime::dispatch(vm, &class, &name, &signature, a)
}

pub(super) fn act(vm: &mut Vm, target: JValue, action: &Value) -> R {
    let view = get(vm, target, "composeView");
    match action["kind"].as_str() {
        Some("text") => return text_fields::edit(vm, target, action),
        Some("click") => {
            callback(vm, get(vm, target, "click"), vec![])?;
        }
        Some("toggle") => {
            let checked = JValue::Int(i32::from(
                action["checked"]
                    .as_bool()
                    .ok_or_else(|| failure(vm, "missing toggle"))?,
            ));
            let value = vm
                .invoke_static(
                    "Ljava/lang/Boolean;",
                    "valueOf",
                    "(Z)Ljava/lang/Boolean;",
                    vec![checked],
                )
                .map_err(NatErr::Fatal)?;
            callback(vm, get(vm, target, "composeChange"), vec![value])?;
        }
        Some("back") => {
            callback(vm, get(vm, target, "onDismiss"), vec![])?;
        }
        _ => return Err(failure(vm, "invalid Compose control action")),
    }
    let root = roots(vm)?;
    let mut pending = vec![vm.classes[root as usize].statics[1]];
    while let Some(node) = pending.pop() {
        if !view.is_null_ref() && node == view {
            runtime::render(vm, view)?;
            break;
        }
        pending.extend(list(vm, get(vm, node, "children")));
    }
    Ok(JValue::Null)
}

#[cfg(test)]
mod tests;
