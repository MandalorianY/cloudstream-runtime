//! java.util.concurrent.locks.ReentrantLock / Condition host shims.

use crate::vm::native::*;

pub(crate) fn reentrant_lock_init(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::ReentrantLock { locked });
    // Fairness controls waiter ordering; it must not make a new lock held.
    // This VM executes synchronously, so both constructors start unlocked.
    *locked = false;
    Ok(JValue::Null)
}

pub(crate) fn condition_await_nanos(_vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(JValue::Long(0))
}

pub(crate) fn condition_await(_vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(JValue::Null)
}

pub(crate) fn condition_signal(_vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(JValue::Null)
}

pub(crate) fn condition_signal_all(_vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(JValue::Null)
}

/// Native methods for Ljava/util/concurrent/locks/ReentrantLock;
pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/util/concurrent/locks/ReentrantLock;"]
        instance "<init>" ["()V", "(Z)V"] => reentrant_lock_init;
        instance "lock" "()V" => |vm, args| {
            require_payload!(mut vm, args[0] => Native::ReentrantLock { locked });
            *locked = true;
            Ok(JValue::Null)
        };
        instance "unlock" "()V" => |vm, args| {
            require_payload!(mut vm, args[0] => Native::ReentrantLock { locked });
            *locked = false;
            Ok(JValue::Null)
        };
        instance "newCondition" "()Ljava/util/concurrent/locks/Condition;" =>
            |vm, _args| opaque_object(vm, "Ljava/util/concurrent/locks/Condition;");
    // The VM runs one guest thread at a time, so stamped reads never race.
    ["Ljava/util/concurrent/locks/StampedLock;"]
        instance "<init>" "()V" => return_void;
        instance "readLock" "()J" => |_, _| Ok(JValue::Long(1));
        instance "writeLock" "()J" => |_, _| Ok(JValue::Long(1));
        instance "tryOptimisticRead" "()J" => |_, _| Ok(JValue::Long(1));
        instance "unlockRead" "(J)V" => return_void;
        instance "unlockWrite" "(J)V" => return_void;
        instance "unlock" "(J)V" => return_void;
        instance "validate" "(J)Z" => return_int::<1>;
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Context, SandboxOptions};

    #[test]
    fn both_constructors_start_unlocked() {
        let data = crate::test_fixture();
        let mut ctx = Context::new_with(&data, SandboxOptions::allow_all()).unwrap();
        let vm = ctx.vm();
        let lock = alloc(
            vm,
            "Ljava/util/concurrent/locks/ReentrantLock;",
            Native::ReentrantLock { locked: true },
        )
        .unwrap();
        reentrant_lock_init(vm, &[lock]).unwrap();
        assert!(matches!(
            payload(vm, lock),
            Some(Native::ReentrantLock { locked: false })
        ));
        reentrant_lock_init(vm, &[lock, JValue::Int(1)]).unwrap();
        assert!(matches!(
            payload(vm, lock),
            Some(Native::ReentrantLock { locked: false })
        ));
    }
}
