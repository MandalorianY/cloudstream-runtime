//! java.util.Date host shims.

use crate::vm::native::*;

// java.util.Date
// ---------------------------------------------------------------------------

pub(crate) fn date_init(vm: &mut Vm, args: &[JValue]) -> R {
    let t = now_millis();
    require_payload!(mut vm, args[0] => Native::Date(dst));
    *dst = t;
    Ok(JValue::Null)
}

pub(crate) fn date_init_ms(vm: &mut Vm, args: &[JValue]) -> R {
    let t = long_of(vm, args[1]);
    require_payload!(mut vm, args[0] => Native::Date(dst));
    *dst = t;
    Ok(JValue::Null)
}

pub(crate) fn date_set_time(vm: &mut Vm, args: &[JValue]) -> R {
    let t = long_of(vm, args[1]);
    require_payload!(mut vm, args[0] => Native::Date(dst));
    *dst = t;
    Ok(JValue::Null)
}

pub(crate) fn date_millis(vm: &mut Vm, v: JValue) -> Result<i64, NatErr> {
    require_payload!(vm, v => Native::Date(t));
    Ok(*t)
}

pub(crate) fn date_equals(vm: &mut Vm, args: &[JValue]) -> R {
    let a = date_millis(vm, args[0])?;
    match payload(vm, args[1]) {
        Some(Native::Date(b)) => Ok(JValue::Int(i32::from(a == *b))),
        _ => Ok(JValue::Int(0)),
    }
}

/// Native methods for Ljava/util/Date;
pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/util/Date;"]
        instance "<init>" "()V" => date_init;
        instance "<init>" "(J)V" => date_init_ms;
        instance "getTime" "()J" => |vm, args| {
            require_payload!(vm, args[0] => Native::Date(t));
            let t = *t;
            Ok(JValue::Long(t))
        };
        instance "setTime" "(J)V" => date_set_time;
        instance "toString" "()Ljava/lang/String;" => |vm, args| {
            let t = date_millis(vm, args[0])?;
            Ok(new_str(vm, &format!("java.util.Date({t})")))
        };
        instance "after" "(Ljava/util/Date;)Z" => |vm, args| {
            let a = date_millis(vm, args[0])?;
            let b = date_millis(vm, args[1])?;
            Ok(JValue::Int(i32::from(a > b)))
        };
        instance "before" "(Ljava/util/Date;)Z" => |vm, args| {
            let a = date_millis(vm, args[0])?;
            let b = date_millis(vm, args[1])?;
            Ok(JValue::Int(i32::from(a < b)))
        };
        instance "equals" "(Ljava/lang/Object;)Z" => date_equals;
        instance "compareTo" ["(Ljava/util/Date;)I", "(Ljava/lang/Object;)I"] => |vm, args| {
            let a = date_millis(vm, args[0])?;
            let b = date_millis(vm, args[1])?;
            Ok(JValue::Int(a.cmp(&b) as i32))
        };
};
