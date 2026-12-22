//! java.util.ArrayList host shims.

use crate::vm::native::*;

collection_storage!(List, LIST_SIZE, LIST_IS_EMPTY, list_clear);

pub(crate) fn list_init(vm: &mut Vm, args: &[JValue]) -> R {
    let items = if args.len() > 1 {
        match args[1] {
            JValue::Null => Vec::new(),
            JValue::Obj(_) => coll_elems(vm, args[1])?,
            _ => Vec::new(),
        }
    } else {
        Vec::new()
    };
    require_payload!(mut vm, args[0] => Native::List(dst));
    *dst = items;
    Ok(JValue::Null)
}

pub(crate) fn list_get(vm: &mut Vm, args: &[JValue]) -> R {
    let i = int_of(vm, args[1]);
    require_payload!(vm, args[0] => Native::List(items));
    match items.get(i as usize) {
        Some(v) => Ok(*v),
        None => Err(ioobe(vm, i)),
    }
}

pub(crate) fn list_set(vm: &mut Vm, args: &[JValue]) -> R {
    let i = int_of(vm, args[1]);
    let new_v = args[2];
    require_payload!(vm, args[0] => Native::List(items));
    let Some(_) = items.get(i as usize) else {
        return Err(ioobe(vm, i));
    };
    let old = items[i as usize];
    require_payload!(mut vm, args[0] => Native::List(dst));
    dst[i as usize] = new_v;
    Ok(old)
}

pub(crate) fn list_add(vm: &mut Vm, args: &[JValue]) -> R {
    let v = args[1];
    if vm.trace_enabled && matches!(v, crate::vm::value::JValue::Int(_)) {
        let len = match payload(vm, args[0]) {
            Some(Native::List(items)) => items.len(),
            _ => 0,
        };
        eprintln!("DEXTRACE list_add INT: list={:?} len={len}", args[0]);
    }
    require_payload!(mut vm, args[0] => Native::List(dst));
    dst.push(v);
    Ok(JValue::Int(1))
}

pub(crate) fn list_add_at(vm: &mut Vm, args: &[JValue]) -> R {
    let i = int_of(vm, args[1]);
    let v = args[2];
    require_payload!(mut vm, args[0] => Native::List(dst));
    if i < 0 || i as usize > dst.len() {
        return Err(ioobe(vm, i));
    }
    dst.insert(i as usize, v);
    Ok(JValue::Null)
}

pub(crate) fn list_remove_at(vm: &mut Vm, args: &[JValue]) -> R {
    let i = int_of(vm, args[1]);
    require_payload!(vm, args[0] => Native::List(items));
    let Some(&old) = items.get(i as usize) else {
        return Err(ioobe(vm, i));
    };
    require_payload!(mut vm, args[0] => Native::List(dst));
    dst.remove(i as usize);
    Ok(old)
}

pub(crate) fn list_remove_obj(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(index) = list_position(vm, args, false)? else {
        return Ok(JValue::Int(0));
    };
    require_payload!(mut vm, args[0] => Native::List(items));
    if index >= items.len() {
        return Err(iae(vm, "list changed during comparison"));
    }
    items.remove(index);
    Ok(JValue::Int(1))
}

fn list_position(vm: &mut Vm, args: &[JValue], reverse: bool) -> Result<Option<usize>, NatErr> {
    require_payload!(vm, args[0] => Native::List(items));
    find_equal(vm, items.clone(), args[1], reverse)
}

pub(crate) fn list_contains(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(JValue::Int(i32::from(
        list_position(vm, args, false)?.is_some(),
    )))
}

pub(crate) fn list_index_of(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(JValue::Int(
        list_position(vm, args, false)?.map_or(-1, |i| i as i32),
    ))
}

pub(crate) fn list_last_index_of(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(JValue::Int(
        list_position(vm, args, true)?.map_or(-1, |i| i as i32),
    ))
}

pub(crate) fn list_iterator(vm: &mut Vm, args: &[JValue]) -> R {
    let list = args[0].as_obj();
    alloc(
        vm,
        "Ljava/util/Iterator;",
        Native::Iter(IterKind::List { list, idx: 0 }),
    )
}

pub(crate) fn list_iterator_zero(vm: &mut Vm, args: &[JValue]) -> R {
    list_iterator_at(vm, &[args[0], JValue::Int(0)])
}

