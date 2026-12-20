use super::*;
use crate::ffi_execute::{scheduled, RuntimeBuffer, RuntimePackage, COPIED_LIBRARY_BYTES};
use std::ffi::CString;
enum Event {
    Request(usize, u8),
    Finished(u32),
}
struct Client {
    tx: mpsc::Sender<Event>,
    stop: Arc<AtomicBool>,
}
unsafe extern "C" fn submit(
    http: *const scheduled::HttpRequest,
    _: *const RuntimeBuffer,
    ticket: *mut c_void,
    user: *mut c_void,
) {
    if !ticket.is_null() {
        let url = (*http).url();
        let index = (*url.data.add(url.length - 1)).wrapping_sub(b'0');
        let _ = (*user.cast::<Client>())
            .tx
            .send(Event::Request(ticket as usize, index));
    }
}
unsafe extern "C" fn stopped(user: *mut c_void) -> i32 {
    (*user.cast::<Client>()).stop.load(Ordering::Acquire) as i32
}
unsafe extern "C" fn finish(result: ERResult, context: *mut c_void) {
    let client = Box::from_raw(context.cast::<Client>());
    crate::er_runtime_string_free(result.data);
    let _ = client.tx.send(Event::Finished(result.code));
}
unsafe extern "C" fn release(_: *mut c_void) {}
unsafe fn start(pool: *mut ERExecutor) -> (mpsc::Receiver<Event>, Arc<AtomicBool>) {
    start_operation(pool, "streams")
}
unsafe fn start_operation(
    pool: *mut ERExecutor,
    operation: &str,
) -> (mpsc::Receiver<Event>, Arc<AtomicBool>) {
    let (tx, rx) = mpsc::channel();
    let flag = Arc::new(AtomicBool::new(false));
    let client = Box::into_raw(Box::new(Client {
        tx,
        stop: flag.clone(),
    }));
    let data = include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../Tests/Fixtures/concurrent-lookup.cs3"
    ));
    let expected = CString::new(crate::host::package_fingerprint(data)).unwrap();
    let text = CString::new(
        serde_json::json!({"schemaVersion":1,"operation":operation,"provider":0,
            "pluginClass":"Lapp/cloudstream/ConcurrentLookupFixture;","useBundledSDK":true,
            "preferences":{},"page":1,"query":"fixture"})
        .to_string(),
    )
    .unwrap();
    let mut i = ERInvocation {
        adapter: c"cloudstream".as_ptr(),
        package: RuntimePackage {
            data: data.as_ptr(),
            length: data.len(),
            owner: data.as_ptr().cast_mut().cast(),
            release: Some(release),
        },
        request: RuntimeBuffer {
            data: text.as_ptr().cast(),
            length: text.as_bytes().len(),
        },
        expected: expected.as_ptr(),
        ..Default::default()
    };
    let services = ERHostServices {
        submit: Some(submit),
        cancelled: Some(stopped),
        user: client.cast(),
        available: crate::status::HTTP,
        ..Default::default()
    };
    let policy = ERExecutionPolicy {
        granted: crate::status::HTTP,
        timezone_mode: crate::status::TIMEZONE_UTC,
        ..Default::default()
    };
    er_executor_submit(&*pool, &mut i, &services, &policy, finish, client.cast());
    assert!(i.package.owner.is_null());
    (rx, flag)
}
fn tickets(rx: &mpsc::Receiver<Event>) -> Vec<(usize, u8)> {
    (0..8)
        .map(|_| match rx.recv_timeout(Duration::from_secs(5)).unwrap() {
            Event::Request(ticket, index) => (ticket, index),
            Event::Finished(code) => panic!("premature return {code}"),
        })
        .collect()
}
unsafe fn deliver(tickets: Vec<(usize, u8)>) {
    for (ticket, index) in tickets.into_iter().rev() {
        assert!(index < 8);
        let meta = [0, 200 + index, 0, 0, 0, 0, 0, 0];
        scheduled::er_runtime_complete_v1(
            ticket as *mut _,
            meta.as_ptr(),
            meta.len(),
            [index + 1].as_ptr(),
            1,
            1,
        );
    }
}
#[test]
fn one_lane_interleaves_parked_invocations() {
    unsafe {
        let pool = er_executor_create(1, 2 * STACK_BYTES);
        assert!(!pool.is_null());
        let (a, client) = start(pool);
        let late = tickets(&a);
        let (b, _) = start(pool);
        let replies = tickets(&b);
        er_executor_destroy(pool);
        client.store(true, Ordering::Release);
        assert!(
            matches!(a.recv_timeout(Duration::from_secs(5)),Ok(Event::Finished(code)) if code==Status::Cancelled as u32)
        );
        deliver(late);
        deliver(replies);
        assert!(
            matches!(b.recv_timeout(Duration::from_secs(5)),Ok(Event::Finished(code)) if code==Status::Success as u32)
        );
    }
}
#[test]
fn lane_permit_balances_queued_and_running_work_on_unwind() {
    let usage = Arc::new(LaneUsage {
        pending_slots: AtomicUsize::new(1),
        outstanding: AtomicUsize::new(0),
    });
    for running in [false, true] {
        let unwind = catch_unwind(|| {
            let mut permit = usage.reserve().unwrap();
            if running {
                permit.begin();
            }
            assert_eq!(
                usage.pending_slots.load(Ordering::Relaxed),
                usize::from(running)
            );
            assert_eq!(usage.outstanding.load(Ordering::Relaxed), 1);
            std::panic::resume_unwind(Box::new("fixture"));
        })
        .unwrap_err();
        assert_eq!(unwind.downcast_ref::<&str>(), Some(&"fixture"));
        assert_eq!(usage.pending_slots.load(Ordering::Relaxed), 1);
        assert_eq!(usage.outstanding.load(Ordering::Relaxed), 0);
    }
}

