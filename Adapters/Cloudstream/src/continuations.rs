//! Synchronous coroutine boundary: HTTP callbacks complete before guest execution resumes.
use dexvm::vm::error::JvmError;
use dexvm::vm::object::Native;
use dexvm::vm::value::JValue;
use dexvm::vm::{NatErr, NativeEntry, Vm};
fn fail() -> NatErr {
    NatErr::Fatal(JvmError::Resolution(
        "unsupported asynchronous continuation".into(),
    ))
}
fn intercepted(_vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    Ok(args[0])
}
fn init(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let JValue::Obj(id) = args[0] else {
        return Err(fail());
    };
    vm.arena.objects[id as usize].native = Some(Native::HostContinuation {
        completion: args[1],
        result: None,
        error: JValue::Null,
        hooks: vec![],
    });
    Ok(JValue::Null)
}
fn start(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let JValue::Obj(id) = args[0] else {
        return Err(fail());
    };
    if !matches!(
        vm.arena.objects[id as usize].native,
        Some(Native::HostContinuation { .. })
    ) {
        return Err(fail());
    }
    Ok(JValue::Null)
}
fn resume(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let JValue::Obj(id) = args[0] else {
        return Err(fail());
    };
    match vm.arena.objects[id as usize].native.as_mut() {
        Some(Native::HostContinuation { result, error, .. })
            if result.is_none() && error.is_null_ref() =>
        {
            *result = Some(args[1]);
            Ok(JValue::Null)
        }
        _ => Err(fail()),
    }
}
fn resume_with(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let failure = match args[1] {
        JValue::Obj(id) => match vm.arena.objects[id as usize].native {
            Some(Native::ResultFailure(e)) => Some(e),
            _ => None,
        },
        _ => None,
    };
    if let Some(exception) = failure {
        let JValue::Obj(id) = args[0] else {
            return Err(fail());
        };
        match vm.arena.objects[id as usize].native.as_mut() {
            Some(Native::HostContinuation { result, error, .. })
                if result.is_none() && error.is_null_ref() =>
            {
                *error = exception;
                Ok(JValue::Null)
            }
            _ => Err(fail()),
        }
    } else {
        resume(vm, args)
    }
}
fn notify(vm: &mut Vm, hook: JValue, cause: JValue) -> Result<(), NatErr> {
    vm.invoke_virtual_args(
        hook,
        "invoke",
        "(Ljava/lang/Object;)Ljava/lang/Object;",
        vec![cause],
    )
    .map(|_| ())
    .map_err(|e| match e {
        JvmError::Uncaught(exception) => NatErr::Throw(exception),
        other => NatErr::Fatal(other),
    })
}

fn cancel(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let JValue::Obj(id) = args[0] else {
        return Err(fail());
    };
    let cause = if args[1].is_null_ref() {
        JValue::Obj(vm.throwable_of(
            "Ljava/util/concurrent/CancellationException;",
            "continuation cancelled",
        ))
    } else {
        args[1]
    };
    let Some(Native::HostContinuation {
        result,
        error,
        hooks,
        ..
    }) = vm.arena.objects[id as usize].native.as_mut()
    else {
        return Err(fail());
    };
    if result.is_some() || !error.is_null_ref() {
        return Ok(JValue::Int(0));
    }
    *error = cause;
    // Publish cancellation before user code re-enters this continuation.
    if let Some(hook) = hooks.pop() {
        notify(vm, hook, cause)?;
    }
    Ok(JValue::Int(1))
}

