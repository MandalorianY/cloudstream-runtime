use super::*;
use crate::vm::{NatErr, NativeEntry};
use std::sync::{Condvar, Mutex};

static RECLAIMED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

#[test]
fn cpu_quantum_returns_to_dispatcher_before_continuing() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let count = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let seen = count.clone();
    vm.suspend = Some(Arc::new(move |_, delay| {
        assert_eq!(delay, Some(Duration::ZERO));
        seen.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }));
    let value = run(
        &mut vm,
        Arc::new(|_| panic!()),
        || {},
        |vm| {
            for _ in 0..129 {
                checkpoint(vm)?;
            }
            Ok(JValue::Int(7))
        },
    )
    .unwrap();
    assert!(matches!(value, JValue::Int(7)));
    assert_eq!(count.load(std::sync::atomic::Ordering::Relaxed), 2);
}

#[test]
fn parked_job_join_is_resumed_at_its_coroutine_deadline() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let result = run(
        &mut vm,
        Arc::new(|_| panic!("unexpected request")),
        || {},
        |vm| {
            let awaited = vm.alloc_string("unfinished job").as_obj();
            vm.execution.coroutine_deadline =
                Some(Instant::now() + std::time::Duration::from_millis(20));
            let Err(NatErr::Throw(timeout)) = wait_on(vm, awaited) else {
                panic!("a parked timed join must wake with a guest timeout");
            };
            let class = vm.object_class(JValue::Obj(timeout)).unwrap();
            assert_eq!(
                vm.class_desc_str(class),
                "kotlinx.coroutines.TimeoutCancellationException"
            );
            Ok(JValue::Null)
        },
    )
    .unwrap();
    assert_eq!(result, JValue::Null);
}

#[test]
fn asynchronous_replies_resume_their_own_jobs_without_transport_threads() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let caller = std::thread::current().id();
    let pending = std::sync::Mutex::new(Vec::new());
    vm.submit = Some(Arc::new(move |input, finish| {
        assert_eq!(std::thread::current().id(), caller);
        let Submission::Http(http) = input else {
            panic!("unexpected command")
        };
        let mut queue = pending.lock().unwrap();
        queue.push((http.url.clone(), finish));
        if queue.len() == 2 {
            while let Some((url, reply)) = queue.pop() {
                reply(Reply::Http(Ok(HttpResp::ok(&url))));
            }
        }
    }));
    let entries = (0..2)
        .map(|id| EntryPoint {
            roots: vec![],
            body: Box::new(move |vm| {
                let url = format!("https://fixture.invalid/{id}");
                let reply = http(
                    vm,
                    HttpData {
                        url: url.clone(),
                        method: "GET".into(),
                        headers: vec![],
                        body: None,
                        connect_timeout_ms: None,
                        read_timeout_ms: None,
                        proxy: None,
                        follow_redirects: None,
                        use_caches: None,
                        pool_epoch: 0,
                        client_identity: Vec::new(),
                    },
                )?;
                assert_eq!(reply.body.as_deref(), Some(url.as_bytes()));
                Ok(JValue::Null)
            }),
        })
        .collect();
    run_all(
        &mut vm,
        Arc::new(|_| panic!("synchronous fallback")),
        || {},
        entries,
    )
    .unwrap();
}

#[test]
fn cold_entries_can_outnumber_running_stacks() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let count = RUNNING_TASK_LIMIT + 32;
    let completed = std::rc::Rc::new(std::cell::Cell::new(0));
    let entries = (0..count)
        .map(|_| {
            let completed = completed.clone();
            EntryPoint {
                roots: vec![],
                body: Box::new(move |_| {
                    completed.set(completed.get() + 1);
                    Ok(JValue::Null)
                }),
            }
        })
        .collect();
    run_all(
        &mut vm,
        Arc::new(|_| panic!("unexpected request")),
        || {},
        entries,
    )
    .unwrap();
    assert_eq!(completed.get(), count);
}

fn start_check(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    // These allocations model a guest parser whose only surviving value enters the HTTP bridge.
    for _ in 0..256 {
        vm.alloc_instance(vm.object_class(args[0]).unwrap())
            .unwrap();
    }
    vm.with_native_roots(args, check)
}

