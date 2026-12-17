//! kotlinx.coroutines host shims.

use crate::vm::native::*;
use crate::vm::{object::LazyGuestJob, scheduler};

pub(crate) fn semaphore_create(vm: &mut Vm, args: &[JValue]) -> R {
    let capacity = args[0].as_int();
    let acquired = if args.get(2).is_some_and(|v| v.as_int() & 2 != 0) {
        0
    } else {
        args[1].as_int()
    };
    if capacity <= 0 || acquired < 0 || acquired > capacity {
        return Err(iae(vm, "invalid semaphore permits"));
    }
    alloc(
        vm,
        "Lkotlinx/coroutines/sync/Semaphore;",
        Native::CoroutineSemaphore {
            available: capacity - acquired,
            capacity,
        },
    )
}
pub(crate) fn semaphore_try_acquire(vm: &mut Vm, args: &[JValue]) -> R {
    match payload_mut(vm, args[0]) {
        Some(Native::CoroutineSemaphore { available, .. }) => {
            if *available == 0 {
                Ok(JValue::Int(0))
            } else {
                *available -= 1;
                Ok(JValue::Int(1))
            }
        }
        _ => Err(npe(vm)),
    }
}
pub(crate) fn semaphore_acquire(vm: &mut Vm, args: &[JValue]) -> R {
    while semaphore_try_acquire(vm, args)?.as_int() == 0 {
        if scheduler::active(vm) {
            scheduler::wait(vm)?;
            continue;
        }
        return Err(uoe(
            vm,
            "semaphore suspension requires an asynchronous scheduler",
        ));
    }
    Ok(lazy_unit_instance(vm))
}
pub(crate) fn semaphore_release(vm: &mut Vm, args: &[JValue]) -> R {
    match payload_mut(vm, args[0]) {
        Some(Native::CoroutineSemaphore {
            available,
            capacity,
        }) if *available < *capacity => {
            *available += 1;
            scheduler::notify(vm)?;
            Ok(JValue::Null)
        }
        Some(Native::CoroutineSemaphore { .. }) => Err(NatErr::Throw(
            vm.err_ise("semaphore released without acquisition"),
        )),
        _ => Err(npe(vm)),
    }
}
pub(crate) fn coroutine_current_context(vm: &mut Vm, args: &[JValue]) -> R {
    if let Some(receiver) = args.first() {
        if let Some(Native::CoroutineScope { context }) = payload(vm, *receiver) {
            return Ok(*context);
        }
    }
    if let Some(context) = vm.execution.coroutine_context {
        return Ok(context);
    }
    empty_context(vm)
}

fn empty_context(vm: &mut Vm) -> R {
    let class = vm.intern("Lkotlin/coroutines/EmptyCoroutineContext;");
    let name = vm.intern("INSTANCE");
    vm.static_field_get(crate::vm::FieldRef {
        class_desc: class,
        name,
        ty: class,
    })
    .map_err(nat_fatal)
}

pub(crate) fn lazy_job_key(vm: &mut Vm) -> JValue {
    vm.alloc_native("Lkotlinx/coroutines/Job$Key;", Native::Opaque)
        .unwrap_or(JValue::Null)
}

pub(crate) fn context_job_or_null(vm: &mut Vm, context: JValue) -> R {
    let job = vm
        .ensure_class_by_desc("Lkotlinx/coroutines/Job;")
        .map_err(nat_fatal)?;
    for element in context_elements(vm, context).into_iter().rev() {
        if let Some(class) = vm.object_class(element) {
            if vm.is_assignable(class, job).map_err(nat_fatal)? {
                return Ok(element);
            }
        }
    }
    Ok(JValue::Null)
}

fn context_job(vm: &mut Vm, args: &[JValue]) -> R {
    let job = context_job_or_null(vm, args[0])?;
    if job.is_null_ref() {
        return Err(NatErr::Throw(
            vm.err_ise("Current context does not contain a Job"),
        ));
    }
    Ok(job)
}
fn scope_job(vm: &mut Vm, receiver: JValue) -> R {
    let context = match payload(vm, receiver) {
        Some(Native::CoroutineScope { context }) => *context,
        _ => receiver,
    };
    context_job_or_null(vm, context)
}

pub(crate) fn coroutine_ensure_active(vm: &mut Vm, args: &[JValue]) -> R {
    vm.check_coroutine_deadlines()?;
    let job = scope_job(vm, args[0])?;
    if let Some(Native::Deferred {
        error: JValue::Obj(cause),
        ..
    }) = payload(vm, job)
    {
        return Err(NatErr::Throw(*cause));
    }
    Ok(JValue::Null)
}

pub(crate) fn coroutine_scope_create(vm: &mut Vm, args: &[JValue]) -> R {
    alloc(
        vm,
        "Lkotlinx/coroutines/CoroutineScope;",
        Native::CoroutineScope { context: args[0] },
    )
}
impl Vm {
    /// Build a scope that owns its jobs and can be cancelled by its host lifecycle.
    pub fn create_owned_coroutine_scope(&mut self, context: JValue) -> R {
        let job = if context_job_or_null(self, context)?.is_null_ref() {
            alloc(
                self,
                "Lkotlinx/coroutines/CompletableJob;",
                Native::pending_job(None),
            )?
        } else {
            let cause = JValue::Obj(self.err_iae("A composition scope cannot accept a parent job"));
            alloc(
                self,
                "Lkotlinx/coroutines/CompletableJob;",
                Native::completed_job(JValue::Null, cause),
            )?
        };
        let context = context_plus(self, &[context, job])?;
        coroutine_scope_create(self, &[context])
    }
}
pub(crate) fn coroutines_dispatchers_io(vm: &mut Vm, _args: &[JValue]) -> R {
    opaque_object(vm, "Lkotlinx/coroutines/CoroutineDispatcher;")
}
pub(crate) fn coroutines_run_blocking(vm: &mut Vm, args: &[JValue]) -> R {
    let scope = opaque_object(vm, "Lkotlinx/coroutines/CoroutineScope;")?;
    inv_virt(
        vm,
        args[1],
        "invoke",
        "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
        &[scope, JValue::Null],
    )
}
fn coroutines_delay_duration(vm: &mut Vm, args: &[JValue]) -> R {
    let ms = crate::vm::native::kotlin::time::timeout_ms(args[0].as_long());
    coroutines_delay(vm, &[JValue::Long(ms), args[1]])
}

