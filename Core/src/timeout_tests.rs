//! HTTP timeout propagation tests with synthetic guest URLConnection calls.
use dexvm::permission::{NetworkPermission, Permission};
use dexvm::vm::native::http::{HttpData, HttpResp};
use dexvm::vm::{error::JvmError, object::Native, value::JValue, NatErr, Vm};
use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

fn connection(vm: &mut Vm) -> JValue {
    vm.perms
        .grant(Permission::Network(NetworkPermission::Connect(
            "fixture.example:443".into(),
        )));
    let cid = vm.ensure_class_by_desc("Ljava/net/URL;").unwrap();
    let url = JValue::Obj(vm.arena.alloc(
        cid,
        vec![],
        Some(Native::URI("https://fixture.example/media".into())),
    ));
    vm.invoke_virtual_args(url, "openConnection", "()Ljava/net/URLConnection;", vec![])
        .unwrap()
}

#[test]
fn request_inherits_remaining_scope_budget_and_keeps_stricter_explicit_timeouts() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let object = connection(&mut vm);
    vm.invoke_virtual_args(object, "setConnectTimeout", "(I)V", vec![JValue::Int(10)])
        .unwrap();
    let requests = Rc::new(RefCell::new(Vec::<HttpData>::new()));
    let capture = requests.clone();
    vm.http = Some(Rc::new(move |request| {
        capture.borrow_mut().push(request.clone());
        Ok(HttpResp::ok("video"))
    }));
    vm.execution.deadline = Some(Instant::now() + Duration::from_secs(5));
    vm.execution.coroutine_deadline = Some(Instant::now() + Duration::from_millis(500));
    vm.invoke_virtual_args(object, "getInputStream", "()Ljava/io/InputStream;", vec![])
        .unwrap();
    let requests = requests.borrow();
    assert_eq!(requests[0].connect_timeout_ms, Some(10));
    assert!(requests[0].read_timeout_ms.unwrap() <= 500);
    assert!(requests[0].read_timeout_ms.unwrap() > 0);
}

#[test]
fn expired_scope_is_catchable_without_starting_another_host_request() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let object = connection(&mut vm);
    vm.http = Some(Rc::new(|_| panic!("expired coroutine must not issue HTTP")));
    vm.execution.coroutine_deadline = Some(Instant::now() - Duration::from_millis(1));
    let Err(JvmError::Uncaught(exception)) =
        vm.invoke_virtual_args(object, "getInputStream", "()Ljava/io/InputStream;", vec![])
    else {
        panic!("catchable scope timeout required")
    };
    let class = vm.arena.objects[exception as usize].class;
    assert_eq!(
        vm.class_desc_str(class),
        "kotlinx.coroutines.TimeoutCancellationException"
    );
}

fn block(vm: &mut Vm, _args: &[JValue]) -> Result<JValue, NatErr> {
    vm.execution.coroutine_deadline = Some(Instant::now() - Duration::from_millis(1));
    let object = connection(vm);
    vm.invoke_virtual_args(object, "getInputStream", "()Ljava/io/InputStream;", vec![])
        .map_err(|error| match error {
            JvmError::Uncaught(exception) => NatErr::Throw(exception),
            error => NatErr::Fatal(error),
        })
}

#[test]
fn with_timeout_restores_the_parent_deadline_after_failure() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    vm.register_native(dexvm::vm::NativeEntry {
        class: "Lkotlin/jvm/functions/Function2;",
        name: "invoke",
        sig: "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
        instance: true,
        f: block,
    })
    .unwrap();
    let cid = vm
        .ensure_class_by_desc("Lkotlin/jvm/functions/Function2;")
        .unwrap();
    let callback = JValue::Obj(vm.alloc_instance(cid).unwrap());
    let outer = Some(Instant::now() + Duration::from_secs(10));
    vm.execution.coroutine_deadline = outer;
    let result = vm.invoke_static(
        "Lkotlinx/coroutines/TimeoutKt;",
        "withTimeout",
        "(JLkotlin/jvm/functions/Function2;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;",
        vec![JValue::Long(1000), callback, JValue::Null],
    );
    assert!(matches!(result, Err(JvmError::Uncaught(_))), "{result:?}");
    assert_eq!(vm.execution.coroutine_deadline, outer);
}

#[test]
fn host_cancellation_cannot_be_downgraded_to_a_source_timeout() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let object = connection(&mut vm);
    vm.http = Some(Rc::new(|_| {
        panic!("cancelled execution must not issue HTTP")
    }));
    vm.execution.cancelled = Some(Rc::new(|| true));
    vm.execution.coroutine_deadline = Some(Instant::now() - Duration::from_millis(1));
    assert!(matches!(
        vm.invoke_virtual_args(object, "getInputStream", "()Ljava/io/InputStream;", vec![]),
        Err(JvmError::Fatal(_))
    ));
}

