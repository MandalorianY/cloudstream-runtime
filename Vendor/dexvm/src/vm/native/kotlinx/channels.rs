//! Buffered channels for both eager invocation and scheduled coroutines.
use crate::vm::native::*;
use crate::vm::scheduler;
use std::collections::VecDeque;

fn create_default(vm: &mut Vm, args: &[JValue]) -> R {
    let mask = args[3].as_int();
    if mask & 4 == 0 && !args[2].is_null_ref() {
        return Err(uoe(vm, "undelivered callbacks are unsupported"));
    }
    let mut overflow = if mask & 2 != 0 {
        0
    } else {
        match payload(vm, args[1]) {
            Some(Native::Enum { name, .. }) if name == "SUSPEND" => 0,
            Some(Native::Enum { name, .. }) if name == "DROP_OLDEST" => 1,
            Some(Native::Enum { name, .. }) if name == "DROP_LATEST" => 2,
            _ => return Err(iae(vm, "invalid channel overflow policy")),
        }
    };
    let requested = if mask & 1 != 0 { 0 } else { args[0].as_int() };
    let capacity = match requested {
        -1 if overflow == 0 => {
            overflow = 1;
            1
        }
        -2 if overflow == 0 => 64,
        -2 | 0 if overflow != 0 => 1,
        value if value >= 0 => value as usize,
        _ => return Err(iae(vm, "invalid channel capacity")),
    };
    alloc(
        vm,
        "Lkotlinx/coroutines/channels/Channel;",
        Native::CoroutineChannel {
            values: VecDeque::new(),
            capacity,
            overflow,
            closed: false,
            cause: JValue::Null,
        },
    )
}

fn try_send(vm: &mut Vm, args: &[JValue]) -> R {
    vm.execution.check().map_err(nat_fatal)?;
    let (closed, length, capacity, overflow) = match payload(vm, args[0]) {
        Some(Native::CoroutineChannel {
            closed,
            values,
            capacity,
            overflow,
            ..
        }) => (*closed, values.len(), *capacity, *overflow),
        _ => return Err(npe(vm)),
    };
    if closed || (length >= capacity && overflow == 0) {
        return opaque_object(vm, "Lkotlinx/coroutines/channels/ChannelResult$Failed;");
    }
    enqueue(vm, args[0], args[1])
}

fn try_receive(vm: &mut Vm, args: &[JValue]) -> R {
    vm.execution.check().map_err(nat_fatal)?;
    require_payload!(mut vm, args[0] => Native::CoroutineChannel { values, .. });
    let Some(value) = values.pop_front() else {
        return opaque_object(vm, "Lkotlinx/coroutines/channels/ChannelResult$Failed;");
    };
    vm.retain_native_values(&[value]);
    scheduler::notify_for(vm, args[0].as_obj())?;
    Ok(value)
}

fn get_or_null(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(if is_success(vm, args)?.is_zero() {
        JValue::Null
    } else {
        args[0]
    })
}

fn send(vm: &mut Vm, args: &[JValue]) -> R {
    let channel = args[0];
    loop {
        vm.execution.check().map_err(nat_fatal)?;
        match payload(vm, channel) {
            Some(Native::CoroutineChannel {
                closed: true,
                cause,
                ..
            }) => {
                let error = match *cause {
                    JValue::Obj(error) => error,
                    _ => vm.throwable_of(
                        "Lkotlinx/coroutines/channels/ClosedSendChannelException;",
                        "channel is closed",
                    ),
                };
                return Err(NatErr::Throw(error));
            }
            Some(Native::CoroutineChannel { capacity: 0, .. }) => {
                return Err(uoe(vm, "rendezvous channels are unsupported"));
            }
            Some(Native::CoroutineChannel {
                values,
                capacity,
                overflow,
                ..
            }) => {
                if values.len() < *capacity || *overflow != 0 {
                    return enqueue(vm, channel, args[1]);
                }
            }
            _ => return Err(npe(vm)),
        }
        if !scheduler::active(vm) {
            return Err(uoe(
                vm,
                "channel suspension requires an asynchronous scheduler",
            ));
        }
        scheduler::wait_on(vm, channel.as_obj())?;
    }
}

