//! Bounded Java executors drain guest work on the cooperative scheduler.

use crate::vm::native::*;
use crate::vm::object::ExecutorTask;

const COMPLETION: &str = "Ljava/util/concurrent/ExecutorCompletionService;";

const POOL: &str = "Ljava/util/concurrent/ThreadPoolExecutor;";
const WORKER: &str = "Ldexvm/internal/ExecutorWorker;";
const FUTURE: &str = "Ldexvm/internal/ExecutorFuture;";
const ABORT: &str = "Ljava/util/concurrent/ThreadPoolExecutor$AbortPolicy;";
const REJECTED: &str = "Ljava/util/concurrent/RejectedExecutionException;";
const MAXIMUM_WORKERS: usize = 32;

fn single_thread_executor(vm: &mut Vm, args: &[JValue]) -> R {
    match args.first() {
        Some(factory) => fixed_thread_executor(vm, &[JValue::Int(1), *factory]),
        None => fixed_thread_executor(vm, &[JValue::Int(1)]),
    }
}

fn fixed_thread_executor(vm: &mut Vm, args: &[JValue]) -> R {
    let count = args[0].as_int();
    if count <= 0 {
        return Err(iae(vm, "invalid fixed pool size"));
    }
    if args.get(1).is_some_and(JValue::is_null_ref) {
        return Err(npe(vm));
    }
    let size = (count as usize).min(MAXIMUM_WORKERS);
    let pool = executor(vm, size, size, i32::MAX as usize, 0)?;
    if let Some(Native::ThreadPool { factory, .. }) = payload_mut(vm, pool) {
        *factory = args.get(1).copied().unwrap_or(JValue::Null);
    }
    Ok(pool)
}

fn cached_thread_executor(vm: &mut Vm, args: &[JValue]) -> R {
    if args.first().is_some_and(JValue::is_null_ref) {
        return Err(npe(vm));
    }
    // No queueing: offer fails, so execute starts another cooperative worker
    // up to the VM's existing limit. Workers exit when the task drains.
    let pool = executor(vm, 0, MAXIMUM_WORKERS, 0, 60_000_000_000)?;
    if let Some(Native::ThreadPool { factory, .. }) = payload_mut(vm, pool) {
        *factory = args.first().copied().unwrap_or(JValue::Null);
    }
    Ok(pool)
}

fn work_queue(vm: &mut Vm, capacity: usize) -> R {
    alloc(
        vm,
        "Ljava/util/concurrent/LinkedBlockingQueue;",
        Native::BlockingQueue {
            items: Default::default(),
            capacity,
        },
    )
}

fn executor(vm: &mut Vm, core: usize, maximum: usize, capacity: usize, keep_alive_ns: i64) -> R {
    let queue = work_queue(vm, capacity)?;
    alloc(
        vm,
        POOL,
        Native::ThreadPool {
            core,
            maximum,
            workers: 0,
            shutdown: false,
            keep_alive_ns,
            queue,
            factory: JValue::Null,
            rejection: JValue::Null,
        },
    )
}

fn init(vm: &mut Vm, args: &[JValue]) -> R {
    let core = args[1].as_int();
    let maximum = args[2].as_int();
    let keep_alive = args[3].as_long();
    if maximum <= 0 || core < 0 || core > maximum || keep_alive < 0 {
        return Err(iae(vm, "invalid executor configuration"));
    }
    if args[4..].iter().any(JValue::is_null_ref) {
        return Err(npe(vm));
    }
    let keep_alive_ns = super::timeunit::to_nanos(vm, &[args[4], args[3]])?.as_long();
    let Some(pool) = vm.arena.objects.get_mut(args[0].as_obj() as usize) else {
        return Err(npe(vm));
    };
    pool.native = Some(Native::ThreadPool {
        core: (core as usize).min(MAXIMUM_WORKERS),
        maximum: (maximum as usize).min(MAXIMUM_WORKERS),
        workers: 0,
        shutdown: false,
        keep_alive_ns,
        queue: args[5],
        factory: args.get(6).copied().unwrap_or(JValue::Null),
        rejection: args.get(7).copied().unwrap_or(JValue::Null),
    });
    Ok(JValue::Null)
}

