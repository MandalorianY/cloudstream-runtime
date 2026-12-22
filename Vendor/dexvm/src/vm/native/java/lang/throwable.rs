//! java.lang.Throwable host shims.

use crate::vm::native::*;

// java.lang.Throwable and subclasses
// ---------------------------------------------------------------------------

pub(crate) fn throwable_message_of(vm: &Vm, v: JValue) -> Option<String> {
    match payload(vm, v) {
        Some(Native::Throwable { message, .. }) => message.clone(),
        _ => None,
    }
}

pub(crate) fn tinit0(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::Throwable { message, cause, .. });
    *message = None;
    *cause = JValue::Null;
    Ok(JValue::Null)
}

fn assertion_detail(vm: &mut Vm, args: &[JValue]) -> R {
    let detail = args[1];
    let cause = if matches!(payload(vm, detail), Some(Native::Throwable { .. })) {
        detail
    } else {
        JValue::Null
    };
    let message = if detail.is_null_ref() {
        "null".to_owned()
    } else {
        to_string_of(vm, detail)?
    };
    let text = new_str(vm, &message);
    tinit_str_cause(vm, &[args[0], text, cause])
}

#[test]
fn assertion_detail_keeps_a_throwable_cause_and_stringifies_null() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let class = vm
        .ensure_class_by_desc("Ljava/lang/AssertionError;")
        .unwrap();
    let error = JValue::Obj(vm.alloc_with_payload(class, None));
    assertion_detail(&mut vm, &[error, JValue::Null]).unwrap();
    let message = throwable_get_message(&mut vm, &[error]).unwrap();
    assert_eq!(jstr(&mut vm, message).unwrap(), "null");
    let cause = JValue::Obj(vm.throwable_of("Ljava/lang/IllegalArgumentException;", "detail"));
    assertion_detail(&mut vm, &[error, cause]).unwrap();
    assert_eq!(throwable_get_cause(&mut vm, &[error]).unwrap(), cause);
}

pub(crate) fn tinit_str(vm: &mut Vm, args: &[JValue]) -> R {
    let msg = jstr(vm, args[1])?;
    require_payload!(mut vm, args[0] => Native::Throwable { message, cause, .. });
    *message = Some(msg);
    *cause = JValue::Null;
    Ok(JValue::Null)
}

pub(crate) fn tinit_str_cause(vm: &mut Vm, args: &[JValue]) -> R {
    let msg = jstr(vm, args[1])?;
    let cause = args[2];
    require_payload!(mut vm, args[0] => Native::Throwable { message, cause: c, .. });
    *message = Some(msg);
    *c = cause;
    Ok(JValue::Null)
}

pub(crate) fn tinit_index(vm: &mut Vm, args: &[JValue]) -> R {
    let index = int_of(vm, args[1]);
    require_payload!(mut vm, args[0] => Native::Throwable { message, cause, .. });
    *message = Some(format!("String index out of range: {index}"));
    *cause = JValue::Null;
    Ok(JValue::Null)
}

pub(crate) fn tinit_cause(vm: &mut Vm, args: &[JValue]) -> R {
    let cause = args[1];
    require_payload!(mut vm, args[0] => Native::Throwable { message, cause: c, .. });
    *message = None;
    *c = cause;
    Ok(JValue::Null)
}

pub(crate) fn throwable_get_message(vm: &mut Vm, args: &[JValue]) -> R {
    match throwable_message_of(vm, args[0]) {
        Some(m) => Ok(new_str(vm, &m)),
        None => Ok(JValue::Null),
    }
}

pub(crate) fn throwable_get_cause(vm: &mut Vm, args: &[JValue]) -> R {
    let cause = match payload(vm, args[0]) {
        Some(Native::Throwable { cause, .. }) => *cause,
        _ => JValue::Null,
    };
    Ok(cause)
}

pub(crate) fn throwable_init_cause(vm: &mut Vm, args: &[JValue]) -> R {
    let cause = args[1];
    require_payload!(mut vm, args[0] => Native::Throwable { cause: c, .. });
    *c = cause;
    Ok(args[0])
}

pub(crate) fn throwable_to_string(vm: &mut Vm, args: &[JValue]) -> R {
    let recv = args[0].as_obj();
    let class = obj_class(vm, recv);
    let desc = vm.str_of(vm.classes[class as usize].descriptor);
    let name = simple_name_of(desc);
    match throwable_message_of(vm, args[0]) {
        Some(m) if !m.is_empty() => Ok(new_str(vm, &format!("{name}: {m}"))),
        _ => Ok(new_str(vm, &name)),
    }
}

pub(crate) fn throwable_print_stack_trace(vm: &mut Vm, args: &[JValue]) -> R {
    let recv = args[0].as_obj();
    let class = obj_class(vm, recv);
    let desc = vm.str_of(vm.classes[class as usize].descriptor);
    let name = simple_name_of(desc);
    match throwable_message_of(vm, args[0]) {
        Some(m) if !m.is_empty() => vm.write_out(&format!("{name}: {m}\n")),
        _ => vm.write_out(&format!("{name}\n")),
    }
    Ok(JValue::Null)
}