fn enqueue(vm: &mut Vm, channel: JValue, value: JValue) -> R {
    if let Some(Native::CoroutineChannel {
        values,
        capacity,
        overflow,
        ..
    }) = payload_mut(vm, channel)
    {
        if values.len() >= *capacity {
            if *overflow == 2 {
                return Ok(lazy_unit_instance(vm));
            }
            if *overflow == 1 {
                values.pop_front();
            }
        }
    }
    if let Some(Native::CoroutineChannel { values, .. }) = payload(vm, channel) {
        if values.len() == values.capacity() {
            vm.execution
                .check_allocation(values.len().max(2) * 2 * std::mem::size_of::<JValue>())
                .map_err(nat_fatal)?;
        }
    }
    if let Some(Native::CoroutineChannel { values, .. }) = payload_mut(vm, channel) {
        values.push_back(value);
    }
    vm.arena.update_payload_size(channel.as_obj());
    scheduler::notify_for(vm, channel.as_obj())?;
    Ok(lazy_unit_instance(vm))
}

fn close(vm: &mut Vm, args: &[JValue]) -> R {
    match payload_mut(vm, args[0]) {
        Some(Native::CoroutineChannel { closed, cause, .. }) => {
            if *closed {
                return Ok(JValue::Int(0));
            }
            *closed = true;
            *cause = args[1];
            scheduler::notify_for(vm, args[0].as_obj())?;
            Ok(JValue::Int(1))
        }
        _ => Err(npe(vm)),
    }
}

fn is_success(vm: &mut Vm, args: &[JValue]) -> R {
    // Kotlin's unboxed ChannelResult stores successful values (including null) directly.
    let JValue::Obj(id) = args[0] else {
        return Ok(JValue::Int(1));
    };
    let failed = vm
        .ensure_class_by_desc("Lkotlinx/coroutines/channels/ChannelResult$Failed;")
        .map_err(nat_fatal)?;
    let failure = vm
        .is_assignable(obj_class(vm, id), failed)
        .map_err(nat_fatal)?;
    Ok(JValue::Int(i32::from(!failure)))
}

fn default_cause(vm: &mut Vm, args: &[JValue]) -> R {
    if !args[3].is_null_ref() {
        return Err(uoe(
            vm,
            "super calls with default arguments are unsupported",
        ));
    }
    if args[0].is_null_ref() {
        return Err(npe(vm));
    }
    Ok(if args[2].as_int() & 1 != 0 {
        JValue::Null
    } else {
        args[1]
    })
}

fn cancel_default(vm: &mut Vm, args: &[JValue]) -> R {
    let cause = default_cause(vm, args)?;
    vm.invoke_virtual_args(
        args[0],
        "cancel",
        "(Ljava/util/concurrent/CancellationException;)V",
        vec![cause],
    )
    .map_err(nat_fatal)
}

fn close_default(vm: &mut Vm, args: &[JValue]) -> R {
    let cause = default_cause(vm, args)?;
    vm.invoke_virtual_args(args[0], "close", "(Ljava/lang/Throwable;)Z", vec![cause])
        .map_err(nat_fatal)
}

fn cancel(vm: &mut Vm, args: &[JValue]) -> R {
    match payload_mut(vm, args[0]) {
        Some(Native::CoroutineChannel {
            closed,
            values,
            cause,
            ..
        }) => {
            *closed = true;
            *cause = args[1];
            values.clear();
            scheduler::notify_for(vm, args[0].as_obj())?;
            Ok(JValue::Null)
        }
        _ => Err(npe(vm)),
    }
}

fn iterator(vm: &mut Vm, args: &[JValue]) -> R {
    if !matches!(payload(vm, args[0]), Some(Native::CoroutineChannel { .. })) {
        return Err(npe(vm));
    }
    alloc(
        vm,
        "Lkotlinx/coroutines/channels/ChannelIterator;",
        Native::CoroutineChannelIterator {
            channel: args[0],
            reserved: None,
        },
    )
}

fn channel_of(vm: &mut Vm, receiver: JValue) -> Result<JValue, NatErr> {
    require_payload!(vm, receiver => Native::CoroutineChannelIterator { channel, .. });
    Ok(*channel)
}

