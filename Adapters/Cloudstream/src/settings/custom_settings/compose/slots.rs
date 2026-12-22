//! Remembered state is addressed by compiler groups, not by a global call index.
use super::*;
pub(super) fn list_value(vm: &mut Vm, values: Vec<JValue>) -> R {
    let cid = vm
        .ensure_class_by_desc("Ljava/util/ArrayList;")
        .map_err(NatErr::Fatal)?;
    let id = vm.alloc_instance(cid).map_err(NatErr::Fatal)?;
    vm.arena.objects[id as usize].native = Some(Native::List(values));
    Ok(JValue::Obj(id))
}
pub(super) fn path(vm: &Vm, c: JValue) -> String {
    list(vm, get(vm, c, "groups"))
        .last()
        .map(|value| text(vm, *value))
        .unwrap_or_default()
}
fn counter(vm: &mut Vm, c: JValue, key: &str) -> i32 {
    let counters = get(vm, c, "counters");
    let count = get(vm, counters, key).as_int();
    set(vm, counters, key, JValue::Int(count + 1));
    count
}
pub(super) fn reset(vm: &mut Vm, c: JValue) -> R {
    let counters = opaque(vm, "Ljava/lang/Object;")?;
    let active = opaque(vm, "Ljava/lang/Object;")?;
    set(vm, c, "counters", counters);
    set(vm, c, "activeSlots", active);
    set(vm, c, "markers", JValue::Null);
    set(vm, c, "groups", JValue::Null);
    set(vm, c, "dirty", JValue::Int(0));
    Ok(JValue::Null)
}

pub(super) fn track_scope(vm: &mut Vm, c: JValue, scope: JValue) {
    let slot = text(vm, get(vm, c, "lastSlot"));
    set(vm, c, &format!("scope:{slot}"), scope);
}

pub(super) fn remove_inactive(vm: &mut Vm, c: JValue) -> Result<(), NatErr> {
    let active = get(vm, c, "activeSlots");
    let id = c.as_obj() as usize;
    let inactive = |vm: &Vm, key| {
        let key = text(vm, key);
        let slot = key.strip_prefix("scope:").unwrap_or(&key);
        (slot.starts_with("slot:") || slot.starts_with("changed:"))
            && get(vm, active, slot) != JValue::Int(1)
    };
    let Some(Native::Map(entries)) = &vm.arena.objects[id].native else {
        return Ok(());
    };
    let forgotten_scopes: Vec<_> = entries
        .iter()
        .filter(|(key, _)| text(vm, *key).starts_with("scope:") && inactive(vm, *key))
        .map(|(_, scope)| *scope)
        .collect();
    for scope in forgotten_scopes {
        vm.invoke_static(
            "Lkotlinx/coroutines/CoroutineScopeKt;",
            "cancel",
            "(Lkotlinx/coroutines/CoroutineScope;Ljava/util/concurrent/CancellationException;)V",
            vec![scope, JValue::Null],
        )
        .map_err(NatErr::Fatal)?;
    }
    if let Some(Native::Map(mut entries)) = vm.arena.objects[id].native.take() {
        entries.retain(|(key, _)| !inactive(vm, *key));
        vm.arena.objects[id].native = Some(Native::Map(entries));
    }
    Ok(())
}
pub(super) fn start(vm: &mut Vm, c: JValue, key: i32) -> R {
    let prefix = format!("{}/g{key}", path(vm, c));
    let index = counter(vm, c, &prefix);
    let key = vm.alloc_string(&format!("{prefix}:{index}"));
    let mut groups = list(vm, get(vm, c, "groups"));
    groups.push(key);
    let groups = list_value(vm, groups)?;
    set(vm, c, "groups", groups);
    Ok(c)
}
pub(super) fn end(vm: &mut Vm, c: JValue) -> R {
    let mut groups = list(vm, get(vm, c, "groups"));
    groups.pop();
    let groups = list_value(vm, groups)?;
    set(vm, c, "groups", groups);
    Ok(JValue::Null)
}
pub(super) fn read(vm: &mut Vm, c: JValue) -> R {
    let prefix = format!("{}/r", path(vm, c));
    let index = counter(vm, c, &prefix);
    let key = format!("slot:{prefix}:{index}");
    let active = get(vm, c, "activeSlots");
    set(vm, active, &key, JValue::Int(1));
    string(vm, c, "lastSlot", &key);
    let value = get(vm, c, &key);
    let present = matches!(&vm.arena.objects[c.as_obj() as usize].native, Some(Native::Map(entries)) if entries.iter().any(|(name, _)| text(vm, *name) == key));
    if present {
        Ok(value)
    } else {
        runtime::empty(vm)
    }
}
pub(super) fn write(vm: &mut Vm, c: JValue, value: JValue) -> R {
    let key = text(vm, get(vm, c, "lastSlot"));
    set(vm, c, &key, value);
    Ok(JValue::Null)
}
pub(super) fn changed(vm: &mut Vm, c: JValue, value: JValue, identity: bool) -> R {
    let prefix = format!("{}/c", path(vm, c));
    let index = counter(vm, c, &prefix);
    let key = format!("changed:{prefix}:{index}");
    let active = get(vm, c, "activeSlots");
    set(vm, active, &key, JValue::Int(1));
    let old = get(vm, c, &key);
    let equal = if identity || !matches!(value, JValue::Obj(_)) {
        old == value
    } else {
        vm.invoke_static(
            "Lkotlin/jvm/internal/Intrinsics;",
            "areEqual",
            "(Ljava/lang/Object;Ljava/lang/Object;)Z",
            vec![old, value],
        )
        .map_err(NatErr::Fatal)?
        .truthy()
    };
    set(vm, c, &key, value);
    Ok(JValue::Int(i32::from(!equal)))
}

/// Host composables use the same group path and slot lifetime as guest remember.
pub(super) fn remember(vm: &mut Vm, c: JValue, kind: &str, create: impl FnOnce(&mut Vm) -> R) -> R {
    if c.is_null_ref() {
        return Err(failure(vm, "missing composer"));
    }
    let prefix = format!("slot:{}/{kind}", path(vm, c));
    let index = counter(vm, c, &prefix);
    let key = format!("{prefix}:{index}");
    let active = get(vm, c, "activeSlots");
    set(vm, active, &key, JValue::Int(1));
    let previous = get(vm, c, &key);
    if !previous.is_null_ref() {
        return Ok(previous);
    }
    let value = create(vm)?;
    set(vm, c, &key, value);
    Ok(value)
}
pub(super) fn skip(vm: &mut Vm, c: JValue) -> R {
    let prefix = format!("{}/", path(vm, c));
    let active = get(vm, c, "activeSlots");
    let keys = match &vm.arena.objects[c.as_obj() as usize].native {
        Some(Native::Map(entries)) => entries
            .iter()
            .map(|(key, _)| text(vm, *key))
            .filter(|k| {
                k.strip_prefix("slot:")
                    .or_else(|| k.strip_prefix("changed:"))
                    .is_some_and(|s| s.starts_with(&prefix))
            })
            .collect::<Vec<_>>(),
        _ => return Err(failure(vm, "invalid composer")),
    };
    for key in keys {
        set(vm, active, &key, JValue::Int(1))
    }
    Ok(JValue::Null)
}
