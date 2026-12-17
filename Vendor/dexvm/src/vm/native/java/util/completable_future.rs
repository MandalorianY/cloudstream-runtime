//! Explicitly completed futures share the VM's scheduler and GC-traced result storage.
use crate::vm::{native::*, scheduler};
use std::time::{Duration, Instant};

const CLASS: &str = "Ljava/util/concurrent/CompletableFuture;";

fn init(vm: &mut Vm, args: &[JValue]) -> R {
    let JValue::Obj(id) = args[0] else {
        return Err(npe(vm));
    };
    vm.arena.objects[id as usize].native = Some(Native::pending_job(None));
    Ok(JValue::Null)
}

fn completed_future(vm: &mut Vm, args: &[JValue]) -> R {
    alloc(vm, CLASS, Native::completed_job(args[0], JValue::Null))
}

fn complete(vm: &mut Vm, args: &[JValue]) -> R {
    let future = args[0];
    require_payload!(mut vm, future => Native::Deferred { value, completed, .. });
    if *completed {
        return Ok(JValue::Int(0));
    }
    *value = args[1];
    *completed = true;
    scheduler::notify_for(vm, future.as_obj())?;
    Ok(JValue::Int(1))
}

fn timed_get(vm: &mut Vm, args: &[JValue]) -> R {
    let future = args[0];
    let nanos = super::timeunit::to_nanos(vm, &[args[2], args[1]])?
        .as_long()
        .max(0) as u64;
    let now = Instant::now();
    let until = now.checked_add(Duration::from_nanos(nanos)).unwrap_or(now);
    loop {
        match payload(vm, future) {
            Some(Native::Deferred {
                value,
                completed: true,
                ..
            }) => return Ok(*value),
            Some(Native::Deferred { .. }) => {}
            _ => return Err(npe(vm)),
        }
        if !scheduler::active(vm) || Instant::now() >= until {
            return Err(guest_exception(
                vm,
                "Ljava/util/concurrent/TimeoutException;",
                "future timed out",
            ));
        }
        scheduler::wait_on_until(vm, future.as_obj(), until)?;
    }
}

pub(super) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/util/concurrent/TimeoutException;"]
        instance "<init>" "()V" => tinit0;
        instance "<init>" "(Ljava/lang/String;)V" => tinit_str;
    [CLASS]
        instance "<init>" "()V" => init;
        static "completedFuture" "(Ljava/lang/Object;)Ljava/util/concurrent/CompletableFuture;" => completed_future;
        instance "complete" "(Ljava/lang/Object;)Z" => complete;
        instance "get" "(JLjava/util/concurrent/TimeUnit;)Ljava/lang/Object;" => timed_get;
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timed_get_yields_to_the_task_that_completes_the_future() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let future = alloc(&mut vm, CLASS, Native::Opaque).unwrap();
        init(&mut vm, &[future]).unwrap();
        let unit = super::super::timeunit::lazy_timeunit_seconds(&mut vm);
        let value = vm.alloc_string("completed");
        scheduler::run_all(
            &mut vm,
            std::sync::Arc::new(|_| panic!("future test does not use HTTP")),
            || {},
            vec![
                scheduler::EntryPoint {
                    roots: vec![future.as_obj(), unit.as_obj(), value.as_obj()],
                    body: Box::new(move |vm| {
                        assert_eq!(
                            timed_get(vm, &[future, JValue::Long(10), unit]).unwrap(),
                            value
                        );
                        Ok(JValue::Null)
                    }),
                },
                scheduler::EntryPoint {
                    roots: vec![future.as_obj(), value.as_obj()],
                    body: Box::new(move |vm| {
                        assert_eq!(complete(vm, &[future, value]).unwrap(), JValue::Int(1));
                        Ok(JValue::Null)
                    }),
                },
            ],
        )
        .unwrap();
    }

    #[test]
    fn completion_is_single_assignment_and_null_is_a_result() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let future = alloc(&mut vm, CLASS, Native::Opaque).unwrap();
        init(&mut vm, &[future]).unwrap();
        let unit = super::super::timeunit::lazy_timeunit_milliseconds(&mut vm);
        let get = [future, JValue::Long(0), unit];
        assert!(matches!(timed_get(&mut vm, &get), Err(NatErr::Throw(_))));
        let other_value = vm.alloc_string("other result");
        assert_eq!(
            complete(&mut vm, &[future, JValue::Null]).unwrap(),
            JValue::Int(1)
        );
        assert_eq!(
            complete(&mut vm, &[future, other_value]).unwrap(),
            JValue::Int(0)
        );
        assert_eq!(timed_get(&mut vm, &get).unwrap(), JValue::Null);
    }
}
