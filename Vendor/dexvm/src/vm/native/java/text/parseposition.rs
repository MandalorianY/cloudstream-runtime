//! java.text.ParsePosition host shims.

use crate::vm::native::*;

pub(crate) fn parse_position_init(vm: &mut Vm, args: &[JValue]) -> R {
    let idx = int_of(vm, args[1]);
    require_payload!(mut vm, args[0] => Native::ParsePosition(dst));
    *dst = idx;
    Ok(JValue::Null)
}

pub(crate) fn parse_position_set_index(vm: &mut Vm, args: &[JValue]) -> R {
    let idx = int_of(vm, args[1]);
    require_payload!(mut vm, args[0] => Native::ParsePosition(dst));
    *dst = idx;
    Ok(JValue::Null)
}

/// Native methods for Ljava/text/ParsePosition;
pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/text/ParsePosition;"]
        instance "<init>" "(I)V" => parse_position_init;
        instance "getIndex" "()I" => getter!(ParsePosition(i) => JValue::Int(*i));
        instance "setIndex" "(I)V" => parse_position_set_index;
};