fn check(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let id = args[0].as_obj();
    let marker = format!("parked native temporary {id}");
    let held = vm.alloc_string(&marker);
    let reply = http(
        vm,
        HttpData {
            url: format!("https://fixture.invalid/{id}"),
            method: "GET".into(),
            headers: vec![],
            body: None,
            connect_timeout_ms: None,
            read_timeout_ms: None,
            proxy: None,
            follow_redirects: None,
            use_caches: None,
            pool_epoch: 0,
            client_identity: Vec::new(),
        },
    )?;
    RECLAIMED.fetch_add(
        vm.collect_since(0, &[]),
        std::sync::atomic::Ordering::Relaxed,
    );
    assert_eq!(vm.str_of_jvalue(held).as_deref(), Some(marker.as_str()));
    assert_eq!(reply.body.unwrap(), id.to_string().as_bytes());
    Ok(JValue::Obj(id))
}

#[test]
fn independent_entries_overlap_and_keep_parked_native_roots() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    vm.register_native(NativeEntry {
        class: "Lfixture/Source;",
        name: "invoke",
        sig: "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
        instance: true,
        f: start_check,
    })
    .unwrap();
    let source = vm.ensure_class_by_desc("Lfixture/Source;").unwrap();
    let entries = (0..8)
        .map(|_| {
            let id = vm.alloc_instance(source).unwrap();
            EntryPoint {
                roots: vec![id],
                body: Box::new(move |vm| {
                    let result = vm.invoke_virtual_args(
                        JValue::Obj(id),
                        "invoke",
                        "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
                        vec![JValue::Null, JValue::Null],
                    )?;
                    assert_eq!(result, JValue::Obj(id));
                    Ok(JValue::Null)
                }),
            }
        })
        .collect();
    let gate = Arc::new((Mutex::new(0), Condvar::new()));
    let observed = gate.clone();
    let transport: Transport = Arc::new(move |request| {
        let mut count = observed.0.lock().unwrap();
        *count += 1;
        observed.1.notify_all();
        let (_count, timeout) = observed
            .1
            .wait_timeout_while(count, Duration::from_secs(3), |n| *n < 8)
            .unwrap();
        if timeout.timed_out() {
            return Ok(HttpResp::ok("timeout"));
        }
        Ok(HttpResp::ok(request.url.rsplit('/').next().unwrap()))
    });
    run_all(&mut vm, transport, || {}, entries).unwrap();
    assert_eq!(*gate.0.lock().unwrap(), 8);
    assert!(vm.frames.is_empty());
}

#[test]
fn completed_entries_release_temporary_graphs_before_starting_siblings() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let class = vm.ensure_class_by_desc("Ljava/lang/String;").unwrap();
    let previous = std::rc::Rc::new(std::cell::Cell::new(None));
    let entries = (0..32)
        .map(|_| {
            let previous = previous.clone();
            EntryPoint {
                roots: vec![],
                body: Box::new(move |vm| {
                    if let Some(id) = previous.get() {
                        assert!(!vm.arena.is_allocated(id));
                    }
                    let id =
                        vm.arena
                            .alloc(class, vec![], Some(Native::Str("x".repeat(128 * 1024))));
                    previous.set(Some(id));
                    Ok(JValue::Null)
                }),
            }
        })
        .collect();
    run_all(
        &mut vm,
        Arc::new(|_| panic!("no HTTP expected")),
        || {},
        entries,
    )
    .unwrap();
}

#[test]
fn completed_job_is_collected_before_memory_pressure_aborts_the_next_job() {
    use std::{cell::Cell, rc::Rc};

    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let class = vm
        .ensure_class_by_desc("Ljava/io/ByteArrayInputStream;")
        .unwrap();
    let bytes = Rc::new(vec![0]);
    let tracked_bytes = Rc::downgrade(&bytes);
    let allocated = Rc::new(Cell::new(false));
    vm.execution.memory_pressure = Some(Rc::new({
        let tracked_bytes = tracked_bytes.clone();
        let allocated = allocated.clone();
        move |_| allocated.get() && tracked_bytes.strong_count() != 0
    }));
    let entries = vec![
        EntryPoint {
            roots: vec![],
            body: Box::new(move |vm| {
                vm.arena.alloc(
                    class,
                    vec![],
                    Some(Native::ByteArrayInputStream { bytes, pos: 0 }),
                );
                allocated.set(true);
                Ok(JValue::Null)
            }),
        },
        EntryPoint {
            roots: vec![],
            body: Box::new(move |_| {
                assert_eq!(tracked_bytes.strong_count(), 0);
                Ok(JValue::Null)
            }),
        },
    ];
    run_all(
        &mut vm,
        Arc::new(|_| panic!("no HTTP expected")),
        || {},
        entries,
    )
    .unwrap();
    assert_eq!(vm.execution.failure.get(), None);
}