pub(crate) fn list_iterator_at(vm: &mut Vm, args: &[JValue]) -> R {
    let list = args[0].as_obj();
    let index = int_of(vm, args[1]);
    let length = require_payload!(vm, args[0] => Native::List(values) => values.len());
    if index < 0 || index as usize > length {
        return Err(ioobe(vm, index));
    }
    let idx = index as usize;
    alloc(
        vm,
        "Ljava/util/ListIterator;",
        Native::Iter(IterKind::List { list, idx }),
    )
}

pub(crate) fn list_sublist(vm: &mut Vm, args: &[JValue]) -> R {
    let from = int_of(vm, args[1]);
    let to = int_of(vm, args[2]);
    require_payload!(vm, args[0] => Native::List(items));
    if from < 0 || to < from || to as usize > items.len() {
        return Err(ioobe(vm, to));
    }
    let slice = items[from as usize..to as usize].to_vec();
    list_alloc(vm, slice)
}

pub(crate) fn list_to_array(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::List(items));
    let items = items.clone();
    let class = vm
        .ensure_class_by_desc("[Ljava/lang/Object;")
        .map_err(nat_fatal)?;
    Ok(JValue::Obj(vm.arena.alloc(
        class,
        Vec::new(),
        Some(Native::Array(ArrayData::Obj(items))),
    )))
}

pub(crate) fn list_to_array_typed(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::List(items));
    let items = items.clone();
    if let Some(Native::Array(ArrayData::Obj(dst))) = payload(vm, args[1]) {
        if dst.len() >= items.len() {
            let mut out = dst.clone();
            for (i, it) in items.iter().enumerate() {
                out[i] = *it;
            }
            if out.len() > items.len() {
                out[items.len()] = JValue::Null;
            }
            require_payload!(mut vm, args[1] => Native::Array(ArrayData::Obj(d)));
            *d = out;
            return Ok(args[1]);
        }
        let cls = vm.arena.objects[args[1].as_obj() as usize].class;
        return Ok(JValue::Obj(vm.arena.alloc(
            cls,
            Vec::new(),
            Some(Native::Array(ArrayData::Obj(items))),
        )));
    }
    list_to_array(vm, args)
}

pub(crate) fn list_add_all(vm: &mut Vm, args: &[JValue]) -> R {
    // List.addAll(int, Collection) takes the index first. Snapshot before
    // borrowing the receiver so addAll(this) also preserves the original order.
    let (at, source) = if args.len() > 2 {
        (Some(int_of(vm, args[1])), args[2])
    } else {
        (None, args[1])
    };
    if source.is_null_ref() {
        return Err(npe(vm));
    }
    let extra = coll_elems(vm, source)?;
    require_payload!(mut vm, args[0] => Native::List(dst));
    let index = match at {
        Some(i) if i < 0 || i as usize > dst.len() => return Err(ioobe(vm, i)),
        Some(i) => i as usize,
        None => dst.len(),
    };
    if extra.is_empty() {
        return Ok(JValue::Int(0));
    }
    dst.splice(index..index, extra);
    Ok(JValue::Int(1))
}

fn filter_membership(vm: &mut Vm, args: &[JValue], retain_matches: bool) -> Result<bool, NatErr> {
    let other = coll_elems(vm, args[1])?;
    require_payload!(vm, args[0] => Native::List(items));
    let (out, _) = filter_snapshot(vm, items.clone(), |vm, item| {
        Ok(contains_key_value(vm, &other, item)? == retain_matches)
    })?;
    require_payload!(mut vm, args[0] => Native::List(dst));
    let changed = dst.len() != out.len();
    *dst = out;
    Ok(changed)
}

pub(crate) fn list_remove_all(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(JValue::Int(i32::from(filter_membership(vm, args, false)?)))
}

pub(crate) fn list_retain_all(vm: &mut Vm, args: &[JValue]) -> R {
    filter_membership(vm, args, true)?;
    Ok(JValue::Null)
}

pub(crate) fn list_to_string(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::List(items));
    super::format_elements(vm, items.clone())
}

pub(crate) fn list_sort_cmp(vm: &mut Vm, args: &[JValue]) -> R {
    super::collections::sort_list(vm, args[0], super::collections::comparator(args[1]))
}

