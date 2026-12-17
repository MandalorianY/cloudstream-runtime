//! java.lang.Thread host shims.

use crate::vm::native::*;

// java.lang.Thread / java.lang.Enum
// ---------------------------------------------------------------------------

pub(crate) fn thread_current(vm: &mut Vm, _args: &[JValue]) -> R {
    if let Some(thread) = vm.java_threads.last() {
        return Ok(JValue::Obj(thread.object));
    }
    alloc(
        vm,
        "Ljava/lang/Thread;",
        Native::Thread {
            name: "main".into(),
            priority: 5,
            daemon: false,
            alive: true,
            interrupted: false,
            started: true,
            pending: false,
            kotlin_block: false,
            group: JValue::Null,
            runnable: JValue::Null,
        },
    )
}

pub(crate) fn thread_get_name(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Thread { name, .. });
    let name = name.clone();
    Ok(new_str(vm, &name))
}

pub(crate) fn thread_is_alive(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Thread { alive, .. });
    Ok(JValue::Int(i32::from(*alive)))
}

pub(crate) fn thread_is_daemon(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Thread { daemon, .. });
    Ok(JValue::Int(i32::from(*daemon)))
}

pub(crate) fn thread_is_interrupted(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Thread { interrupted, .. });
    Ok(JValue::Int(i32::from(*interrupted)))
}

pub(crate) fn thread_interrupted(_vm: &mut Vm, _args: &[JValue]) -> R {
    // Top-level execution always runs on the VM's implicit main thread.
    Ok(JValue::Int(0))
}

pub(crate) fn thread_init(vm: &mut Vm, args: &[JValue]) -> R {
    let (runnable, name) = match args.get(1).copied() {
        None => (JValue::Null, "Thread-0".to_owned()),
        Some(v) if matches!(payload(vm, v), Some(Native::Str(_))) => (JValue::Null, jstr(vm, v)?),
        Some(v) => {
            let name = match args.get(2).copied() {
                Some(n) => jstr(vm, n)?,
                None => "Thread-0".to_owned(),
            };
            (v, name)
        }
    };
    require_payload!(mut vm, args[0] => n);
    match n {
        Native::Thread {
            name: dst_name,
            runnable: dst_runnable,
            ..
        } => {
            *dst_name = name;
            *dst_runnable = runnable;
        }
        _ => return Err(npe(vm)),
    }
    Ok(JValue::Null)
}

pub(crate) fn thread_set_name(vm: &mut Vm, args: &[JValue]) -> R {
    let name = jstr(vm, args[1])?;
    require_payload!(mut vm, args[0] => Native::Thread { name: dst, .. });
    *dst = name;
    Ok(JValue::Null)
}

fn thread_init_with_group(vm: &mut Vm, args: &[JValue]) -> R {
    // Guest threads share the VM scheduler and its stack limits.
    thread_init(vm, &[args[0], args[2], args[3]])?;
    if let Some(Native::Thread { group, .. }) = payload_mut(vm, args[0]) {
        *group = args[1];
    }
    Ok(JValue::Null)
}

fn thread_set_priority(vm: &mut Vm, args: &[JValue]) -> R {
    let priority = int_of(vm, args[1]);
    if !(1..=10).contains(&priority) {
        return Err(iae(vm, "invalid thread priority"));
    }
    require_payload!(mut vm, args[0] => Native::Thread { priority: value, .. });
    *value = priority;
    Ok(JValue::Null)
}

fn thread_get_priority(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Thread { priority, .. });
    Ok(JValue::Int(*priority))
}

pub(crate) fn thread_set_daemon(vm: &mut Vm, args: &[JValue]) -> R {
    let daemon = int_of(vm, args[1]) != 0;
    require_payload!(mut vm, args[0] => Native::Thread { daemon: dst, alive, .. });
    if *alive {
        return Err(iae(vm, "cannot change daemon status of an active thread"));
    }
    *dst = daemon;
    Ok(JValue::Null)
}

pub(crate) fn thread_interrupt(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::Thread { interrupted, .. });
    *interrupted = true;
    Ok(JValue::Null)
}

pub(crate) fn thread_run(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Thread { runnable, kotlin_block, .. });
    let runnable = *runnable;
    if runnable.is_null() {
        return Ok(JValue::Null);
    }
    if *kotlin_block {
        vm.invoke_virtual_args(runnable, "invoke", "()Ljava/lang/Object;", vec![])
            .map_err(nat_fatal)?;
        return Ok(JValue::Null);
    }
    vm.invoke_virtual_args(runnable, "run", "()V", vec![])
        .map_err(nat_fatal)
}