fn coroutines_with_timeout_duration(vm: &mut Vm, args: &[JValue]) -> R {
    let ms = crate::vm::native::kotlin::time::timeout_ms(args[0].as_long());
    coroutines_with_timeout(vm, &[JValue::Long(ms), args[1], args[2]])
}

fn with_timeout_or_null_duration(vm: &mut Vm, args: &[JValue]) -> R {
    let ms = crate::vm::native::kotlin::time::timeout_ms(args[0].as_long());
    with_timeout_or_null(vm, &[JValue::Long(ms), args[1], args[2]])
}

pub(crate) fn coroutines_with_timeout(vm: &mut Vm, args: &[JValue]) -> R {
    let limit = args[0].as_long();
    if limit <= 0 {
        return Err(guest_exception(
            vm,
            "Lkotlinx/coroutines/TimeoutCancellationException;",
            "coroutine timeout",
        ));
    }
    let scope = opaque_object(vm, "Lkotlinx/coroutines/CoroutineScope;")?;
    let start = std::time::Instant::now();
    let previous = vm.execution.coroutine_deadline;
    if let Some(deadline) = start.checked_add(std::time::Duration::from_millis(limit as u64)) {
        vm.execution.coroutine_deadline =
            Some(previous.map_or(deadline, |outer| outer.min(deadline)));
    }
    let result = invoke_two(vm, args[1], scope, args[2]);
    vm.execution.coroutine_deadline = previous;
    if matches!(result, Err(NatErr::Fatal(_))) {
        return result;
    }
    // HTTP inherits the remaining scope budget; restore an outer deadline on every result.
    if start.elapsed().as_millis() >= limit as u128 {
        return Err(guest_exception(
            vm,
            "Lkotlinx/coroutines/TimeoutCancellationException;",
            "coroutine timeout",
        ));
    }
    result
}
fn with_timeout_or_null(vm: &mut Vm, args: &[JValue]) -> R {
    match coroutines_with_timeout(vm, args) {
        Err(NatErr::Throw(id))
            if vm.class_desc_str(vm.arena.objects[id as usize].class)
                == "kotlinx.coroutines.TimeoutCancellationException" =>
        {
            Ok(JValue::Null)
        }
        result => result,
    }
}
pub(crate) fn completable_deferred_default(vm: &mut Vm, _args: &[JValue]) -> R {
    alloc(
        vm,
        "Lkotlinx/coroutines/CompletableDeferred;",
        Native::pending_job(None),
    )
}
pub(crate) fn mutex_default(vm: &mut Vm, args: &[JValue]) -> R {
    let locked = args.first().is_some_and(|value| !value.is_zero())
        && args.get(1).is_none_or(|mask| int_of(vm, *mask) & 1 == 0);
    alloc(
        vm,
        "Lkotlinx/coroutines/sync/Mutex;",
        Native::Mutex {
            locked,
            owner: JValue::Null,
        },
    )
}
fn mutex_owner(args: &[JValue]) -> JValue {
    args.get(1).copied().unwrap_or(JValue::Null)
}
// Kotlin's static default bridges put the mask immediately before the marker.
// A continuation is not the owner, even in the short lock(Continuation) form.
fn default_owner(vm: &Vm, args: &[JValue]) -> JValue {
    if int_of(vm, args[args.len() - 2]) & 1 != 0 {
        JValue::Null
    } else {
        args[1]
    }
}

fn mutex_lock_default(vm: &mut Vm, args: &[JValue]) -> R {
    mutex_lock(vm, &[args[0], default_owner(vm, args), args[2]])
}
fn mutex_unlock_default(vm: &mut Vm, args: &[JValue]) -> R {
    mutex_unlock(vm, &[args[0], default_owner(vm, args)])
}
pub(crate) fn mutex_lock(vm: &mut Vm, args: &[JValue]) -> R {
    let lock = if args.len() == 2 { &args[..1] } else { args };
    while mutex_try_lock(vm, lock)?.is_zero() {
        if scheduler::active(vm) {
            scheduler::wait(vm)?;
            continue;
        }
        return Err(nat_fatal(JvmError::Resolution(
            "contended coroutine mutex cannot suspend".into(),
        )));
    }
    Ok(lazy_unit_instance(vm))
}
pub(crate) fn mutex_try_lock(vm: &mut Vm, args: &[JValue]) -> R {
    let requested = mutex_owner(args);
    require_payload!(mut vm, args[0] => Native::Mutex { locked, owner });
    if *locked {
        if !requested.is_null_ref() && *owner == requested {
            return Err(NatErr::Throw(
                vm.err_ise("Mutex is already locked by this owner"),
            ));
        }
        return Ok(JValue::Int(0));
    }
    *locked = true;
    *owner = requested;
    Ok(JValue::Int(1))
}
pub(crate) fn mutex_unlock(vm: &mut Vm, args: &[JValue]) -> R {
    let requested = mutex_owner(args);
    require_payload!(mut vm, args[0] => Native::Mutex { locked, owner });
    if !*locked || (!requested.is_null_ref() && *owner != requested) {
        return Err(NatErr::Throw(
            vm.err_ise("Mutex is not locked by this owner"),
        ));
    }
    *locked = false;
    *owner = JValue::Null;
    scheduler::notify(vm)?;
    Ok(JValue::Null)
}
pub(crate) fn mutex_is_locked(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Mutex { locked, .. });
    Ok(JValue::Int(i32::from(*locked)))
}
fn mutex_holds_lock(vm: &mut Vm, args: &[JValue]) -> R {
    let requested = mutex_owner(args);
    if requested.is_null_ref() {
        return Err(iae(vm, "Mutex owner must not be null"));
    }
    match payload(vm, args[0]) {
        Some(Native::Mutex { locked, owner }) => {
            Ok(JValue::Int(i32::from(*locked && *owner == requested)))
        }
        _ => Err(npe(vm)),
    }
}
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
/// Wait on the VM worker. Host cancellation and scoped timeouts remain observable
/// while the renderer and the network host run on their own executors.
fn coroutine_yield(vm: &mut Vm, _: &[JValue]) -> R {
    vm.check_coroutine_deadlines()?;
    // Queue the running job behind other ready jobs without imposing a timer.
    if scheduler::active(vm) {
        scheduler::sleep(vm, std::time::Instant::now())?;
        vm.check_coroutine_deadlines()?;
    }
    Ok(lazy_unit_instance(vm))
}

