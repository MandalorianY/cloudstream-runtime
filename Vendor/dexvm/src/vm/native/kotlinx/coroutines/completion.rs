//! Job completion, callbacks, and await/join operations.

use super::*;

pub(crate) fn completable_deferred_default(vm: &mut Vm, _args: &[JValue]) -> R {
    alloc(
        vm,
        "Lkotlinx/coroutines/CompletableDeferred;",
        Native::pending_job(None),
    )
}
pub(crate) fn deferred_await(vm: &mut Vm, args: &[JValue]) -> R {
    job_start(vm, args)?;
    while scheduler::active(vm)
        && matches!(
            payload(vm, args[0]),
            Some(Native::Deferred {
                completed: false,
                ..
            })
        )
    {
        scheduler::wait_on(vm, args[0].as_obj())?;
    }
    match payload(vm, args[0]) {
        Some(Native::Deferred { value, error, .. }) => match error {
            JValue::Obj(e) => Err(NatErr::Throw(*e)),
            _ => Ok(*value),
        },
        _ => Err(npe(vm)),
    }
}

pub(super) fn deferred_is_completed(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Deferred { completed, .. });
    Ok(JValue::Int(i32::from(*completed)))
}

pub(super) fn job_is_active(vm: &mut Vm, args: &[JValue]) -> R {
    vm.execution.check().map_err(NatErr::Fatal)?;
    match payload(vm, args[0]) {
        Some(Native::Deferred {
            lazy,
            completed,
            error,
            ..
        }) => Ok(JValue::Int(i32::from(
            lazy.is_none() && !*completed && error.is_null_ref(),
        ))),
        _ => Err(npe(vm)),
    }
}

pub(super) fn job_is_cancelled(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(JValue::Int(i32::from(matches!(
        payload(vm, args[0]), Some(Native::Deferred { error, .. }) if !error.is_null_ref()
    ))))
}

pub(super) fn deferred_completion_exception(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::Deferred {
            completed: true,
            error,
            ..
        }) => Ok(*error),
        Some(Native::Deferred { .. }) => Err(NatErr::Throw(vm.err_ise("deferred is still active"))),
        _ => Err(npe(vm)),
    }
}

pub(super) fn deferred_complete(vm: &mut Vm, args: &[JValue]) -> R {
    complete_deferred(vm, args[0], args[1], JValue::Null)
}

pub(super) fn deferred_complete_exceptionally(vm: &mut Vm, args: &[JValue]) -> R {
    if args[1].is_null_ref() {
        return Err(npe(vm));
    }
    complete_deferred(vm, args[0], JValue::Null, args[1])
}

pub(super) fn complete_deferred(
    vm: &mut Vm,
    deferred: JValue,
    result: JValue,
    failure: JValue,
) -> R {
    let Some(handles) = publish_job_completion(vm, deferred, result, failure) else {
        return Ok(JValue::Int(0));
    };
    let notification = invoke_job_completion(vm, &handles, failure);
    scheduler::notify_for(vm, deferred.as_obj())?;
    notification?;
    Ok(JValue::Int(1))
}

pub(crate) fn publish_job_completion(
    vm: &mut Vm,
    deferred: JValue,
    result: JValue,
    failure: JValue,
) -> Option<Vec<JValue>> {
    let Some(Native::Deferred {
        value,
        error,
        completed,
        completion_handles,
        lazy,
    }) = payload_mut(vm, deferred)
    else {
        return None;
    };
    if *completed {
        return None;
    }
    *value = result;
    *error = failure;
    *completed = true;
    *lazy = None;
    Some(std::mem::take(completion_handles))
}