#[test]
fn pressure_that_blocks_a_required_guest_stack_is_a_limit() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    vm.execution.memory_pressure = Some(std::rc::Rc::new(|bytes| bytes == STACK_HEADROOM));
    vm.register_native(NativeEntry {
        class: "Lfixture/Parked;",
        name: "invoke",
        sig: "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
        instance: true,
        f: |vm, _| {
            wait(vm)?;
            Ok(JValue::Null)
        },
    })
    .unwrap();
    let result = run(
        &mut vm,
        Arc::new(|_| panic!("no HTTP expected")),
        || {},
        |vm| {
            let parked = vm.alloc_native("Lfixture/Parked;", Native::Opaque)?;
            for _ in 0..RUNNING_TASK_LIMIT {
                let job =
                    vm.alloc_native("Lkotlinx/coroutines/Deferred;", Native::pending_job(None))?;
                spawn(vm, job.as_obj(), parked, JValue::Null).map_err(JvmError::from)?;
            }
            wait(vm).map_err(JvmError::from)?;
            Ok(JValue::Null)
        },
    );
    assert!(matches!(result, Err(JvmError::Fatal(_))), "{result:?}");
    assert_eq!(
        vm.execution.failure.get(),
        Some(crate::vm::execution::Fault::Limit)
    );
}

#[test]
#[cfg(feature = "android")]
fn suspended_browser_call_does_not_pin_unrelated_guest_objects() {
    use std::{cell::Cell, rc::Rc};

    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let class = vm
        .ensure_class_by_desc("Landroid/webkit/CookieManager;")
        .unwrap();
    let manager = vm.alloc_instance(class).unwrap();
    let garbage = Rc::new(Cell::new(None));
    let gate = Arc::new((Mutex::new(false), Condvar::new()));
    let browser_gate = gate.clone();
    vm.browser = Some(Rc::new(|_| panic!("browser call must suspend")));
    vm.shared_browser = Some(Arc::new(move |_| {
        let (lock, signal) = &*browser_gate;
        let (released, _) = signal
            .wait_timeout_while(lock.lock().unwrap(), Duration::from_secs(3), |ready| {
                !*ready
            })
            .unwrap();
        if !*released {
            return Err("browser did not overlap another guest job".into());
        }
        Ok(serde_json::json!({"value": "fixture"}))
    }));
    let observing = garbage.clone();
    let entries = vec![
        EntryPoint {
            roots: vec![manager],
            body: Box::new(move |vm| {
                garbage.set(Some(
                    vm.alloc_owned_string("temporary".repeat(1024)).as_obj(),
                ));
                let url = vm.alloc_string("https://fixture.invalid");
                let result = vm.invoke_virtual_args(
                    JValue::Obj(manager),
                    "getCookie",
                    "(Ljava/lang/String;)Ljava/lang/String;",
                    vec![url],
                )?;
                assert_eq!(vm.str_of_jvalue(result).as_deref(), Some("fixture"));
                Ok(JValue::Null)
            }),
        },
        EntryPoint {
            roots: vec![],
            body: Box::new(|_| Ok(JValue::Null)),
        },
        EntryPoint {
            roots: vec![],
            body: Box::new(move |vm| {
                let collected = !vm.arena.is_allocated(observing.get().unwrap());
                *gate.0.lock().unwrap() = true;
                gate.1.notify_all();
                assert!(collected);
                Ok(JValue::Null)
            }),
        },
    ];
    run_all(
        &mut vm,
        Arc::new(|_| panic!("no HTTP expected")),
        || {},
        entries,
    )
    .unwrap();
}

