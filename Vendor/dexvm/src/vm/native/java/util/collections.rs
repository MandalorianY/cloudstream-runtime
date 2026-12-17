//! java.util.Collections host shims.

use crate::vm::native::*;

// ---------------------------------------------------------------------------
// java.util.Collections (all static)
// ---------------------------------------------------------------------------

pub(crate) fn collections_empty_list(vm: &mut Vm, _args: &[JValue]) -> R {
    alloc(vm, "Ljava/util/ArrayList;", Native::List(Vec::new()))
}

fn new_set_from_map(vm: &mut Vm, args: &[JValue]) -> R {
    let map = args[0];
    if inv_virt(vm, map, "isEmpty", "()Z", &[])?.is_zero() {
        return Err(iae(vm, "backing map must be empty"));
    }
    alloc(
        vm,
        "Ljava/util/Collections$SetFromMap;",
        Native::MapBackedSet(map),
    )
}

fn set_backing_map(vm: &mut Vm, set: JValue) -> Result<JValue, NatErr> {
    require_payload!(vm, set => Native::MapBackedSet(map));
    Ok(*map)
}

fn map_set_add(vm: &mut Vm, args: &[JValue]) -> R {
    let map = set_backing_map(vm, args[0])?;
    let value = box_value(vm, true)?;
    let previous = inv_virt(
        vm,
        map,
        "put",
        "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
        &[args[1], value],
    )?;
    Ok(JValue::Int(i32::from(previous.is_null_ref())))
}

fn map_set_remove(vm: &mut Vm, args: &[JValue]) -> R {
    let map = set_backing_map(vm, args[0])?;
    let previous = inv_virt(
        vm,
        map,
        "remove",
        "(Ljava/lang/Object;)Ljava/lang/Object;",
        &[args[1]],
    )?;
    Ok(JValue::Int(i32::from(!previous.is_null_ref())))
}

pub(crate) fn collections_singleton_map(vm: &mut Vm, args: &[JValue]) -> R {
    alloc(
        vm,
        "Ljava/util/HashMap;",
        Native::Map(vec![(args[0], args[1])]),
    )
}

pub(super) fn sort_list(
    vm: &mut Vm,
    receiver: JValue,
    compare: impl FnMut(&mut Vm, JValue, JValue) -> Result<Ordering, NatErr>,
) -> R {
    let list = JValue::Obj(receiver.as_obj());
    require_payload!(vm, list => Native::List(items));
    let mut sorted = items.clone();
    sort_snapshot(vm, &mut sorted, compare)?;
    require_payload!(mut vm, list => Native::List(dst));
    *dst = sorted;
    Ok(JValue::Null)
}

// Guest comparisons can re-enter the VM. Never borrow the receiver across a
// callback or publish a partially sorted result after a guest exception.
pub(crate) fn sort_snapshot(
    vm: &mut Vm,
    values: &mut [JValue],
    mut compare: impl FnMut(&mut Vm, JValue, JValue) -> Result<Ordering, NatErr>,
) -> Result<(), NatErr> {
    vm.retain_native_values(values);
    let mut error = None;
    values.sort_by(|a, b| {
        if error.is_some() {
            return Ordering::Equal;
        }
        compare(vm, *a, *b).unwrap_or_else(|err| {
            error = Some(err);
            Ordering::Equal
        })
    });
    error.map_or(Ok(()), Err)
}

pub(super) fn comparator(
    receiver: JValue,
) -> impl Fn(&mut Vm, JValue, JValue) -> Result<Ordering, NatErr> {
    move |vm, a, b| {
        let result = guest_compare(vm, receiver, a, b)?;
        Ok(match result {
            JValue::Int(value) => value.cmp(&0),
            _ => Ordering::Equal,
        })
    }
}

