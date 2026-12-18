//! Select clause registration and await dispatch.

use super::*;

pub(super) fn register_clause(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[1] => Native::AwaitClause(job));
    let job = *job;
    require_payload!(mut vm, args[0] => Native::SelectClauses(clauses));
    clauses.push((job, args[2]));
    job_start(vm, &[job])?;
    Ok(JValue::Null)
}
pub(super) fn select_await(vm: &mut Vm, args: &[JValue]) -> R {
    loop {
        require_payload!(vm, args[0] => Native::SelectClauses(clauses));
        if let Some((job, block)) = clauses.iter().copied().find(|(job, _)| {
            matches!(
                payload(vm, *job),
                Some(Native::Deferred {
                    completed: true,
                    ..
                })
            )
        }) {
            let value = deferred_await(vm, &[job])?;
            return inv_virt(
                vm,
                block,
                "invoke",
                "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
                &[value, args[1]],
            );
        }
        if !scheduler::active(vm) {
            return Err(uoe(vm, "no ready select clause"));
        }
        scheduler::wait(vm)?;
    }
}