#[test]
fn failed_entry_cancels_pending_siblings_and_restores_vm() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let gate = Arc::new((Mutex::new((0usize, false)), Condvar::new()));
    let network = gate.clone();
    let transport: Transport = Arc::new(move |request| {
        let mut state = network.0.lock().unwrap();
        state.0 += 1;
        network.1.notify_all();
        let (mut state, timeout) = network
            .1
            .wait_timeout_while(state, Duration::from_secs(3), |s| s.0 < 8)
            .unwrap();
        assert!(!timeout.timed_out());
        if !request.url.ends_with("/0") {
            let (next, timeout) = network
                .1
                .wait_timeout_while(state, Duration::from_secs(3), |s| !s.1)
                .unwrap();
            assert!(!timeout.timed_out());
            state = next;
        }
        drop(state);
        Ok(HttpResp::ok(""))
    });
    let entries = (0..10)
        .map(|index| EntryPoint {
            roots: vec![],
            body: Box::new(move |vm| {
                http(
                    vm,
                    HttpData {
                        url: format!("https://fixture.invalid/{index}"),
                        method: "GET".into(),
                        headers: vec![],
                        body: None,
                        connect_timeout_ms: None,
                        read_timeout_ms: None,
                        proxy: None,
                        follow_redirects: None,
                        use_caches: None,
                        pool_epoch: 0,
                        client_identity: Vec::new(),
                    },
                )?;
                if index == 0 {
                    return Err(JvmError::Fatal("failed section".into()));
                }
                Ok(JValue::Null)
            }),
        })
        .collect();
    let cancel = gate.clone();
    let error = run_all(
        &mut vm,
        transport,
        move || {
            cancel.0.lock().unwrap().1 = true;
            cancel.1.notify_all();
        },
        entries,
    )
    .unwrap_err();
    assert!(error.to_string().contains("failed section"));
    assert_eq!(*gate.0.lock().unwrap(), (8, true));
    assert!(!active(&vm));
    assert!(vm.frames.is_empty());
    assert!(vm.job_roots.is_empty());
}

#[test]
fn a_waiting_browser_does_not_block_an_independent_http_job() {
    use super::super::browser;
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    vm.register_native(NativeEntry {
        class: "Lfixture/Source;",
        name: "invoke",
        sig: "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
        instance: true,
        f: |vm, _| {
            let _ = http(
                vm,
                HttpData {
                    url: "https://fixture.invalid/".into(),
                    method: "GET".into(),
                    headers: vec![],
                    body: None,
                    connect_timeout_ms: None,
                    read_timeout_ms: None,
                    proxy: None,
                    follow_redirects: None,
                    use_caches: None,
                    pool_epoch: 0,
                    client_identity: Vec::new(),
                },
            )?;
            Ok(JValue::Null)
        },
    })
    .unwrap();
    let source_class = vm.ensure_class_by_desc("Lfixture/Source;").unwrap();
    let source = vm.alloc_instance(source_class).unwrap();
    let job_class = vm
        .ensure_class_by_desc("Lkotlinx/coroutines/Deferred;")
        .unwrap();
    let job = vm
        .arena
        .alloc(job_class, vec![], Some(Native::pending_job(None)));
    let gate = Arc::new((Mutex::new(false), Condvar::new()));
    let browser_gate = gate.clone();
    vm.browser = Some(std::rc::Rc::new(|_| {
        Err("unexpected synchronous call".into())
    }));
    vm.shared_browser = Some(Arc::new(move |_| {
        let (lock, signal) = &*browser_gate;
        let (arrived, _) = signal
            .wait_timeout_while(lock.lock().unwrap(), Duration::from_secs(3), |ready| {
                !*ready
            })
            .unwrap();
        Ok(serde_json::json!({"available": *arrived}))
    }));
    let transport = Arc::new(move |_: &HttpData| {
        *gate.0.lock().unwrap() = true;
        gate.1.notify_all();
        Ok(HttpResp::ok(""))
    });
    let result = run(
        &mut vm,
        transport,
        || {},
        move |vm| {
            spawn(vm, job, JValue::Obj(source), JValue::Null)?;
            Ok(JValue::Int(i32::from(browser::available(vm)?)))
        },
    );
    assert_eq!(result.unwrap(), JValue::Int(1));
}

#[test]
fn eight_outstanding_requests_resume_their_own_guest_stacks_in_one_vm() {
    assert_parallel_guest_requests(MAX_CONCURRENT_REQUESTS, None);
}

#[test]
fn isolated_jobs_still_fetch_concurrently() {
    assert_parallel_guest_requests(MAX_CONCURRENT_REQUESTS, Some(|_| false));
}

#[test]
fn constrained_jobs_keep_two_requests_in_flight() {
    assert_parallel_guest_requests(
        CONSTRAINED_HTTP_CONCURRENCY,
        Some(|size| size == RESPONSE_HEADROOM),
    );
}