/// Native methods for Ljava/util/ArrayList;
pub(super) fn list_hash(vm: &mut Vm, args: &[JValue]) -> R {
    if vm.recursion_depth > 64 {
        return Err(iae(vm, "list hash nesting limit"));
    }
    let mut hash = 1i32;
    for value in coll_elems(vm, args[0])? {
        // A self-referential collection must not recurse on the native stack.
        if value == args[0] {
            return Err(iae(vm, "recursive list hash"));
        }
        hash = hash.wrapping_mul(31).wrapping_add(java_hash(vm, value));
    }
    Ok(JValue::Int(hash))
}

// Evaluate guest code without holding a borrow into the VM. Do not remove
// anything if a predicate throws. A boolean per element avoids copying the list.
fn filter_collection(
    vm: &mut Vm,
    receiver: JValue,
    mut test: impl FnMut(&mut Vm, JValue) -> R,
) -> R {
    let len = match payload(vm, receiver) {
        Some(
            Native::List(values)
            | Native::Set(values)
            | Native::PriorityQueue { items: values, .. },
        ) => values.len(),
        _ => return Err(uoe(vm, "removeIf on a collection view")),
    };
    let mut remove = Vec::with_capacity(len);
    for index in 0..len {
        let value = match payload(vm, receiver) {
            Some(
                Native::List(values)
                | Native::Set(values)
                | Native::PriorityQueue { items: values, .. },
            ) if values.len() == len => values[index],
            _ => return Err(concurrent_change(vm)),
        };
        remove.push(!test(vm, value)?.is_zero());
    }
    let Some(
        Native::List(values) | Native::Set(values) | Native::PriorityQueue { items: values, .. },
    ) = payload_mut(vm, receiver)
    else {
        return Err(concurrent_change(vm));
    };
    if values.len() != len {
        return Err(concurrent_change(vm));
    }
    let mut index = 0;
    values.retain(|_| {
        index += 1;
        !remove[index - 1]
    });
    Ok(JValue::Int((len != values.len()).into()))
}

fn concurrent_change(vm: &mut Vm) -> NatErr {
    guest_exception(
        vm,
        "Ljava/util/ConcurrentModificationException;",
        "collection changed during removeIf",
    )
}

pub(super) fn remove_if(vm: &mut Vm, args: &[JValue]) -> R {
    if args[1].is_null_ref() {
        return Err(npe(vm));
    }
    filter_collection(vm, args[0], |vm, value| {
        inv_virt(vm, args[1], "test", "(Ljava/lang/Object;)Z", &[value])
    })
}

#[test]
fn remove_if_preserves_order_and_does_not_commit_a_throwing_predicate() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let a = vm.alloc_string("a");
    let b = vm.alloc_string("b");
    let list = alloc(
        &mut vm,
        "Ljava/util/ArrayList;",
        Native::List(vec![a, b, a]),
    )
    .unwrap();
    assert!(filter_collection(&mut vm, list, |vm, v| {
        if v == b {
            Err(npe(vm))
        } else {
            Ok(JValue::Int(1))
        }
    })
    .is_err());
    assert!(matches!(payload(&vm, list), Some(Native::List(v)) if v == &[a,b,a]));
    let changed =
        filter_collection(&mut vm, list, |_, v| Ok(JValue::Int((v == a).into()))).unwrap();
    assert_eq!(changed, JValue::Int(1));
    assert!(matches!(payload(&vm, list), Some(Native::List(v)) if v == &[b]));
    let set = alloc(&mut vm, "Ljava/util/HashSet;", Native::Set(vec![a, b])).unwrap();
    assert_eq!(
        filter_collection(&mut vm, set, |_, _| Ok(JValue::Int(0))).unwrap(),
        JValue::Int(0)
    );
    assert!(vm
        .invoke_virtual_args(
            set,
            "removeIf",
            "(Ljava/util/function/Predicate;)Z",
            vec![JValue::Null]
        )
        .is_err());
}

