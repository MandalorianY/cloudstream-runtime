//! kotlinx.coroutines host shims.

use crate::vm::native::*;
use crate::vm::{object::LazyGuestJob, scheduler};

mod synchronization;
use synchronization::{default_owner, mutex_holds_lock, mutex_lock_default, mutex_unlock_default};
pub(crate) use synchronization::{
    mutex_default, mutex_is_locked, mutex_lock, mutex_try_lock, mutex_unlock, semaphore_acquire,
    semaphore_create, semaphore_release, semaphore_try_acquire,
};

mod context;
use context::{context_element_init, context_get, context_job, context_plus, scope_job};
pub(crate) use context::{
    context_job_or_null, coroutine_current_context, coroutine_ensure_active,
    coroutine_scope_create, coroutines_dispatchers_io, coroutines_run_blocking, lazy_job_key,
};

mod time;
use time::{
    coroutine_yield, coroutines_delay_duration, coroutines_with_timeout_duration,
    with_timeout_or_null, with_timeout_or_null_duration,
};
pub(crate) use time::{coroutines_delay, coroutines_with_timeout};

mod completion;
pub(crate) use completion::{
    completable_deferred_default, deferred_await, deferred_await_all, invoke_job_completion,
    publish_job_completion,
};
use completion::{
    complete_deferred, completion_dispose, deferred_complete, deferred_complete_exceptionally,
    deferred_completion_exception, deferred_is_completed, job_invoke_on_completion, job_is_active,
    job_is_cancelled, job_join, job_join_all,
};

mod jobs;
use jobs::{
    coroutine_context_cancel_children, coroutine_scope_cancel, job_cancel_and_join, job_start,
};
pub(crate) use jobs::{
    coroutines_async_default, coroutines_is_active, coroutines_job_cancel_default,
    coroutines_launch_default, coroutines_scope, coroutines_supervisor_job_default,
    coroutines_supervisor_scope, coroutines_with_context,
};

mod select;
use select::{register_clause, select_await};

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
        assert!(
            vm.invoke_static(
                "Lkotlinx/coroutines/DelayKt;",
                "delay_Unknown",
                "(JLkotlin/coroutines/Continuation;)Ljava/lang/Object;",
                vec![JValue::Long(0), JValue::Null]
            )
            .is_err()
        );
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
    ["Lkotlinx/coroutines/Job$-CC;"]
        static "cancel$default" "(Lkotlinx/coroutines/Job;Ljava/util/concurrent/CancellationException;ILjava/lang/Object;)V" => rooted_native!(coroutines_job_cancel_default);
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
        static "CompletableDeferred" "(Ljava/lang/Object;)Lkotlinx/coroutines/CompletableDeferred;" => |vm, args| {
            alloc(vm,"Lkotlinx/coroutines/CompletableDeferred;",Native::completed_job(args[0],JValue::Null))
        };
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