#[test]
fn new_discovery_uses_the_idle_lane_while_other_invocations_wait() {
    unsafe {
        let pool = er_executor_create(2, 4 * STACK_BYTES);
        assert!(!pool.is_null());
        let mut active: Vec<_> = (0..4)
            .map(|_| {
                let (rx, _) = start(pool);
                (tickets(&rx), rx)
            })
            .collect();
        // A and C remain parked; the other lane has fully drained B and D.
        for index in [3, 1] {
            let (requests, rx) = active.remove(index);
            deliver(requests);
            expect_finish(&rx, Status::Success);
        }
        let (fast, _) = start_operation(pool, "discover");
        let terminal_while_parked = fast.recv_timeout(Duration::from_secs(2)).ok();
        er_executor_destroy(pool);
        for (requests, rx) in active {
            deliver(requests);
            expect_finish(&rx, Status::Success);
        }
        let result = terminal_while_parked.unwrap_or_else(|| {
            expect_finish(&fast, Status::Success);
            panic!("discovery was queued behind work despite an idle lane");
        });
        assert!(matches!(result, Event::Finished(code) if code == Status::Success as u32));
    }
}

#[test]
fn queued_package_integrity_is_checked_after_submission() {
    unsafe extern "C" fn released(owner: *mut c_void) {
        let tx = Box::from_raw(owner.cast::<mpsc::Sender<thread::ThreadId>>());
        let _ = tx.send(thread::current().id());
    }
    unsafe extern "C" fn finished(result: ERResult, context: *mut c_void) {
        let tx = Box::from_raw(context.cast::<mpsc::Sender<u32>>());
        crate::er_runtime_string_free(result.data);
        let _ = tx.send(result.code);
    }
    unsafe {
        let pool = er_executor_create(1, STACK_BYTES);
        assert!(!pool.is_null());
        let (active, _) = start(pool);
        let requests = tickets(&active);
        let (release_tx, release_rx) = mpsc::channel::<thread::ThreadId>();
        let (finish_tx, finish_rx) = mpsc::channel::<u32>();
        let mut invocation = ERInvocation {
            adapter: c"fixture.echo".as_ptr(),
            package: RuntimePackage {
                data: b"package".as_ptr(),
                length: b"package".len(),
                owner: Box::into_raw(Box::new(release_tx)).cast(),
                release: Some(released),
            },
            request: RuntimeBuffer {
                data: b"{}".as_ptr(),
                length: 2,
            },
            ..Default::default()
        };
        {
            let expected = CString::new("0".repeat(64)).unwrap();
            invocation.expected = expected.as_ptr();
            er_executor_submit(
                &*pool,
                &mut invocation,
                &Default::default(),
                &Default::default(),
                finished,
                Box::into_raw(Box::new(finish_tx)).cast(),
            );
        }
        assert!(invocation.package.owner.is_null());
        let released_while_queued = release_rx.try_recv().ok();
        er_executor_destroy(pool);
        deliver(requests);
        expect_finish(&active, Status::Success);
        assert_eq!(
            finish_rx.recv_timeout(Duration::from_secs(2)).unwrap(),
            Status::IntegrityMismatch as u32
        );
        let released_on = released_while_queued
            .unwrap_or_else(|| release_rx.recv_timeout(Duration::from_secs(2)).unwrap());
        assert_ne!(released_on, thread::current().id());
        assert!(released_while_queued.is_none());
    }
}

