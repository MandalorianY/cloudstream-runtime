//! Equality-conflated StateFlow on the VM's cooperative coroutine scheduler.

use crate::vm::native::*;
use crate::vm::scheduler;

fn create(vm: &mut Vm, args: &[JValue]) -> R {
    alloc(
        vm,
        "Lkotlinx/coroutines/flow/StateFlowImpl;",
        Native::StateFlow {
            value: args[0],
            revision: 0,
        },
    )
}

fn read_only(vm: &mut Vm, args: &[JValue]) -> R {
    alloc(
        vm,
        "Lkotlinx/coroutines/flow/ReadonlyStateFlow;",
        Native::Lazy(args[0]),
    )
}

fn source(vm: &Vm, object: JValue) -> JValue {
    match payload(vm, object) {
        Some(Native::Lazy(flow)) => *flow,
        _ => object,
    }
}

fn state(vm: &mut Vm, flow: JValue) -> Result<(JValue, u64), NatErr> {
    require_payload!(vm, flow => Native::StateFlow { value, revision });
    Ok((*value, *revision))
}

fn get(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(state(vm, source(vm, args[0]))?.0)
}

fn replay_cache(vm: &mut Vm, args: &[JValue]) -> R {
    let value = get(vm, args)?;
    list_alloc(vm, vec![value])
}

fn equal(vm: &mut Vm, former: JValue, next: JValue) -> Result<bool, NatErr> {
    if former == next {
        return Ok(true);
    }
    let result = vm.with_native_roots(&[former, next], |vm, _| {
        Ok(JValue::Int(i32::from(java_equals(vm, former, next)?)))
    })?;
    Ok(!result.is_zero())
}

fn update(
    vm: &mut Vm,
    flow: JValue,
    expected: Option<JValue>,
    next: JValue,
) -> Result<bool, NatErr> {
    loop {
        vm.check_coroutine_deadlines()?;
        let (current, revision) = state(vm, flow)?;
        let matches = match expected {
            Some(expected) => equal(vm, current, expected)?,
            None => true,
        };
        let unchanged = matches && equal(vm, current, next)?;
        require_payload!(mut vm, flow => Native::StateFlow { value, revision: latest });
        // Guest equals may suspend and let another coroutine update the flow.
        if *latest != revision {
            continue;
        }
        if !matches || unchanged {
            return Ok(matches);
        }
        *value = next;
        *latest = latest.wrapping_add(1);
        scheduler::notify_for(vm, flow.as_obj())?;
        return Ok(true);
    }
}

fn set(vm: &mut Vm, args: &[JValue]) -> R {
    update(vm, args[0], None, args[1])?;
    Ok(JValue::Null)
}

fn emit(vm: &mut Vm, args: &[JValue]) -> R {
    set(vm, args)?;
    Ok(lazy_unit_instance(vm))
}

fn try_emit(vm: &mut Vm, args: &[JValue]) -> R {
    set(vm, args)?;
    Ok(JValue::Int(1))
}

fn compare_and_set(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(JValue::Int(i32::from(update(
        vm,
        args[0],
        Some(args[1]),
        args[2],
    )?)))
}

fn reset_replay_cache(vm: &mut Vm, _args: &[JValue]) -> R {
    Err(uoe(vm, "StateFlow always retains its current value"))
}

fn collect(vm: &mut Vm, args: &[JValue]) -> R {
    if !scheduler::active(vm) {
        return Err(uoe(
            vm,
            "StateFlow collection requires a scheduled coroutine",
        ));
    }
    let flow = source(vm, args[0]);
    // The cursor keeps only the last delivered value rooted across suspensions.
    let cursor = alloc(vm, "Ljava/lang/Object;", Native::Lazy(JValue::Null))?;
    let mut delivered = false;
    loop {
        vm.check_coroutine_deadlines()?;
        let (current, revision) = state(vm, flow)?;
        require_payload!(vm, cursor => Native::Lazy(previous));
        if !delivered || !equal(vm, *previous, current)? {
            require_payload!(mut vm, cursor => Native::Lazy(previous));
            *previous = current;
            let result = inv_virt(
                vm,
                args[1],
                "emit",
                "(Ljava/lang/Object;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;",
                &[current, args[2]],
            )?;
            if vm.coroutine_suspended == Some(result) {
                return Ok(result);
            }
            delivered = true;
        }
        if state(vm, flow)?.1 == revision {
            scheduler::wait_on(vm, flow.as_obj())?;
        }
    }
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Lkotlinx/coroutines/flow/StateFlowKt;"]
        static "MutableStateFlow" "(Ljava/lang/Object;)Lkotlinx/coroutines/flow/MutableStateFlow;" => create;
    ["Lkotlinx/coroutines/flow/FlowKt;"]
        static "asStateFlow" "(Lkotlinx/coroutines/flow/MutableStateFlow;)Lkotlinx/coroutines/flow/StateFlow;" => read_only;
    ["Lkotlinx/coroutines/flow/StateFlowImpl;"]
        instance "getValue" "()Ljava/lang/Object;" => get;
        instance "setValue" "(Ljava/lang/Object;)V" => rooted_native!(set);
        instance "compareAndSet" "(Ljava/lang/Object;Ljava/lang/Object;)Z" => rooted_native!(compare_and_set);
        instance "getReplayCache" "()Ljava/util/List;" => replay_cache;
        instance "emit" "(Ljava/lang/Object;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;" => rooted_native!(emit);
        instance "tryEmit" "(Ljava/lang/Object;)Z" => rooted_native!(try_emit);
        instance "resetReplayCache" "()V" => reset_replay_cache;
        instance "collect" "(Lkotlinx/coroutines/flow/FlowCollector;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;" => rooted_native!(collect);
    ["Lkotlinx/coroutines/flow/ReadonlyStateFlow;"]
        instance "getValue" "()Ljava/lang/Object;" => get;
        instance "getReplayCache" "()Ljava/util/List;" => replay_cache;
        instance "collect" "(Lkotlinx/coroutines/flow/FlowCollector;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;" => rooted_native!(collect);
    ["Lkotlinx/coroutines/flow/Flow;"]
        instance "collect" "(Lkotlinx/coroutines/flow/FlowCollector;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;" => rooted_native!(collect);
};

