//! java.beans host shims: change-notification types used by headless UI glue.
//!
//! The runtime never owns a live bean graph, so events carry no listeners and
//! notification is observably a no-op rather than an error.
use crate::vm::native::*;

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/beans/PropertyChangeEvent;"]
        instance "<init>" "(Ljava/lang/Object;Ljava/lang/String;Ljava/lang/Object;Ljava/lang/Object;)V" => return_void;
    ["Ljava/beans/PropertyChangeListener;"] instance "propertyChange" "(Ljava/beans/PropertyChangeEvent;)V" => return_void;
};