#[test]
fn direct_drivers_keep_integrity_failure_before_request_validation() {
    let expected = CString::new("0".repeat(64)).unwrap();
    let bytes = b"package";
    for manual in [false, true] {
        let mut invocation = ERInvocation {
            adapter: c"fixture.echo".as_ptr(),
            package: RuntimePackage {
                data: bytes.as_ptr(),
                length: bytes.len(),
                owner: bytes.as_ptr().cast_mut().cast(),
                release: Some(release),
            },
            request: RuntimeBuffer {
                data: b"\xFF".as_ptr(), // Rejected if request validation runs first.
                length: 1,
            },
            expected: expected.as_ptr(),
            ..Default::default()
        };
        let services = ERHostServices::default();
        let policy = ERExecutionPolicy::default();
        let result = unsafe {
            if manual {
                let handle = er_execution_create(&mut invocation, &services, &policy);
                let mut result = ERResult::default();
                let step = er_execution_resume(&mut *handle, &mut result);
                er_execution_destroy(handle);
                assert_eq!(step, -1);
                result
            } else {
                er_runtime_execute(&mut invocation, &services, &policy)
            }
        };
        unsafe { crate::er_runtime_string_free(result.data) };
        assert!(invocation.package.owner.is_null());
        assert_eq!(result.code, Status::IntegrityMismatch as u32);
    }
}