fn get_result(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let JValue::Obj(id) = args[0] else {
        return Err(fail());
    };
    loop {
        match vm.arena.objects[id as usize].native.as_ref() {
            Some(Native::HostContinuation {
                result: Some(value),
                error,
                ..
            }) if error.is_null_ref() => return Ok(*value),
            Some(Native::HostContinuation {
                error: JValue::Obj(exception),
                ..
            }) => return Err(NatErr::Throw(*exception)),
            Some(Native::HostContinuation { .. }) => {
                if let Err(error) = dexvm::vm::browser::pump(vm) {
                    if let NatErr::Throw(exception) = error {
                        let ty = vm
                            .ensure_class_by_desc("Ljava/util/concurrent/CancellationException;")
                            .map_err(NatErr::Fatal)?;
                        if vm
                            .is_assignable(vm.arena.objects[exception as usize].class, ty)
                            .map_err(NatErr::Fatal)?
                        {
                            let outer = vm.execution.coroutine_deadline.take();
                            let notified = cancel(vm, &[args[0], JValue::Obj(exception)]);
                            vm.execution.coroutine_deadline = outer;
                            notified?;
                        }
                    }
                    return Err(error);
                }
            }
            _ => return Err(fail()),
        }
    }
}
fn cancellation_hook(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let JValue::Obj(id) = args[0] else {
        return Err(fail());
    };
    match vm.arena.objects[id as usize].native.as_mut() {
        Some(Native::HostContinuation {
            hooks,
            error,
            result,
            ..
        }) => {
            if !hooks.is_empty() {
                return Err(NatErr::Throw(vm.throwable_of(
                    "Ljava/lang/IllegalStateException;",
                    "cancellation handler already registered",
                )));
            }
            if let JValue::Obj(cause) = *error {
                let ty = vm
                    .ensure_class_by_desc("Ljava/util/concurrent/CancellationException;")
                    .map_err(NatErr::Fatal)?;
                if vm
                    .is_assignable(vm.arena.objects[cause as usize].class, ty)
                    .map_err(NatErr::Fatal)?
                {
                    notify(vm, args[1], JValue::Obj(cause))?;
                }
            } else if result.is_none() {
                hooks.push(args[1]);
            }
            Ok(JValue::Null)
        }
        _ => Err(fail()),
    }
}
fn is_active(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let JValue::Obj(id) = args[0] else {
        return Err(fail());
    };
    match vm.arena.objects[id as usize].native.as_ref() {
        Some(Native::HostContinuation { result, error, .. }) => Ok(JValue::Int(i32::from(
            result.is_none() && error.is_null_ref() && !vm.execution.interrupted(),
        ))),
        _ => Err(fail()),
    }
}
pub const TABLE: &[NativeEntry] = &[
    NativeEntry {
        class: "Lkotlinx/coroutines/CancellableContinuationImpl;",
        name: "cancel",
        sig: "(Ljava/lang/Throwable;)Z",
        instance: true,
        f: cancel,
    },
    NativeEntry {
        class: "Lkotlin/coroutines/SafeContinuation;",
        name: "<init>",
        sig: "(Lkotlin/coroutines/Continuation;)V",
        instance: true,
        f: init,
    },
    NativeEntry {
        class: "Lkotlin/coroutines/SafeContinuation;",
        name: "getOrThrow",
        sig: "()Ljava/lang/Object;",
        instance: true,
        f: get_result,
    },
    NativeEntry {
        class: "Lkotlin/coroutines/SafeContinuation;",
        name: "resumeWith",
        sig: "(Ljava/lang/Object;)V",
        instance: true,
        f: resume_with,
    },
    NativeEntry {
        class: "Lkotlin/coroutines/intrinsics/IntrinsicsKt;",
        name: "intercepted",
        sig: "(Lkotlin/coroutines/Continuation;)Lkotlin/coroutines/Continuation;",
        instance: false,
        f: intercepted,
    },
    NativeEntry {
        class: "Lkotlinx/coroutines/CancellableContinuationImpl;",
        name: "<init>",
        sig: "(Lkotlin/coroutines/Continuation;I)V",
        instance: true,
        f: init,
    },
    NativeEntry {
        class: "Lkotlinx/coroutines/CancellableContinuationImpl;",
        name: "initCancellability",
        sig: "()V",
        instance: true,
        f: start,
    },
    NativeEntry {
        class: "Lkotlinx/coroutines/CancellableContinuationImpl;",
        name: "getResult",
        sig: "()Ljava/lang/Object;",
        instance: true,
        f: get_result,
    },
    NativeEntry {
        class: "Lkotlinx/coroutines/CancellableContinuation;",
        name: "isActive",
        sig: "()Z",
        instance: true,
        f: is_active,
    },
    NativeEntry {
        class: "Lkotlinx/coroutines/CancellableContinuationImpl;",
        name: "isActive",
        sig: "()Z",
        instance: true,
        f: is_active,
    },
    NativeEntry {
        class: "Lkotlinx/coroutines/CancellableContinuationImpl;",
        name: "resume",
        sig: "(Ljava/lang/Object;Lkotlin/jvm/functions/Function1;)V",
        instance: true,
        f: resume,
    },
    NativeEntry {
        class: "Lkotlin/coroutines/Continuation;",
        name: "resumeWith",
        sig: "(Ljava/lang/Object;)V",
        instance: true,
        f: resume_with,
    },
    NativeEntry {
        class: "Lkotlinx/coroutines/CancellableContinuationImpl;",
        name: "resumeWith",
        sig: "(Ljava/lang/Object;)V",
        instance: true,
        f: resume_with,
    },
    NativeEntry {
        class: "Lkotlinx/coroutines/CancellableContinuation;",
        name: "invokeOnCancellation",
        sig: "(Lkotlin/jvm/functions/Function1;)V",
        instance: true,
        f: cancellation_hook,
    },
    NativeEntry {
        class: "Lkotlinx/coroutines/CancellableContinuationImpl;",
        name: "invokeOnCancellation",
        sig: "(Lkotlin/jvm/functions/Function1;)V",
        instance: true,
        f: cancellation_hook,
    },
];

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cancelled_continuation_does_not_resume_or_pump() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let class = vm
            .ensure_class_by_desc("Lkotlinx/coroutines/CancellableContinuationImpl;")
            .unwrap();
        let receiver = JValue::Obj(vm.alloc_instance(class).unwrap());
        init(&mut vm, &[receiver, JValue::Null]).unwrap();
        assert_eq!(is_active(&mut vm, &[receiver]).unwrap(), JValue::Int(1));
        for expected in [1, 0] {
            assert_eq!(
                cancel(&mut vm, &[receiver, JValue::Null]).unwrap(),
                JValue::Int(expected)
            );
        }
        assert_eq!(is_active(&mut vm, &[receiver]).unwrap(), JValue::Int(0));
        assert!(matches!(
            get_result(&mut vm, &[receiver]),
            Err(NatErr::Throw(_))
        ));
    }
}
