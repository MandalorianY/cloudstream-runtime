//! java.io.PrintStream host shims.

use crate::vm::native::*;

pub(crate) fn ps_println(vm: &mut Vm, args: &[JValue]) -> R {
    let s = if args.len() > 1 {
        to_string_of(vm, args[1])?
    } else {
        String::new()
    };
    vm.write_out(&format!("{s}\n"));
    Ok(JValue::Null)
}

pub(crate) fn ps_print(vm: &mut Vm, args: &[JValue]) -> R {
    let s = to_string_of(vm, args[1])?;
    vm.write_out(&s);
    Ok(JValue::Null)
}

pub fn lazy_print_stream(vm: &mut Vm) -> JValue {
    let Ok(class) = vm.ensure_class_by_desc("Ljava/io/PrintStream;") else {
        return JValue::Null;
    };
    JValue::Obj(vm.arena.alloc(class, Vec::new(), Some(Native::PrintStream)))
}

// java.io.PrintStream.<init> (objects constructed by dex)
// ---------------------------------------------------------------------------

pub(crate) fn ps_init(vm: &mut Vm, args: &[JValue]) -> R {
    if payload_mut(vm, args[0]).is_none() {
        return Err(npe(vm));
    }
    Ok(JValue::Null)
}

// ---------------------------------------------------------------------------

/// Native methods for Ljava/io/PrintStream;
pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/io/PrintStream;"]
        instance "<init>" "(Ljava/io/OutputStream;)V" => ps_init;
        instance "println" [
            "()V", "(Ljava/lang/String;)V", "(I)V", "(J)V", "(Z)V", "(F)V", "(D)V", "(Ljava/lang/Object;)V",
        ] => ps_println;
        instance "println" "(C)V" => |vm, args| {
            let c = int_of(vm, args[1]) as u16;
            vm.write_out(&format!("{}\n", u16str(&[c])));
            Ok(JValue::Null)
        };
        instance "println" "([C)V" => |vm, args| {
            let s = require_payload!(vm, args[1] => Native::Array(ArrayData::Char(cs)) => u16str(cs));
            vm.write_out(&format!("{s}\n"));
            Ok(JValue::Null)
        };
        instance "print" ["(Ljava/lang/String;)V", "(I)V", "(J)V", "(Z)V", "(F)V", "(D)V", "(Ljava/lang/Object;)V"] => ps_print;
        instance "print" "(C)V" => |vm, args| {
            let c = int_of(vm, args[1]) as u16;
            vm.write_out(&u16str(&[c]));
            Ok(JValue::Null)
        };
        instance "flush" "()V" => return_void;
        instance "close" "()V" => return_void;
};
