//! Coroutine context lookup, scope setup, and composition.

use super::*;

pub(crate) fn coroutine_current_context(vm: &mut Vm, args: &[JValue]) -> R {
    if let Some(receiver) = args.first() {
        if let Some(Native::CoroutineScope { context }) = payload(vm, *receiver) {
            return Ok(*context);
        }
    }
    if let Some(context) = vm.execution.coroutine_context {
        return Ok(context);
    }
    empty_context(vm)
}

fn empty_context(vm: &mut Vm) -> R {
    let class = vm.intern("Lkotlin/coroutines/EmptyCoroutineContext;");
    let name = vm.intern("INSTANCE");
    vm.static_field_get(crate::vm::FieldRef {
        class_desc: class,
        name,
        ty: class,
    })
    .map_err(nat_fatal)
}

pub(crate) fn lazy_job_key(vm: &mut Vm) -> JValue {
    vm.alloc_native("Lkotlinx/coroutines/Job$Key;", Native::Opaque)
        .unwrap_or(JValue::Null)
}

pub(crate) fn context_job_or_null(vm: &mut Vm, context: JValue) -> R {
    let job = vm
        .ensure_class_by_desc("Lkotlinx/coroutines/Job;")
        .map_err(nat_fatal)?;
    for element in context_elements(vm, context).into_iter().rev() {
        if let Some(class) = vm.object_class(element) {
            if vm.is_assignable(class, job).map_err(nat_fatal)? {
                return Ok(element);
            }
        }
    }
    Ok(JValue::Null)
}

pub(super) fn context_job(vm: &mut Vm, args: &[JValue]) -> R {
    let job = context_job_or_null(vm, args[0])?;
    if job.is_null_ref() {
        return Err(NatErr::Throw(
            vm.err_ise("Current context does not contain a Job"),
        ));
    }
    Ok(job)
}
pub(super) fn scope_job(vm: &mut Vm, receiver: JValue) -> R {
    let context = match payload(vm, receiver) {
        Some(Native::CoroutineScope { context }) => *context,
        _ => receiver,
    };
    context_job_or_null(vm, context)
}

pub(crate) fn coroutine_ensure_active(vm: &mut Vm, args: &[JValue]) -> R {
    vm.check_coroutine_deadlines()?;
    let job = scope_job(vm, args[0])?;
    if let Some(Native::Deferred {
        error: JValue::Obj(cause),
        ..
    }) = payload(vm, job)
    {
        return Err(NatErr::Throw(*cause));
    }
    Ok(JValue::Null)
}

pub(crate) fn coroutine_scope_create(vm: &mut Vm, args: &[JValue]) -> R {
    alloc(
        vm,
        "Lkotlinx/coroutines/CoroutineScope;",
        Native::CoroutineScope { context: args[0] },
    )
}
impl Vm {
    /// Build a scope that owns its jobs and can be cancelled by its host lifecycle.
    pub fn create_owned_coroutine_scope(&mut self, context: JValue) -> R {
        let job = if context_job_or_null(self, context)?.is_null_ref() {
            alloc(
                self,
                "Lkotlinx/coroutines/CompletableJob;",
                Native::pending_job(None),
            )?
        } else {
            let cause = JValue::Obj(self.err_iae("A composition scope cannot accept a parent job"));
            alloc(
                self,
                "Lkotlinx/coroutines/CompletableJob;",
                Native::completed_job(JValue::Null, cause),
            )?
        };
        let context = context_plus(self, &[context, job])?;
        coroutine_scope_create(self, &[context])
    }
}
pub(crate) fn coroutines_dispatchers_io(vm: &mut Vm, _args: &[JValue]) -> R {
    opaque_object(vm, "Lkotlinx/coroutines/CoroutineDispatcher;")
}
pub(crate) fn coroutines_run_blocking(vm: &mut Vm, args: &[JValue]) -> R {
    let scope = opaque_object(vm, "Lkotlinx/coroutines/CoroutineScope;")?;
    inv_virt(
        vm,
        args[1],
        "invoke",
        "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
        &[scope, JValue::Null],
    )
}
fn context_elements(vm: &Vm, value: JValue) -> Vec<JValue> {
    if vm
        .object_class(value)
        .is_some_and(|class| vm.class_desc_str(class) == "kotlin.coroutines.EmptyCoroutineContext")
    {
        return Vec::new();
    }
    match payload(vm, value) {
        Some(Native::CoroutineContext(values)) => values.clone(),
        _ => vec![value],
    }
}

pub(super) fn context_element_init(vm: &mut Vm, args: &[JValue]) -> R {
    let JValue::Obj(receiver) = args[0] else {
        return Err(npe(vm));
    };
    vm.arena.objects[receiver as usize].native =
        Some(Native::CoroutineContextElement { key: args[1] });
    Ok(JValue::Null)
}

fn context_element_key(vm: &Vm, element: JValue) -> Option<JValue> {
    match payload(vm, element) {
        Some(Native::CoroutineContextElement { key }) => Some(*key),
        _ => None,
    }
}

pub(super) fn context_get(vm: &mut Vm, args: &[JValue]) -> R {
    for element in context_elements(vm, args[0]).into_iter().rev() {
        if let Some(key) = context_element_key(vm, element) {
            if java_equals(vm, key, args[1])? {
                return Ok(element);
            }
        }
    }
    Ok(JValue::Null)
}

/// Composition retains context elements instead of discarding SupervisorJob/dispatcher.
pub(super) fn context_plus(vm: &mut Vm, args: &[JValue]) -> R {
    fn role(vm: &Vm, value: JValue) -> String {
        let JValue::Obj(id) = value else {
            return String::new();
        };
        let class = vm.arena.objects[id as usize].class;
        let descriptor = vm.class_desc_str(class);
        match descriptor.as_str() {
            "Lkotlinx/coroutines/CompletableJob;" | "Lkotlinx/coroutines/Job;" => "job".into(),
            "Lkotlinx/coroutines/MainCoroutineDispatcher;"
            | "Lkotlinx/coroutines/CoroutineDispatcher;" => "dispatcher".into(),
            _ => descriptor.into(),
        }
    }
    let mut values = context_elements(vm, args[0]);
    for value in context_elements(vm, args[1]) {
        if let Some(key) = context_element_key(vm, value) {
            if let Some(index) = values
                .iter()
                .position(|old| context_element_key(vm, *old) == Some(key))
            {
                values.remove(index);
            }
        } else {
            let role_key = role(vm, value);
            values.retain(|old| {
                context_element_key(vm, *old).is_some() || role(vm, *old) != role_key
            });
        }
        values.push(value);
    }
    if values.len() > 64 {
        return Err(iae(vm, "coroutine context limit"));
    }
    alloc(
        vm,
        "Lkotlin/coroutines/CoroutineContext;",
        Native::CoroutineContext(values),
    )
}