pub(super) fn job_invoke_on_completion(vm: &mut Vm, args: &[JValue]) -> R {
    let [job, handler, ..] = args else {
        return Err(npe(vm));
    };
    if handler.is_null_ref() {
        return Err(npe(vm));
    }
    let Some(Native::Deferred {
        completed,
        error,
        completion_handles,
        ..
    }) = payload(vm, *job)
    else {
        return Err(uoe(vm, "completion handlers require a deferred guest job"));
    };
    let (completed, error) = (*completed, *error);
    if completion_handles.len() >= 128 {
        return Err(uoe(vm, "guest job completion handler limit"));
    }
    let handle = alloc(
        vm,
        "Lkotlinx/coroutines/DisposableHandle;",
        Native::CoroutineCompletionHandle(Some(*handler)),
    )?;
    if completed {
        invoke_job_completion(vm, &[handle], error)?;
    } else if let Some(Native::Deferred {
        completion_handles, ..
    }) = payload_mut(vm, *job)
    {
        completion_handles.push(handle);
    }
    Ok(handle)
}

pub(super) fn completion_dispose(vm: &mut Vm, args: &[JValue]) -> R {
    if let Some(Native::CoroutineCompletionHandle(handler)) = payload_mut(vm, args[0]) {
        *handler = None;
    }
    Ok(JValue::Null)
}

pub(crate) fn invoke_job_completion(vm: &mut Vm, handles: &[JValue], failure: JValue) -> R {
    // Both the pending handlers and the cause can outlive a scheduler yield.
    vm.with_native_roots(handles, |vm, handles| {
        vm.retain_native_values(&[failure]);
        let mut result = Ok(JValue::Null);
        for handle in handles {
            if let Some(Native::CoroutineCompletionHandle(handler)) = payload_mut(vm, *handle) {
                if let Some(handler) = handler.take() {
                    vm.retain_native_values(&[handler]);
                    let invoked = invoke_one(vm, handler, failure);
                    if let Err(NatErr::Throw(id)) = invoked {
                        vm.retain_native_values(&[JValue::Obj(id)]);
                    }
                    result = result.and(invoked);
                }
            }
        }
        result
    })
}

fn job_snapshot(vm: &mut Vm, collection: JValue) -> Result<Vec<JValue>, NatErr> {
    // A custom collection iterator may reenter the guest while building its snapshot.
    let permit = vm.gc_stack.permit.take();
    let jobs = coll_elems(vm, collection);
    vm.gc_stack.permit = permit;
    let jobs = jobs?;
    vm.retain_native_values(&jobs);
    Ok(jobs)
}

pub(crate) fn deferred_await_all(vm: &mut Vm, args: &[JValue]) -> R {
    let jobs = job_snapshot(vm, args[0])?;
    let mut values = Vec::with_capacity(jobs.len());
    for job in jobs {
        let value = deferred_await(vm, &[job])?;
        vm.retain_native_values(&[value]);
        values.push(value);
    }
    list_alloc(vm, values)
}

pub(super) fn job_join(vm: &mut Vm, args: &[JValue]) -> R {
    vm.execution.check().map_err(nat_fatal)?;
    job_start(vm, args)?;
    if scheduler::active(vm) && matches!(payload(vm, args[0]), Some(Native::Deferred { .. })) {
        while matches!(
            payload(vm, args[0]),
            Some(Native::Deferred {
                completed: false,
                ..
            })
        ) {
            scheduler::wait_on(vm, args[0].as_obj())?;
        }
        return Ok(lazy_unit_instance(vm));
    }
    // launch returns only after the eager guest job has completed.
    if !matches!(
        payload(vm, args[0]),
        Some(
            Native::Opaque
                | Native::Deferred {
                    completed: true,
                    ..
                }
        )
    ) {
        return Err(uoe(vm, "job suspension requires an asynchronous scheduler"));
    }
    Ok(lazy_unit_instance(vm))
}

pub(super) fn job_join_all(vm: &mut Vm, args: &[JValue]) -> R {
    let jobs = job_snapshot(vm, args[0])?;
    for job in jobs {
        vm.invoke_virtual_args(
            job,
            "join",
            "(Lkotlin/coroutines/Continuation;)Ljava/lang/Object;",
            vec![args[1]],
        )
        .map_err(nat_fatal)?;
    }
    Ok(lazy_unit_instance(vm))
}
