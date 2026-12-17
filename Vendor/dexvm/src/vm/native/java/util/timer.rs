//! Timers are owned by the VM. Deadlines do not keep an idle extension alive.
//! A timer runs one callback at a time; unrelated timers can suspend independently.
use crate::vm::native::*;
use crate::vm::scheduler;

const TIMER: &str = "Ljava/util/Timer;";
const TASK: &str = "Ljava/util/TimerTask;";

#[derive(Clone, Copy)]
pub(crate) struct Alarm {
    pub timer: JValue,
    pub task: JValue,
    due: i64,
    period: i64,
    fixed: bool,
}

fn init(vm: &mut Vm, a: &[JValue]) -> R {
    let named = vm
        .native_method()
        .is_some_and(|(_, _, sig)| vm.str_of(sig).contains("String;"));
    let name = if named {
        jstr(vm, a[1])?
    } else {
        format!("Timer-{}", a[0].as_obj())
    };
    let daemon = a
        .get(1 + usize::from(named))
        .is_some_and(|v| v.as_int() != 0);
    let thread = alloc(
        vm,
        "Ljava/lang/Thread;",
        Native::Thread {
            name,
            priority: 5,
            daemon,
            alive: true,
            interrupted: false,
            started: true,
            pending: false,
            kotlin_block: false,
            group: JValue::Null,
            runnable: JValue::Null,
        },
    )?;
    vm.arena.objects[a[0].as_obj() as usize].native = Some(Native::Timer {
        thread,
        cancelled: false,
        busy: false,
    });
    Ok(JValue::Null)
}

fn task_init(vm: &mut Vm, a: &[JValue]) -> R {
    vm.arena.objects[a[0].as_obj() as usize].native = Some(Native::TimerTask {
        used: false,
        cancelled: false,
        last: 0,
    });
    Ok(JValue::Null)
}

fn schedule<const FIXED: bool, const DATE: bool>(vm: &mut Vm, a: &[JValue]) -> R {
    let time = if DATE {
        super::date::date_millis(vm, a[2])?
    } else {
        long_of(vm, a[2])
    };
    let period = a.get(3).map_or(0, |v| long_of(vm, *v));
    if time < 0 || (a.len() == 4 && period <= 0) {
        return Err(iae(vm, "invalid timer interval"));
    }
    let due = if DATE {
        time
    } else {
        now_millis()
            .checked_add(time)
            .ok_or_else(|| iae(vm, "timer overflow"))?
    };
    if a[1].is_null_ref() {
        return Err(npe(vm));
    }
    if vm.alarms.len() >= 256
        || !matches!(
            payload(vm, a[0]),
            Some(Native::Timer {
                cancelled: false,
                ..
            })
        )
    {
        return Err(guest_exception(
            vm,
            "Ljava/lang/IllegalStateException;",
            "timer unavailable",
        ));
    }
    let Some(Native::TimerTask {
        used,
        cancelled: false,
        ..
    }) = payload_mut(vm, a[1]).filter(|n| matches!(n, Native::TimerTask { used: false, .. }))
    else {
        return Err(guest_exception(
            vm,
            "Ljava/lang/IllegalStateException;",
            "task already used",
        ));
    };
    *used = true;
    vm.alarms.push(Alarm {
        timer: a[0],
        task: a[1],
        due,
        period,
        fixed: FIXED,
    });
    Ok(JValue::Null)
}

fn cancel(vm: &mut Vm, a: &[JValue]) -> R {
    require_payload!(mut vm, a[0] => Native::Timer { cancelled, .. });
    *cancelled = true;
    vm.alarms.retain(|entry| entry.timer != a[0]);
    Ok(JValue::Null)
}

fn task_cancel(vm: &mut Vm, a: &[JValue]) -> R {
    let scheduled = vm.alarms.iter().any(|entry| entry.task == a[0]);
    require_payload!(mut vm, a[0] => Native::TimerTask { cancelled, .. });
    let result = scheduled && !*cancelled;
    *cancelled = true;
    Ok(JValue::Int(result.into()))
}

fn last_time(vm: &mut Vm, a: &[JValue]) -> R {
    require_payload!(vm, a[0] => Native::TimerTask { last, .. });
    Ok(JValue::Long(*last))
}

fn purge(vm: &mut Vm, a: &[JValue]) -> R {
    let before = vm.alarms.len();
    vm.alarms.retain(|entry| {
        entry.timer != a[0]
            || !matches!(
                vm.arena.objects[entry.task.as_obj() as usize].native,
                Some(Native::TimerTask {
                    cancelled: true,
                    ..
                })
            )
    });
    Ok(JValue::Int((before - vm.alarms.len()) as i32))
}

pub(crate) fn next_delay(vm: &Vm) -> Option<std::time::Duration> {
    let due = vm
        .alarms
        .iter()
        .filter(|alarm| {
            matches!(
                payload(vm, alarm.timer),
                Some(Native::Timer {
                    busy: false,
                    cancelled: false,
                    ..
                })
            )
        })
        .map(|alarm| alarm.due)
        .min()?;
    Some(std::time::Duration::from_millis(
        due.saturating_sub(now_millis()).max(0) as u64,
    ))
}

