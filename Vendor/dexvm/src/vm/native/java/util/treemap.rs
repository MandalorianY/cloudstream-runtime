use crate::vm::native::*;

type Search = Result<(usize, Option<JValue>), NatErr>;

fn comparator(vm: &Vm, map: JValue) -> JValue {
    vm.instance_field(map.as_obj(), "comparator")
        .unwrap_or(JValue::Null)
}

fn compare(
    vm: &mut Vm,
    comparator: JValue,
    left: JValue,
    right: JValue,
) -> Result<Ordering, NatErr> {
    let order = if comparator.is_null_ref() {
        inv_virt(vm, left, "compareTo", "(Ljava/lang/Object;)I", &[right])?
    } else {
        guest_compare(vm, comparator, left, right)?
    };
    Ok(order.as_int().cmp(&0))
}

fn locate(vm: &mut Vm, map: JValue, key: JValue, inserting: bool) -> Search {
    let comparator = comparator(vm, map);
    if comparator.is_null_ref() {
        let class = vm.object_class(key).ok_or_else(|| npe(vm))?;
        let comparable = vm
            .ensure_class_by_desc("Ljava/lang/Comparable;")
            .map_err(nat_fatal)?;
        if !vm.is_assignable(class, comparable).map_err(nat_fatal)? {
            return Err(guest_exception(
                vm,
                "Ljava/lang/ClassCastException;",
                "TreeMap key is not Comparable",
            ));
        }
    }

    require_payload!(vm, map => Native::Map(entries));
    let mut lower = 0;
    let mut upper = entries.len();
    if upper == 0 && inserting {
        compare(vm, comparator, key, key)?;
    }
    while lower < upper {
        let middle = lower + (upper - lower) / 2;
        let entry = match payload(vm, map) {
            Some(Native::Map(entries)) => entries.get(middle).copied(),
            _ => None,
        };
        let (entry_key, value) = entry.ok_or_else(|| modified(vm))?;
        match compare(vm, comparator, key, entry_key)? {
            Ordering::Less => upper = middle,
            Ordering::Greater => lower = middle + 1,
            Ordering::Equal => return Ok((middle, Some(value))),
        }
    }
    Ok((lower, None))
}

fn modified(vm: &mut Vm) -> NatErr {
    guest_exception(
        vm,
        "Ljava/util/ConcurrentModificationException;",
        "TreeMap changed during comparison",
    )
}

fn init(vm: &mut Vm, args: &[JValue]) -> R {
    let JValue::Obj(map) = args[0] else {
        return Err(npe(vm));
    };
    let comparator = args.get(1).copied().unwrap_or(JValue::Null);
    if !vm.instance_field_set(map, "comparator", comparator) {
        return Err(npe(vm));
    }
    vm.arena.objects[map as usize].native = Some(Native::Map(Vec::new()));
    Ok(JValue::Null)
}

fn get(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(locate(vm, args[0], args[1], false)?
        .1
        .unwrap_or_else(|| args.get(2).copied().unwrap_or(JValue::Null)))
}

fn contains_key(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(JValue::Int(i32::from(
        locate(vm, args[0], args[1], false)?.1.is_some(),
    )))
}

fn put(vm: &mut Vm, args: &[JValue]) -> R {
    let (index, previous) = locate(vm, args[0], args[1], true)?;
    if previous.is_none() {
        vm.execution
            .check_allocation(std::mem::size_of::<(JValue, JValue)>())
            .map_err(nat_fatal)?;
    }
    require_payload!(mut vm, args[0] => Native::Map(entries));
    if previous.is_some() {
        let Some(entry) = entries.get_mut(index) else {
            return Err(modified(vm));
        };
        entry.1 = args[2];
    } else if index <= entries.len() {
        entries.insert(index, (args[1], args[2]));
    } else {
        return Err(modified(vm));
    }
    Ok(previous.unwrap_or(JValue::Null))
}

pub(crate) fn sorted_map_copy(vm: &mut Vm, args: &[JValue]) -> R {
    let class = vm
        .ensure_class_by_desc("Ljava/util/TreeMap;")
        .map_err(nat_fatal)?;
    let map = JValue::Obj(vm.alloc_instance(class).map_err(nat_fatal)?);
    vm.retain_native_values(&[map]);
    init(vm, &[map, args.get(1).copied().unwrap_or(JValue::Null)])?;
    put_all(vm, &[map, args[0]])?;
    Ok(map)
}

