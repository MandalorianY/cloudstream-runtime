//! ArrayDeque adapters over guest list storage.

use super::*;

pub(in super::super) fn arraydeque_init(vm: &mut Vm, args: &[JValue]) -> R {
    let items = if args.len() > 1 && !args[1].is_null() {
        coll_elems(vm, args[1]).unwrap_or_default()
    } else {
        Vec::new()
    };
    let JValue::Obj(id) = args[0] else {
        return Err(npe(vm));
    };
    vm.arena.objects[id as usize].native = Some(Native::ArrayDeque(items));
    Ok(JValue::Null)
}
pub(in super::super) fn arraydeque_set(vm: &mut Vm, args: &[JValue]) -> R {
    let i = int_of(vm, args[1]);
    let value = args[2];
    require_payload!(mut vm, args[0] => Native::ArrayDeque(items));
    match items.get_mut(i as usize) {
        Some(slot) => {
            let old = *slot;
            *slot = value;
            Ok(old)
        }
        None => Err(ioobe(vm, i)),
    }
}
pub(super) fn arraydeque_get(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::ArrayDeque(items));
    let index = int_of(vm, args[1]);
    items
        .get(index as usize)
        .copied()
        .ok_or_else(|| ioobe(vm, index))
}

pub(super) fn arraydeque_iterator(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::ArrayDeque(_));
    let list = args[0].as_obj();
    alloc(
        vm,
        "Ljava/util/Iterator;",
        Native::Iter(IterKind::List { list, idx: 0 }),
    )
}

pub(super) fn remove_last(vm: &mut Vm, list: JValue, nullable: bool) -> R {
    match collection_len(vm, list)? {
        0 if nullable => Ok(JValue::Null),
        0 => Err(no_such_elem(vm)),
        len => list_remove_at(vm, &[list, JValue::Int((len - 1) as i32)]),
    }
}
