//! java.util.concurrent.locks.Condition host shims.

use crate::vm::native::*;

/// Native methods for Ljava/util/concurrent/locks/Condition;
pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/util/concurrent/locks/Condition;"]
        instance "awaitNanos" "(J)J" => condition_await_nanos;
        instance "await" "()V" => condition_await;
        instance "signal" "()V" => condition_signal;
        instance "signalAll" "()V" => condition_signal_all;
};
