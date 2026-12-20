use super::*;

/// Invoke one guest entry point, including its nested Kotlin jobs, on a single heap.
pub fn run(
    vm: &mut Vm,
    transport: Transport,
    cancel_http: impl Fn(),
    body: impl FnOnce(&mut Vm) -> ResultValue + 'static,
) -> ResultValue {
    run_jobs(
        vm,
        transport,
        cancel_http,
        vec![job(None, None, None, body)],
    )
}

/// Independent entry points share one interpreter and the same HTTP backpressure.
/// Each entry must publish every captured guest handle; host results can be moved
/// out inside its body so completed guest graphs need not remain live.
pub struct EntryPoint {
    pub roots: Vec<u32>,
    pub body: Box<dyn FnOnce(&mut Vm) -> ResultValue>,
}
pub fn run_all(
    vm: &mut Vm,
    transport: Transport,
    cancel_http: impl Fn(),
    entries: Vec<EntryPoint>,
) -> Result<(), JvmError> {
    if entries.len() > TASK_LIMIT {
        return Err(JvmError::Fatal("guest task limit".into()));
    }
    let jobs = entries
        .into_iter()
        .map(|entry| {
            let mut task = job(None, None, None, entry.body);
            task.captures = entry.roots;
            task
        })
        .collect();
    run_jobs(vm, transport, cancel_http, jobs).map(|_| ())
}
fn run_jobs(
    vm: &mut Vm,
    transport: Transport,
    cancel_http: impl Fn(),
    entries: Vec<Job>,
) -> ResultValue {
    let mut entries: VecDeque<_> = entries.into();
    let Some(root) = entries.pop_front() else {
        return Ok(JValue::Null);
    };
    let submit = vm.submit.clone();
    let suspend = vm.suspend.clone();
    let host_floor = vm.arena.generation;
    let registration = vm.registration_daemons.is_some();
    // Keep source checks concurrent while limiting overlapping response bodies in the helper.
    let response_collection_interval = if vm.execution.memory_pressure.is_some() {
        64 * 1024
    } else {
        HTTP_BYTES_BETWEEN_COLLECTIONS
    };
    let mut state = Some(Box::new(std::mem::replace(
        vm,
        Vm::shell(vec![], Box::new(std::io::sink())),
    )));
    let mut jobs = Jobs {
        ready: [(root, None)].into(),
        waiting: vec![],
        cold: VecDeque::new(),
        entries,
        sleeping: vec![],
        pending_requests: VecDeque::new(),
        in_flight: Default::default(),
    };
    let mut ticket = 0;
    let mut root_result = None;
    let mut delivered_http_bytes = 0usize;
    let mut completed_task = false;
    let mut was_constrained = false;
    let result = with_transport(suspend, |dispatch| {
        let outcome = (|| loop {
            // Timer callbacks are operation-scoped cooperative jobs, not host threads.
            if !registration
                && root_result.is_none()
                && state.as_ref().is_some_and(|vm| !vm.alarms.is_empty())
                && jobs.running_count() < RUNNING_TASK_LIMIT
            {
                if let Some(alarm) =
                    crate::vm::native::timer::ready(state.as_mut().expect("dispatcher owns VM"))
                {
                    let mut child = job(None, None, None, move |vm| {
                        crate::vm::native::timer::fire(vm, alarm)
                    });
                    child.is_java_thread = true;
                    child
                        .captures
                        .extend([alarm.timer.as_obj(), alarm.task.as_obj()]);
                    jobs.ready.push_back((child, None));
                }
            }
            let current = state.as_ref().expect("dispatcher owns VM");
            current.execution.check_cancellation()?;
            // Reserve room for a response before increasing overlap. While
            // pressure is high, let active jobs advance and release their
            // state while keeping independent request progress possible.
            let constrained = !current.execution.has_allocation_headroom(RESPONSE_HEADROOM);
            let available_requests = if constrained {
                CONSTRAINED_HTTP_CONCURRENCY
            } else {
                MAX_CONCURRENT_REQUESTS
            };
            for (id, response) in dispatch.poll() {
                if let Some(task) = jobs.in_flight.remove(&id) {
                    jobs.ready.push_front((task, Some(response)));
                }
            }
            // Defer detached initializer I/O until load actually suspends. Otherwise
            // cancelling it at registration exit can close the next operation's broker.
            let load_ready = registration
                && jobs.ready.iter().any(|(job, _)| {
                    job.deferred.is_none() && !job.is_java_thread && !job.is_completion_handler
                });
            while !load_ready && jobs.in_flight.len() < available_requests {
                let Some((task, request)) = jobs.pending_requests.pop_front() else {
                    break;
                };
                ticket += 1;
                let id = ticket;
                jobs.in_flight.insert(id, task);
                dispatch.start(id, request, transport.clone(), submit.as_ref());
            }
            let now = Instant::now();
            let mut i = 0;
            while i < jobs.sleeping.len() {
                if jobs.sleeping[i].0 <= now {
                    let (_, mut task) = jobs.sleeping.swap_remove(i);
                    task.waiting_on = None;
                    jobs.ready.push_back((task, None));
                } else {
                    i += 1;
                }
            }
            jobs.wake_joined_scopes();
            let idle_transport = jobs.in_flight.is_empty() && jobs.pending_requests.is_empty();
            let mut stack_limited = false;
            if jobs.ready.is_empty()
                && jobs.in_flight.len() + jobs.pending_requests.len() < available_requests
            {
                let running = jobs.running_count();
                let next = if running < RUNNING_TASK_LIMIT {
                    jobs.take_awaited_job()
                        .or_else(|| jobs.cold.pop_front())
                        .or_else(|| jobs.entries.pop_front())
                } else if current.execution.has_allocation_headroom(STACK_HEADROOM) {
                    // Awaited children can release wave after wave of parked parents.
                    // If the broker has no work, allow a queued producer to wake them too.
                    jobs.take_awaited_job()
                        .or_else(|| idle_transport.then(|| jobs.cold.pop_front()).flatten())
                } else {
                    stack_limited = !jobs.cold.is_empty();
                    None
                };
                if let Some(task) = next {
                    jobs.ready.push_back((task, None));
                }
            }
            let Some((mut task, response)) = jobs.ready.pop_front() else {
                if jobs.count() == 0 {
                    return root_result.take().unwrap_or(Ok(JValue::Null));
                }
                if jobs.in_flight.is_empty()
                    && jobs.sleeping.is_empty()
                    && jobs.pending_requests.is_empty()
                {
                    // Once all entry points have returned, passive hot-flow
                    // observers cannot receive further emissions on this VM.
                    // Unwind them through the ordinary cancellation path below.
                    if root_result.is_some()
                        && jobs.iter().all(|job| {
                            job.is_java_thread
                                || (job.deferred.is_some()
                                    && job
                                        .waiting_on
                                        .and_then(|id| current.arena.get(id))
                                        .is_some_and(|o| {
                                            matches!(o.native, Some(Native::SharedFlow(_)))
                                        }))
                        })
                    {
                        return root_result.take().expect("root has returned");
                    }
                    if stack_limited {
                        return Err(current.execution.allocation_denied(STACK_HEADROOM));
                    }
                    return Err(JvmError::Fatal(format!(
                        "guest coroutines cannot make progress ({} waiting, {} queued)",
                        jobs.waiting.len(),
                        jobs.queued_count(),
                    )));
                }
                if constrained && (!was_constrained || completed_task || delivered_http_bytes > 0) {
                    // This VM may sit on its caches throughout slow HTTP while a sibling needs the pages.
                    let owned = state.as_mut().expect("dispatcher owns VM");
                    jobs.publish_roots(
                        owned,
                        host_floor,
                        None,
                        root_result
                            .as_ref()
                            .and_then(|result| result.as_ref().ok())
                            .copied(),
                    );
                    owned.decoded_cache.trim(192 * 1024);
                    #[cfg(feature = "jsoup")]
                    owned.document_cache.evict();
                    owned.collect_since(host_floor, &[]);
                    was_constrained = true;
                    completed_task = false;
                    delivered_http_bytes = 0;
                }
                let vm = state.as_ref().expect("dispatcher owns VM");
                let now = Instant::now();
                let deadline = jobs
                    .sleeping
                    .iter()
                    .map(|(at, _)| *at)
                    .chain(vm.execution.deadline)
                    .min()
                    .map(|at| at.saturating_duration_since(now));
                let alarm = if !registration
                    && root_result.is_none()
                    && jobs.running_count() < RUNNING_TASK_LIMIT
                {
                    crate::vm::native::timer::next_delay(vm)
                } else {
                    None
                };
                // Completion (including transport cancellation) wakes recv immediately.
                // A poll-only host can cancel an idle guest without sending a reply.
                let poll = vm
                    .execution
                    .cancelled
                    .as_ref()
                    .map(|_| std::time::Duration::from_millis(50));
                dispatch.wait(deadline.into_iter().chain(alarm).chain(poll).min());
                continue;
            };
            let owned = state.as_mut().expect("dispatcher owns VM");
            jobs.publish_roots(
                owned,
                host_floor,
                Some(&task),
                root_result
                    .as_ref()
                    .and_then(|result| result.as_ref().ok())
                    .copied(),
            );
            if !task.started() {
                // Guest jobs expose captures. Host entries also retain the
                // handles that existed when this batch began.
                owned.gc_stack.permit = Some(if task.deferred.is_some() || task.is_java_thread {
                    0
                } else {
                    host_floor
                });
            }
            let incoming_bytes = match &response {
                Some(Reply::Http(reply)) => reply.body.as_ref().map_or(0, Vec::len),
                _ => 0,
            };
            // Reclaim at a safepoint before materializing a
            // large reply, while all parked stacks have their roots published.
            let memory_pressure = !owned.execution.has_allocation_headroom(0);
            let entered_pressure = constrained && !was_constrained;
            was_constrained = constrained;
            if completed_task
                || memory_pressure
                || entered_pressure
                || delivered_http_bytes.saturating_add(incoming_bytes)
                    >= response_collection_interval
            {
                if constrained {
                    // Executing frames own their decoded instructions independently.
                    owned.decoded_cache.trim(192 * 1024);
                }
                #[cfg(feature = "jsoup")]
                if memory_pressure
                    || entered_pressure
                    || (incoming_bytes >= response_collection_interval
                        && owned.execution.memory_pressure.is_some())
                {
                    owned.document_cache.evict();
                }
                owned.collect_since(host_floor.max(task.protected), &[]);
                delivered_http_bytes = 0;
                completed_task = false;
            }
            owned.execution.check_allocation(0)?;
            delivered_http_bytes += incoming_bytes.min(response_collection_interval);
            let stopping = task.stopping;
            if stopping && !task.started() {
                if let Some(id) = task.deferred {
                    let cause = cancellation_cause(owned);
                    jobs.finish_job(owned, id, JValue::Null, cause, true);
                }
                continue;
            }
            match task.resume(Resume {
                vm: state.take().expect("dispatcher owns VM"),
                response,
                stopping,
            }) {
                CoroutineResult::Return((vm, result)) => {
                    state = Some(vm);
                    completed_task = true;
                    if let Some(id) = task.deferred {
                        let vm = state.as_mut().unwrap();
                        if !stopping {
                            if let Err(error) = &result {
                                record_child_failure(vm, error);
                            }
                        }
                        let (value, error) = if stopping {
                            (JValue::Null, cancellation_cause(vm))
                        } else {
                            match result {
                                Ok(value) => (value, JValue::Null),
                                Err(JvmError::Uncaught(id)) => (JValue::Null, JValue::Obj(id)),
                                Err(JvmError::MissingMethod(name)) => (
                                    JValue::Null,
                                    JValue::Obj(
                                        vm.throwable_of("Ljava/lang/NoSuchMethodError;", &name),
                                    ),
                                ),
                                Err(JvmError::MissingClass(name)) => (
                                    JValue::Null,
                                    JValue::Obj(
                                        vm.throwable_of("Ljava/lang/NoClassDefFoundError;", &name),
                                    ),
                                ),
                                Err(e) => return Err(e),
                            }
                        };
                        jobs.finish_job(vm, id, value, error, stopping);
                        if !stopping {
                            if let Some(owner) = task.owner {
                                jobs.fail_scope(vm, owner, error)?;
                            }
                        }
                    } else if task.is_java_thread {
                        if let Err(error) = &result {
                            match error {
                                JvmError::Uncaught(_) => {
                                    record_child_failure(state.as_mut().unwrap(), error)
                                }
                                _ if !stopping => return result,
                                _ => {}
                            }
                        }
                        jobs.wake_waiters(None, false);
                    } else {
                        let value = result?;
                        if !task.is_completion_handler {
                            if registration {
                                // The plug-in has returned from load. Only work
                                // it awaited belongs to this registration.
                                return Ok(value);
                            }
                            root_result = Some(Ok(value));
                        }
                        jobs.wake_waiters(None, false);
                    }
                }
                CoroutineResult::Yield(suspended) => {
                    task.protected = suspended.protected;
                    task.saved_roots = suspended.roots;
                    state = Some(suspended.vm);
                    match suspended.event {
                        Event::Quantum => unreachable!("handled by job"),
                        Event::Cancel(id, cause) | Event::CancelChildren(id, cause) => {
                            let targets = match suspended.event {
                                Event::CancelChildren(..) => jobs.children(id),
                                _ => vec![id],
                            };
                            let vm = state.as_mut().unwrap();
                            for target in targets {
                                task.cancel_if_descendant(target);
                                jobs.cancel(vm, target, cause);
                            }
                            jobs.ready.push_back((task, None));
                        }
                        Event::Request(request) => {
                            #[cfg(feature = "jsoup")]
                            if state.as_ref().unwrap().execution.memory_pressure.is_some()
                                && matches!(request, Operation::Command(..))
                            {
                                // The browser can stay active for seconds. A read-only
                                // guest HTML tree can be rebuilt if extraction resumes.
                                state.as_ref().unwrap().document_cache.evict();
                            }
                            jobs.pending_requests.push_back((task, request));
                        }
                        Event::Sleep(until) => jobs.sleeping.push((until, task)),
                        Event::Wait(key) => {
                            task.waiting_on = key;
                            jobs.waiting.push(task);
                        }
                        Event::JoinScope(scope) => {
                            task.joining_scope = Some(scope);
                            jobs.waiting.push(task);
                        }
                        Event::WaitUntil(key, until) => {
                            task.waiting_on = Some(key);
                            jobs.sleeping.push((until, task));
                        }
                        Event::Notify(key) => {
                            jobs.wake_waiters(key, false);
                            jobs.ready.push_back((task, None));
                        }
                        Event::Finish => {
                            jobs.waiting.push(task);
                            return Ok(JValue::Null);
                        }
                        Event::RunJavaThread(thread) => {
                            if jobs.running_count() + 2 > RUNNING_TASK_LIMIT {
                                jobs.waiting.push(task);
                                return Err(JvmError::Fatal("guest task limit".into()));
                            }
                            let mut child = job(None, None, None, move |vm| {
                                crate::vm::native::run_started_thread(vm, thread).map_err(|error| {
                                    match error {
                                        NatErr::Throw(id) => JvmError::Uncaught(id),
                                        NatErr::Fatal(error) => error,
                                    }
                                })
                            });
                            child.is_java_thread = true;
                            child.captures.push(thread.as_obj());
                            jobs.ready.push_back((task, None));
                            jobs.ready.push_back((child, None));
                        }
                        Event::Spawn {
                            job: id,
                            block,
                            scope: receiver,
                            owner,
                            context,
                            deadline,
                        } => {
                            // Cold jobs only retain their captures. Allocate a coroutine stack
                            // when a job is dispatched, independently of the HTTP limit.
                            if jobs.count() + 2 > TASK_LIMIT {
                                jobs.waiting.push(task);
                                return Err(JvmError::Fatal("guest task limit".into()));
                            }
                            let mut child = job(Some(id), context, deadline, move |vm| {
                                vm.invoke_virtual_args(
                                    block,
                                    "invoke",
                                    "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
                                    vec![receiver, JValue::Null],
                                )
                            });
                            child.ancestors = task.ancestors.clone();
                            child.ancestors.extend(task.deferred);
                            if owner != task.deferred {
                                child.ancestors.extend(owner);
                            }
                            child.owner = owner;
                            child.captures = [Some(block), Some(receiver), context]
                                .into_iter()
                                .flatten()
                                .filter_map(|v| {
                                    if let JValue::Obj(id) = v {
                                        Some(id)
                                    } else {
                                        None
                                    }
                                })
                                .collect();
                            // Let running guest tasks start their dependencies
                            // before opening another independent task. HTTP
                            // still uses the shared concurrent request limit.
                            // Registration ends when load returns. Give each direct initializer
                            // a turn before the parent resumes, but never drain detached
                            // jobs or wait for their HTTP, timers or descendants.
                            if registration
                                && task.deferred.is_none()
                                && !task.is_java_thread
                                && !task.is_completion_handler
                                && jobs.running_count() + 2 <= RUNNING_TASK_LIMIT
                            {
                                jobs.ready.push_back((child, None));
                            } else if task.deferred.is_some() {
                                jobs.cold.push_front(child);
                            } else {
                                jobs.cold.push_back(child);
                            }
                            jobs.ready.push_back((task, None));
                        }
                    }
                }
            }
        })();
        // A provider can invoke several scheduled entry points on one transport
        // (for example, one per home shelf). Successful, fully drained work must
        // leave that transport open for the next entry point.
        if outcome.is_err() || !jobs.in_flight.is_empty() {
            cancel_http();
        }
        // Resume parked calls with cancellation so all native scopes can exit on their
        // own stack, including targets built with abort-on-panic.
        for mut task in jobs.drain() {
            if !task.started() {
                continue;
            }
            loop {
                let mut vm = state.take().expect("dispatcher owns VM");
                // Unwinding may reenter the guest while other stacks still hold native handles.
                vm.parked_generation = vm.arena.generation;
                match task.resume(Resume {
                    vm,
                    response: None,
                    stopping: true,
                }) {
                    CoroutineResult::Return((vm, _)) => {
                        state = Some(vm);
                        break;
                    }
                    CoroutineResult::Yield(suspended) => state = Some(suspended.vm),
                }
            }
        }
        outcome
    });
    *vm = *state.expect("all switches return the VM");
    vm.parked_generation = 0;
    vm.job_roots.clear();
    result
}