fn allow_core_timeout(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::ThreadPool { keep_alive_ns, .. });
    if args[1].as_int() != 0 && *keep_alive_ns == 0 {
        return Err(iae(vm, "core threads must have a nonzero keep-alive time"));
    }
    // Guest workers hold no native threads and release their stack when the queue drains.
    Ok(JValue::Null)
}

fn execute(vm: &mut Vm, args: &[JValue]) -> R {
    let pool = args[0];
    let runnable = args[1];
    if runnable.is_null_ref() {
        return Err(npe(vm));
    }
    require_payload!(vm, pool => Native::ThreadPool { core, maximum, workers, queue, factory, rejection, .. });
    if matches!(
        payload(vm, pool),
        Some(Native::ThreadPool { shutdown: true, .. })
    ) {
        return reject(vm, *rejection, runnable, pool);
    }
    let (core, maximum, workers, queue, factory, rejection) =
        (*core, *maximum, *workers, *queue, *factory, *rejection);
    let first = if workers < core {
        runnable
    } else if inv_virt(vm, queue, "offer", "(Ljava/lang/Object;)Z", &[runnable])?.as_int() != 0 {
        if workers != 0 {
            return Ok(JValue::Null);
        }
        JValue::Null
    } else if workers < maximum {
        runnable
    } else {
        return reject(vm, rejection, runnable, pool);
    };
    let worker = alloc(vm, WORKER, Native::ExecutorWorker { pool, first })?;
    let thread = if factory.is_null_ref() {
        let class = vm
            .ensure_class_by_desc("Ljava/lang/Thread;")
            .map_err(nat_fatal)?;
        let thread = JValue::Obj(vm.alloc_instance(class).map_err(nat_fatal)?);
        inv_virt(vm, thread, "<init>", "(Ljava/lang/Runnable;)V", &[worker])?;
        thread
    } else {
        inv_virt(
            vm,
            factory,
            "newThread",
            "(Ljava/lang/Runnable;)Ljava/lang/Thread;",
            &[worker],
        )?
    };
    if thread.is_null_ref() {
        return reject(vm, rejection, runnable, pool);
    }
    if let Some(Native::ThreadPool { workers, .. }) = payload_mut(vm, pool) {
        *workers += 1;
    }
    inv_virt(vm, thread, "start", "()V", &[])
}

fn reject(vm: &mut Vm, rejection: JValue, runnable: JValue, pool: JValue) -> R {
    if rejection.is_null_ref() {
        return Err(NatErr::Throw(
            vm.throwable_of(REJECTED, "executor rejected the task"),
        ));
    }
    inv_virt(
        vm,
        rejection,
        "rejectedExecution",
        "(Ljava/lang/Runnable;Ljava/util/concurrent/ThreadPoolExecutor;)V",
        &[runnable, pool],
    )
}

fn completion_init(vm: &mut Vm, args: &[JValue]) -> R {
    if args[1].is_null_ref() {
        return Err(npe(vm));
    }
    let queue = work_queue(vm, i32::MAX as usize)?;
    initialize_receiver!(
        vm,
        args,
        Native::CompletionService {
            executor: args[1],
            queue
        }
    )
}

fn poll_completion(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::CompletionService { queue, .. });
    inv_virt(
        vm,
        *queue,
        "poll",
        "(JLjava/util/concurrent/TimeUnit;)Ljava/lang/Object;",
        &args[1..],
    )
}

fn submit(vm: &mut Vm, args: &[JValue]) -> R {
    if args[1].is_null_ref() {
        return Err(npe(vm));
    }
    let (executor, completion) = match payload(vm, args[0]) {
        Some(Native::CompletionService { executor, queue }) => (*executor, *queue),
        Some(Native::ThreadPool { .. }) => (args[0], JValue::Null),
        _ => return Err(npe(vm)),
    };
    let task = alloc(
        vm,
        FUTURE,
        Native::ExecutorFuture {
            state: ExecutorTask::Pending(args[1]),
            completion,
        },
    )?;
    inv_virt(vm, executor, "execute", "(Ljava/lang/Runnable;)V", &[task])?;
    Ok(task)
}