#[test]
fn saturation_does_not_copy_borrowed_libraries_or_lose_the_package_owner() {
    type Report = (Arc<AtomicUsize>, mpsc::Sender<(u32, usize)>);
    unsafe extern "C" fn released(owner: *mut c_void) {
        let count = Box::from_raw(owner.cast::<Arc<AtomicUsize>>());
        count.fetch_add(1, Ordering::SeqCst);
    }
    unsafe extern "C" fn report(result: ERResult, context: *mut c_void) {
        let state = Box::from_raw(context.cast::<Report>());
        crate::er_runtime_string_free(result.data);
        let _ = state.1.send((result.code, state.0.load(Ordering::SeqCst)));
    }
    unsafe {
        let pool = er_executor_create(1, STACK_BYTES);
        let (active, _) = start(pool);
        let requests = tickets(&active);
        let (pending, _) = start(pool);
        let released_count = Arc::new(AtomicUsize::new(0));
        let (tx, rx) = mpsc::channel::<(u32, usize)>();
        let library = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../Tests/Fixtures/runtime-fixture.dex"
        ));
        let libraries = [RuntimeBuffer {
            data: library.as_ptr(),
            length: library.len(),
        }];
        let bytes = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../Tests/Fixtures/catalog.cs3"
        ));
        let mut invocation = ERInvocation {
            adapter: c"fixture.echo".as_ptr(),
            package: RuntimePackage {
                data: bytes.as_ptr(),
                length: bytes.len(),
                owner: Box::into_raw(Box::new(released_count.clone())).cast(),
                release: Some(released),
            },
            libraries: libraries.as_ptr(),
            count: libraries.len(),
            request: RuntimeBuffer {
                data: b"{}".as_ptr(),
                length: 2,
            },
            ..Default::default()
        };
        let start = COPIED_LIBRARY_BYTES.with(std::cell::Cell::get);
        er_executor_submit(
            &*pool,
            &mut invocation,
            &Default::default(),
            &Default::default(),
            report,
            Box::into_raw(Box::new((released_count.clone(), tx))).cast(),
        );
        let copied_bytes = COPIED_LIBRARY_BYTES.with(std::cell::Cell::get) - start;
        er_executor_destroy(pool);
        deliver(requests);
        expect_finish(&active, Status::Success);
        deliver(tickets(&pending));
        expect_finish(&pending, Status::Success);
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(2)).unwrap(),
            (Status::ResourceLimit as u32, 0)
        );
        assert!(invocation.package.owner.is_null());
        assert_eq!(released_count.load(Ordering::SeqCst), 1);
        assert_eq!(copied_bytes, 0);
    }
}

#[test]
fn cancelled_queue_releases_capacity_while_all_lanes_are_parked() {
    unsafe {
        let pool = er_executor_create(2, 4 * STACK_BYTES);
        assert!(!pool.is_null());
        let mut active = Vec::new();
        for _ in 0..4 {
            let (rx, _) = start(pool);
            active.push((tickets(&rx), rx));
        }
        let pending: Vec<_> = (0..4).map(|_| start(pool)).collect();
        let (overflow, _) = start(pool);
        expect_finish(&overflow, Status::ResourceLimit);
        let started = Instant::now();
        for (_, flag) in &pending {
            flag.store(true, Ordering::Release);
        }
        for (rx, _) in pending {
            expect_finish(&rx, Status::Cancelled);
        }
        eprintln!("four queued cancellations: {:?}", started.elapsed());
        let replacements: Vec<_> = (0..4).map(|_| start(pool)).collect();
        er_executor_destroy(pool);
        for (requests, rx) in active {
            deliver(requests);
            expect_finish(&rx, Status::Success);
        }
        for (rx, _) in replacements {
            deliver(tickets(&rx));
            expect_finish(&rx, Status::Success);
        }
    }
}

#[test]
fn invalid_queued_input_finishes_while_the_only_lane_is_parked() {
    unsafe {
        let pool = er_executor_create(1, STACK_BYTES);
        let (active, _) = start(pool);
        let requests = tickets(&active);
        let (tx, rx) = mpsc::channel();
        let client = Box::into_raw(Box::new(Client {
            tx,
            stop: Arc::default(),
        }));
        let bytes = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../Tests/Fixtures/catalog.cs3"
        ));
        let mut invalid = ERInvocation {
            adapter: c"cloudstream".as_ptr(),
            package: RuntimePackage {
                data: bytes.as_ptr(),
                length: bytes.len(),
                owner: bytes.as_ptr().cast_mut().cast(),
                release: Some(release),
            },
            request: RuntimeBuffer {
                data: b"\xff".as_ptr(),
                length: 1,
            },
            ..Default::default()
        };
        er_executor_submit(
            &*pool,
            &mut invalid,
            &Default::default(),
            &Default::default(),
            finish,
            client.cast(),
        );
        let reported = rx.recv_timeout(Duration::from_secs(2));
        let next = reported.is_ok().then(|| start(pool).0);
        er_executor_destroy(pool);
        deliver(requests);
        expect_finish(&active, Status::Success);
        if let Some(next) = next {
            deliver(tickets(&next));
            expect_finish(&next, Status::Success);
        } else {
            expect_finish(&rx, Status::InvalidRequest);
        }
        assert!(invalid.package.owner.is_null());
        assert!(
            matches!(reported, Ok(Event::Finished(code)) if code == Status::InvalidRequest as u32),
            "already-invalid input waited for an unrelated active invocation"
        );
    }
}

