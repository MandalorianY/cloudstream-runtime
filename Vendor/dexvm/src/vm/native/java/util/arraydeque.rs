//! java.util.ArrayDeque host shims.

use crate::vm::native::*;

collection_storage!(ArrayDeque, DEQUE_SIZE, DEQUE_IS_EMPTY, deque_init);

pub(crate) fn deque_add_last(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::ArrayDeque(dst));
    dst.push(args[1]);
    Ok(JValue::Null)
}

pub(crate) fn deque_add_first(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::ArrayDeque(dst));
    dst.insert(0, args[1]);
    Ok(JValue::Null)
}

pub(crate) fn deque_add(vm: &mut Vm, args: &[JValue]) -> R {
    deque_add_last(vm, args)?;
    Ok(JValue::Int(1))
}

fn endpoint<const STRICT: bool>(vm: &mut Vm, item: Option<JValue>) -> R {
    match item {
        Some(value) => Ok(value),
        None if STRICT => Err(no_such_elem(vm)),
        None => Ok(JValue::Null),
    }
}

pub(crate) fn deque_peek<const LAST: bool, const STRICT: bool>(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::ArrayDeque(items));
    let item = if LAST { items.last() } else { items.first() }.copied();
    endpoint::<STRICT>(vm, item)
}

pub(crate) fn deque_end<const LAST: bool, const STRICT: bool>(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::ArrayDeque(items));
    let item = if LAST {
        items.pop()
    } else {
        (!items.is_empty()).then(|| items.remove(0))
    };
    endpoint::<STRICT>(vm, item)
}

fn deque_contains(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::ArrayDeque(items));
    let items = items.clone();
    vm.retain_native_values(&items);
    Ok(JValue::Int(i32::from(
        find_equal(vm, items, args[1], false)?.is_some(),
    )))
}

fn deque_iterator<const REVERSE: bool>(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::ArrayDeque(items));
    let mut snapshot = items.clone();
    if REVERSE {
        snapshot.reverse();
    }
    let list = list_alloc(vm, snapshot)?;
    super::arraylist::list_iterator(vm, &[list])
}

/// Native methods for Ljava/util/ArrayDeque;
pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/util/ArrayDeque;"]
        instance "<init>" ["()V", "(I)V"] => deque_init;
        instance "add" "(Ljava/lang/Object;)Z" => deque_add;
        instance "push" "(Ljava/lang/Object;)V" => deque_add_first;
        instance "pop" "()Ljava/lang/Object;" => deque_end::<false, true>;
        instance "peek" "()Ljava/lang/Object;" => deque_peek::<false, false>;
        instance "pollFirst" "()Ljava/lang/Object;" => deque_end::<false, false>;
        instance "poll" "()Ljava/lang/Object;" => deque_end::<false, false>;
        instance "getLast" "()Ljava/lang/Object;" => deque_peek::<true, true>;
        instance "contains" "(Ljava/lang/Object;)Z" => rooted_native!(deque_contains);
        instance "descendingIterator" "()Ljava/util/Iterator;" => rooted_native!(deque_iterator::<true>);
        instance "iterator" "()Ljava/util/Iterator;" => rooted_native!(deque_iterator::<false>);
        instance "addLast" "(Ljava/lang/Object;)V" => deque_add_last;
        instance "addFirst" "(Ljava/lang/Object;)V" => deque_add_first;
        instance "removeFirst" "()Ljava/lang/Object;" => deque_end::<false, true>;
        instance "removeLast" "()Ljava/lang/Object;" => deque_end::<true, true>;
        instance "size" "()I" => DEQUE_SIZE;
        instance "isEmpty" "()Z" => DEQUE_IS_EMPTY;
        instance "peekFirst" "()Ljava/lang/Object;" => deque_peek::<false, false>;
};

#[test]
fn shared_api_poll_first_removes_only_the_head() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let a = vm.alloc_string("first");
    let b = vm.alloc_string("second");
    let queue = alloc(
        &mut vm,
        "Ljava/util/ArrayDeque;",
        Native::ArrayDeque(vec![a, b]),
    )
    .unwrap();
    for expected in [a, b, JValue::Null] {
        assert_eq!(
            inv_virt(&mut vm, queue, "pollFirst", "()Ljava/lang/Object;", &[]).unwrap(),
            expected
        );
    }
}