pub(crate) fn thread_start(vm: &mut Vm, args: &[JValue]) -> R {
    let this = args[0];
    let restricted = vm.registration_daemons.is_some();
    require_payload!(mut vm, this => Native::Thread { started, alive, daemon, priority, pending, .. });
    if *started {
        return Err(iae(vm, "thread already started"));
    }
    *started = true;
    *alive = true;
    if restricted && *daemon && *priority < 5 {
        *pending = true;
        if let (JValue::Obj(id), Some(daemons)) = (this, &mut vm.registration_daemons) {
            if daemons.len() >= 128 {
                return Err(nat_fatal(JvmError::Fatal("guest task limit".into())));
            }
            daemons.push(id);
        }
        return Ok(JValue::Null);
    }
    if !restricted && crate::vm::scheduler::active(vm) {
        crate::vm::scheduler::start_java_thread(vm, this)?;
        Ok(JValue::Null)
    } else {
        run_started_thread(vm, this)
    }
}

pub(crate) fn run_started_thread(vm: &mut Vm, this: JValue) -> R {
    vm.java_threads.push(crate::vm::GuestThread {
        object: this.as_obj(),
        locals: Default::default(),
    });
    let result = vm
        .invoke_virtual_args(this, "run", "()V", vec![])
        .map_err(nat_fatal);
    vm.java_threads.pop();
    if let Some(Native::Thread { alive, .. }) = payload_mut(vm, this) {
        *alive = false;
    }
    crate::vm::scheduler::notify_for(vm, this.as_obj())?;
    result
}

pub(crate) fn thread_sleep(vm: &mut Vm, args: &[JValue]) -> R {
    let millis = match args[0] {
        JValue::Long(v) => v,
        JValue::Int(v) => i64::from(v),
        _ => return Err(iae(vm, "invalid sleep duration")),
    };
    let nanos = match args.get(1) {
        Some(JValue::Int(v)) => *v,
        Some(_) => return Err(iae(vm, "invalid nanosecond value")),
        None => 0,
    };
    if millis < 0 || !(0..=999_999).contains(&nanos) {
        return Err(iae(vm, "invalid sleep duration"));
    }
    let duration = std::time::Duration::from_millis(millis as u64)
        + std::time::Duration::from_nanos(nanos as u64);
    let until = std::time::Instant::now()
        .checked_add(duration)
        .ok_or_else(|| {
            nat_fatal(JvmError::Fatal(
                "guest sleep duration limit exceeded".into(),
            ))
        })?;
    if crate::vm::scheduler::active(vm) {
        crate::vm::scheduler::sleep(vm, until)?;
        return Ok(JValue::Null);
    }
    loop {
        vm.execution.check().map_err(nat_fatal)?;
        timer::poll(vm)?;
        let remaining = until.saturating_duration_since(std::time::Instant::now());
        if remaining.is_zero() {
            break;
        }
        std::thread::sleep(remaining.min(std::time::Duration::from_millis(10)));
    }
    Ok(JValue::Null)
}

pub(crate) fn thread_join(vm: &mut Vm, args: &[JValue]) -> R {
    if let Some(Native::Thread { pending, .. }) = payload_mut(vm, args[0]) {
        if std::mem::take(pending) {
            return run_started_thread(vm, args[0]);
        }
    }
    while crate::vm::scheduler::active(vm)
        && matches!(
            payload(vm, args[0]),
            Some(Native::Thread { alive: true, .. })
        )
    {
        crate::vm::scheduler::wait_on(vm, args[0].as_obj())?;
    }
    Ok(JValue::Null)
}