pub(crate) fn coroutines_delay(vm: &mut Vm, args: &[JValue]) -> R {
    use std::time::{Duration, Instant};
    let delay = Duration::from_millis(args[0].as_long().max(0) as u64);
    let start = Instant::now();
    if scheduler::active(vm) {
        let until = start
            .checked_add(delay)
            .unwrap_or_else(|| vm.execution.deadline.unwrap_or(start));
        scheduler::sleep(
            vm,
            vm.execution
                .coroutine_deadline
                .map_or(until, |d| d.min(until)),
        )?;
        vm.check_coroutine_deadlines()?;
        return Ok(lazy_unit_instance(vm));
    }
    loop {
        vm.check_coroutine_deadlines()?;
        let remaining = delay.saturating_sub(start.elapsed());
        if remaining.is_zero() {
            break;
        }
        std::thread::sleep(remaining.min(Duration::from_millis(10)));
    }
    Ok(lazy_unit_instance(vm))
}

#[cfg(test)]
mod delay_tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn escaped_and_exact_duration_calls_use_packed_nanoseconds() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        vm.execution.coroutine_deadline = Some(Instant::now() + Duration::from_secs(1));
        for name in ["delay_VtjQ1oo", "delay-VtjQ1oo"] {
            vm.invoke_static(
                "Lkotlinx/coroutines/DelayKt;",
                name,
                "(JLkotlin/coroutines/Continuation;)Ljava/lang/Object;",
                vec![JValue::Long(2_000_000), JValue::Null],
            )
            .unwrap();
        }
        assert!(vm
            .invoke_static(
                "Lkotlinx/coroutines/DelayKt;",
                "delay_Unknown",
                "(JLkotlin/coroutines/Continuation;)Ljava/lang/Object;",
                vec![JValue::Long(0), JValue::Null]
            )
            .is_err());
    }

    #[test]
    fn delay_observes_elapsed_time_scope_expiry_and_host_cancellation() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let start = Instant::now();
        coroutines_delay(&mut vm, &[JValue::Long(15)]).unwrap();
        assert!(start.elapsed() >= Duration::from_millis(15));
        vm.execution.coroutine_deadline = Some(Instant::now() + Duration::from_millis(5));
        assert!(matches!(
            coroutines_delay(&mut vm, &[JValue::Long(1000)]),
            Err(NatErr::Throw(_))
        ));
        vm.execution.cancelled = Some(std::rc::Rc::new(|| true));
        assert!(matches!(
            coroutines_delay(&mut vm, &[JValue::Long(1000)]),
            Err(NatErr::Fatal(_))
        ));
    }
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

fn job_cancel_and_join(vm: &mut Vm, args: &[JValue]) -> R {
    coroutines_job_cancel_default(vm, &[args[0]])?;
    job_join(vm, args)
}

