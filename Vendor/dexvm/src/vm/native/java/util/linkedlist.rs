//! LinkedList shares the VM list payload so both indexed and deque operations
//! observe the same elements, including nulls. It does not implement RandomAccess.
use super::arraylist::*;
use crate::vm::native::*;

const CLASS: &str = "Ljava/util/LinkedList;";

fn init(vm: &mut Vm, args: &[JValue]) -> R {
    if args.get(1).is_some_and(|v| v.is_null_ref()) {
        return Err(npe(vm));
    }
    list_init(vm, args)
}

fn prepend(vm: &mut Vm, args: &[JValue]) -> R {
    list_add_at(vm, &[args[0], JValue::Int(0), args[1]])
}

fn append(vm: &mut Vm, args: &[JValue]) -> R {
    list_add(vm, args)?;
    Ok(JValue::Null)
}

fn end<const LAST: bool, const REMOVE: bool, const STRICT: bool>(
    vm: &mut Vm,
    args: &[JValue],
) -> R {
    require_payload!(mut vm, args[0] => Native::List(values));
    if values.is_empty() {
        return if STRICT {
            Err(guest_exception(
                vm,
                "Ljava/util/NoSuchElementException;",
                "",
            ))
        } else {
            Ok(JValue::Null)
        };
    }
    let i = if LAST { values.len() - 1 } else { 0 };
    Ok(if REMOVE { values.remove(i) } else { values[i] })
}

fn remove_last_occurrence(vm: &mut Vm, args: &[JValue]) -> R {
    let index = list_last_index_of(vm, args)?;
    if index.as_int() < 0 {
        return Ok(JValue::Int(0));
    }
    list_remove_at(vm, &[args[0], index])?;
    Ok(JValue::Int(1))
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    [CLASS]
        family list_core (hash list_hash) => init;
        family list_bulk () => list_iterator;
        instance "addFirst" "(Ljava/lang/Object;)V" => prepend;
        instance "push" "(Ljava/lang/Object;)V" => prepend;
        instance "addLast" "(Ljava/lang/Object;)V" => append;
        instance "offerFirst" "(Ljava/lang/Object;)Z" => |vm, args| {
            prepend(vm, args)?;
            Ok(JValue::Int(1))
        };
        instance "offer" "(Ljava/lang/Object;)Z" => list_add;
        instance "offerLast" "(Ljava/lang/Object;)Z" => list_add;
        instance "removeFirstOccurrence" "(Ljava/lang/Object;)Z" => list_remove_obj;
        instance "removeLastOccurrence" "(Ljava/lang/Object;)Z" => remove_last_occurrence;
        instance "peek" "()Ljava/lang/Object;" => end::<false, false, false>;
        instance "peekFirst" "()Ljava/lang/Object;" => end::<false, false, false>;
        instance "element" "()Ljava/lang/Object;" => end::<false, false, true>;
        instance "getFirst" "()Ljava/lang/Object;" => end::<false, false, true>;
        instance "poll" "()Ljava/lang/Object;" => end::<false, true, false>;
        instance "pollFirst" "()Ljava/lang/Object;" => end::<false, true, false>;
        instance "pop" "()Ljava/lang/Object;" => end::<false, true, true>;
        instance "remove" "()Ljava/lang/Object;" => end::<false, true, true>;
        instance "removeFirst" "()Ljava/lang/Object;" => end::<false, true, true>;
        instance "peekLast" "()Ljava/lang/Object;" => end::<true, false, false>;
        instance "getLast" "()Ljava/lang/Object;" => end::<true, false, true>;
        instance "pollLast" "()Ljava/lang/Object;" => end::<true, true, false>;
        instance "removeLast" "()Ljava/lang/Object;" => end::<true, true, true>;
};

#[test]
fn list_and_deque_views_share_order_and_distinguish_null_from_empty() {
    let mut vm = Vm::shell(vec![], Box::new(std::io::sink()));
    let class = vm.ensure_class_by_desc(CLASS).unwrap();
    let list = JValue::Obj(vm.alloc_with_payload(class, None));
    init(&mut vm, &[list]).unwrap();
    let text = new_str(&mut vm, "a");
    append(&mut vm, &[list, text]).unwrap();
    prepend(&mut vm, &[list, JValue::Null]).unwrap();
    assert_eq!(list_get(&mut vm, &[list, JValue::Int(1)]).unwrap(), text);
    assert_eq!(
        end::<false, true, true>(&mut vm, &[list]).unwrap(),
        JValue::Null
    );
    assert_eq!(end::<true, false, false>(&mut vm, &[list]).unwrap(), text);
    assert_eq!(end::<true, true, true>(&mut vm, &[list]).unwrap(), text);
    assert!(end::<false, true, true>(&mut vm, &[list]).is_err());
    assert_eq!(
        end::<false, true, false>(&mut vm, &[list]).unwrap(),
        JValue::Null
    );
    assert!(init(&mut vm, &[list, JValue::Null]).is_err());
}

#[test]
fn indexed_bulk_insert_and_empty_collection_follow_list_contract() {
    let mut vm = Vm::shell(vec![], Box::new(std::io::sink()));
    let list = alloc(&mut vm, CLASS, Native::List(Vec::new())).unwrap();
    let extra = alloc(&mut vm, CLASS, Native::List(Vec::new())).unwrap();
    assert_eq!(
        list_add_all(&mut vm, &[list, extra]).unwrap(),
        JValue::Int(0)
    );
    assert!(list_add_all(&mut vm, &[list, JValue::Int(1), extra]).is_err());
    let text = new_str(&mut vm, "a");
    append(&mut vm, &[extra, text]).unwrap();
    append(&mut vm, &[list, JValue::Null]).unwrap();
    assert_eq!(
        list_add_all(&mut vm, &[list, JValue::Int(0), extra]).unwrap(),
        JValue::Int(1)
    );
    assert_eq!(coll_elems(&mut vm, list).unwrap(), vec![text, JValue::Null]);
    assert_eq!(
        list_add_all(&mut vm, &[list, list]).unwrap(),
        JValue::Int(1)
    );
    assert_eq!(
        coll_elems(&mut vm, list).unwrap(),
        vec![text, JValue::Null, text, JValue::Null]
    );
}