fn expect_finish(rx: &mpsc::Receiver<Event>, expected: Status) {
    match rx.recv_timeout(Duration::from_secs(2)).unwrap() {
        Event::Finished(code) => assert_eq!(code, expected as u32),
        Event::Request(..) => panic!("unexpected guest HTTP request"),
    }
}

#[test]
fn advisory_headroom_does_not_replace_provider_failure() {
    struct Pressure {
        limit: Option<usize>,
        probes: usize,
        requests: usize,
    }
    unsafe extern "C" fn pressure(bytes: usize, user: *mut c_void) -> i32 {
        let state = &mut *user.cast::<Pressure>();
        state.probes += usize::from(bytes == 4 * 1024 * 1024);
        i32::from(state.limit == Some(bytes))
    }
    unsafe extern "C" fn offline(
        _: *const scheduled::HttpRequest,
        _: *const RuntimeBuffer,
        ticket: *mut c_void,
        user: *mut c_void,
    ) {
        if !ticket.is_null() {
            (*user.cast::<Pressure>()).requests += 1;
            scheduled::er_runtime_complete_v1(ticket, std::ptr::null(), 0, std::ptr::null(), 0, 0);
        }
    }
    crate::tool_sdk::install().unwrap();
    let package = include_bytes!("../../../../Tests/Fixtures/catalog.cs3");
    for (provider, limit, expected) in [
        (99, None, Status::ProviderFailure),
        (99, Some(4 * 1024 * 1024), Status::ProviderFailure),
        (0, Some(4 * 1024 * 1024), Status::Success),
        (0, Some(0), Status::ResourceLimit),
    ] {
        let request = serde_json::json!({"operation":"search","provider":provider,
            "pluginClass":"Lapp/cloudstream/CatalogFixture;","useBundledSDK":true,
            "preferences":{},"page":1,"query":"basic"})
        .to_string();
        let mut state = Pressure {
            limit,
            probes: 0,
            requests: 0,
        };
        let mut invocation = ERInvocation {
            adapter: c"cloudstream".as_ptr(),
            package: RuntimePackage {
                data: package.as_ptr(),
                length: package.len(),
                owner: package.as_ptr().cast_mut().cast(),
                release: Some(release),
            },
            request: RuntimeBuffer {
                data: request.as_ptr(),
                length: request.len(),
            },
            ..Default::default()
        };
        let services = ERHostServices {
            submit: Some(offline),
            user: std::ptr::from_mut(&mut state).cast(),
            memory_pressure: Some(pressure),
            available: crate::status::HTTP,
            ..Default::default()
        };
        let policy = ERExecutionPolicy {
            granted: crate::status::HTTP,
            ..Default::default()
        };
        let result = unsafe { er_runtime_execute(&mut invocation, &services, &policy) };
        assert!(!result.data.is_null());
        let response: serde_json::Value = unsafe {
            let response = serde_json::from_slice(std::slice::from_raw_parts(
                result.data.cast::<u8>(),
                result.length,
            ));
            crate::er_runtime_string_free(result.data);
            response.unwrap()
        };
        assert_eq!(result.code, expected as u32, "{response}");
        assert_eq!(state.probes > 0, limit != Some(0));
        assert_eq!(state.requests, 0);
        if expected == Status::ProviderFailure {
            assert_eq!(response["error"], "provider unavailable");
        }
    }
}