pub(crate) fn throwable_fill_in_stack_trace(vm: &mut Vm, args: &[JValue]) -> R {
    let snapshot = vm.guest_trace();
    require_payload!(mut vm, args[0] => Native::Throwable { trace, .. });
    *trace = snapshot;
    Ok(args[0])
}

pub(crate) fn throwable_get_stack_trace(vm: &mut Vm, args: &[JValue]) -> R {
    let snapshot = match payload(vm, args[0]) {
        Some(Native::Throwable { trace, .. }) => trace.clone(),
        Some(Native::Thread { alive: true, .. })
            if vm
                .java_threads
                .last()
                .is_none_or(|thread| thread.object == args[0].as_obj()) =>
        {
            vm.guest_trace()
        }
        _ => return alloc_empty_arr(vm, "Ljava/lang/StackTraceElement;"),
    };
    let mut entries = Vec::with_capacity(snapshot.len());
    for &(class, slot, pc) in snapshot.iter() {
        entries.push(alloc(
            vm,
            "Ljava/lang/StackTraceElement;",
            Native::TraceElement(class, slot, pc),
        )?);
    }
    object_array(vm, "Ljava/lang/StackTraceElement;", entries)
}

fn trace_method(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::TraceElement(class, slot, _));
    let name = vm.classes[*class as usize].methods[*slot as usize].name;
    Ok(new_str(vm, &vm.str_of(name).to_owned()))
}

fn trace_file(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::TraceElement(class, _, _));
    let descriptor = vm.str_of(vm.classes[*class as usize].descriptor);
    let Some(file) = vm.class_source_file(descriptor).map(str::to_owned) else {
        return Ok(JValue::Null);
    };
    Ok(new_str(vm, &file))
}

fn trace_line(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::TraceElement(class, slot, pc));
    let code = &vm.classes[*class as usize].methods[*slot as usize].code;
    Ok(JValue::Int(
        code.as_ref()
            .and_then(|code| code.source_line(*pc))
            .unwrap_or(-1),
    ))
}

// ---------------------------------------------------------------------------

/// Native methods for Ljava/lang/Throwable;

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/lang/AssertionError;"] instance "<init>" "(Ljava/lang/Object;)V" => rooted_native!(assertion_detail);
    ["Ljava/time/DateTimeException;"]
        instance "<init>" "(Ljava/lang/String;)V" => tinit_str;
        instance "<init>" "(Ljava/lang/String;Ljava/lang/Throwable;)V" => tinit_str_cause;
    ["Ljava/lang/StackTraceElement;"]
        instance "getClassName" "()Ljava/lang/String;" => |vm, args| {
            require_payload!(vm, args[0] => Native::TraceElement(class, _, _));
            let name = super::class::desc_to_java_name(&vm.class_desc_str(*class));
            Ok(new_str(vm, &name))
        };
        instance "getMethodName" "()Ljava/lang/String;" => trace_method;
        instance "getFileName" "()Ljava/lang/String;" => trace_file;
        instance "getLineNumber" "()I" => trace_line;
    ["Ljava/io/EOFException;"]
        instance "<init>" "()V" => tinit0;
        instance "<init>" "(Ljava/lang/String;)V" => tinit_str;
    ["Ljava/io/InterruptedIOException;"] instance "<init>" "(Ljava/lang/String;)V" => tinit_str;
    ["Ljava/net/SocketTimeoutException;"] instance "<init>" "(Ljava/lang/String;)V" => tinit_str;
    ["Ljava/lang/StringIndexOutOfBoundsException;"] instance "<init>" "(I)V" => tinit_index;
    ["Ljava/lang/Throwable;"]
        instance "getMessage" "()Ljava/lang/String;" => throwable_get_message;
        instance "getLocalizedMessage" "()Ljava/lang/String;" => throwable_get_message;
        instance "getCause" "()Ljava/lang/Throwable;" => throwable_get_cause;
        instance "initCause" "(Ljava/lang/Throwable;)Ljava/lang/Throwable;" => throwable_init_cause;
        instance "toString" "()Ljava/lang/String;" => throwable_to_string;
        instance "printStackTrace" "()V" => throwable_print_stack_trace;
        instance "printStackTrace" "(Ljava/io/PrintStream;)V" => return_void;
        instance "fillInStackTrace" "()Ljava/lang/Throwable;" => throwable_fill_in_stack_trace;
        instance "addSuppressed" "(Ljava/lang/Throwable;)V" => return_void;
        instance "getSuppressed" "()[Ljava/lang/Throwable;" => |vm, _| alloc_empty_arr(vm, "Ljava/lang/Throwable;");
        instance "getStackTrace" "()[Ljava/lang/StackTraceElement;" => throwable_get_stack_trace;
};
