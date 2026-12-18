//! Coroutine timeouts, yielding, and delay.

use super::*;

pub(super) fn coroutines_delay_duration(vm: &mut Vm, args: &[JValue]) -> R {
    let ms = crate::vm::native::kotlin::time::timeout_ms(args[0].as_long());
    coroutines_delay(vm, &[JValue::Long(ms), args[1]])
}

pub(super) fn coroutines_with_timeout_duration(vm: &mut Vm, args: &[JValue]) -> R {
    let ms = crate::vm::native::kotlin::time::timeout_ms(args[0].as_long());
    coroutines_with_timeout(vm, &[JValue::Long(ms), args[1], args[2]])
}

pub(super) fn with_timeout_or_null_duration(vm: &mut Vm, args: &[JValue]) -> R {
    let ms = crate::vm::native::kotlin::time::timeout_ms(args[0].as_long());
    with_timeout_or_null(vm, &[JValue::Long(ms), args[1], args[2]])
}

pub(crate) fn coroutines_with_timeout(vm: &mut Vm, args: &[JValue]) -> R {
    let limit = args[0].as_long();
    if limit <= 0 {
        return Err(guest_exception(
            vm,
            "Lkotlinx/coroutines/TimeoutCancellationException;",
            "coroutine timeout",
        ));
    }
    let scope = opaque_object(vm, "Lkotlinx/coroutines/CoroutineScope;")?;
    let start = std::time::Instant::now();
    let previous = vm.execution.coroutine_deadline;
    if let Some(deadline) = start.checked_add(std::time::Duration::from_millis(limit as u64)) {
        vm.execution.coroutine_deadline =
            Some(previous.map_or(deadline, |outer| outer.min(deadline)));
    }
    let result = invoke_two(vm, args[1], scope, args[2]);
    vm.execution.coroutine_deadline = previous;
    if matches!(result, Err(NatErr::Fatal(_))) {
        return result;
    }
    // HTTP inherits the remaining scope budget; restore an outer deadline on every result.
    if start.elapsed().as_millis() >= limit as u128 {
        return Err(guest_exception(
            vm,
            "Lkotlinx/coroutines/TimeoutCancellationException;",
            "coroutine timeout",
        ));
    }
    result
}
pub(super) fn with_timeout_or_null(vm: &mut Vm, args: &[JValue]) -> R {
    match coroutines_with_timeout(vm, args) {
        Err(NatErr::Throw(id))
            if vm.class_desc_str(vm.arena.objects[id as usize].class)
                == "kotlinx.coroutines.TimeoutCancellationException" =>
        {
            Ok(JValue::Null)
        }
        result => result,
    }
}
/// Wait on the VM worker. Host cancellation and scoped timeouts remain observable
/// while the renderer and the network host run on their own executors.
pub(super) fn coroutine_yield(vm: &mut Vm, _: &[JValue]) -> R {
    vm.check_coroutine_deadlines()?;
    // Queue the running job behind other ready jobs without imposing a timer.
    if scheduler::active(vm) {
        scheduler::sleep(vm, std::time::Instant::now())?;
        vm.check_coroutine_deadlines()?;
    }
    Ok(lazy_unit_instance(vm))
}

pub(crate) fn coroutines_delay(vm: &mut Vm, args: &[JValue]) -> R {
    use std::time::{Duration, Instant};
    let delay = Duration::from_millis(args[0].as_long().max(0) as u64);
    let start = Instant::now();
    if scheduler::active(vm) {
        let until = start
            .checked_add(delay)
            .unwrap_or_else(|| vm.execution.deadline.unwrap_or(start));
        scheduler::sleep(
            vm,
            vm.execution
                .coroutine_deadline
                .map_or(until, |d| d.min(until)),
        )?;
        vm.check_coroutine_deadlines()?;
        return Ok(lazy_unit_instance(vm));
    }
    loop {
        vm.check_coroutine_deadlines()?;
        let remaining = delay.saturating_sub(start.elapsed());
        if remaining.is_zero() {
            break;
        }
        std::thread::sleep(remaining.min(Duration::from_millis(10)));
    }
    Ok(lazy_unit_instance(vm))
}
