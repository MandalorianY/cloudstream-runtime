use super::*;

#[test]
fn completion_service_publishes_success_and_failure_in_completion_order() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let executor_class = "Lfixture/DeferredExecutor;";
    vm.register_native(ne!(
        executor_class,
        "execute",
        "(Ljava/lang/Runnable;)V",
        true,
        |vm, args| {
            require_payload!(mut vm, args[0] => Native::List(tasks));
            tasks.push(args[1]);
            Ok(JValue::Null)
        }
    ))
    .unwrap();
    vm.register_native(ne!(
        "Lfixture/Good;",
        "call",
        "()Ljava/lang/Object;",
        true,
        |vm, _| Ok(vm.alloc_string("ready"))
    ))
    .unwrap();
    vm.register_native(ne!(
        "Lfixture/Bad;",
        "call",
        "()Ljava/lang/Object;",
        true,
        |vm, _| Err(ioe(vm, "failed"))
    ))
    .unwrap();
    let executor = alloc(&mut vm, executor_class, Native::List(Vec::new())).unwrap();
    let service =
        opaque_object(&mut vm, "Ljava/util/concurrent/ExecutorCompletionService;").unwrap();
    inv_virt(
        &mut vm,
        service,
        "<init>",
        "(Ljava/util/concurrent/Executor;)V",
        &[executor],
    )
    .unwrap();
    let submit = |vm: &mut Vm, class| {
        let job = opaque_object(vm, class).unwrap();
        inv_virt(
            vm,
            service,
            "submit",
            "(Ljava/util/concurrent/Callable;)Ljava/util/concurrent/Future;",
            &[job],
        )
        .unwrap()
    };
    let good = submit(&mut vm, "Lfixture/Good;");
    let bad = submit(&mut vm, "Lfixture/Bad;");
    let cancelled = submit(&mut vm, "Lfixture/Bad;");
    let poll = |vm: &mut Vm| {
        let unit = super::super::timeunit::lazy_timeunit_seconds(vm);
        inv_virt(
            vm,
            service,
            "poll",
            "(JLjava/util/concurrent/TimeUnit;)Ljava/util/concurrent/Future;",
            &[JValue::Long(0), unit],
        )
        .unwrap()
    };
    assert_eq!(poll(&mut vm), JValue::Null);
    for expected in [1, 0] {
        assert_eq!(
            inv_virt(&mut vm, cancelled, "cancel", "(Z)Z", &[JValue::Int(1)]).unwrap(),
            JValue::Int(expected)
        );
    }
    vm.gc(&[service.as_obj()]);
    let Some(Native::List(tasks)) = payload_mut(&mut vm, executor) else {
        panic!("missing executor")
    };
    for task in std::mem::take(tasks).into_iter().rev() {
        inv_virt(&mut vm, task, "run", "()V", &[]).unwrap();
    }
    vm.gc(&[service.as_obj()]);
    assert_eq!(poll(&mut vm), cancelled);
    assert!(
        matches!(get(&mut vm,&[cancelled]),Err(NatErr::Throw(id)) if vm.class_desc_str(obj_class(&vm,id))=="java.util.concurrent.CancellationException")
    );
    assert_eq!(poll(&mut vm), bad);
    assert!(
        matches!(get(&mut vm,&[bad]),Err(NatErr::Throw(id)) if vm.class_desc_str(obj_class(&vm,id))=="java.util.concurrent.ExecutionException")
    );
    assert_eq!(poll(&mut vm), good);
    let result = get(&mut vm, &[good]).unwrap();
    assert_eq!(jstr(&mut vm, result).unwrap(), "ready");
    assert_eq!(poll(&mut vm), JValue::Null);
}