#[test]
fn cancel_children_keeps_the_parent_and_other_scopes_active() {
    use super::super::native::alloc;
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    vm.register_native(NativeEntry {
        class: "Lfixture/Child;",
        name: "invoke",
        sig: "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
        instance: true,
        f: |_, args| Ok(args[0]),
    })
    .unwrap();
    let result = run(
        &mut vm,
        Arc::new(|_| panic!("unexpected HTTP request")),
        || {},
        |vm| {
            vm.with_native_roots(&[], |vm, _| {
                let block = alloc(vm, "Lfixture/Child;", Native::Opaque)?;
                let deferred = "Lkotlinx/coroutines/Deferred;";
                let mut scopes = Vec::new();
                for _ in 0..2 {
                    let context = alloc(vm, "Lkotlinx/coroutines/CompletableJob;", Native::Opaque)?;
                    let scope = alloc(
                        vm,
                        "Lkotlinx/coroutines/CoroutineScope;",
                        Native::CoroutineScope { context },
                    )?;
                    let child = alloc(vm, deferred, Native::pending_job(None))?.as_obj();
                    scopes.push((context, scope, child));
                    spawn(vm, child, block, scope)?;
                }
                let (parent, scope, cancelled) = scopes[0];
                let cause = cancellation_cause(vm);
                cancel_children(vm, parent.as_obj(), cause)?;
                assert!(matches!(
                    vm.arena.objects[cancelled as usize].native,
                    Some(Native::Deferred {
                        completed: true,
                        error: JValue::Obj(_),
                        ..
                    })
                ));
                let next_child = alloc(vm, deferred, Native::pending_job(None))?.as_obj();
                spawn(vm, next_child, block, scope)?;
                for child in [scopes[1].2, next_child] {
                    while matches!(
                        vm.arena.objects[child as usize].native,
                        Some(Native::Deferred {
                            completed: false,
                            ..
                        })
                    ) {
                        wait_on(vm, child)?;
                    }
                    assert!(
                        matches!(vm.arena.objects[child as usize].native, Some(Native::Deferred {
                completed: true, value, error: JValue::Null, ..
            }) if value == block)
                    );
                }
                Ok(JValue::Null)
            })
            .map_err(JvmError::from)
        },
    );
    result.unwrap();
}

fn assert_parallel_guest_requests(count: usize, pressure: Option<fn(usize) -> bool>) {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    if let Some(pressure) = pressure {
        vm.execution.memory_pressure = Some(std::rc::Rc::new(pressure));
    }
    vm.register_native(NativeEntry {
        class: "Lfixture/Source;",
        name: "invoke",
        sig: "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
        instance: true,
        f: start_check,
    })
    .unwrap();
    let source = vm.ensure_class_by_desc("Lfixture/Source;").unwrap();
    let deferred = vm
        .ensure_class_by_desc("Lkotlinx/coroutines/Deferred;")
        .unwrap();
    let mut tasks = Vec::new();
    for _ in 0..count {
        tasks.push((
            vm.alloc_instance(source).unwrap(),
            vm.arena
                .alloc(deferred, vec![], Some(Native::pending_job(None))),
        ));
    }
    let arrivals = Arc::new((Mutex::new(0), Condvar::new()));
    let gate = arrivals.clone();
    let transport: Transport = Arc::new(move |request| {
        let (lock, signal) = &*gate;
        let mut arrived = lock.lock().unwrap();
        *arrived += 1;
        signal.notify_all();
        let (_arrivals, timeout) = signal
            .wait_timeout_while(arrived, Duration::from_secs(3), |n| *n < count)
            .unwrap();
        if timeout.timed_out() {
            return Ok(HttpResp::ok("timeout"));
        }
        Ok(HttpResp::ok(request.url.rsplit('/').next().unwrap()))
    });
    let result = run(
        &mut vm,
        transport,
        || {},
        move |vm| {
            for &(source, deferred) in &tasks {
                spawn(vm, deferred, JValue::Obj(source), JValue::Null).unwrap();
            }
            for (source, id) in tasks {
                loop {
                    if let Some(Native::Deferred {
                        completed: true,
                        value,
                        ..
                    }) = &vm.arena.objects[id as usize].native
                    {
                        assert_eq!(*value, JValue::Obj(source));
                        break;
                    }
                    wait(vm).unwrap();
                }
            }
            Ok(JValue::Int(count as i32))
        },
    );
    assert_eq!(result.unwrap(), JValue::Int(count as i32));
    assert_eq!(*arrivals.0.lock().unwrap(), count);
    if pressure.is_none_or(|pressure| !pressure(RESPONSE_HEADROOM)) {
        assert!(RECLAIMED.load(std::sync::atomic::Ordering::Relaxed) >= count * 256);
    }
}
