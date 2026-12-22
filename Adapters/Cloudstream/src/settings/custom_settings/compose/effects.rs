//! Commit guest effects only after composition succeeds. Each view retains its
//! own registrations; leaving a group or changing a key disposes the old result.
use super::*;

pub(super) fn schedule(vm: &mut Vm, a: &[JValue]) -> R {
    let c = a[2];
    let slot = slots::remember(vm, c, "disposable", |vm| opaque(vm, "Ljava/lang/Object;"))?;
    let view = get(vm, c, "view");
    set(vm, slot, "nextKey", a[0]);
    set(vm, slot, "block", a[1]);
    let mut pending = list(vm, get(vm, view, "pendingDisposables"));
    pending.push(slot);
    let pending = slots::list_value(vm, pending)?;
    set(vm, view, "pendingDisposables", pending);
    Ok(JValue::Null)
}

pub(super) fn commit(vm: &mut Vm, view: JValue) -> R {
    let pending = get(vm, view, "pendingDisposables");
    let next = list(vm, pending);
    for slot in list(vm, get(vm, view, "disposables")).into_iter().rev() {
        let result = get(vm, slot, "result");
        if result.is_null_ref() {
            continue;
        }
        if next.contains(&slot)
            && vm
                .invoke_static(
                    "Lkotlin/jvm/internal/Intrinsics;",
                    "areEqual",
                    "(Ljava/lang/Object;Ljava/lang/Object;)Z",
                    vec![get(vm, slot, "key"), get(vm, slot, "nextKey")],
                )
                .map_err(NatErr::Fatal)?
                .truthy()
        {
            continue;
        }
        set(vm, slot, "result", JValue::Null);
        invoke(vm, result, "dispose", "()V", vec![])?;
    }
    set(vm, view, "disposables", pending);
    set(vm, view, "pendingDisposables", JValue::Null);
    for slot in next {
        let block = get(vm, slot, "block");
        set(vm, slot, "block", JValue::Null);
        if get(vm, slot, "result").is_null_ref() {
            let scope = opaque(vm, "Landroidx/compose/runtime/DisposableEffectScope;")?;
            let result = callback(vm, block, vec![scope])?;
            if result.is_null_ref() {
                return Err(failure(vm, "missing DisposableEffectResult"));
            }
            set(vm, slot, "result", result);
            set(vm, slot, "key", get(vm, slot, "nextKey"));
        }
    }
    Ok(JValue::Null)
}

// A settings invocation produces one snapshot. Run producers on the guest
// scheduler, not inline: a ticker must not hold the snapshot open indefinitely.
pub(super) fn produce(vm: &mut Vm, a: &[JValue]) -> R {
    let c = a[2];
    let state = slots::remember(vm, c, "producer", |vm| {
        let state = opaque(vm, "Landroidx/compose/runtime/ProduceStateScope;")?;
        set(vm, state, "value", a[0]);
        set(vm, state, "producer", a[1]);
        Ok(state)
    })?;
    let view = get(vm, c, "view");
    let mut states = list(vm, get(vm, view, "pendingProducers"));
    states.push(state);
    let states = slots::list_value(vm, states)?;
    set(vm, view, "pendingProducers", states);
    Ok(state)
}

pub(super) fn launch(vm: &mut Vm, view: JValue) -> R {
    let pending = get(vm, view, "pendingProducers");
    let states = list(vm, pending);
    for state in list(vm, get(vm, view, "producers")) {
        if !states.contains(&state) {
            cancel(vm, state)?;
        }
    }
    set(vm, view, "producers", pending);
    set(vm, view, "pendingProducers", JValue::Null);
    for state in states {
        if !get(vm, state, "job").is_null_ref() {
            continue;
        }
        if !dexvm::vm::scheduler::active(vm) {
            return Err(failure(vm, "state producer requires a scheduler"));
        }
        let block = get(vm, state, "producer");
        let job=vm.invoke_static("Lkotlinx/coroutines/BuildersKt;","launch$default","(Lkotlinx/coroutines/CoroutineScope;Lkotlin/coroutines/CoroutineContext;Lkotlinx/coroutines/CoroutineStart;Lkotlin/jvm/functions/Function2;ILjava/lang/Object;)Lkotlinx/coroutines/Job;",vec![state,JValue::Null,JValue::Null,block,JValue::Int(3),JValue::Null]).map_err(NatErr::Fatal)?;
        set(vm, state, "job", job);
        dexvm::vm::scheduler::start_pending(vm, job.as_obj())?;
    }
    Ok(JValue::Null)
}
fn cancel(vm: &mut Vm, state: JValue) -> R {
    let job = get(vm, state, "job");
    if !job.is_null_ref() {
        vm.invoke_static("Lkotlinx/coroutines/Job;","cancel$default","(Lkotlinx/coroutines/Job;Ljava/util/concurrent/CancellationException;ILjava/lang/Object;)V",vec![job,JValue::Null,JValue::Int(1),JValue::Null]).map_err(NatErr::Fatal)?;
        set(vm, state, "job", JValue::Null);
    }
    Ok(JValue::Null)
}
pub(super) fn finish(vm: &mut Vm, view: JValue) -> R {
    for state in list(vm, get(vm, view, "producers")) {
        cancel(vm, state)?;
    }
    set(vm, view, "producers", JValue::Null);
    Ok(JValue::Null)
}

// Run a keyed launch once per slot. Background jobs cannot outlive a snapshot;
// the slot marker prevents replay of work when a later action recomposes.
pub(super) fn launched(vm: &mut Vm, a: &[JValue]) -> R {
    let c = a[2];
    let slot = slots::remember(vm, c, "launch", |vm| opaque(vm, "Ljava/lang/Object;"))?;
    let same = !get(vm, slot, "scheduled").is_null_ref()
        && vm
            .invoke_static(
                "Lkotlin/jvm/internal/Intrinsics;",
                "areEqual",
                "(Ljava/lang/Object;Ljava/lang/Object;)Z",
                vec![get(vm, slot, "key"), a[0]],
            )
            .map_err(NatErr::Fatal)?
            .truthy();
    if !same {
        cancel(vm, slot)?;
        set(vm, slot, "scheduled", JValue::Int(1));
        set(vm, slot, "key", a[0]);
        set(vm, slot, "producer", a[1]);
    }
    if !same || !get(vm, slot, "job").is_null_ref() {
        let view = get(vm, c, "view");
        let mut pending = list(vm, get(vm, view, "pendingProducers"));
        pending.push(slot);
        let pending = slots::list_value(vm, pending)?;
        set(vm, view, "pendingProducers", pending);
    }
    Ok(JValue::Null)
}
