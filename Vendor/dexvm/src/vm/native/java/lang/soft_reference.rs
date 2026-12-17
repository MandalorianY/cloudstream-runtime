//! The bounded helper clears softly reachable objects on collection. The
//! queue and the inherited Reference methods share the weak-handle state.
use super::super::reference::init;
use crate::vm::native::*;

const SOFT: &str = "Ljava/lang/ref/SoftReference;";
pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    [SOFT] instance "<init>" ["(Ljava/lang/Object;)V", "(Ljava/lang/Object;Ljava/lang/ref/ReferenceQueue;)V"] => init;
};