pub(crate) fn ready(vm: &mut Vm) -> Option<Alarm> {
    if vm.alarms.is_empty() {
        return None;
    }
    let now = now_millis();
    loop {
        let index = vm
            .alarms
            .iter()
            .enumerate()
            .filter(|(_, alarm)| {
                alarm.due <= now
                    && matches!(
                        payload(vm, alarm.timer),
                        Some(Native::Timer {
                            busy: false,
                            cancelled: false,
                            ..
                        })
                    )
            })
            .min_by_key(|(_, alarm)| alarm.due)?
            .0;
        let mut alarm = vm.alarms.remove(index);
        let Some(Native::TimerTask {
            last,
            cancelled: false,
            ..
        }) = payload_mut(vm, alarm.task)
        else {
            continue;
        };
        *last = if alarm.fixed { alarm.due } else { now };
        if let Some(next) = last.checked_add(alarm.period).filter(|_| alarm.period > 0) {
            alarm.due = next;
            vm.alarms.push(alarm);
        }
        if let Some(Native::Timer { busy, .. }) = payload_mut(vm, alarm.timer) {
            *busy = true;
        }
        return Some(alarm);
    }
}

pub(crate) fn fire(vm: &mut Vm, alarm: Alarm) -> Result<JValue, JvmError> {
    let Some(Native::Timer { thread, .. }) = payload(vm, alarm.timer) else {
        return Ok(JValue::Null);
    };
    let object = thread.as_obj();
    vm.java_threads.push(crate::vm::GuestThread {
        object,
        locals: Default::default(),
    });
    let result = vm.invoke_virtual_args(alarm.task, "run", "()V", vec![]);
    vm.java_threads.pop();
    if let Some(Native::Timer { busy, .. }) = payload_mut(vm, alarm.timer) {
        *busy = false;
    }
    if result.is_err() {
        let _ = cancel(vm, &[alarm.timer]);
    }
    result
}

pub(crate) fn poll(vm: &mut Vm) -> Result<(), NatErr> {
    if !scheduler::active(vm) {
        if let Some(alarm) = ready(vm) {
            vm.with_native_roots(&[alarm.timer, alarm.task], |vm, _| {
                fire(vm, alarm).map_err(nat_fatal)
            })?;
        }
    }
    Ok(())
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    [TIMER]
        instance "<init>" ["()V", "(Z)V", "(Ljava/lang/String;)V", "(Ljava/lang/String;Z)V"] => init;
        instance "schedule" "(Ljava/util/TimerTask;J)V" => schedule::<false, false>;
        instance "schedule" "(Ljava/util/TimerTask;JJ)V" => schedule::<false, false>;
        instance "schedule" "(Ljava/util/TimerTask;Ljava/util/Date;)V" => schedule::<false, true>;
        instance "schedule" "(Ljava/util/TimerTask;Ljava/util/Date;J)V" => schedule::<false, true>;
        instance "scheduleAtFixedRate" "(Ljava/util/TimerTask;JJ)V" => schedule::<true, false>;
        instance "scheduleAtFixedRate" "(Ljava/util/TimerTask;Ljava/util/Date;J)V" => schedule::<true, true>;
        instance "cancel" "()V" => cancel;
        instance "purge" "()I" => purge;
    [TASK]
        instance "<init>" "()V" => task_init;
        instance "cancel" "()Z" => task_cancel;
        instance "scheduledExecutionTime" "()J" => last_time;
};

#[test]
fn timer_runs_on_scheduler_and_does_not_keep_scope_alive() {
    fn callback(vm: &mut Vm, a: &[JValue]) -> R {
        assert!(!vm.java_threads.is_empty());
        assert_eq!(task_cancel(vm, a)?, JValue::Int(1));
        Ok(JValue::Null)
    }
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    vm.register_platform_method(TASK, "run", "()V", true, callback)
        .unwrap();
    let timer = alloc(&mut vm, TIMER, Native::Opaque).unwrap();
    let task = alloc(&mut vm, TASK, Native::Opaque).unwrap();
    let name = vm.alloc_string("worker");
    vm.invoke_virtual_args(
        timer,
        "<init>",
        "(Ljava/lang/String;Z)V",
        vec![name, JValue::Int(1)],
    )
    .unwrap();
    task_init(&mut vm, &[task]).unwrap();
    let args = [timer, task, JValue::Long(0), JValue::Long(60000)];
    schedule::<false, false>(&mut vm, &args).unwrap();
    assert!(schedule::<false, false>(&mut vm, &args).is_err());
    vm.gc(&[]);
    scheduler::run(
        &mut vm,
        std::sync::Arc::new(|_| panic!("unexpected I/O")),
        || {},
        |_| Ok(JValue::Null),
    )
    .unwrap();
    assert!(matches!(last_time(&mut vm, &[task]).unwrap(), JValue::Long(t) if t > 0));
    assert_eq!(purge(&mut vm, &[timer]).unwrap(), JValue::Int(1));
    assert!(vm.alarms.is_empty());
    let other = alloc(&mut vm, TASK, Native::Opaque).unwrap();
    task_init(&mut vm, &[other]).unwrap();
    assert!(
        schedule::<true, false>(&mut vm, &[timer, other, JValue::Long(1), JValue::Long(0)])
            .is_err()
    );
    cancel(&mut vm, &[timer]).unwrap();
    assert!(schedule::<false, false>(&mut vm, &[timer, other, JValue::Long(0)]).is_err());
}
