//! java.util.HashSet host shims.

use crate::vm::native::*;

collection_storage!(Set, SET_SIZE, SET_IS_EMPTY, set_clear);

use super::list_alloc;

// ---- java.util.HashSet ----

pub(crate) fn set_init(vm: &mut Vm, args: &[JValue]) -> R {
    set_clear(vm, args)?;
    match args.get(1) {
        Some(JValue::Obj(_)) => {
            set_add_all(vm, args)?;
        }
        Some(JValue::Null) => return Err(npe(vm)),
        _ => {}
    }
    Ok(JValue::Null)
}

fn is_tree(vm: &Vm, set: JValue) -> bool {
    matches!(set, JValue::Obj(id) if vm.str_of(vm.classes[vm.arena.objects[id as usize].class as usize].descriptor) == "Ljava/util/TreeSet;")
}

// Retain natural order on every mutation, including later additions via Set.add.
fn tree_position(vm: &mut Vm, set: JValue, value: JValue) -> Result<Result<usize, usize>, NatErr> {
    if value.is_null_ref() {
        return Err(npe(vm));
    }
    require_payload!(vm, set => Native::Set(items));
    let (mut low, mut high) = (0, items.len());
    while low < high {
        let middle = (low + high) / 2;
        require_payload!(vm, set => Native::Set(items));
        let Some(&current) = items.get(middle) else {
            return Err(iae(vm, "set changed during comparison"));
        };
        match java_cmp(vm, current, value)? {
            std::cmp::Ordering::Less => low = middle + 1,
            std::cmp::Ordering::Greater => high = middle,
            std::cmp::Ordering::Equal => return Ok(Ok(middle)),
        }
    }
    Ok(Err(low))
}

pub(crate) fn set_contains(vm: &mut Vm, args: &[JValue]) -> R {
    if is_tree(vm, args[0]) {
        return Ok(JValue::Int(i32::from(
            tree_position(vm, args[0], args[1])?.is_ok(),
        )));
    }
    require_payload!(vm, args[0] => Native::Set(items));
    Ok(JValue::Int(i32::from(
        find_equal(vm, items.clone(), args[1], false)?.is_some(),
    )))
}

pub(crate) fn set_add(vm: &mut Vm, args: &[JValue]) -> R {
    let v = args[1];
    if super::enumset::is_enum_set(vm, args[0]) {
        return super::enumset::insert(vm, args);
    }
    if is_tree(vm, args[0]) {
        let Err(index) = tree_position(vm, args[0], v)? else {
            return Ok(JValue::Int(0));
        };
        require_payload!(mut vm, args[0] => Native::Set(items));
        if index > items.len() {
            return Err(iae(vm, "set changed during comparison"));
        }
        items.insert(index, v);
        return Ok(JValue::Int(1));
    }
    require_payload!(vm, args[0] => Native::Set(items));
    let items = items.clone();
    if already_present(vm, &items, v)? {
        return Ok(JValue::Int(0));
    }
    require_payload!(mut vm, args[0] => Native::Set(dst));
    dst.push(v);
    Ok(JValue::Int(1))
}

pub(crate) fn set_remove(vm: &mut Vm, args: &[JValue]) -> R {
    let index = if is_tree(vm, args[0]) {
        tree_position(vm, args[0], args[1])?.ok()
    } else {
        require_payload!(vm, args[0] => Native::Set(items));
        find_equal(vm, items.clone(), args[1], false)?
    };
    let Some(index) = index else {
        return Ok(JValue::Int(0));
    };
    require_payload!(mut vm, args[0] => Native::Set(items));
    if index >= items.len() {
        return Err(iae(vm, "set changed during comparison"));
    }
    items.remove(index);
    Ok(JValue::Int(1))
}

pub(crate) fn set_iterator(vm: &mut Vm, args: &[JValue]) -> R {
    let set = args[0].as_obj();
    alloc(
        vm,
        "Ljava/util/Iterator;",
        Native::Iter(IterKind::Set { set, idx: 0 }),
    )
}

