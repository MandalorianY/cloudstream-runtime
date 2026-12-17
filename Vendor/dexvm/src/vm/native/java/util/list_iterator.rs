//! java.util.ListIterator host shims.

use crate::vm::native::*;

// ListIterator shares the iter_* impls with Iterator (see iterator.rs).

fn has_previous(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Iter(IterKind::List { idx, .. }));
    Ok(JValue::Int(i32::from(*idx > 0)))
}
fn previous(vm: &mut Vm, args: &[JValue]) -> R {
    let (list, index) = match payload(vm, args[0]) {
        Some(Native::Iter(IterKind::List { list, idx })) => (*list, *idx),
        _ => return Err(npe(vm)),
    };
    let index = index.checked_sub(1).ok_or_else(|| no_such_elem(vm))?;
    let item = match payload(vm, JValue::Obj(list)) {
        Some(Native::List(items)) => items.get(index).copied().ok_or_else(|| no_such_elem(vm))?,
        _ => return Err(npe(vm)),
    };
    if let Some(Native::Iter(IterKind::List { idx, .. })) = payload_mut(vm, args[0]) {
        *idx = index;
    }
    Ok(item)
}

/// Native methods for Ljava/util/ListIterator;
pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/util/ListIterator;"]
        instance "nextIndex" "()I" => getter!(Iter(IterKind::List { idx, .. }) => JValue::Int(*idx as i32));
        instance "hasPrevious" "()Z" => has_previous;
        instance "previous" "()Ljava/lang/Object;" => previous;
        instance "hasNext" "()Z" => iter_has_next;
        instance "next" "()Ljava/lang/Object;" => iter_next;
        instance "remove" "()V" => iter_remove;
};
