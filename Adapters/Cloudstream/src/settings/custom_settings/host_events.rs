//! SDK application events belong to the host facade, not the bundled Android activity UI.
use super::*;
const MAIN: &str = "Lcom/lagradost/cloudstream3/MainActivity;";
const COMPANION: &str = "Lcom/lagradost/cloudstream3/MainActivity$Companion;";
const ACTIVITY: &str = "Landroidx/appcompat/app/AppCompatActivity;";
const LIFECYCLE: &str = "Landroidx/lifecycle/Lifecycle;";
pub(super) fn lifecycle(vm: &mut Vm, args: &[JValue]) -> R {
    let current = get(vm, args[0], "lifecycle");
    if !current.is_null_ref() {
        return Ok(current);
    }
    let current = allocate(vm, LIFECYCLE)?;
    set(vm, args[0], "lifecycle", current);
    Ok(current)
}
fn no_android_lifecycle(_: &mut Vm, _: &[JValue]) -> R {
    // The guest activity is scoped to the current invocation. No Android activity events arrive.
    Ok(JValue::Null)
}
fn is_finished(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(JValue::Int(i32::from(
        get(vm, args[0], "finished") == JValue::Int(1),
    )))
}
fn finish(vm: &mut Vm, args: &[JValue]) -> R {
    super::lifecycle::destroy(vm, args[0])?;
    set(vm, args[0], "finished", JValue::Int(1));
    Ok(JValue::Null)
}
fn event(vm: &mut Vm, key: &str) -> R {
    let host = activity(vm, &[])?;
    let existing = get(vm, host, key);
    if !existing.is_null_ref() {
        return Ok(existing);
    }
    let event = new(vm, "Lcom/lagradost/cloudstream3/utils/Event;")?;
    invoke(vm, event, "<init>", "()V", vec![])?;
    set(vm, host, key, event);
    Ok(event)
}
pub fn install(vm: &mut Vm) -> Result<(), String> {
    vm.define_host_class("Landroidx/lifecycle/LifecycleOwner;")
        .map_err(|e| e.to_string())?;
    let observer = vm
        .define_host_class("Landroidx/lifecycle/LifecycleObserver;")
        .map_err(|e| e.to_string())?;
    let default_observer = vm
        .define_host_class("Landroidx/lifecycle/DefaultLifecycleObserver;")
        .map_err(|e| e.to_string())?;
    vm.classes[default_observer as usize]
        .interfaces
        .push(observer);
    register(
        vm,
        ACTIVITY,
        "getLifecycle",
        "()Landroidx/lifecycle/Lifecycle;",
        true,
        lifecycle,
    )?;
    // D8 moves Java interface defaults to a companion class. These callbacks
    // have empty default bodies; overrides remain on the guest observer.
    for name in [
        "$default$onCreate", "$default$onStart", "$default$onResume",
        "$default$onPause", "$default$onStop", "$default$onDestroy",
    ] {
        register(
            vm,
            "Landroidx/lifecycle/DefaultLifecycleObserver$-CC;",
            name,
            "(Landroidx/lifecycle/DefaultLifecycleObserver;Landroidx/lifecycle/LifecycleOwner;)V",
            false,
            no_android_lifecycle,
        )?;
    }
    for name in ["addObserver", "removeObserver"] {
        register(
            vm,
            LIFECYCLE,
            name,
            "(Landroidx/lifecycle/LifecycleObserver;)V",
            true,
            no_android_lifecycle,
        )?;
    }
    for name in ["isFinishing", "isDestroyed"] {
        register(
            vm,
            "Landroidx/appcompat/app/AppCompatActivity;",
            name,
            "()Z",
            true,
            is_finished,
        )?;
    }
    register(
        vm,
        "Landroidx/appcompat/app/AppCompatActivity;",
        "finish",
        "()V",
        true,
        finish,
    )?;
    let main = vm.define_host_class(MAIN).map_err(|e| e.to_string())?;
    let activity = vm
        .ensure_class_by_desc("Landroidx/appcompat/app/AppCompatActivity;")
        .map_err(|e| e.to_string())?;
    vm.classes[main as usize].superclass = Some(activity);
    vm.define_host_class(COMPANION).map_err(|e| e.to_string())?;
    register(
        vm,
        COMPANION,
        "getReloadHomeEvent",
        "()Lcom/lagradost/cloudstream3/utils/Event;",
        true,
        |vm, _| event(vm, "reloadHomeEvent"),
    )?;
    register(
        vm,
        COMPANION,
        "getBookmarksUpdatedEvent",
        "()Lcom/lagradost/cloudstream3/utils/Event;",
        true,
        |vm, _| event(vm, "bookmarksUpdatedEvent"),
    )?;
    register(
        vm,
        COMPANION,
        "getAfterPluginsLoadedEvent",
        "()Lcom/lagradost/cloudstream3/utils/Event;",
        true,
        |vm, _| event(vm, "afterPluginsLoadedEvent"),
    )?;
    register(
        vm,
        COMPANION,
        "getMainPluginsLoadedEvent",
        "()Lcom/lagradost/cloudstream3/utils/Event;",
        true,
        |vm, _| event(vm, "mainPluginsLoadedEvent"),
    )?;
    register(
        vm,
        COMPANION,
        "getReloadAccountEvent",
        "()Lcom/lagradost/cloudstream3/utils/Event;",
        true,
        |vm, _| event(vm, "reloadAccountEvent"),
    )?;
    let companion = new(vm, COMPANION).map_err(|e| format!("{e:?}"))?;
    let field = (vm.intern("Companion"), vm.intern(COMPANION));
    vm.classes[main as usize]
        .static_fields
        .insert(field, (main, 0));
    vm.classes[main as usize].statics = vec![companion];
    vm.classes[main as usize].statics_lazy = vec![None];
    Ok(())
}