fn already_present(vm: &mut Vm, items: &[JValue], value: JValue) -> Result<bool, NatErr> {
    let hash = java_hash(vm, value);
    for &item in items {
        if java_hash(vm, item) == hash && java_equals(vm, item, value)? {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(crate) fn set_add_all(vm: &mut Vm, args: &[JValue]) -> R {
    let extra = coll_elems(vm, args[1])?;
    extend_set(vm, args[0], extra)
}

pub(super) fn extend_set(vm: &mut Vm, set: JValue, extra: Vec<JValue>) -> R {
    vm.retain_native_values(&extra);
    if is_tree(vm, set) || super::enumset::is_enum_set(vm, set) {
        let mut changed = false;
        for value in extra {
            changed |= set_add(vm, &[set, value])?.truthy();
        }
        return Ok(JValue::Int(changed.into()));
    }
    require_payload!(vm, set => Native::Set(items));
    let mut out = items.clone();
    vm.retain_native_values(&out);
    let original = out.len();
    for value in extra {
        if !already_present(vm, &out, value)? {
            out.push(value);
        }
    }
    require_payload!(mut vm, set => Native::Set(dst));
    let changed = out.len() != original;
    *dst = out;
    Ok(JValue::Int(changed.into()))
}

pub(crate) fn set_to_string(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Set(items));
    super::format_elements(vm, items.clone())
}

/// Native methods for Ljava/util/HashSet;
fn snapshot_iterator(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Set(items));
    let list = list_alloc(vm, items.clone())?.as_obj();
    alloc(
        vm,
        "Ljava/util/Iterator;",
        Native::Iter(IterKind::List { list, idx: 0 }),
    )
}

fn set_contains_all(vm: &mut Vm, args: &[JValue]) -> R {
    if args[1].is_null_ref() {
        return Err(npe(vm));
    }
    let items = coll_elems(vm, args[1])?;
    vm.retain_native_values(&items);
    for item in items {
        if !set_contains(vm, &[args[0], item])?.truthy() {
            return Ok(JValue::Int(0));
        }
    }
    Ok(JValue::Int(1))
}

macro_rules! set_methods {
    ($class:expr, $iterator:expr,) => {
        binding_table! { [$class]
            instance "size" "()I" => SET_SIZE;
            instance "isEmpty" "()Z" => SET_IS_EMPTY;
            instance "containsAll" "(Ljava/util/Collection;)Z" => rooted_native!(set_contains_all);
            instance "contains" "(Ljava/lang/Object;)Z" => set_contains;
            instance "add" "(Ljava/lang/Object;)Z" => set_add;
            instance "remove" "(Ljava/lang/Object;)Z" => set_remove;
            instance "clear" "()V" => set_clear;
            instance "iterator" "()Ljava/util/Iterator;" => $iterator;
            instance "addAll" "(Ljava/util/Collection;)Z" => set_add_all;
            instance "toString" "()Ljava/lang/String;" => set_to_string;
        }
    };
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/util/HashSet;"]
        instance "<init>" ["()V", "(Ljava/util/Collection;)V", "(I)V", "(IF)V"] => set_init;
        family set_methods () => set_iterator;
};
pub(crate) const TREE_TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/util/TreeSet;"]
        instance "<init>" ["(Ljava/util/Comparator;)V", "(Ljava/util/Comparator;Z)V"] => set_clear;
        family set_methods () => set_iterator;
        instance "<init>" ["()V", "(Ljava/util/Collection;)V"] => set_init;
};
pub(crate) const LINKED_TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/util/LinkedHashSet;"]
        instance "<init>" ["()V", "(Ljava/util/Collection;)V", "(I)V"] => set_init;
        family set_methods () => set_iterator;
};
pub(crate) const COPY_ON_WRITE_TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/util/concurrent/CopyOnWriteArraySet;"]
        instance "<init>" ["()V", "(Ljava/util/Collection;)V"] => set_init;
        family set_methods () => snapshot_iterator;
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_on_write_iterator_keeps_the_original_members() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let set = alloc(
            &mut vm,
            "Ljava/util/concurrent/CopyOnWriteArraySet;",
            Native::Set(Vec::new()),
        )
        .unwrap();
        let old = vm.alloc_string("old");
        let new = vm.alloc_string("new");
        let source = list_alloc(&mut vm, vec![old, old]).unwrap();
        set_init(&mut vm, &[set, source]).unwrap();
        assert_eq!(SET_SIZE(&mut vm, &[set]).unwrap(), JValue::Int(1));
        let iterator = snapshot_iterator(&mut vm, &[set]).unwrap();
        set_remove(&mut vm, &[set, old]).unwrap();
        set_add(&mut vm, &[set, new]).unwrap();
        vm.gc(&[set.as_obj(), iterator.as_obj()]);
        assert_eq!(super::super::iter_next(&mut vm, &[iterator]).unwrap(), old);
        assert_eq!(
            super::super::iter_has_next(&mut vm, &[iterator]).unwrap(),
            JValue::Int(0)
        );
    }
}