fn has_next(vm: &mut Vm, args: &[JValue]) -> R {
    let channel = channel_of(vm, args[0])?;
    let available = loop {
        if matches!(
            payload(vm, args[0]),
            Some(Native::CoroutineChannelIterator {
                reserved: Some(_),
                ..
            })
        ) {
            break true;
        }
        require_payload!(mut vm, channel => Native::CoroutineChannel { values, closed, cause, .. });
        if let Some(value) = values.pop_front() {
            if let Some(Native::CoroutineChannelIterator { reserved, .. }) =
                payload_mut(vm, args[0])
            {
                *reserved = Some(value);
            }
            scheduler::notify_for(vm, channel.as_obj())?;
            break true;
        }
        if let JValue::Obj(error) = *cause {
            return Err(NatErr::Throw(error));
        }
        if *closed {
            break false;
        }
        if !scheduler::active(vm) {
            return Err(uoe(
                vm,
                "channel suspension requires an asynchronous scheduler",
            ));
        }
        scheduler::wait_on(vm, channel.as_obj())?;
    };
    box_value::<bool>(vm, available)
}

fn next(vm: &mut Vm, args: &[JValue]) -> R {
    if let Some(Native::CoroutineChannelIterator { reserved, .. }) = payload_mut(vm, args[0]) {
        if let Some(value) = reserved.take() {
            return Ok(value);
        }
    }
    let channel = channel_of(vm, args[0])?;
    match payload_mut(vm, channel) {
        Some(Native::CoroutineChannel { values, .. }) => match values.pop_front() {
            Some(value) => {
                scheduler::notify_for(vm, channel.as_obj())?;
                Ok(value)
            }
            None => Err(NatErr::Throw(vm.throwable_of(
                "Ljava/util/NoSuchElementException;",
                "channel iterator exhausted".to_owned(),
            ))),
        },
        _ => Err(npe(vm)),
    }
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Lkotlinx/coroutines/channels/ChannelKt;"]
        static "Channel$default" "(ILkotlinx/coroutines/channels/BufferOverflow;Lkotlin/jvm/functions/Function1;ILjava/lang/Object;)Lkotlinx/coroutines/channels/Channel;" => create_default;
    ["Lkotlinx/coroutines/channels/Channel;"]
        instance "send" "(Ljava/lang/Object;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;" => rooted_native!(send);
        instance "tryReceive-PtdJZtk" "()Ljava/lang/Object;" => rooted_native!(try_receive);
        instance "trySend-JP2dKIU" "(Ljava/lang/Object;)Ljava/lang/Object;" => rooted_native!(try_send);
        instance "close" "(Ljava/lang/Throwable;)Z" => rooted_native!(close);
    ["Lkotlinx/coroutines/channels/ChannelResult;"]
        static "getOrNull-impl" "(Ljava/lang/Object;)Ljava/lang/Object;" => get_or_null;
        static "isSuccess-impl" "(Ljava/lang/Object;)Z" => is_success;
    ["Lkotlinx/coroutines/channels/ReceiveChannel$-CC;"]
        static "cancel$default" "(Lkotlinx/coroutines/channels/ReceiveChannel;Ljava/util/concurrent/CancellationException;ILjava/lang/Object;)V" => rooted_native!(cancel_default);
    ["Lkotlinx/coroutines/channels/SendChannel$-CC;"]
        static "close$default" "(Lkotlinx/coroutines/channels/SendChannel;Ljava/lang/Throwable;ILjava/lang/Object;)Z" => rooted_native!(close_default);
    ["Lkotlinx/coroutines/channels/SendChannel;"]
        static "close$default" "(Lkotlinx/coroutines/channels/SendChannel;Ljava/lang/Throwable;ILjava/lang/Object;)Z" => rooted_native!(close_default);
    ["Lkotlinx/coroutines/channels/SendChannel$DefaultImpls;"]
        static "close$default" "(Lkotlinx/coroutines/channels/SendChannel;Ljava/lang/Throwable;ILjava/lang/Object;)Z" => rooted_native!(close_default);
    ["Lkotlinx/coroutines/channels/Channel;"]
        instance "cancel" "(Ljava/util/concurrent/CancellationException;)V" => rooted_native!(cancel);
        instance "iterator" "()Lkotlinx/coroutines/channels/ChannelIterator;" => iterator;
    ["Lkotlinx/coroutines/channels/ChannelIterator;"]
        instance "hasNext" "(Lkotlin/coroutines/Continuation;)Ljava/lang/Object;" => rooted_native!(has_next);
        instance "next" "()Ljava/lang/Object;" => next;
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desugared_channel_checks_send_and_cancels_pending_values() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let channel = create_default(
            &mut vm,
            &[
                JValue::Int(1),
                JValue::Null,
                JValue::Null,
                JValue::Int(6),
                JValue::Null,
            ],
        )
        .unwrap();
        for expected in [1, 0] {
            let result = try_send(&mut vm, &[channel, JValue::Null]).unwrap();
            assert_eq!(
                vm.invoke_static(
                    "Lkotlinx/coroutines/channels/ChannelResult;",
                    "isSuccess-impl",
                    "(Ljava/lang/Object;)Z",
                    vec![result]
                )
                .unwrap(),
                JValue::Int(expected)
            );
        }
        vm.invoke_static("Lkotlinx/coroutines/channels/ReceiveChannel$-CC;", "cancel$default",
            "(Lkotlinx/coroutines/channels/ReceiveChannel;Ljava/util/concurrent/CancellationException;ILjava/lang/Object;)V",
            vec![channel, JValue::Null, JValue::Int(1), JValue::Null]).unwrap();
        assert!(
            matches!(payload(&vm, channel), Some(Native::CoroutineChannel { closed: true, values, .. }) if values.is_empty())
        );
    }

    #[test]
    fn channel_close_default_owners_preserve_mask_and_throwable() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let cause = JValue::Obj(vm.throwable_of("Ljava/lang/IllegalStateException;", "closed"));
        let signature =
            "(Lkotlinx/coroutines/channels/SendChannel;Ljava/lang/Throwable;ILjava/lang/Object;)Z";
        for owner in [
            "Lkotlinx/coroutines/channels/SendChannel;",
            "Lkotlinx/coroutines/channels/SendChannel$DefaultImpls;",
            "Lkotlinx/coroutines/channels/SendChannel$-CC;",
        ] {
            for mask in [0, 1] {
                let channel = create_default(
                    &mut vm,
                    &[
                        JValue::Int(1),
                        JValue::Null,
                        JValue::Null,
                        JValue::Int(6),
                        JValue::Null,
                    ],
                )
                .unwrap();
                let args = vec![channel, cause, JValue::Int(mask), JValue::Null];
                assert_eq!(
                    vm.invoke_static(owner, "close$default", signature, args.clone())
                        .unwrap(),
                    JValue::Int(1)
                );
                assert_eq!(
                    vm.invoke_static(owner, "close$default", signature, args)
                        .unwrap(),
                    JValue::Int(0)
                );
                let expected = if mask == 0 { cause } else { JValue::Null };
                assert!(matches!(payload(&vm, channel),
                    Some(Native::CoroutineChannel { closed: true, cause, .. }) if *cause == expected));
            }
        }
    }

    #[test]
    fn scheduled_consumer_waits_for_producer_and_reserves_its_element() {
        use crate::vm::NativeEntry;
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let channel = create_default(
            &mut vm,
            &[
                JValue::Int(1),
                JValue::Null,
                JValue::Null,
                JValue::Int(6),
                JValue::Null,
            ],
        )
        .unwrap();
        let first = iterator(&mut vm, &[channel]).unwrap();
        let second = iterator(&mut vm, &[channel]).unwrap();
        vm.register_native(NativeEntry {
            class: "Lfixture/Producer;",
            name: "invoke",
            sig: "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
            instance: true,
            f: |vm, args| {
                for value in [JValue::Int(1), JValue::Int(2)] {
                    vm.invoke_virtual_args(
                        args[1],
                        "send",
                        "(Ljava/lang/Object;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;",
                        vec![value, JValue::Null],
                    )
                    .map_err(nat_fatal)?;
                }
                close(vm, &[args[1], JValue::Null])
            },
        })
        .unwrap();
        let class = vm.ensure_class_by_desc("Lfixture/Producer;").unwrap();
        let producer = JValue::Obj(vm.alloc_instance(class).unwrap());
        let deferred = vm
            .ensure_class_by_desc("Lkotlinx/coroutines/Deferred;")
            .unwrap();
        let job = vm
            .arena
            .alloc(deferred, vec![], Some(Native::pending_job(None)));
        scheduler::run(
            &mut vm,
            std::sync::Arc::new(|_| unreachable!()),
            || {},
            move |vm| {
                scheduler::spawn(vm, job, producer, channel)?;
                for it in [first, first, second] {
                    let available = has_next(vm, &[it, JValue::Null])?;
                    assert!(matches!(
                        payload(vm, available),
                        Some(Native::BoolBox(true))
                    ));
                }
                assert_eq!(next(vm, &[second])?, JValue::Int(2));
                assert_eq!(next(vm, &[first])?, JValue::Int(1));
                let done = has_next(vm, &[second, JValue::Null])?;
                assert!(matches!(payload(vm, done), Some(Native::BoolBox(false))));
                Ok(JValue::Null)
            },
        )
        .unwrap();
    }

    #[test]
    fn closed_buffered_channel_drains_fifo_and_preserves_nullable_values() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let channel = create_default(
            &mut vm,
            &[
                JValue::Int(2),
                JValue::Null,
                JValue::Null,
                JValue::Int(6),
                JValue::Null,
            ],
        )
        .unwrap();
        let first = vm.alloc_string("first");
        try_send(&mut vm, &[channel, first]).unwrap();
        try_send(&mut vm, &[channel, JValue::Null]).unwrap();
        let failed = try_send(&mut vm, &[channel, first]).unwrap();
        assert_eq!(
            vm.class_desc_str(vm.arena.objects[failed.as_obj() as usize].class),
            "kotlinx.coroutines.channels.ChannelResult$Failed"
        );
        assert_eq!(
            close(&mut vm, &[channel, JValue::Null]).unwrap().as_int(),
            1
        );
        assert_eq!(
            close(&mut vm, &[channel, JValue::Null]).unwrap().as_int(),
            0
        );
        let iterator = iterator(&mut vm, &[channel]).unwrap();
        vm.gc(&[iterator.as_obj()]);
        let available = has_next(&mut vm, &[iterator, JValue::Null]).unwrap();
        assert!(matches!(
            payload(&mut vm, available),
            Some(Native::BoolBox(true))
        ));
        assert_eq!(next(&mut vm, &[iterator]).unwrap(), first);
        assert_eq!(next(&mut vm, &[iterator]).unwrap(), JValue::Null);
        let end = has_next(&mut vm, &[iterator, JValue::Null]).unwrap();
        assert!(matches!(
            payload(&mut vm, end),
            Some(Native::BoolBox(false))
        ));
        assert!(next(&mut vm, &[iterator]).is_err());
    }

    #[test]
    fn open_empty_channel_does_not_fake_suspension_and_cancel_discards_values() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let channel = create_default(
            &mut vm,
            &[
                JValue::Int(i32::MAX),
                JValue::Null,
                JValue::Null,
                JValue::Int(6),
                JValue::Null,
            ],
        )
        .unwrap();
        let iterator = iterator(&mut vm, &[channel]).unwrap();
        assert!(has_next(&mut vm, &[iterator, JValue::Null]).is_err());
        try_send(&mut vm, &[channel, JValue::Null]).unwrap();
        cancel(&mut vm, &[channel, JValue::Null]).unwrap();
        assert!(next(&mut vm, &[iterator]).is_err());
    }

    #[test]
    fn closed_channel_delivers_buffer_before_throwing_its_cause() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let channel = create_default(
            &mut vm,
            &[
                JValue::Int(1),
                JValue::Null,
                JValue::Null,
                JValue::Int(6),
                JValue::Null,
            ],
        )
        .unwrap();
        try_send(&mut vm, &[channel, JValue::Int(42)]).unwrap();
        let cause = vm.throwable_of("Ljava/lang/IllegalStateException;", "producer failed");
        close(&mut vm, &[channel, JValue::Obj(cause)]).unwrap();
        let iterator = iterator(&mut vm, &[channel]).unwrap();
        vm.gc(&[iterator.as_obj()]);
        assert_eq!(next(&mut vm, &[iterator]).unwrap().as_int(), 42);
        assert!(
            matches!(has_next(&mut vm, &[iterator, JValue::Null]), Err(NatErr::Throw(error)) if error == cause)
        );
    }

    #[test]
    fn dropping_policies_accept_sends_and_keep_the_correct_element() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        for (name, ordinal, expected) in [("DROP_LATEST", 2, 4), ("DROP_OLDEST", 1, 7)] {
            let policy = alloc(
                &mut vm,
                "Lkotlinx/coroutines/channels/BufferOverflow;",
                Native::Enum {
                    name: name.into(),
                    ordinal,
                },
            )
            .unwrap();
            let ch = create_default(
                &mut vm,
                &[
                    JValue::Int(1),
                    policy,
                    JValue::Null,
                    JValue::Int(4),
                    JValue::Null,
                ],
            )
            .unwrap();
            send(&mut vm, &[ch, JValue::Int(4)]).unwrap();
            try_send(&mut vm, &[ch, JValue::Int(7)]).unwrap();
            let it = iterator(&mut vm, &[ch]).unwrap();
            assert_eq!(next(&mut vm, &[it]).unwrap(), JValue::Int(expected));
        }
    }
}
