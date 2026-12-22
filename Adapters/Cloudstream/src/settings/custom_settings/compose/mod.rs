//! Headless Compose execution. Guest state and callbacks are retained by the VM;
//! layout and controls are emitted through the same tree as Android Views.
mod containers;
mod effects;
mod nodes;
mod portable;
mod registration;
mod runtime;
mod semantics;
mod slider;
mod slots;
mod text_fields;
mod typography;
mod widgets;
use super::*;
use dexvm::vm::parse_sig;
const COMPOSER: &str = "Landroidx/compose/runtime/Composer;";
const VIEW: &str = "Landroidx/compose/ui/platform/ComposeView;";

pub(super) fn install(vm: &mut Vm) -> Result<(), String> {
    registration::install(vm, registration::Mode::Settings)
}
pub(super) fn install_values(vm: &mut Vm) -> Result<(), String> {
    registration::install(vm, registration::Mode::Values)
}
fn node_value(vm: &mut Vm, class: &str) -> R {
    if installed_activity(vm).is_some() {
        new(vm, class)
    } else {
        opaque(vm, class)
    }
}
const DETACHED: &str = "Lapp/cloudstream/DetachedComposition;";
fn has_detached_composition(vm: &mut Vm) -> bool {
    let id = vm.intern(DETACHED);
    vm.class_by_desc.contains_key(&id)
}
fn composer(vm: &mut Vm) -> R {
    // A detached ComposeView has no settings Activity and must not install
    // SettingsRoots: other host services use that class to detect settings mode.
    let Some(host) = installed_activity(vm) else {
        let id = vm.define_host_class(DETACHED).map_err(NatErr::Fatal)? as usize;
        if let Some(value) = vm.classes[id].statics.first() {
            return Ok(*value);
        }
        let c = opaque(vm, COMPOSER)?;
        vm.classes[id].statics.push(c);
        vm.classes[id].statics_lazy.push(None);
        return Ok(c);
    };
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
    let view = if get(vm, target, "composeView").is_null_ref() {
        target
    } else {
        get(vm, target, "composeView")
    };
    let source = get(vm, target, "interactionSource");
    match action["kind"].as_str() {
        Some("text") => return text_fields::edit(vm, target, action),
        Some("click") => {
            portable::press(vm, source, |vm| {
                callback(vm, get(vm, target, "click"), vec![])
            })?;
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
            portable::press(vm, source, |vm| {
                callback(vm, get(vm, target, "composeChange"), vec![value])
            })?;
        }
        Some("back") => {
            let back = get(vm, target, "backHandler");
            callback(
                vm,
                if back.is_null_ref() {
                    get(vm, target, "onDismiss")
                } else {
                    back
                },
                vec![],
            )?;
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
