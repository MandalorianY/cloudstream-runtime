use crate::vm::native::*;

pub(crate) fn latch_init(vm: &mut Vm, args: &[JValue]) -> R {
    let count = int_of(vm, args[1]).max(0);
    require_payload!(mut vm, args[0] => Native::CountDownLatch(slot));
    *slot = count;
    Ok(JValue::Null)
}
pub(crate) fn semaphore_init(vm: &mut Vm, args: &[JValue]) -> R {
    let permits = int_of(vm, args[1]);
    require_payload!(mut vm, args[0] => Native::Semaphore(slot));
    *slot = permits;
    Ok(JValue::Null)
}
pub(crate) fn semaphore_release(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::Semaphore(slot));
    *slot += 1;
    Ok(JValue::Null)
}
pub(crate) fn semaphore_try_acquire(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::Semaphore(slot));
    if *slot > 0 {
        *slot -= 1;
        Ok(JValue::Int(1))
    } else {
        Ok(JValue::Int(0))
    }
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/util/concurrent/CountDownLatch;"]
        instance "<init>" "(I)V" => latch_init;
        instance "countDown" "()V" => |vm, args| {
            require_payload!(mut vm, args[0] => Native::CountDownLatch(slot));
            *slot = slot.saturating_sub(1);
            Ok(JValue::Null)
        };
        instance "getCount" "()J" => getter!(CountDownLatch(n) => JValue::Long(i64::from(*n)));
        instance "await" "(JLjava/util/concurrent/TimeUnit;)Z" => getter!(CountDownLatch(n) => JValue::Int(i32::from(*n == 0)));
    ["Ljava/util/concurrent/Semaphore;"]
        instance "<init>" "(I)V" => semaphore_init;
        instance "release" "()V" => semaphore_release;
        instance "tryAcquire" ["(JLjava/util/concurrent/TimeUnit;)Z", "()Z"] => semaphore_try_acquire;
};