// Constructors differ in null handling. Only indexed lists expose the bulk
// editing and range operations; CopyOnWriteArrayList has a smaller surface.
macro_rules! list_core {
    ($class:expr, $init:expr, $(capacity $capacity:literal)? $(hash $hash:ident)?) => {
        binding_table! { [$class]
            instance "<init>" "()V" => $init;
            $(instance "<init>" $capacity => $init;)?
            instance "<init>" "(Ljava/util/Collection;)V" => $init;
            $(instance "hashCode" "()I" => $hash;)?
            instance "size" "()I" => LIST_SIZE;
            instance "isEmpty" "()Z" => LIST_IS_EMPTY;
            instance "get" "(I)Ljava/lang/Object;" => list_get;
            instance "set" "(ILjava/lang/Object;)Ljava/lang/Object;" => list_set;
            instance "add" "(Ljava/lang/Object;)Z" => list_add;
            instance "add" "(ILjava/lang/Object;)V" => list_add_at;
            instance "remove" "(I)Ljava/lang/Object;" => list_remove_at;
            instance "remove" "(Ljava/lang/Object;)Z" => list_remove_obj;
            instance "clear" "()V" => list_clear;
            instance "contains" "(Ljava/lang/Object;)Z" => list_contains;
            instance "indexOf" "(Ljava/lang/Object;)I" => list_index_of;
        }
    };
}

macro_rules! list_bulk {
    ($class:expr, $iterator:expr, $($capacity:literal)?) => {
        binding_table! { [$class]
            instance "lastIndexOf" "(Ljava/lang/Object;)I" => list_last_index_of;
            instance "iterator" "()Ljava/util/Iterator;" => $iterator;
            instance "listIterator" "()Ljava/util/ListIterator;" => list_iterator_zero;
            instance "listIterator" "(I)Ljava/util/ListIterator;" => list_iterator_at;
            instance "subList" "(II)Ljava/util/List;" => list_sublist;
            $(instance "ensureCapacity" $capacity => return_void;)?
            instance "toArray" "()[Ljava/lang/Object;" => list_to_array;
            instance "toArray" "([Ljava/lang/Object;)[Ljava/lang/Object;" => list_to_array_typed;
            instance "addAll" "(Ljava/util/Collection;)Z" => list_add_all;
            instance "addAll" "(ILjava/util/Collection;)Z" => list_add_all;
            instance "removeAll" "(Ljava/util/Collection;)Z" => list_remove_all;
            instance "retainAll" "(Ljava/util/Collection;)Z" => list_retain_all;
            instance "toString" "()Ljava/lang/String;" => list_to_string;
            instance "sort" "(Ljava/util/Comparator;)V" => list_sort_cmp;
        }
    };
}
pub(super) use {list_bulk, list_core};

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/util/AbstractCollection;"] instance "removeIf" "(Ljava/util/function/Predicate;)Z" => rooted_native!(remove_if);
    ["Ljava/util/ArrayList;"] instance "hashCode" "()I" => list_hash;
    ["Ljava/util/AbstractCollection;"]
        instance "size" "()I" => LIST_SIZE;
        instance "isEmpty" "()Z" => LIST_IS_EMPTY;
    ["Ljava/util/AbstractList;"]
        instance "get" "(I)Ljava/lang/Object;" => list_get;
        instance "remove" "(I)Ljava/lang/Object;" => list_remove_at;
        instance "subList" "(II)Ljava/util/List;" => list_sublist;
    ["Ljava/util/AbstractCollection;"]
        instance "add" "(Ljava/lang/Object;)Z" => |vm, args| super::collection_dispatch(vm, args, list_add, set_add);
        instance "remove" "(Ljava/lang/Object;)Z" => |vm, args| super::collection_dispatch(vm, args, list_remove_obj, set_remove);
        instance "clear" "()V" => |vm, args| super::collection_dispatch(vm, args, list_clear, set_clear);
        instance "contains" "(Ljava/lang/Object;)Z" => |vm, args| super::collection_dispatch(vm, args, list_contains, set_contains);
        instance "containsAll" "(Ljava/util/Collection;)Z" => coll_generic_contains_all;
        instance "addAll" "(Ljava/util/Collection;)Z" => |vm, args| super::collection_dispatch(vm, args, list_add_all, set_add_all);
    ["Ljava/util/ArrayList;"]
        family list_core (capacity "(I)V") => list_init;
        family list_bulk ("(I)V") => list_iterator;
};

/// java.util.concurrent.CopyOnWriteArrayList: extends Object directly (not
/// ArrayList), so it needs its own entries even though they share the same
/// `Native::List`-backed implementations.
pub(crate) const COW_TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/util/concurrent/CopyOnWriteArrayList;"]
        family list_core () => list_init;
        instance "iterator" "()Ljava/util/Iterator;" => list_iterator;
        instance "toArray" "()[Ljava/lang/Object;" => list_to_array;
        instance "addAll" "(Ljava/util/Collection;)Z" => list_add_all;
        instance "toString" "()Ljava/lang/String;" => list_to_string;
};
