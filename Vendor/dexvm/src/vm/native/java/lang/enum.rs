//! java.lang.Enum host shims.

use crate::vm::native::*;

pub(crate) fn enum_init(vm: &mut Vm, args: &[JValue]) -> R {
    let name = jstr(vm, args[1])?;
    let ordinal = int_of(vm, args[2]);
    require_payload!(mut vm, args[0] => n);
    match n {
        Native::Enum {
            name: dst,
            ordinal: o,
        } => {
            *dst = name;
            *o = ordinal;
        }
        _ => return Err(npe(vm)),
    }
    Ok(JValue::Null)
}

pub(crate) fn enum_name(vm: &mut Vm, args: &[JValue]) -> R {
    let name = require_payload!(vm, args[0] => Native::Enum { name, .. } => name.clone());
    Ok(new_str(vm, &name))
}

pub(crate) fn enum_compare_to(vm: &mut Vm, args: &[JValue]) -> R {
    let a = require_payload!(vm, args[0] => Native::Enum { ordinal, .. } => *ordinal);
    let b = require_payload!(vm, args[1] => Native::Enum { ordinal, .. } => *ordinal);
    Ok(JValue::Int(a.cmp(&b) as i32))
}

fn enum_value_of(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::ClassObj(ClassOrPrim::Class(class)));
    let class = *class;
    let wanted = jstr(vm, args[1])?;
    vm.ensure_class_initialized(class).map_err(nat_fatal)?;
    let statics = vm.classes[class as usize].statics.clone();
    for value in statics {
        if let Some(Native::Enum { name, .. }) = payload(vm, value) {
            if name == &wanted && obj_class(vm, value.as_obj()) == class {
                return Ok(value);
            }
        }
    }
    Err(iae(
        vm,
        format!("No enum constant {}.{wanted}", vm.class_desc_str(class)),
    ))
}

// ---------------------------------------------------------------------------

/// Native methods for Ljava/lang/Enum;
pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/lang/Enum;"]
        static "valueOf" "(Ljava/lang/Class;Ljava/lang/String;)Ljava/lang/Enum;" => enum_value_of;
        instance "<init>" "(Ljava/lang/String;I)V" => enum_init;
        instance "name" "()Ljava/lang/String;" => enum_name;
        instance "ordinal" "()I" => getter!(Enum { ordinal, .. } => JValue::Int(*ordinal));
        instance "toString" "()Ljava/lang/String;" => enum_name;
        instance "compareTo" ["(Ljava/lang/Enum;)I", "(Ljava/lang/Object;)I"] => enum_compare_to;
};
