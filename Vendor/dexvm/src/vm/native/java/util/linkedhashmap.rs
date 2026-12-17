//! java.util.LinkedHashMap host shims.

use crate::vm::native::*;

// LinkedHashMap shares the map_* impls with HashMap (see hashmap.rs).

pub(crate) const TABLE: &[NativeEntry] =
    super::hashmap::hash_map_table!("Ljava/util/LinkedHashMap;", ordered = "(IFZ)V");