#[test]
fn timeout_or_null_returns_null_for_scope_timeout_but_preserves_host_cancellation() {
    for (method, cancelled) in [
        ("withTimeoutOrNull", false),
        ("withTimeoutOrNull", true),
        ("withTimeoutOrNull-KLykuaI", false),
        ("withTimeoutOrNull-KLykuaI", true),
    ] {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        vm.register_native(dexvm::vm::NativeEntry {
            class: "Lkotlin/jvm/functions/Function2;",
            name: "invoke",
            sig: "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
            instance: true,
            f: block,
        })
        .unwrap();
        let cid = vm
            .ensure_class_by_desc("Lkotlin/jvm/functions/Function2;")
            .unwrap();
        let callback = JValue::Obj(vm.alloc_instance(cid).unwrap());
        if cancelled {
            vm.execution.cancelled = Some(Rc::new(|| true));
        }
        let outer = Some(Instant::now() + Duration::from_secs(10));
        vm.execution.coroutine_deadline = outer;
        let result = vm.invoke_static(
            "Lkotlinx/coroutines/TimeoutKt;",
            method,
            "(JLkotlin/jvm/functions/Function2;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;",
            vec![JValue::Long(1000), callback, JValue::Null],
        );
        if cancelled {
            assert!(matches!(result, Err(JvmError::Fatal(_))));
        } else {
            assert_eq!(result.unwrap(), JValue::Null);
        }
        assert_eq!(vm.execution.coroutine_deadline, outer);
    }
}

#[test]
fn connection_output_is_isolated_and_sent_once_per_response() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let first = connection(&mut vm);
    let second = connection(&mut vm);
    let requests = Rc::new(RefCell::new(Vec::<HttpData>::new()));
    let capture = requests.clone();
    vm.http = Some(Rc::new(move |request| {
        capture.borrow_mut().push(request.clone());
        Ok(HttpResp::ok("done"))
    }));
    let output = |vm: &mut Vm, receiver| {
        vm.invoke_virtual_args(
            receiver,
            "getOutputStream",
            "()Ljava/io/OutputStream;",
            vec![],
        )
    };
    assert!(output(&mut vm, first).is_err());
    let put = vm.alloc_string("PUT");
    vm.invoke_virtual_args(
        second,
        "setRequestMethod",
        "(Ljava/lang/String;)V",
        vec![put],
    )
    .unwrap();
    for receiver in [first, second] {
        vm.invoke_virtual_args(receiver, "setDoOutput", "(Z)V", vec![JValue::Int(1)])
            .unwrap();
    }
    let a = output(&mut vm, first).unwrap();
    let b = output(&mut vm, second).unwrap();
    assert_ne!(a, b);
    assert_eq!(output(&mut vm, first).unwrap(), a);
    for (stream, value) in [(a, 65), (b, 255), (a, 0)] {
        vm.invoke_virtual_args(stream, "write", "(I)V", vec![JValue::Int(value)])
            .unwrap();
    }
    assert!(requests.borrow().is_empty());
    assert!(vm
        .invoke_virtual_args(first, "setDoOutput", "(Z)V", vec![JValue::Int(0)])
        .is_err());
    for receiver in [second, first] {
        for _ in 0..2 {
            let code = vm
                .invoke_virtual_args(receiver, "getResponseCode", "()I", vec![])
                .unwrap();
            assert_eq!(code, JValue::Int(200));
        }
        assert!(output(&mut vm, receiver).is_err());
    }
    assert!(vm
        .invoke_virtual_args(a, "write", "(I)V", vec![JValue::Int(42)])
        .is_err());
    let captured = requests.borrow();
    assert_eq!(captured.len(), 2);
    assert_eq!(captured[0].method, "PUT");
    assert_eq!(captured[0].body.as_deref(), Some(&[255][..]));
    assert_eq!(captured[1].method, "POST");
    assert_eq!(captured[1].body.as_deref(), Some(&[65, 0][..]));
}

#[test]
fn failed_upload_is_not_implicitly_replayed() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let receiver = connection(&mut vm);
    let calls = Rc::new(std::cell::Cell::new(0));
    let capture = calls.clone();
    vm.http = Some(Rc::new(move |_| {
        capture.set(capture.get() + 1);
        Err(crate::TransportFailure::Network)
    }));
    vm.invoke_virtual_args(receiver, "setDoOutput", "(Z)V", vec![JValue::Int(1)])
        .unwrap();
    vm.invoke_virtual_args(
        receiver,
        "getOutputStream",
        "()Ljava/io/OutputStream;",
        vec![],
    )
    .unwrap();
    for _ in 0..2 {
        assert!(vm
            .invoke_virtual_args(receiver, "getResponseCode", "()I", vec![])
            .is_err());
    }
    assert_eq!(calls.get(), 1);
}

#[test]
fn server_599_is_a_response_not_a_transport_failure() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let receiver = connection(&mut vm);
    vm.http = Some(Rc::new(|_| {
        let mut response = HttpResp::ok("server body");
        response.code = 599;
        Ok(response)
    }));
    assert_eq!(
        vm.invoke_virtual_args(receiver, "getResponseCode", "()I", vec![])
            .unwrap(),
        JValue::Int(599)
    );
}
