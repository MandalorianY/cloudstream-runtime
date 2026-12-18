//! Kotlin coroutine semaphores and mutexes.

use super::*;

pub(crate) fn semaphore_create(vm: &mut Vm, args: &[JValue]) -> R {
    let capacity = args[0].as_int();
    let acquired = if args.get(2).is_some_and(|v| v.as_int() & 2 != 0) {
        0
    } else {
        args[1].as_int()
    };
    if capacity <= 0 || acquired < 0 || acquired > capacity {
        return Err(iae(vm, "invalid semaphore permits"));
    }
    alloc(
        vm,
        "Lkotlinx/coroutines/sync/Semaphore;",
        Native::CoroutineSemaphore {
            available: capacity - acquired,
            capacity,
        },
    )
}
pub(crate) fn semaphore_try_acquire(vm: &mut Vm, args: &[JValue]) -> R {
    match payload_mut(vm, args[0]) {
        Some(Native::CoroutineSemaphore { available, .. }) => {
            if *available == 0 {
                Ok(JValue::Int(0))
            } else {
                *available -= 1;
                Ok(JValue::Int(1))
            }
        }
        _ => Err(npe(vm)),
    }
}
pub(crate) fn semaphore_acquire(vm: &mut Vm, args: &[JValue]) -> R {
    while semaphore_try_acquire(vm, args)?.as_int() == 0 {
        if scheduler::active(vm) {
            scheduler::wait(vm)?;
            continue;
        }
        return Err(uoe(
            vm,
            "semaphore suspension requires an asynchronous scheduler",
        ));
    }
    Ok(lazy_unit_instance(vm))
}
pub(crate) fn semaphore_release(vm: &mut Vm, args: &[JValue]) -> R {
    match payload_mut(vm, args[0]) {
        Some(Native::CoroutineSemaphore {
            available,
            capacity,
        }) if *available < *capacity => {
            *available += 1;
            scheduler::notify(vm)?;
            Ok(JValue::Null)
        }
        Some(Native::CoroutineSemaphore { .. }) => Err(NatErr::Throw(
            vm.err_ise("semaphore released without acquisition"),
        )),
        _ => Err(npe(vm)),
    }
}
pub(crate) fn mutex_default(vm: &mut Vm, args: &[JValue]) -> R {
    let locked = args.first().is_some_and(|value| !value.is_zero())
        && args.get(1).is_none_or(|mask| int_of(vm, *mask) & 1 == 0);
    alloc(
        vm,
        "Lkotlinx/coroutines/sync/Mutex;",
        Native::Mutex {
            locked,
            owner: JValue::Null,
        },
    )
}
fn mutex_owner(args: &[JValue]) -> JValue {
    args.get(1).copied().unwrap_or(JValue::Null)
}
// Kotlin's static default bridges put the mask immediately before the marker.
// A continuation is not the owner, even in the short lock(Continuation) form.
pub(super) fn default_owner(vm: &Vm, args: &[JValue]) -> JValue {
    if int_of(vm, args[args.len() - 2]) & 1 != 0 {
        JValue::Null
    } else {
        args[1]
    }
}

pub(super) fn mutex_lock_default(vm: &mut Vm, args: &[JValue]) -> R {
    mutex_lock(vm, &[args[0], default_owner(vm, args), args[2]])
}
pub(super) fn mutex_unlock_default(vm: &mut Vm, args: &[JValue]) -> R {
    mutex_unlock(vm, &[args[0], default_owner(vm, args)])
}
pub(crate) fn mutex_lock(vm: &mut Vm, args: &[JValue]) -> R {
    let lock = if args.len() == 2 { &args[..1] } else { args };
    while mutex_try_lock(vm, lock)?.is_zero() {
        if scheduler::active(vm) {
            scheduler::wait(vm)?;
            continue;
        }
        return Err(nat_fatal(JvmError::Resolution(
            "contended coroutine mutex cannot suspend".into(),
        )));
    }
    Ok(lazy_unit_instance(vm))
}
pub(crate) fn mutex_try_lock(vm: &mut Vm, args: &[JValue]) -> R {
    let requested = mutex_owner(args);
    require_payload!(mut vm, args[0] => Native::Mutex { locked, owner });
    if *locked {
        if !requested.is_null_ref() && *owner == requested {
            return Err(NatErr::Throw(
                vm.err_ise("Mutex is already locked by this owner"),
            ));
        }
        return Ok(JValue::Int(0));
    }
    *locked = true;
    *owner = requested;
    Ok(JValue::Int(1))
}
pub(crate) fn mutex_unlock(vm: &mut Vm, args: &[JValue]) -> R {
    let requested = mutex_owner(args);
    require_payload!(mut vm, args[0] => Native::Mutex { locked, owner });
    if !*locked || (!requested.is_null_ref() && *owner != requested) {
        return Err(NatErr::Throw(
            vm.err_ise("Mutex is not locked by this owner"),
        ));
    }
    *locked = false;
    *owner = JValue::Null;
    scheduler::notify(vm)?;
    Ok(JValue::Null)
}
pub(crate) fn mutex_is_locked(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Mutex { locked, .. });
    Ok(JValue::Int(i32::from(*locked)))
}
pub(super) fn mutex_holds_lock(vm: &mut Vm, args: &[JValue]) -> R {
    let requested = mutex_owner(args);
    if requested.is_null_ref() {
        return Err(iae(vm, "Mutex owner must not be null"));
    }
    match payload(vm, args[0]) {
        Some(Native::Mutex { locked, owner }) => {
            Ok(JValue::Int(i32::from(*locked && *owner == requested)))
        }
        _ => Err(npe(vm)),
    }
}