fn publish(vm: &mut Vm, task: JValue) -> R {
    require_payload!(mut vm, task => Native::ExecutorFuture { completion, .. });
    // Disconnect before notifying: keeping a completed Future must not retain
    // all subsequent completions or allow a second publication.
    let queue = std::mem::replace(completion, JValue::Null);
    if !queue.is_null_ref() {
        inv_virt(vm, queue, "offer", "(Ljava/lang/Object;)Z", &[task])?;
    }
    crate::vm::scheduler::notify_for(vm, task.as_obj())?;
    Ok(JValue::Null)
}

fn cancel(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::ExecutorFuture { state, .. });
    // Cooperative executors can withdraw queued work, not interrupt a
    // currently executing guest frame.
    if !matches!(state, ExecutorTask::Pending(_)) {
        return Ok(JValue::Int(0));
    }
    *state = ExecutorTask::Cancelled;
    publish(vm, args[0])?;
    Ok(JValue::Int(1))
}

fn run_callable(vm: &mut Vm, args: &[JValue]) -> R {
    let task = args[0];
    require_payload!(mut vm, task => Native::ExecutorFuture { state, .. });
    let ExecutorTask::Pending(callable) = *state else {
        return Ok(JValue::Null);
    };
    *state = ExecutorTask::Running;
    vm.retain_native_values(&[callable]);
    let result = match inv_virt(vm, callable, "call", "()Ljava/lang/Object;", &[]) {
        Ok(value) => Ok(value),
        Err(NatErr::Throw(exception) | NatErr::Fatal(JvmError::Uncaught(exception))) => {
            Err(exception)
        }
        Err(error) => return Err(error),
    };
    require_payload!(mut vm, task => Native::ExecutorFuture { state, .. });
    *state = ExecutorTask::Complete(result);
    publish(vm, task)
}

fn get(vm: &mut Vm, args: &[JValue]) -> R {
    use std::time::{Duration, Instant};
    let deadline = if args.len() == 3 {
        if args[2].is_null_ref() {
            return Err(npe(vm));
        }
        let nanos = super::timeunit::to_nanos(vm, &[args[2], args[1]])?.as_long();
        Instant::now().checked_add(Duration::from_nanos(nanos.max(0) as u64))
    } else {
        None
    };
    let task = args[0];
    loop {
        match payload(vm, task) {
            Some(Native::ExecutorFuture {
                state: ExecutorTask::Complete(Ok(value)),
                ..
            }) => return Ok(*value),
            Some(Native::ExecutorFuture {
                state: ExecutorTask::Complete(Err(exception)),
                ..
            }) => {
                let cause = JValue::Obj(*exception);
                let exception = alloc(
                    vm,
                    "Ljava/util/concurrent/ExecutionException;",
                    Native::Throwable {
                        trace: vm.guest_trace(),
                        message: None,
                        cause,
                    },
                )?;
                return Err(NatErr::Throw(exception.as_obj()));
            }
            Some(Native::ExecutorFuture {
                state: ExecutorTask::Cancelled,
                ..
            }) => {
                return Err(guest_exception(
                    vm,
                    "Ljava/util/concurrent/CancellationException;",
                    "task cancelled",
                ));
            }
            Some(Native::ExecutorFuture { .. })
                if deadline.is_some_and(|end| Instant::now() >= end) =>
            {
                return Err(guest_exception(
                    vm,
                    "Ljava/util/concurrent/TimeoutException;",
                    "future is pending",
                ));
            }
            Some(Native::ExecutorFuture { .. }) if crate::vm::scheduler::active(vm) => {
                if let Some(end) = deadline {
                    let until = vm
                        .execution
                        .coroutine_deadline
                        .map_or(end, |outer| outer.min(end));
                    crate::vm::scheduler::wait_on_until(vm, task.as_obj(), until)?;
                } else {
                    crate::vm::scheduler::wait_on(vm, task.as_obj())?;
                }
            }
            Some(Native::ExecutorFuture { .. }) => {
                return Err(NatErr::Throw(vm.err_ise("executor task did not complete")));
            }
            _ => return Err(npe(vm)),
        }
    }
}