fn shuffle(vm: &mut Vm, args: &[JValue]) -> R {
    let list = args[0];
    let len = match payload(vm, list) {
        Some(Native::List(values)) => values.len(),
        _ if list.is_null_ref() => return Err(npe(vm)),
        _ => return Err(uoe(vm, "shuffle requires a mutable list")),
    };
    let random = match args.get(1) {
        Some(random) => *random,
        None => {
            let random = alloc(vm, "Ljava/util/Random;", Native::Random(0))?;
            super::random::random_init(vm, &[random])?;
            random
        }
    };
    for end in (2..=len).rev() {
        let index =
            inv_virt(vm, random, "nextInt", "(I)I", &[JValue::Int(end as i32)])?.as_int() as usize;
        // nextInt may be overridden by guest code and may suspend.
        require_payload!(mut vm, list => Native::List(values));
        if index >= end || values.len() < end {
            return Err(iae(vm, "invalid shuffle index or list size"));
        }
        values.swap(index, end - 1);
    }
    Ok(JValue::Null)
}

#[test]
fn shuffle_uses_the_supplied_java_random_in_place() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let list = list_alloc(&mut vm, (0..5).map(JValue::Int).collect()).unwrap();
    let random = alloc(&mut vm, "Ljava/util/Random;", Native::Random(0)).unwrap();
    super::random::random_init_seed(&mut vm, &[random, JValue::Long(42)]).unwrap();
    vm.invoke_static(
        "Ljava/util/Collections;",
        "shuffle",
        "(Ljava/util/List;Ljava/util/Random;)V",
        vec![list, random],
    )
    .unwrap();
    assert_eq!(
        coll_elems(&mut vm, list).unwrap(),
        [1, 2, 3, 4, 0].map(JValue::Int)
    );
}

/// Do not install a default payload on an uninitialized receiver.
pub(crate) fn reverse_list(
    vm: &mut Vm,
    receiver: JValue,
    invalid: impl FnOnce(&mut Vm) -> NatErr,
) -> R {
    let JValue::Obj(id) = receiver else {
        return Err(invalid(vm));
    };
    let Some(Native::List(items)) = vm.arena.get_mut(id).and_then(|obj| obj.native.as_mut()) else {
        return Err(invalid(vm));
    };
    items.reverse();
    Ok(JValue::Null)
}

pub(crate) fn collections_reverse(vm: &mut Vm, args: &[JValue]) -> R {
    reverse_list(vm, args[0], npe)
}

pub(crate) fn collections_add_all(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[1] => Native::Array(ArrayData::Obj(items)));
    append_elements(vm, args[0], items.clone())
}

/// Native methods for Ljava/util/Collections;
fn enumeration(vm: &mut Vm, args: &[JValue]) -> R {
    if args[0].is_null_ref() {
        return Err(npe(vm));
    }
    let items = coll_elems(vm, args[0])?;
    let list = alloc(vm, "Ljava/util/ArrayList;", Native::List(items))?;
    alloc(
        vm,
        "Ljava/util/Enumeration;",
        Native::Iter(IterKind::List {
            list: list.as_obj(),
            idx: 0,
        }),
    )
}

fn consume_enumeration(vm: &mut Vm, args: &[JValue]) -> R {
    let object = args[0];
    if object.is_null_ref() {
        return Err(npe(vm));
    }
    let list = collections_empty_list(vm, &[])?;
    vm.retain_native_values(&[list]);
    while vm
        .invoke_virtual_args(object, "hasMoreElements", "()Z", vec![])
        .map_err(nat_fatal)?
        .as_int()
        != 0
    {
        let value = vm
            .invoke_virtual_args(object, "nextElement", "()Ljava/lang/Object;", vec![])
            .map_err(nat_fatal)?;
        if let Some(Native::List(values)) = payload_mut(vm, list) {
            if values.len() >= 65536 {
                return Err(iae(vm, "enumeration limit"));
            }
            values.push(value);
        }
    }
    Ok(list)
}