fn put_all(vm: &mut Vm, args: &[JValue]) -> R {
    let entries = match payload(vm, args[1]) {
        Some(Native::Map(entries)) => entries.clone(),
        _ => return Err(iae(vm, "not a map")),
    };
    for (key, value) in entries {
        vm.check_coroutine_deadlines()?;
        put(vm, &[args[0], key, value])?;
    }
    Ok(JValue::Null)
}

fn remove(vm: &mut Vm, args: &[JValue]) -> R {
    let (index, previous) = locate(vm, args[0], args[1], false)?;
    if let Some(previous) = previous {
        require_payload!(mut vm, args[0] => Native::Map(entries));
        if index >= entries.len() {
            return Err(modified(vm));
        }
        entries.remove(index);
        Ok(previous)
    } else {
        Ok(JValue::Null)
    }
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/util/TreeMap;"]
        instance "<init>" ["()V", "(Ljava/util/Comparator;)V"] => init;
        instance "comparator" "()Ljava/util/Comparator;" => |vm, args| Ok(comparator(vm, args[0]));
        instance "get" "(Ljava/lang/Object;)Ljava/lang/Object;" => get;
        instance "getOrDefault" "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;" => get;
        instance "containsKey" "(Ljava/lang/Object;)Z" => contains_key;
        instance "containsValue" "(Ljava/lang/Object;)Z" => map_contains_value;
        instance "put" "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;" => put;
        instance "putAll" "(Ljava/util/Map;)V" => put_all;
        instance "remove" "(Ljava/lang/Object;)Ljava/lang/Object;" => remove;
        instance "clear" "()V" => map_clear;
        instance "keySet" "()Ljava/util/Set;" => map_keys;
        instance "values" "()Ljava/util/Collection;" => map_values;
        instance "entrySet" "()Ljava/util/Set;" => map_entries;
        instance "toString" "()Ljava/lang/String;" => map_to_string;
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comparator_controls_key_identity_and_iteration_order() {
        let mut context =
            crate::Context::new_with(&crate::test_fixture(), Default::default()).unwrap();
        let vm = context.vm();
        let class = vm.ensure_class_by_desc("Ljava/util/TreeMap;").unwrap();
        let map = JValue::Obj(vm.alloc_instance(class).unwrap());
        let cmp = lazy_string_case_insensitive_order(vm);
        init(vm, &[map, cmp]).unwrap();
        let bravo = vm.alloc_string("Bravo");
        let alpha = vm.alloc_string("alpha");
        let equivalent = vm.alloc_string("BRAVO");
        let first = vm.alloc_string("first value");
        let second = vm.alloc_string("second value");
        let replacement = vm.alloc_string("replacement");
        let source = alloc(
            vm,
            "Ljava/util/LinkedHashMap;",
            Native::Map(vec![
                (bravo, first),
                (alpha, second),
                (equivalent, replacement),
            ]),
        )
        .unwrap();
        let copy = vm
            .invoke_static(
                "Lkotlin/collections/MapsKt;",
                "toSortedMap",
                "(Ljava/util/Map;Ljava/util/Comparator;)Ljava/util/SortedMap;",
                vec![source, cmp],
            )
            .unwrap();
        assert_eq!(comparator(vm, copy), cmp);
        assert!(matches!(payload(vm, copy), Some(Native::Map(items))
            if items == &vec![(alpha, second), (bravo, replacement)]));
        assert!(matches!(payload(vm, source), Some(Native::Map(items)) if items.len() == 3));
        let signature = "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;";
        vm.invoke_virtual_args(map, "put", signature, vec![bravo, first])
            .unwrap();
        vm.invoke_virtual_args(map, "put", signature, vec![alpha, second])
            .unwrap();
        assert_eq!(
            vm.invoke_virtual_args(map, "put", signature, vec![equivalent, replacement])
                .unwrap(),
            first
        );
        assert_eq!(get(vm, &[map, equivalent]).unwrap(), replacement);
        let keys = vm
            .invoke_virtual(map, "keySet", "()Ljava/util/Set;")
            .unwrap();
        assert_eq!(coll_elems(vm, keys).unwrap(), vec![alpha, bravo]);
        assert_eq!(remove(vm, &[map, equivalent]).unwrap(), replacement);
        assert_eq!(map_size(vm, &[map]).unwrap(), JValue::Int(1));
    }
}
