//! SDK application events belong to the host facade, not the bundled Android activity UI.
use super::*;
const MAIN: &str = "Lcom/lagradost/cloudstream3/MainActivity;";
const COMPANION: &str = "Lcom/lagradost/cloudstream3/MainActivity$Companion;";
const LIFECYCLE: &str = "Landroidx/lifecycle/Lifecycle;";
pub(super) fn lifecycle(vm: &mut Vm, args: &[JValue]) -> R {
    let current = get(vm, args[0], "lifecycle");
    if !current.is_null_ref() {
        return Ok(current);
    }
    let current = allocate(vm, LIFECYCLE)?;
    set(vm, current, "owner", args[0]);
    set(vm, args[0], "lifecycle", current);
    Ok(current)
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
        "getReloadLibraryEvent",
        "()Lcom/lagradost/cloudstream3/utils/Event;",
        true,
        |vm, _| event(vm, "reloadLibraryEvent"),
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

#[test]
fn library_reload_is_a_stable_event_distinct_from_home_reload() {
    let package = include_bytes!("../../../../../Tests/Fixtures/custom-settings.cs3");
    let mut runtime = crate::Runtime::prepare(package, crate::bundled_sdk::BUNDLED_SDK).unwrap();
    let vm = runtime.context.vm();
    super::install(vm).unwrap();
    let field = dexvm::vm::FieldRef {
        class_desc: vm.intern(MAIN),
        name: vm.intern("Companion"),
        ty: vm.intern(COMPANION),
    };
    let companion = vm.static_field_get(field).unwrap();
    let mut getter = |name| {
        invoke(
            vm,
            companion,
            name,
            "()Lcom/lagradost/cloudstream3/utils/Event;",
            vec![],
        )
        .unwrap()
    };
    let library = getter("getReloadLibraryEvent");
    assert!(!library.is_null_ref());
    assert_eq!(library, getter("getReloadLibraryEvent"));
    assert_ne!(library, getter("getReloadHomeEvent"));
}