#[test]
fn zero_timeout_polls_without_cancelling_the_future() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let unit = super::timeunit::lazy_timeunit_seconds(&mut vm);
    let task = alloc(
        &mut vm,
        FUTURE,
        Native::ExecutorFuture {
            state: ExecutorTask::Running,
            completion: JValue::Null,
        },
    )
    .unwrap();
    let args = [task, JValue::Long(0), unit];
    let Err(NatErr::Throw(id)) = get(&mut vm, &args) else {
        panic!("expected timeout");
    };
    assert_eq!(
        vm.class_desc_str(obj_class(&vm, id)),
        "java.util.concurrent.TimeoutException"
    );
    let Some(Native::ExecutorFuture { state, .. }) = payload_mut(&mut vm, task) else {
        panic!("lost task");
    };
    *state = ExecutorTask::Complete(Ok(unit));
    assert_eq!(get(&mut vm, &args).unwrap(), unit);
}

fn run(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::ExecutorWorker { pool, first });
    let pool = *pool;
    let first = std::mem::replace(first, JValue::Null);
    require_payload!(vm, pool => Native::ThreadPool { queue, .. });
    let queue = *queue;
    let result = (|| {
        let mut runnable = first;
        loop {
            if !runnable.is_null_ref() {
                inv_virt(vm, runnable, "run", "()V", &[])?;
            }
            runnable = inv_virt(vm, queue, "poll", "()Ljava/lang/Object;", &[])?;
            if runnable.is_null_ref() {
                return Ok(JValue::Null);
            }
        }
    })();
    if let Some(Native::ThreadPool { workers, .. }) = payload_mut(vm, pool) {
        *workers = workers.saturating_sub(1);
    }
    result
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/util/concurrent/Executors;"]
        static "newFixedThreadPool" "(I)Ljava/util/concurrent/ExecutorService;" => rooted_native!(fixed_thread_executor);
        static "newFixedThreadPool" "(ILjava/util/concurrent/ThreadFactory;)Ljava/util/concurrent/ExecutorService;" => rooted_native!(fixed_thread_executor);
        static "newCachedThreadPool" "(Ljava/util/concurrent/ThreadFactory;)Ljava/util/concurrent/ExecutorService;" => rooted_native!(cached_thread_executor);
        static "newCachedThreadPool" "()Ljava/util/concurrent/ExecutorService;" => rooted_native!(cached_thread_executor);
        static "newSingleThreadExecutor" "(Ljava/util/concurrent/ThreadFactory;)Ljava/util/concurrent/ExecutorService;" => rooted_native!(single_thread_executor);
        static "newSingleThreadExecutor" "()Ljava/util/concurrent/ExecutorService;" => rooted_native!(single_thread_executor);
    [POOL]
        instance "<init>" "(IIJLjava/util/concurrent/TimeUnit;Ljava/util/concurrent/BlockingQueue;)V" => init;
        instance "<init>" "(IIJLjava/util/concurrent/TimeUnit;Ljava/util/concurrent/BlockingQueue;Ljava/util/concurrent/ThreadFactory;Ljava/util/concurrent/RejectedExecutionHandler;)V" => init;
        instance "allowCoreThreadTimeOut" "(Z)V" => allow_core_timeout;
        instance "shutdown" "()V" => |vm,a| {
            require_payload!(mut vm, a[0] => Native::ThreadPool { shutdown, .. });
            // Already scheduled workers retain their queues and drain accepted tasks.
            *shutdown = true;
            Ok(JValue::Null)
        };
        instance "isShutdown" "()Z" => |vm,a| {
            require_payload!(vm, a[0] => Native::ThreadPool { shutdown, .. });
            Ok(JValue::Int((*shutdown).into()))
        };
        instance "isTerminated" "()Z" => |vm,a| {
            require_payload!(vm, a[0] => Native::ThreadPool { shutdown, workers, .. });
            Ok(JValue::Int((*shutdown && *workers == 0).into()))
        };
        instance "execute" "(Ljava/lang/Runnable;)V" => rooted_native!(execute);
        instance "submit" "(Ljava/util/concurrent/Callable;)Ljava/util/concurrent/Future;" => rooted_native!(submit);
    [ABORT]
        instance "<init>" "()V" => return_void;
        instance "rejectedExecution" "(Ljava/lang/Runnable;Ljava/util/concurrent/ThreadPoolExecutor;)V" => |vm, _| {
            Err(NatErr::Throw(vm.throwable_of(REJECTED, "executor rejected the task")))
        };
    [REJECTED] instance "<init>" "()V" => return_void;
    [WORKER] instance "run" "()V" => rooted_native!(run);
    [COMPLETION]
        instance "<init>" "(Ljava/util/concurrent/Executor;)V" => rooted_native!(completion_init);
        instance "submit" "(Ljava/util/concurrent/Callable;)Ljava/util/concurrent/Future;" => rooted_native!(submit);
        instance "poll" "(JLjava/util/concurrent/TimeUnit;)Ljava/util/concurrent/Future;" => rooted_native!(poll_completion);
    [FUTURE]
        instance "cancel" "(Z)Z" => rooted_native!(cancel);
        instance "run" "()V" => rooted_native!(run_callable);
        instance "get" ["()Ljava/lang/Object;", "(JLjava/util/concurrent/TimeUnit;)Ljava/lang/Object;"] => rooted_native!(get);
};