fn coroutine_context_cancel_children(vm: &mut Vm, args: &[JValue]) -> R {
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

fn coroutine_scope_cancel(vm: &mut Vm, args: &[JValue]) -> R {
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

fn job_start(vm: &mut Vm, args: &[JValue]) -> R {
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

fn deferred_is_completed(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Deferred { completed, .. });
    Ok(JValue::Int(i32::from(*completed)))
}

fn job_is_active(vm: &mut Vm, args: &[JValue]) -> R {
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

fn job_is_cancelled(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(JValue::Int(i32::from(matches!(
        payload(vm, args[0]), Some(Native::Deferred { error, .. }) if !error.is_null_ref()
    ))))
}

fn deferred_completion_exception(vm: &mut Vm, args: &[JValue]) -> R {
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

fn deferred_complete(vm: &mut Vm, args: &[JValue]) -> R {
    complete_deferred(vm, args[0], args[1], JValue::Null)
}

fn deferred_complete_exceptionally(vm: &mut Vm, args: &[JValue]) -> R {
    if args[1].is_null_ref() {
        return Err(npe(vm));
    }
    complete_deferred(vm, args[0], JValue::Null, args[1])
}

fn complete_deferred(vm: &mut Vm, deferred: JValue, result: JValue, failure: JValue) -> R {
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

fn job_invoke_on_completion(vm: &mut Vm, args: &[JValue]) -> R {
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

fn completion_dispose(vm: &mut Vm, args: &[JValue]) -> R {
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

#[test]
fn coroutine_scope_waits_for_children_and_propagates_child_failure() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    vm.register_native(NativeEntry {
        class: "Lfixture/ScopeBody;",
        name: "invoke",
        sig: "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
        instance: true,
        f: |vm, args| {
            let fails = matches!(payload(vm, args[0]), Some(Native::BoolBox(true)));
            let child = alloc(vm, "Lfixture/ScopeChild;", Native::BoolBox(fails))?;
            coroutines_launch_default(vm, &[args[1], JValue::Null, JValue::Null, child])
        },
    })
    .unwrap();
    vm.register_native(NativeEntry {
        class: "Lfixture/ScopeChild;",
        name: "invoke",
        sig: "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
        instance: true,
        f: |vm, args| {
            scheduler::sleep(
                vm,
                std::time::Instant::now() + std::time::Duration::from_millis(5),
            )?;
            if matches!(payload(vm, args[0]), Some(Native::BoolBox(true))) {
                Err(NatErr::Throw(vm.err_ise("scope child failed")))
            } else {
                Ok(JValue::Null)
            }
        },
    })
    .unwrap();
    for fails in [false, true] {
        let body = alloc(&mut vm, "Lfixture/ScopeBody;", Native::BoolBox(fails)).unwrap();
        scheduler::run(
            &mut vm,
            std::sync::Arc::new(|_| unreachable!()),
            || {},
            move |vm| {
                vm.with_native_roots(&[body], |vm, _| {
                    vm.execution.coroutine_context = Some(alloc(
                        vm,
                        "Lkotlin/coroutines/CoroutineContext;",
                        Native::CoroutineContext(Vec::new()),
                    )?);
                    let result = coroutines_scope(vm, &[body, JValue::Null]);
                    if fails {
                        let Err(NatErr::Throw(error)) = result else {
                            panic!("expected scope failure")
                        };
                        assert_eq!(
                            vm.class_desc_str(vm.arena.objects[error as usize].class),
                            "java.lang.IllegalStateException"
                        );
                    } else {
                        assert_eq!(
                            deferred_is_completed(vm, &[result.unwrap()]).unwrap(),
                            JValue::Int(1)
                        );
                    }
                    Ok(JValue::Null)
                })
                .map_err(|error| match error {
                    NatErr::Throw(id) => JvmError::Uncaught(id),
                    NatErr::Fatal(error) => error,
                })
            },
        )
        .unwrap();
    }
}

#[test]
fn deferred_completion_handler_wakes_waiters_and_honors_disposal() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    vm.register_native(NativeEntry {
        class: "Lfixture/JobBody;",
        name: "invoke",
        sig: "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
        instance: true,
        f: |_vm, _args| Ok(JValue::Null),
    })
    .unwrap();
    vm.register_native(NativeEntry {
        class: "Lfixture/JobHandler;",
        name: "invoke",
        sig: "(Ljava/lang/Object;)Ljava/lang/Object;",
        instance: true,
        f: rooted_native!(complete_test_gate),
    })
    .unwrap();
    let gate = completable_deferred_default(&mut vm, &[]).unwrap();
    let disposed_gate = completable_deferred_default(&mut vm, &[]).unwrap();
    let body = alloc(&mut vm, "Lfixture/JobBody;", Native::Opaque).unwrap();
    let handler = alloc(&mut vm, "Lfixture/JobHandler;", Native::BoxedResult(gate)).unwrap();
    let disposed = alloc(
        &mut vm,
        "Lfixture/JobHandler;",
        Native::BoxedResult(disposed_gate),
    )
    .unwrap();
    let lazy = alloc(
        &mut vm,
        "Ljava/lang/Enum;",
        Native::Enum {
            name: "LAZY".into(),
            ordinal: 1,
        },
    )
    .unwrap();
    let result = scheduler::run(
        &mut vm,
        std::sync::Arc::new(|_| unreachable!()),
        || {},
        move |vm| {
            vm.with_native_roots(
                &[gate, disposed_gate, body, handler, disposed, lazy],
                |vm, _| {
                    let job =
                        coroutines_async_default(vm, &[JValue::Null, JValue::Null, lazy, body])
                            .unwrap();
                    let register = |vm: &mut Vm, handler| {
                        inv_virt(vm,
            job, "invokeOnCompletion",
            "(Lkotlin/jvm/functions/Function1;)Lkotlinx/coroutines/DisposableHandle;",
            &[handler],
        )
                    };
                    register(vm, handler)?;
                    let handle = register(vm, disposed)?;
                    inv_virt(vm, handle, "dispose", "()V", &[])?;
                    assert_eq!(deferred_is_completed(vm, &[gate]).unwrap(), JValue::Int(0));
                    assert_eq!(inv_virt(vm, gate, "isActive", "()Z", &[])?, JValue::Int(1));
                    assert_eq!(inv_virt(vm, job, "isActive", "()Z", &[])?, JValue::Int(0));
                    assert_eq!(inv_virt(vm, job, "start", "()Z", &[])?, JValue::Int(1));
                    assert_eq!(inv_virt(vm, job, "isActive", "()Z", &[])?, JValue::Int(1));
                    assert_eq!(inv_virt(vm, job, "start", "()Z", &[])?, JValue::Int(0));
                    let value = deferred_await(vm, &[gate]).unwrap();
                    assert_eq!(inv_virt(vm, job, "isActive", "()Z", &[])?, JValue::Int(0));
                    assert_eq!(inv_virt(vm, gate, "isActive", "()Z", &[])?, JValue::Int(0));
                    assert_eq!(
                        deferred_is_completed(vm, &[disposed_gate]).unwrap(),
                        JValue::Int(0)
                    );
                    register(vm, disposed)?;
                    assert_eq!(
                        deferred_is_completed(vm, &[disposed_gate]).unwrap(),
                        JValue::Int(1)
                    );
                    Ok(value)
                },
            )
            .map_err(|error| match error {
                NatErr::Throw(id) => JvmError::Uncaught(id),
                NatErr::Fatal(error) => error,
            })
        },
    );
    if let Err(JvmError::Uncaught(id)) = result {
        panic!(
            "completion callback threw: {:?}",
            payload(&vm, JValue::Obj(id)).map(|_| vm.str_of_jvalue(JValue::Obj(id)))
        );
    }
    assert_eq!(result.unwrap(), JValue::Int(7));
}

#[cfg(test)]
fn complete_test_gate(vm: &mut Vm, args: &[JValue]) -> R {
    assert!(args[1].is_null_ref());
    let Some(Native::BoxedResult(gate)) = payload(vm, args[0]) else {
        unreachable!()
    };
    assert_eq!(
        complete_deferred(vm, *gate, JValue::Int(7), JValue::Null)?,
        JValue::Int(1)
    );
    Ok(JValue::Null)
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

fn job_join(vm: &mut Vm, args: &[JValue]) -> R {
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

fn job_join_all(vm: &mut Vm, args: &[JValue]) -> R {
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

fn context_elements(vm: &Vm, value: JValue) -> Vec<JValue> {
    if vm
        .object_class(value)
        .is_some_and(|class| vm.class_desc_str(class) == "kotlin.coroutines.EmptyCoroutineContext")
    {
        return Vec::new();
    }
    match payload(vm, value) {
        Some(Native::CoroutineContext(values)) => values.clone(),
        _ => vec![value],
    }
}

fn context_element_init(vm: &mut Vm, args: &[JValue]) -> R {
    let JValue::Obj(receiver) = args[0] else {
        return Err(npe(vm));
    };
    vm.arena.objects[receiver as usize].native =
        Some(Native::CoroutineContextElement { key: args[1] });
    Ok(JValue::Null)
}

fn context_element_key(vm: &Vm, element: JValue) -> Option<JValue> {
    match payload(vm, element) {
        Some(Native::CoroutineContextElement { key }) => Some(*key),
        _ => None,
    }
}

fn context_get(vm: &mut Vm, args: &[JValue]) -> R {
    for element in context_elements(vm, args[0]).into_iter().rev() {
        if let Some(key) = context_element_key(vm, element) {
            if java_equals(vm, key, args[1])? {
                return Ok(element);
            }
        }
    }
    Ok(JValue::Null)
}

/// Composition retains context elements instead of discarding SupervisorJob/dispatcher.
fn context_plus(vm: &mut Vm, args: &[JValue]) -> R {
    fn role(vm: &Vm, value: JValue) -> String {
        let JValue::Obj(id) = value else {
            return String::new();
        };
        let class = vm.arena.objects[id as usize].class;
        let descriptor = vm.class_desc_str(class);
        match descriptor.as_str() {
            "Lkotlinx/coroutines/CompletableJob;" | "Lkotlinx/coroutines/Job;" => "job".into(),
            "Lkotlinx/coroutines/MainCoroutineDispatcher;"
            | "Lkotlinx/coroutines/CoroutineDispatcher;" => "dispatcher".into(),
            _ => descriptor.into(),
        }
    }
    let mut values = context_elements(vm, args[0]);
    for value in context_elements(vm, args[1]) {
        if let Some(key) = context_element_key(vm, value) {
            if let Some(index) = values
                .iter()
                .position(|old| context_element_key(vm, *old) == Some(key))
            {
                values.remove(index);
            }
        } else {
            let role_key = role(vm, value);
            values.retain(|old| {
                context_element_key(vm, *old).is_some() || role(vm, *old) != role_key
            });
        }
        values.push(value);
    }
    if values.len() > 64 {
        return Err(iae(vm, "coroutine context limit"));
    }
    alloc(
        vm,
        "Lkotlin/coroutines/CoroutineContext;",
        Native::CoroutineContext(values),
    )
}
fn register_clause(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[1] => Native::AwaitClause(job));
    let job = *job;
    require_payload!(mut vm, args[0] => Native::SelectClauses(clauses));
    clauses.push((job, args[2]));
    job_start(vm, &[job])?;
    Ok(JValue::Null)
}
fn select_await(vm: &mut Vm, args: &[JValue]) -> R {
    loop {
        require_payload!(vm, args[0] => Native::SelectClauses(clauses));
        if let Some((job, block)) = clauses.iter().copied().find(|(job, _)| {
            matches!(
                payload(vm, *job),
                Some(Native::Deferred {
                    completed: true,
                    ..
                })
            )
        }) {
            let value = deferred_await(vm, &[job])?;
            return inv_virt(
                vm,
                block,
                "invoke",
                "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
                &[value, args[1]],
            );
        }
        if !scheduler::active(vm) {
            return Err(uoe(vm, "no ready select clause"));
        }
        scheduler::wait(vm)?;
    }
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Lkotlinx/coroutines/YieldKt;"] static "yield" "(Lkotlin/coroutines/Continuation;)Ljava/lang/Object;" => rooted_native!(coroutine_yield);
    ["Lkotlinx/coroutines/selects/SelectImplementation;"]
        instance "<init>" "(Lkotlin/coroutines/CoroutineContext;)V" => |vm, args| {
            vm.arena.objects[args[0].as_obj() as usize].native = Some(Native::SelectClauses(Vec::new()));
            Ok(JValue::Null)
        };
        instance "invoke" "(Lkotlinx/coroutines/selects/SelectClause1;Lkotlin/jvm/functions/Function2;)V" => rooted_native!(register_clause);
        instance "doSelect" "(Lkotlin/coroutines/Continuation;)Ljava/lang/Object;" => rooted_native!(select_await);
    ["Lkotlinx/coroutines/Deferred;"]
        instance "getOnAwait" "()Lkotlinx/coroutines/selects/SelectClause1;" =>
            |vm, args| alloc(vm, "Lkotlinx/coroutines/selects/SelectClause1;", Native::AwaitClause(args[0]));
    ["Lkotlinx/coroutines/Job;"] instance "start" "()Z" => rooted_native!(job_start);
    ["Lkotlinx/coroutines/Deferred;"]
        instance "start" "()Z" => rooted_native!(job_start);
        instance "isActive" "()Z" => job_is_active;
        instance "isCompleted" "()Z" => deferred_is_completed;
        instance "isCancelled" "()Z" => job_is_cancelled;
        instance "getCompletionExceptionOrNull" "()Ljava/lang/Throwable;" => deferred_completion_exception;
    ["Lkotlinx/coroutines/Job;"]
        instance "isCancelled" "()Z" => job_is_cancelled;
        instance "isActive" "()Z" => job_is_active;
        instance "isCompleted" "()Z" => deferred_is_completed;
        instance "join" "(Lkotlin/coroutines/Continuation;)Ljava/lang/Object;" => rooted_native!(job_join);
        instance "invokeOnCompletion" "(Lkotlin/jvm/functions/Function1;)Lkotlinx/coroutines/DisposableHandle;" => rooted_native!(job_invoke_on_completion);
    ["Lkotlinx/coroutines/Deferred;"]
        instance "invokeOnCompletion" "(Lkotlin/jvm/functions/Function1;)Lkotlinx/coroutines/DisposableHandle;" => rooted_native!(job_invoke_on_completion);
    ["Lkotlinx/coroutines/DisposableHandle;"] instance "dispose" "()V" => completion_dispose;
    ["Lkotlinx/coroutines/Deferred;"]
        instance "cancel" "(Ljava/util/concurrent/CancellationException;)V" => rooted_native!(coroutines_job_cancel_default);
    ["Lkotlinx/coroutines/JobKt;"]
        static "cancelAndJoin" "(Lkotlinx/coroutines/Job;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;" => rooted_native!(job_cancel_and_join);
    ["Lkotlinx/coroutines/Job$DefaultImpls;"]
        static "cancel$default" "(Lkotlinx/coroutines/Job;Ljava/util/concurrent/CancellationException;ILjava/lang/Object;)V" => rooted_native!(coroutines_job_cancel_default);
    ["Lkotlinx/coroutines/Job;"]
        instance "cancel" "(Ljava/util/concurrent/CancellationException;)V" => rooted_native!(coroutines_job_cancel_default);
    ["Lkotlinx/coroutines/AwaitKt;"]
        static "joinAll" "(Ljava/util/Collection;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;" => rooted_native!(job_join_all);
    ["Lkotlinx/coroutines/TimeoutKt;"]
        static "withTimeoutOrNull" "(JLkotlin/jvm/functions/Function2;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;" => rooted_native!(with_timeout_or_null);
        static "withTimeoutOrNull-KLykuaI" "(JLkotlin/jvm/functions/Function2;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;" => rooted_native!(with_timeout_or_null_duration);
    ["Lkotlin/coroutines/CoroutineContext;"]
        instance "plus" "(Lkotlin/coroutines/CoroutineContext;)Lkotlin/coroutines/CoroutineContext;" => context_plus;
    ["Lkotlinx/coroutines/CoroutineDispatcher;"]
        instance "plus" "(Lkotlin/coroutines/CoroutineContext;)Lkotlin/coroutines/CoroutineContext;" => context_plus;
    ["Lkotlin/coroutines/CoroutineContext;"]
        instance "get" "(Lkotlin/coroutines/CoroutineContext$Key;)Lkotlin/coroutines/CoroutineContext$Element;" => context_get;
    ["Lkotlin/coroutines/AbstractCoroutineContextElement;"]
        instance "<init>" "(Lkotlin/coroutines/CoroutineContext$Key;)V" => context_element_init;
        instance "plus" "(Lkotlin/coroutines/CoroutineContext;)Lkotlin/coroutines/CoroutineContext;" => context_plus;
    ["Lkotlinx/coroutines/CoroutineScopeKt;"] static "ensureActive" "(Lkotlinx/coroutines/CoroutineScope;)V" => coroutine_ensure_active;
    ["Lkotlinx/coroutines/BuildersKt;"]
        static "runBlocking" "(Lkotlin/coroutines/CoroutineContext;Lkotlin/jvm/functions/Function2;)Ljava/lang/Object;" => rooted_native!(coroutines_run_blocking);
        static "runBlocking$default" "(Lkotlin/coroutines/CoroutineContext;Lkotlin/jvm/functions/Function2;ILjava/lang/Object;)Ljava/lang/Object;" => rooted_native!(coroutines_run_blocking);
    ["Lkotlinx/coroutines/sync/SemaphoreKt;"]
        static "Semaphore" "(II)Lkotlinx/coroutines/sync/Semaphore;" => semaphore_create;
        static "Semaphore$default" "(IIILjava/lang/Object;)Lkotlinx/coroutines/sync/Semaphore;" => semaphore_create;
    ["Lkotlinx/coroutines/sync/Semaphore;"]
        instance "acquire" "(Lkotlin/coroutines/Continuation;)Ljava/lang/Object;" => rooted_native!(semaphore_acquire);
        instance "tryAcquire" "()Z" => semaphore_try_acquire;
        instance "release" "()V" => rooted_native!(semaphore_release);
        instance "getAvailablePermits" "()I" => getter!(CoroutineSemaphore { available, .. } => JValue::Int(*available));
    ["Lkotlinx/coroutines/CoroutineScopeKt;"]
        static "currentCoroutineContext" "(Lkotlin/coroutines/Continuation;)Ljava/lang/Object;" => coroutine_current_context;
    ["Lkotlin/coroutines/jvm/internal/ContinuationImpl;"]
        instance "getContext" "()Lkotlin/coroutines/CoroutineContext;" => coroutine_current_context;
    ["Lkotlinx/coroutines/CoroutineScope;"]
        instance "getCoroutineContext" "()Lkotlin/coroutines/CoroutineContext;" => coroutine_current_context;
    ["Lkotlinx/coroutines/JobKt;"]
        static "getJob" "(Lkotlin/coroutines/CoroutineContext;)Lkotlinx/coroutines/Job;" => context_job;
        static "cancelChildren" "(Lkotlin/coroutines/CoroutineContext;Ljava/util/concurrent/CancellationException;)V" => rooted_native!(coroutine_context_cancel_children);
        static "cancelChildren$default" "(Lkotlin/coroutines/CoroutineContext;Ljava/util/concurrent/CancellationException;ILjava/lang/Object;)V" => rooted_native!(coroutine_context_cancel_children);
        static "ensureActive" "(Lkotlin/coroutines/CoroutineContext;)V" => coroutine_ensure_active;
    ["Lkotlinx/coroutines/TimeoutKt;"]
        static "withTimeout" "(JLkotlin/jvm/functions/Function2;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;" => rooted_native!(coroutines_with_timeout);
    ["Lkotlinx/coroutines/CoroutineScopeKt;"]
        static "CoroutineScope" "(Lkotlin/coroutines/CoroutineContext;)Lkotlinx/coroutines/CoroutineScope;" => coroutine_scope_create;
    ["Lkotlinx/coroutines/GlobalScope;"]
        static "getInstance" "()Lkotlinx/coroutines/GlobalScope;" => |vm, _| opaque_object(vm, "Lkotlinx/coroutines/GlobalScope;");
    ["Lkotlinx/coroutines/Dispatchers;"]
        static "getIO" "()Lkotlinx/coroutines/CoroutineDispatcher;" => coroutines_dispatchers_io;
        static "getDefault" "()Lkotlinx/coroutines/CoroutineDispatcher;" => coroutines_dispatchers_io;
        static "getMain" "()Lkotlinx/coroutines/MainCoroutineDispatcher;" =>
            |vm, _| opaque_object(vm, "Lkotlinx/coroutines/MainCoroutineDispatcher;");
    ["Lkotlinx/coroutines/BuildersKt;"]
        static "runBlockingK" "(Lkotlin/coroutines/CoroutineContext;Lkotlin/jvm/functions/Function2;)Ljava/lang/Object;" => rooted_native!(coroutines_run_blocking);
        static "runBlockingK$default" "(Lkotlin/coroutines/CoroutineContext;Lkotlin/jvm/functions/Function2;ILjava/lang/Object;)Ljava/lang/Object;" => rooted_native!(coroutines_run_blocking);
    ["Lkotlinx/coroutines/TimeoutKt;"]
        static "withTimeout-KLykuaI" "(JLkotlin/jvm/functions/Function2;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;" => rooted_native!(coroutines_with_timeout_duration);
    ["Lkotlinx/coroutines/CompletableDeferredKt;"]
        static "CompletableDeferred$default" "(Lkotlinx/coroutines/Job;ILjava/lang/Object;)Lkotlinx/coroutines/CompletableDeferred;" => completable_deferred_default;
    ["Lkotlinx/coroutines/CompletableDeferred;"]
        instance "isActive" "()Z" => job_is_active;
        instance "isCompleted" "()Z" => deferred_is_completed;
        instance "await" "(Lkotlin/coroutines/Continuation;)Ljava/lang/Object;" => rooted_native!(deferred_await);
        instance "complete" "(Ljava/lang/Object;)Z" => rooted_native!(deferred_complete);
        instance "completeExceptionally" "(Ljava/lang/Throwable;)Z" => rooted_native!(deferred_complete_exceptionally);
    ["Lkotlinx/coroutines/BuildersKt;"]
        static "launch" "(Lkotlinx/coroutines/CoroutineScope;Lkotlin/coroutines/CoroutineContext;Lkotlinx/coroutines/CoroutineStart;Lkotlin/jvm/functions/Function2;)Lkotlinx/coroutines/Job;" => rooted_native!(coroutines_launch_default);
        static "launch$default" "(Lkotlinx/coroutines/CoroutineScope;Lkotlin/coroutines/CoroutineContext;Lkotlinx/coroutines/CoroutineStart;Lkotlin/jvm/functions/Function2;ILjava/lang/Object;)Lkotlinx/coroutines/Job;" => rooted_native!(coroutines_launch_default);
        static "async" "(Lkotlinx/coroutines/CoroutineScope;Lkotlin/coroutines/CoroutineContext;Lkotlinx/coroutines/CoroutineStart;Lkotlin/jvm/functions/Function2;)Lkotlinx/coroutines/Deferred;" => rooted_native!(coroutines_async_default);
        static "async$default" "(Lkotlinx/coroutines/CoroutineScope;Lkotlin/coroutines/CoroutineContext;Lkotlinx/coroutines/CoroutineStart;Lkotlin/jvm/functions/Function2;ILjava/lang/Object;)Lkotlinx/coroutines/Deferred;" => rooted_native!(coroutines_async_default);
    ["Lkotlinx/coroutines/CoroutineScopeKt;"]
        static "coroutineScope" "(Lkotlin/jvm/functions/Function2;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;" => rooted_native!(coroutines_scope);
    ["Lkotlinx/coroutines/BuildersKt;"]
        static "withContext" "(Lkotlin/coroutines/CoroutineContext;Lkotlin/jvm/functions/Function2;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;" => rooted_native!(coroutines_with_context);
    ["Lkotlinx/coroutines/Deferred;"]
        instance "await" "(Lkotlin/coroutines/Continuation;)Ljava/lang/Object;" => rooted_native!(deferred_await);
    ["Lkotlinx/coroutines/AwaitKt;"]
        static "awaitAll" "(Ljava/util/Collection;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;" => rooted_native!(deferred_await_all);
        static "awaitAll" "([Lkotlinx/coroutines/Deferred;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;" => rooted_native!(deferred_await_all);
    ["Lkotlinx/coroutines/sync/Mutex$DefaultImpls;"]
        static "lock$default" "(Lkotlinx/coroutines/sync/Mutex;Ljava/lang/Object;Lkotlin/coroutines/Continuation;ILjava/lang/Object;)Ljava/lang/Object;" => rooted_native!(mutex_lock_default);
        static "tryLock$default" "(Lkotlinx/coroutines/sync/Mutex;Ljava/lang/Object;ILjava/lang/Object;)Z" =>
            |vm, args| mutex_try_lock(vm, &[args[0], default_owner(vm, args)]);
        static "unlock$default" "(Lkotlinx/coroutines/sync/Mutex;Ljava/lang/Object;ILjava/lang/Object;)V" => rooted_native!(mutex_unlock_default);
    ["Lkotlinx/coroutines/sync/Mutex;"]
        instance "lock" "(Ljava/lang/Object;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;" => rooted_native!(mutex_lock);
        instance "tryLock" "(Ljava/lang/Object;)Z" => mutex_try_lock;
        instance "unlock" "(Ljava/lang/Object;)V" => rooted_native!(mutex_unlock);
        instance "holdsLock" "(Ljava/lang/Object;)Z" => mutex_holds_lock;
        instance "getIsLocked" "()Z" => mutex_is_locked;
    ["Lkotlinx/coroutines/sync/MutexKt;"]
        static "Mutex" "(Z)Lkotlinx/coroutines/sync/Mutex;" => mutex_default;
        static "Mutex$default" "(ZILjava/lang/Object;)Lkotlinx/coroutines/sync/Mutex;" => mutex_default;
    ["Lkotlinx/coroutines/sync/Mutex;"]
        instance "lock" "(Lkotlin/coroutines/Continuation;)Ljava/lang/Object;" => rooted_native!(mutex_lock);
        instance "tryLock" "()Z" => mutex_try_lock;
        instance "unlock" "()V" => rooted_native!(mutex_unlock);
        instance "isLocked" "()Z" => mutex_is_locked;
    ["Lkotlinx/coroutines/SupervisorKt;"]
        static "SupervisorJob" "(Lkotlinx/coroutines/Job;)Lkotlinx/coroutines/CompletableJob;" => coroutines_supervisor_job_default;
        static "SupervisorJob$default" "(Lkotlinx/coroutines/Job;ILjava/lang/Object;)Lkotlinx/coroutines/CompletableJob;" => coroutines_supervisor_job_default;
        static "supervisorScope" "(Lkotlin/jvm/functions/Function2;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;" => rooted_native!(coroutines_supervisor_scope);
    ["Lkotlinx/coroutines/Job;"]
        static "cancel$default" "(Lkotlinx/coroutines/Job;Ljava/util/concurrent/CancellationException;ILjava/lang/Object;)V" => rooted_native!(coroutines_job_cancel_default);
    ["Lkotlinx/coroutines/CoroutineScopeKt;"]
        static "cancel" "(Lkotlinx/coroutines/CoroutineScope;Ljava/util/concurrent/CancellationException;)V" => rooted_native!(coroutine_scope_cancel);
        static "cancel$default" "(Lkotlinx/coroutines/CoroutineScope;Ljava/util/concurrent/CancellationException;ILjava/lang/Object;)V" => rooted_native!(coroutine_scope_cancel);
        static "cancel$default" "(Lkotlinx/coroutines/CoroutineScope;Ljava/lang/Throwable;ILjava/lang/Object;)V" => rooted_native!(coroutines_job_cancel_default);
    ["Lkotlinx/coroutines/JobKt;"] static "isActive" "(Lkotlin/coroutines/CoroutineContext;)Z" => coroutines_is_active;
    ["Lkotlinx/coroutines/CoroutineScopeKt;"] static "isActive" "(Lkotlinx/coroutines/CoroutineScope;)Z" => coroutines_is_active;
    ["Lkotlinx/coroutines/MainCoroutineDispatcher;"] instance "getImmediate" "()Lkotlinx/coroutines/MainCoroutineDispatcher;" => return_first;
    ["Lkotlinx/coroutines/DelayKt;"]
        static "delay" "(JLkotlin/coroutines/Continuation;)Ljava/lang/Object;" => rooted_native!(coroutines_delay);
        static "delay-VtjQ1oo" "(JLkotlin/coroutines/Continuation;)Ljava/lang/Object;" => rooted_native!(coroutines_delay_duration);
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exceptional_completion_preserves_the_original_failure() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let deferred = completable_deferred_default(&mut vm, &[]).unwrap();
        let failure = vm.throwable_of("Ljava/lang/IllegalStateException;", "source failed");
        let completed = vm.invoke_virtual_args(
            deferred,
            "completeExceptionally",
            "(Ljava/lang/Throwable;)Z",
            vec![JValue::Obj(failure)],
        );
        assert_eq!(completed.unwrap(), JValue::Int(1));
        assert_eq!(
            deferred_complete(&mut vm, &[deferred, JValue::Null]).unwrap(),
            JValue::Int(0),
        );
        assert!(matches!(
            deferred_await(&mut vm, &[deferred]),
            Err(NatErr::Throw(id)) if id == failure
        ));
    }

    #[test]
    fn abstract_context_elements_can_be_combined_by_virtual_call() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let first_key = vm.alloc_string("first");
        let second_key = vm.alloc_string("second");
        let element = "Lkotlin/coroutines/AbstractCoroutineContextElement;";
        let first = alloc(
            &mut vm,
            element,
            Native::CoroutineContextElement { key: first_key },
        )
        .unwrap();
        let second = alloc(
            &mut vm,
            element,
            Native::CoroutineContextElement { key: second_key },
        )
        .unwrap();
        let combined = vm
            .invoke_virtual_args(
                first,
                "plus",
                "(Lkotlin/coroutines/CoroutineContext;)Lkotlin/coroutines/CoroutineContext;",
                vec![second],
            )
            .unwrap();
        assert_eq!(context_get(&mut vm, &[combined, first_key]).unwrap(), first);
        assert_eq!(
            context_get(&mut vm, &[combined, second_key]).unwrap(),
            second
        );
    }

    #[test]
    fn get_job_uses_the_job_in_the_supplied_context() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let dispatcher = coroutines_dispatchers_io(&mut vm, &[]).unwrap();
        let job = coroutines_supervisor_job_default(&mut vm, &[]).unwrap();
        let combined = context_plus(&mut vm, &[job, dispatcher]).unwrap();
        let lookup = |vm: &mut Vm, context| {
            vm.invoke_static(
                "Lkotlinx/coroutines/JobKt;",
                "getJob",
                "(Lkotlin/coroutines/CoroutineContext;)Lkotlinx/coroutines/Job;",
                vec![context],
            )
        };
        assert_eq!(lookup(&mut vm, combined).unwrap(), job);
        assert!(lookup(&mut vm, dispatcher).is_err());
    }

    #[test]
    fn scope_cancellation_resolves_its_own_job() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let dispatcher = coroutines_dispatchers_io(&mut vm, &[]).unwrap();
        let without_job = coroutine_scope_create(&mut vm, &[dispatcher]).unwrap();
        assert!(matches!(
            coroutine_scope_cancel(&mut vm, &[without_job, JValue::Null]),
            Err(NatErr::Throw(_))
        ));
        let job = coroutines_supervisor_job_default(&mut vm, &[]).unwrap();
        let combined = context_plus(&mut vm, &[job, dispatcher]).unwrap();
        let with_job = coroutine_scope_create(&mut vm, &[combined]).unwrap();
        assert_eq!(
            coroutine_scope_cancel(&mut vm, &[with_job, JValue::Null]).unwrap(),
            JValue::Null
        );
    }
}
