//! Lazy materializers for Kotlin singleton and companion fields.
use super::support::opaque_inst;
use crate::vm::native::*;

pub(crate) fn unit_instance(vm: &mut Vm) -> JValue {
    opaque_inst(vm, "Lkotlin/Unit;")
}

pub(crate) fn lazy_enum_value(vm: &mut Vm, class: &str, name: &str, ordinal: i32) -> JValue {
    alloc(
        vm,
        class,
        Native::Enum {
            name: name.into(),
            ordinal,
        },
    )
    .unwrap_or(JValue::Null)
}
