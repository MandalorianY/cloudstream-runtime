//! Guest jobs belong to the lifecycle, not to the app or a shared dispatcher.
use super::*;

mod observers;

const OWNER: &str = "Landroidx/lifecycle/LifecycleOwner;";
const VIEW: &str = "Ldexvm/internal/FragmentViewOwner;";
const SCOPE: &str = "Landroidx/lifecycle/LifecycleCoroutineScope;";
const FRAGMENT: &str = "Landroidx/fragment/app/Fragment;";
const JOBS: &str = "Lkotlinx/coroutines/CoroutineScopeKt;";

fn view_owner(vm: &mut Vm, a: &[JValue]) -> R {
    let fragment = a[0];
    if get(vm, fragment, "fragmentView").is_null_ref()
        || get(vm, fragment, "detached") == JValue::Int(1)
    {
        return Err(failure(vm, "fragment has no active view"));
    }
    let existing = get(vm, fragment, "viewLifecycleOwner");
    if !existing.is_null_ref() {
        return Ok(existing);
    }
    let owner = allocate(vm, VIEW)?;
    set(vm, fragment, "viewLifecycleOwner", owner);
    Ok(owner)
}

fn scope(vm: &mut Vm, a: &[JValue]) -> R {
    if a[0].is_null_ref() {
        return Err(failure(vm, "null lifecycle owner"));
    }
    let lifecycle = invoke(
        vm,
        a[0],
        "getLifecycle",
        "()Landroidx/lifecycle/Lifecycle;",
        vec![],
    )?;
    if lifecycle.is_null_ref() {
        return Err(failure(vm, "missing lifecycle"));
    }
    let current = get(vm, lifecycle, "scope");
    if !current.is_null_ref() {
        return Ok(current);
    }
    let dispatcher = vm
        .invoke_static(
            "Lkotlinx/coroutines/Dispatchers;",
            "getMain",
            "()Lkotlinx/coroutines/MainCoroutineDispatcher;",
            vec![],
        )
        .map_err(NatErr::Fatal)?;
    let owned = vm.create_owned_coroutine_scope(dispatcher)?;
    let context = invoke(
        vm,
        owned,
        "getCoroutineContext",
        "()Lkotlin/coroutines/CoroutineContext;",
        vec![],
    )?;
    let result = vm
        .alloc_native(SCOPE, Native::CoroutineScope { context })
        .map_err(NatErr::Fatal)?;
    set(vm, lifecycle, "scope", result);
    if get(vm, lifecycle, "destroyed") == JValue::Int(1) {
        cancel(vm, result)?;
    }
    Ok(result)
}

fn cancel(vm: &mut Vm, scope: JValue) -> R {
    vm.invoke_static(
        JOBS,
        "cancel",
        "(Lkotlinx/coroutines/CoroutineScope;Ljava/util/concurrent/CancellationException;)V",
        vec![scope, JValue::Null],
    )
    .map_err(NatErr::Fatal)
}

pub(super) fn destroy(vm: &mut Vm, owner: JValue) -> R {
    if owner.is_null_ref() {
        return Ok(JValue::Null);
    }
    let lifecycle = host_events::lifecycle(vm, &[owner])?;
    if get(vm, lifecycle, "destroyed") != JValue::Int(1) {
        set(vm, lifecycle, "destroyed", JValue::Int(1));
        // Guest callbacks may throw. Always detach subscriptions and cancel jobs.
        let result = observers::destroy(vm, lifecycle);
        live_data::destroy(vm, lifecycle)?;
        let current = get(vm, lifecycle, "scope");
        if !current.is_null_ref() {
            cancel(vm, current)?;
        }
        result?;
    }
    Ok(JValue::Null)
}

pub(super) fn destroy_view(vm: &mut Vm, fragment: JValue) -> R {
    let owner = get(vm, fragment, "viewLifecycleOwner");
    if !owner.is_null_ref() {
        destroy(vm, owner)?;
        set(vm, fragment, "viewLifecycleOwner", JValue::Null);
    }
    set(vm, fragment, "fragmentView", JValue::Null);
    Ok(JValue::Null)
}

pub(super) fn install(vm: &mut Vm) -> Result<(), String> {
    vm.define_host_class("Landroidx/lifecycle/Lifecycle;")
        .map_err(|e| e.to_string())?;
    observers::install(vm)?;
    live_data::install(vm)?;
    let owner = vm.ensure_class_by_desc(OWNER).map_err(|e| e.to_string())?;
    for desc in [FRAGMENT, "Landroidx/fragment/app/FragmentActivity;", VIEW] {
        let class = vm
            .ensure_class_by_desc(desc)
            .or_else(|_| vm.define_host_class(desc))
            .map_err(|e| e.to_string())?;
        let interfaces = &mut vm.classes[class as usize].interfaces;
        if !interfaces.contains(&owner) {
            interfaces.push(owner);
        }
        register(
            vm,
            desc,
            "getLifecycle",
            "()Landroidx/lifecycle/Lifecycle;",
            true,
            host_events::lifecycle,
        )?;
    }
    register(
        vm,
        FRAGMENT,
        "getViewLifecycleOwner",
        "()Landroidx/lifecycle/LifecycleOwner;",
        true,
        view_owner,
    )?;
    register(
        vm,
        "Landroidx/lifecycle/LifecycleOwnerKt;",
        "getLifecycleScope",
        "(Landroidx/lifecycle/LifecycleOwner;)Landroidx/lifecycle/LifecycleCoroutineScope;",
        false,
        scope,
    )
}

#[test]
fn view_jobs_cancel_without_cancelling_fragment_or_peer() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    install(&mut vm).unwrap();
    let fragment = allocate(&mut vm, FRAGMENT).unwrap();
    let peer = allocate(&mut vm, FRAGMENT).unwrap();
    assert!(view_owner(&mut vm, &[fragment]).is_err());
    let root = allocate(&mut vm, "Landroid/view/View;").unwrap();
    set(&mut vm, fragment, "fragmentView", root);
    let view = view_owner(&mut vm, &[fragment]).unwrap();
    let a = scope(&mut vm, &[view]).unwrap();
    let b = scope(&mut vm, &[fragment]).unwrap();
    let c = scope(&mut vm, &[peer]).unwrap();
    assert_eq!(a, scope(&mut vm, &[view]).unwrap());
    let active = |vm: &mut Vm, v| {
        vm.invoke_static(
            JOBS,
            "isActive",
            "(Lkotlinx/coroutines/CoroutineScope;)Z",
            vec![v],
        )
        .unwrap()
    };
    assert_eq!(active(&mut vm, a), JValue::Int(1));
    destroy_view(&mut vm, fragment).unwrap();
    assert_eq!(active(&mut vm, a), JValue::Int(0));
    assert_eq!(active(&mut vm, b), JValue::Int(1));
    destroy(&mut vm, fragment).unwrap();
    assert_eq!(active(&mut vm, b), JValue::Int(0));
    assert_eq!(active(&mut vm, c), JValue::Int(1));
}

#[cfg(test)]
mod observer_tests;
