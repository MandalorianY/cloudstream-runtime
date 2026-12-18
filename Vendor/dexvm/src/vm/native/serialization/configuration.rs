//! JsonBuilder options and annotation defaults.

use super::*;

/// `JsonBuilder.set*(...)` — builder configuration is not tracked.
pub(super) fn json_builder_set(_vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(JValue::Null)
}

pub(super) fn json_builder_lenient(vm: &mut Vm, args: &[JValue]) -> R {
    let enabled = args[1].as_int() != 0;
    require_payload!(mut vm, args[0] => Native::JsonWithModule { lenient, .. });
    *lenient = enabled;
    Ok(JValue::Null)
}
pub(super) fn json_builder_trailing(vm: &mut Vm, args: &[JValue]) -> R {
    let enabled = args[1].as_int() != 0;
    require_payload!(mut vm, args[0] => Native::JsonWithModule { trailing_comma, .. });
    *trailing_comma = enabled;
    Ok(JValue::Null)
}
/// Each builder inherits configuration without mutating the shared default Json.
pub(super) fn json_builder_default(vm: &mut Vm, args: &[JValue]) -> R {
    let state = if args[2].as_int() & 1 == 0 {
        match payload(vm, args[0]) {
            Some(Native::JsonWithModule {
                module,
                lenient,
                trailing_comma,
            }) => (*module, *lenient, *trailing_comma),
            _ => (JValue::Null, false, false),
        }
    } else {
        (JValue::Null, false, false)
    };
    let builder = alloc(
        vm,
        "Lkotlinx/serialization/json/JsonBuilder;",
        Native::JsonWithModule {
            module: state.0,
            lenient: state.1,
            trailing_comma: state.2,
        },
    )?;
    if args[2].as_int() & 2 == 0 {
        invoke_function1(vm, args[1], builder)?;
    }
    let Some(native @ Native::JsonWithModule { .. }) = payload(vm, builder).cloned() else {
        return Err(npe(vm));
    };
    alloc(vm, "Lkotlinx/serialization/json/Json;", native)
}

/// `ProtoNumber.number()` — protobuf field annotation; 0 by default.
pub(super) fn proto_number_number(_vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(JValue::Int(0))
}

/// `JsonClassDiscriminator.discriminator()` — kotlinx default discriminator.
pub(super) fn json_class_discriminator(vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(new_str(vm, "type"))
}