#[cfg(test)]
mod tests {
    use super::*;

    fn record(vm: &mut Vm, args: &[JValue]) -> R {
        require_payload!(mut vm, args[0] => Native::List(values));
        values.push(args[1]);
        if values.len() == 2 {
            return Err(guest_exception(
                vm,
                "Ljava/util/concurrent/CancellationException;",
                "finish test collection",
            ));
        }
        Ok(lazy_unit_instance(vm))
    }

    #[test]
    fn collector_waits_for_a_distinct_value_and_propagates_cancellation() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let class = "Lfixture/StateCollector;";
        vm.register_native(NativeEntry {
            class,
            name: "emit",
            sig: "(Ljava/lang/Object;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;",
            instance: true,
            f: record,
        })
        .unwrap();
        let collector = alloc(&mut vm, class, Native::List(Vec::new())).unwrap();
        let initial = vm.alloc_owned_string("initial".into());
        let duplicate = vm.alloc_owned_string("initial".into());
        let next = vm.alloc_owned_string("next".into());
        let flow = create(&mut vm, &[initial]).unwrap();
        let entries = vec![
            scheduler::EntryPoint {
                roots: vec![
                    flow.as_obj(),
                    collector.as_obj(),
                    initial.as_obj(),
                    next.as_obj(),
                ],
                body: Box::new(move |vm| {
                    let result = vm.invoke_virtual_args(
                        flow,
                        "collect",
                        "(Lkotlinx/coroutines/flow/FlowCollector;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;",
                        vec![collector, JValue::Null],
                    );
                    assert!(matches!(result, Err(JvmError::Uncaught(_))));
                    assert!(
                        matches!(payload(vm, collector), Some(Native::List(values)) if *values == [initial, next])
                    );
                    Ok(JValue::Null)
                }),
            },
            scheduler::EntryPoint {
                roots: vec![flow.as_obj(), duplicate.as_obj(), next.as_obj()],
                body: Box::new(move |vm| {
                    let signature = "(Ljava/lang/Object;)V";
                    vm.invoke_virtual_args(flow, "setValue", signature, vec![duplicate])?;
                    vm.invoke_virtual_args(flow, "setValue", signature, vec![next])
                }),
            },
        ];
        scheduler::run_all(
            &mut vm,
            std::sync::Arc::new(|_| Ok(crate::vm::native::http::HttpResp::ok(""))),
            || {},
            entries,
        )
        .unwrap();
    }

    #[test]
    fn conflates_by_equality_and_exposes_a_live_read_only_view() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let initial = vm.alloc_owned_string("initial".into());
        let equal_value = vm.alloc_owned_string("initial".into());
        let replacement = vm.alloc_string("replacement");
        let flow = vm
            .invoke_static(
                "Lkotlinx/coroutines/flow/StateFlowKt;",
                "MutableStateFlow",
                "(Ljava/lang/Object;)Lkotlinx/coroutines/flow/MutableStateFlow;",
                vec![initial],
            )
            .unwrap();
        let view = read_only(&mut vm, &[flow]).unwrap();
        assert_eq!(set(&mut vm, &[flow, equal_value]).unwrap(), JValue::Null);
        assert_eq!(state(&mut vm, flow).unwrap(), (initial, 0));
        assert_eq!(
            compare_and_set(&mut vm, &[flow, replacement, JValue::Null]).unwrap(),
            JValue::Int(0)
        );
        assert_eq!(
            compare_and_set(&mut vm, &[flow, equal_value, JValue::Null]).unwrap(),
            JValue::Int(1)
        );
        assert_eq!(
            vm.invoke_virtual(view, "getValue", "()Ljava/lang/Object;")
                .unwrap(),
            JValue::Null
        );
        assert_eq!(
            try_emit(&mut vm, &[flow, replacement]).unwrap(),
            JValue::Int(1)
        );
        let cache = replay_cache(&mut vm, &[view]).unwrap();
        assert_eq!(coll_elems(&mut vm, cache).unwrap(), vec![replacement]);
        assert!(reset_replay_cache(&mut vm, &[flow]).is_err());
    }
}