#[test]
fn collections_list_consumes_only_remaining_elements() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let name = vm.alloc_string("value");
    let data = alloc(
        &mut vm,
        "Ljava/util/ArrayList;",
        Native::List(vec![name, JValue::Null, name]),
    )
    .unwrap();
    let values = enumeration(&mut vm, &[data]).unwrap();
    assert_eq!(
        super::iterator::iter_next(&mut vm, &[values]).unwrap(),
        name
    );
    let list = consume_enumeration(&mut vm, &[values]).unwrap();
    assert_eq!(coll_elems(&mut vm, list).unwrap(), vec![JValue::Null, name]);
    let empty = consume_enumeration(&mut vm, &[values]).unwrap();
    assert!(coll_elems(&mut vm, empty).unwrap().is_empty());
}

fn disjoint(vm: &mut Vm, args: &[JValue]) -> R {
    if args[0].is_null_ref() || args[1].is_null_ref() {
        return Err(npe(vm));
    }
    let (haystack, needle) = if matches!(payload(vm, args[0]), Some(Native::Set(_))) {
        (args[0], args[1])
    } else {
        (args[1], args[0])
    };
    let items = coll_elems(vm, needle)?;
    vm.retain_native_values(&items);
    for item in items {
        if inv_virt(vm, haystack, "contains", "(Ljava/lang/Object;)Z", &[item])?.truthy() {
            return Ok(JValue::Int(0));
        }
    }
    Ok(JValue::Int(1))
}

