//! Coroutine creation, scoped execution, and job cancellation.

use super::*;

pub(crate) fn coroutines_launch_default(vm: &mut Vm, args: &[JValue]) -> R {
    let job = create_job(vm, args, "Lkotlinx/coroutines/Job;")?;
    if let Some(Native::Deferred {
        error: JValue::Obj(cause),
        ..
    }) = payload(vm, job)
    {
        return Err(NatErr::Throw(*cause));
    }
    Ok(job)
}
pub(crate) fn coroutines_supervisor_job_default(vm: &mut Vm, _args: &[JValue]) -> R {
    opaque_object(vm, "Lkotlinx/coroutines/CompletableJob;")
}
pub(crate) fn coroutines_job_cancel_default(vm: &mut Vm, args: &[JValue]) -> R {
    let job = args[0];
    if matches!(
        payload(vm, job),
        Some(Native::Deferred {
            completed: false,
            ..
        })
    ) {
        let cause = args
            .get(1)
            .copied()
            .filter(|cause| !cause.is_null_ref())
            .filter(|_| args.get(2).is_none_or(|mask| mask.as_int() & 1 == 0))
            .unwrap_or_else(|| scheduler::cancellation_cause(vm));
        if scheduler::active(vm) {
            scheduler::cancel_job(vm, job.as_obj(), cause)?;
        } else {
            complete_deferred(vm, job, JValue::Null, cause)?;
        }
    }
    Ok(JValue::Null)
}

pub(super) fn job_cancel_and_join(vm: &mut Vm, args: &[JValue]) -> R {
    coroutines_job_cancel_default(vm, &[args[0]])?;
    job_join(vm, args)
}

pub(super) fn coroutine_context_cancel_children(vm: &mut Vm, args: &[JValue]) -> R {
    if scheduler::active(vm) {
        if let JValue::Obj(job) = context_job_or_null(vm, args[0])? {
            let cause = args[1];
            let default = args.get(2).is_some_and(|mask| mask.as_int() & 1 != 0);
            let cause = if default || cause.is_null_ref() {
                scheduler::cancellation_cause(vm)
            } else {
                cause
            };
            scheduler::cancel_children(vm, job, cause)?;
        }
    }
    Ok(JValue::Null)
}

pub(super) fn coroutine_scope_cancel(vm: &mut Vm, args: &[JValue]) -> R {
    let context = inv_virt(
        vm,
        args[0],
        "getCoroutineContext",
        "()Lkotlin/coroutines/CoroutineContext;",
        &[],
    )?;
    let job = context_job(vm, &[context])?;
    let cause = if args.get(2).is_some_and(|mask| mask.as_int() & 1 != 0) {
        JValue::Null
    } else {
        args[1]
    };
    inv_virt(
        vm,
        job,
        "cancel",
        "(Ljava/util/concurrent/CancellationException;)V",
        &[cause],
    )
}
pub(crate) fn coroutines_is_active(vm: &mut Vm, args: &[JValue]) -> R {
    vm.execution.check().map_err(NatErr::Fatal)?;
    let job = scope_job(vm, args[0])?;
    let expired = vm
        .execution
        .coroutine_deadline
        .is_some_and(|d| d <= std::time::Instant::now());
    let finished = matches!(
        payload(vm, job),
        Some(Native::Deferred {
            completed: true,
            ..
        })
    );
    Ok(JValue::Int(i32::from(!expired && !finished)))
}
pub(crate) fn coroutines_supervisor_scope(vm: &mut Vm, args: &[JValue]) -> R {
    let scope = opaque_object(vm, "Lkotlinx/coroutines/CoroutineScope;")?;
    invoke_two(vm, args[0], scope, args[1])
}
pub(crate) fn coroutines_scope(vm: &mut Vm, args: &[JValue]) -> R {
    let job = alloc(
        vm,
        "Lkotlinx/coroutines/CompletableJob;",
        Native::pending_job(None),
    )?;
    let result = coroutines_with_context(vm, &[job, args[0], args[1]]);
    if !scheduler::active(vm) {
        return result;
    }
    let (value, failure) = match result {
        Ok(value) => (value, JValue::Null),
        Err(NatErr::Throw(error)) => (JValue::Null, JValue::Obj(error)),
        Err(error) => return Err(error),
    };
    vm.with_native_roots(&[job, value, failure], |vm, _| {
        if !failure.is_null_ref() {
            let cause = scheduler::cancellation_cause(vm);
            scheduler::cancel_children(vm, job.as_obj(), cause)?;
        }
        scheduler::join_scope(vm, job.as_obj())?;
        let failure = if failure.is_null_ref() {
            match payload(vm, job) {
                Some(Native::Deferred { error, .. }) => *error,
                _ => JValue::Null,
            }
        } else {
            failure
        };
        complete_deferred(vm, job, value, failure)?;
        match failure {
            JValue::Obj(error) => Err(NatErr::Throw(error)),
            _ => Ok(value),
        }
    })
}
pub(crate) fn coroutines_with_context(vm: &mut Vm, args: &[JValue]) -> R {
    let current = coroutine_current_context(vm, &[])?;
    let context = context_plus(vm, &[current, args[0]])?;
    let scope = coroutine_scope_create(vm, &[context])?;
    let previous = vm.execution.coroutine_context.replace(context);
    let result = invoke_two(vm, args[1], scope, args[2]);
    vm.execution.coroutine_context = previous;
    result
}
fn create_job(vm: &mut Vm, args: &[JValue], class: &str) -> R {
    let lazy = matches!(payload(vm, args[2]), Some(Native::Enum { name, .. }) if name == "LAZY")
        && args.get(4).is_none_or(|mask| mask.as_int() & 2 == 0);
    let job = alloc(
        vm,
        class,
        Native::pending_job(Some(Box::new(LazyGuestJob {
            scope: args[0],
            block: args[3],
        }))),
    )?;
    if !lazy {
        job_start(vm, &[job])?;
    }
    Ok(job)
}

pub(crate) fn coroutines_async_default(vm: &mut Vm, args: &[JValue]) -> R {
    create_job(vm, args, "Lkotlinx/coroutines/Deferred;")
}

pub(super) fn job_start(vm: &mut Vm, args: &[JValue]) -> R {
    let job = args[0];
    let Some(Native::Deferred { lazy, .. }) = payload_mut(vm, job) else {
        return Ok(JValue::Int(0));
    };
    let Some(body) = lazy.take() else {
        return Ok(JValue::Int(0));
    };
    if let Some(Native::CoroutineScope { context }) = payload(vm, body.scope) {
        let parent = context_job_or_null(vm, *context)?;
        if let Some(Native::Deferred {
            error: error @ JValue::Obj(_),
            ..
        }) = payload(vm, parent)
        {
            complete_deferred(vm, job, JValue::Null, *error)?;
            return Ok(JValue::Int(0));
        }
    }
    if scheduler::active(vm) {
        scheduler::spawn(vm, job.as_obj(), body.block, body.scope)?;
        return Ok(JValue::Int(1));
    }
    let result = inv_virt(
        vm,
        body.block,
        "invoke",
        "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
        &[body.scope, JValue::Null],
    );
    let (value, cause) = match result {
        Ok(v) => (v, JValue::Null),
        Err(NatErr::Throw(e)) => (JValue::Null, JValue::Obj(e)),
        Err(e) => return Err(e),
    };
    complete_deferred(vm, job, value, cause)?;
    Ok(JValue::Int(1))
}