#[cfg(test)]
mod fixed_pool_tests {
    use super::*;

    #[test]
    fn cached_pool_retains_factory_and_uses_cooperative_workers() {
        let mut context =
            crate::Context::new_with(&crate::test_fixture(), Default::default()).unwrap();
        let vm = context.vm();
        assert!(cached_thread_executor(vm, &[JValue::Null]).is_err());
        let custom = opaque_object(vm, "Ljava/lang/Object;").unwrap();
        let pool = vm
            .invoke_static(
                "Ljava/util/concurrent/Executors;",
                "newCachedThreadPool",
                "(Ljava/util/concurrent/ThreadFactory;)Ljava/util/concurrent/ExecutorService;",
                vec![custom],
            )
            .unwrap();
        vm.gc(&[pool.as_obj()]);
        assert!(vm.arena.is_allocated(custom.as_obj()));
        assert!(matches!(payload(vm, pool), Some(Native::ThreadPool {
            core: 0, maximum: MAXIMUM_WORKERS, factory, ..
        }) if *factory == custom));
    }

    #[test]
    fn fixed_pool_retains_factory_and_bounds_workers() {
        let mut context =
            crate::Context::new_with(&crate::test_fixture(), Default::default()).unwrap();
        let vm = context.vm();
        assert!(fixed_thread_executor(vm, &[JValue::Int(0)]).is_err());
        assert!(fixed_thread_executor(vm, &[JValue::Int(2), JValue::Null]).is_err());
        let custom = opaque_object(vm, "Ljava/lang/Object;").unwrap();
        assert!(single_thread_executor(vm, &[JValue::Null]).is_err());
        let single = vm
            .invoke_static(
                "Ljava/util/concurrent/Executors;",
                "newSingleThreadExecutor",
                "(Ljava/util/concurrent/ThreadFactory;)Ljava/util/concurrent/ExecutorService;",
                vec![custom],
            )
            .unwrap();
        assert!(
            matches!(payload(vm, single), Some(Native::ThreadPool { core: 1, maximum: 1, factory, .. }) if *factory == custom)
        );
        let pool = vm
            .invoke_static(
                "Ljava/util/concurrent/Executors;",
                "newFixedThreadPool",
                "(ILjava/util/concurrent/ThreadFactory;)Ljava/util/concurrent/ExecutorService;",
                vec![JValue::Int(128), custom],
            )
            .unwrap();
        vm.gc(&[pool.as_obj()]);
        assert!(vm.arena.is_allocated(custom.as_obj()));
        let Some(Native::ThreadPool {
            core,
            maximum,
            factory,
            ..
        }) = payload(vm, pool)
        else {
            panic!("expected fixed pool");
        };
        assert_eq!(
            (*core, *maximum, *factory),
            (MAXIMUM_WORKERS, MAXIMUM_WORKERS, custom)
        );
    }
}

#[cfg(test)]
mod completion_tests;