#[test]
fn sets_compare_by_membership_not_reference_or_order() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let x = new_str(&mut vm, "x");
    let other_x = new_str(&mut vm, "x");
    let y = new_str(&mut vm, "y");
    let set = alloc(&mut vm, "Ljava/util/HashSet;", Native::Set(vec![x])).unwrap();
    for (values, all, none) in [
        (vec![], 1, 1),
        (vec![other_x, x], 1, 0),
        (vec![y], 0, 1),
        (vec![y, x], 0, 0),
    ] {
        let list = alloc(&mut vm, "Ljava/util/ArrayList;", Native::List(values)).unwrap();
        let actual = vm
            .invoke_virtual_args(set, "containsAll", "(Ljava/util/Collection;)Z", vec![list])
            .unwrap();
        assert_eq!(actual, JValue::Int(all));
        assert_eq!(
            vm.with_native_roots(&[list, set], disjoint).unwrap(),
            JValue::Int(none)
        );
    }
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/util/Collections;"]
        static "disjoint" "(Ljava/util/Collection;Ljava/util/Collection;)Z" => rooted_native!(disjoint);
        static "shuffle" ["(Ljava/util/List;)V", "(Ljava/util/List;Ljava/util/Random;)V"] => rooted_native!(shuffle);
    ["Ljava/util/Enumeration;"]
        instance "hasMoreElements" "()Z" => super::iterator::iter_has_next;
        instance "nextElement" "()Ljava/lang/Object;" => super::iterator::iter_next;
    ["Ljava/util/Collections;"]
        static "list" "(Ljava/util/Enumeration;)Ljava/util/ArrayList;" => rooted_native!(consume_enumeration);
        static "enumeration" "(Ljava/util/Collection;)Ljava/util/Enumeration;" => rooted_native!(enumeration);
        static "newSetFromMap" "(Ljava/util/Map;)Ljava/util/Set;" => new_set_from_map;
    ["Ljava/util/Collections$SetFromMap;"]
        instance "add" "(Ljava/lang/Object;)Z" => map_set_add;
        instance "contains" "(Ljava/lang/Object;)Z" => |vm, args| {
            let map = set_backing_map(vm, args[0])?;
            inv_virt(vm, map, "containsKey", "(Ljava/lang/Object;)Z", &[args[1]])
        };
        instance "remove" "(Ljava/lang/Object;)Z" => map_set_remove;
        instance "clear" "()V" => |vm, args| {
            let map = set_backing_map(vm, args[0])?;
            inv_virt(vm, map, "clear", "()V", &[])
        };
        instance "size" "()I" => |vm, args| {
            let map = set_backing_map(vm, args[0])?;
            inv_virt(vm, map, "size", "()I", &[])
        };
        instance "isEmpty" "()Z" => |vm, args| {
            let map = set_backing_map(vm, args[0])?;
            inv_virt(vm, map, "isEmpty", "()Z", &[])
        };
        instance "iterator" "()Ljava/util/Iterator;" => |vm, args| {
            let map = set_backing_map(vm, args[0])?;
            let keys = inv_virt(vm, map, "keySet", "()Ljava/util/Set;", &[])?;
            inv_virt(vm, keys, "iterator", "()Ljava/util/Iterator;", &[])
        };
    ["Ljava/util/Collections;"]
        static "emptyIterator" "()Ljava/util/Iterator;" => |vm, _args| {
            let list = collections_empty_list(vm, &[])?;
            super::arraylist::list_iterator(vm, &[list])
        };
        static "emptyList" "()Ljava/util/List;" => collections_empty_list;
        static "emptySet" "()Ljava/util/Set;" => |vm, _| alloc(vm, "Ljava/util/HashSet;", Native::Set(Vec::new()));
        static "emptyMap" "()Ljava/util/Map;" => |vm, _| alloc(vm, "Ljava/util/HashMap;", Native::Map(Vec::new()));
        static "singleton" "(Ljava/lang/Object;)Ljava/util/Set;" => |vm, args| alloc(vm, "Ljava/util/HashSet;", Native::Set(vec![args[0]]));
        static "singletonList" "(Ljava/lang/Object;)Ljava/util/List;" =>
            |vm, args| alloc(vm, "Ljava/util/ArrayList;", Native::List(vec![args[0]]));
        static "singletonMap" "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/util/Map;" => collections_singleton_map;
        static "unmodifiableCollection" "(Ljava/util/Collection;)Ljava/util/Collection;" => return_first;
        static "unmodifiableList" "(Ljava/util/List;)Ljava/util/List;" => return_first;
        static "unmodifiableSet" "(Ljava/util/Set;)Ljava/util/Set;" => return_first;
        static "unmodifiableMap" "(Ljava/util/Map;)Ljava/util/Map;" => return_first;
        static "synchronizedList" "(Ljava/util/List;)Ljava/util/List;" => return_first;
        static "synchronizedSet" "(Ljava/util/Set;)Ljava/util/Set;" => return_first;
        static "synchronizedMap" "(Ljava/util/Map;)Ljava/util/Map;" => return_first;
        static "sort" "(Ljava/util/List;)V" => |vm, args| sort_list(vm, args[0], java_cmp);
        static "sort" "(Ljava/util/List;Ljava/util/Comparator;)V" => list_sort_cmp;
        static "reverse" "(Ljava/util/List;)V" => collections_reverse;
        static "addAll" "(Ljava/util/Collection;[Ljava/lang/Object;)Z" => rooted_native!(collections_add_all);
};

#[cfg(test)]
mod sort_tests {
    use super::*;

    #[test]
    fn failed_comparison_does_not_publish_a_partial_sort() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let original = vec![JValue::Int(3), JValue::Int(1), JValue::Int(2)];
        let list = list_alloc(&mut vm, original.clone()).unwrap();
        let mut calls = 0;
        let result = sort_list(&mut vm, list, |vm, a, b| {
            calls += 1;
            if calls == 2 {
                return Err(iae(vm, "comparison failed"));
            }
            Ok(a.as_int().cmp(&b.as_int()))
        });
        assert!(matches!(result, Err(NatErr::Throw(_))));
        assert_eq!(calls, 2, "no guest callbacks after a failed comparison");
        assert_eq!(coll_elems(&mut vm, list).unwrap(), original);
    }
}