/// Native methods for Ljava/lang/Thread;
pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/lang/ThreadGroup;"]
        instance "<init>" "(Ljava/lang/String;)V" => |vm, a| {
            if a[1].is_null_ref() || !vm.instance_field_set(a[0].as_obj(), "name", a[1]) {
                return Err(npe(vm));
            }
            Ok(JValue::Null)
        };
        instance "getName" "()Ljava/lang/String;" => |vm, a| vm.instance_field(a[0].as_obj(), "name").ok_or_else(|| npe(vm));
    ["Ljava/lang/Thread;"]
        instance "getThreadGroup" "()Ljava/lang/ThreadGroup;" => |vm, a| {
            require_payload!(vm, a[0] => Native::Thread { group, .. });
            Ok(*group)
        };
        instance "<init>" "()V" => thread_init;
        instance "<init>" "(Ljava/lang/ThreadGroup;Ljava/lang/Runnable;Ljava/lang/String;J)V" => thread_init_with_group;
        instance "setPriority" "(I)V" => thread_set_priority;
        instance "getPriority" "()I" => thread_get_priority;
        instance "<init>" "(Ljava/lang/Runnable;)V" => thread_init;
        instance "<init>" "(Ljava/lang/String;)V" => thread_init;
        instance "<init>" "(Ljava/lang/Runnable;Ljava/lang/String;)V" => thread_init;
        static "currentThread" "()Ljava/lang/Thread;" => thread_current;
        instance "start" "()V" => rooted_native!(thread_start);
        instance "run" "()V" => rooted_native!(thread_run);
        static "yield" "()V" => |_vm, _args| {
            std::thread::yield_now();
            Ok(JValue::Null)
        };
        instance "interrupt" "()V" => thread_interrupt;
        static "interrupted" "()Z" => thread_interrupted;
        static "sleep" ["(J)V", "(JI)V"] => thread_sleep;
        instance "setName" "(Ljava/lang/String;)V" => thread_set_name;
        instance "setDaemon" "(Z)V" => thread_set_daemon;
        instance "join" "()V" => rooted_native!(thread_join);
        instance "getName" "()Ljava/lang/String;" => thread_get_name;
        instance "getId" "()J" => |_, _| Ok(JValue::Long(1));
        instance "isAlive" "()Z" => thread_is_alive;
        instance "isDaemon" "()Z" => thread_is_daemon;
        instance "isInterrupted" "()Z" => thread_is_interrupted;
        instance "getStackTrace" "()[Ljava/lang/StackTraceElement;" => crate::vm::native::throwable_get_stack_trace;
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Context, SandboxOptions};

    #[test]
    fn registration_can_join_daemons_without_draining_background_work() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let class = vm.ensure_class_by_desc("Ljava/lang/Thread;").unwrap();
        let joined = JValue::Obj(vm.alloc_instance(class).unwrap());
        let detached = JValue::Obj(vm.alloc_instance(class).unwrap());
        vm.register_plugin(|vm| {
            for thread in [joined, detached] {
                thread_set_daemon(vm, &[thread, JValue::Int(1)]).unwrap();
                thread_set_priority(vm, &[thread, JValue::Int(1)]).unwrap();
                thread_start(vm, &[thread]).unwrap();
                assert_eq!(thread_is_alive(vm, &[thread]).unwrap(), JValue::Int(1));
            }
            thread_join(vm, &[joined]).unwrap();
            assert_eq!(thread_is_alive(vm, &[joined]).unwrap(), JValue::Int(0));
        });
        assert_eq!(
            thread_is_alive(&mut vm, &[detached]).unwrap(),
            JValue::Int(0)
        );
        assert!(thread_start(&mut vm, &[detached]).is_err());
    }

    #[test]
    fn thread_properties_are_stateful_and_static_methods_are_static() {
        let data = crate::test_fixture();
        let mut ctx = Context::new_with(&data, SandboxOptions::allow_all()).unwrap();
        let vm = ctx.vm();
        let thread = alloc(
            vm,
            "Ljava/lang/Thread;",
            Native::Thread {
                name: "old".into(),
                priority: 5,
                daemon: false,
                alive: false,
                interrupted: false,
                started: false,
                pending: false,
                kotlin_block: false,
                group: JValue::Null,
                runnable: JValue::Null,
            },
        )
        .unwrap();
        let name = vm.alloc_string("worker");
        thread_set_name(vm, &[thread, name]).unwrap();
        thread_set_priority(vm, &[thread, JValue::Int(1)]).unwrap();
        assert_eq!(thread_get_priority(vm, &[thread]).unwrap(), JValue::Int(1));
        thread_set_daemon(vm, &[thread, JValue::Int(1)]).unwrap();
        thread_interrupt(vm, &[thread]).unwrap();
        let got_name = thread_get_name(vm, &[thread]).unwrap();
        assert_eq!(jstr(vm, got_name).unwrap(), "worker");
        assert_eq!(thread_is_daemon(vm, &[thread]).unwrap(), JValue::Int(1));
        assert_eq!(
            thread_is_interrupted(vm, &[thread]).unwrap(),
            JValue::Int(1)
        );

        for method in ["sleep", "yield"] {
            assert!(TABLE
                .iter()
                .filter(|e| e.name == method)
                .all(|e| !e.instance));
        }
    }
}
