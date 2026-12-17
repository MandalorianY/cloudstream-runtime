use crate::vm::native::*;
use crate::vm::scheduler;
use std::time::{Duration, Instant};

fn blocking_init(vm: &mut Vm, args: &[JValue]) -> R {
    let capacity = args.get(1).map_or(i32::MAX, JValue::as_int);
    if capacity <= 0 {
        return Err(iae(vm, "queue capacity must be positive"));
    }
    require_payload!(mut vm, args[0] => queue);
    *queue = Native::BlockingQueue {
        items: Default::default(),
        capacity: capacity as usize,
    };
    Ok(JValue::Null)
}

fn blocking_offer(vm: &mut Vm, args: &[JValue]) -> R {
    if args[1].is_null_ref() {
        return Err(npe(vm));
    }
    require_payload!(mut vm, args[0] => Native::BlockingQueue { items, capacity });
    if items.len() >= *capacity {
        return Ok(JValue::Int(0));
    }
    if items.len() >= 20_000 {
        return Err(nat_fatal(JvmError::Fatal("guest queue limit".into())));
    }
    items.push_back(args[1]);
    scheduler::notify_for(vm, args[0].as_obj())?;
    Ok(JValue::Int(1))
}

fn blocking_poll(vm: &mut Vm, args: &[JValue]) -> R {
    let duration = if args.len() == 3 {
        Duration::from_nanos(
            super::timeunit::to_nanos(vm, &[args[2], args[1]])?
                .as_long()
                .max(0) as u64,
        )
    } else {
        Duration::ZERO
    };
    let end = Instant::now()
        .checked_add(duration)
        .ok_or_else(|| iae(vm, "queue timeout out of range"))?;
    loop {
        require_payload!(mut vm, args[0] => Native::BlockingQueue { items, .. });
        if let Some(item) = items.pop_front() {
            // The item is no longer reachable through the queue and is not
            // in a guest register until poll returns. Notification can park
            // this task while another task triggers collection.
            return vm.with_native_roots(&[args[0], item], |vm, _| {
                scheduler::notify_for(vm, args[0].as_obj())?;
                Ok(item)
            });
        }
        if Instant::now() >= end || !scheduler::active(vm) {
            return Ok(JValue::Null);
        }
        scheduler::wait_on_until(vm, args[0].as_obj(), end)?;
    }
}

fn blocking_clear(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::BlockingQueue { items, .. });
    items.clear();
    scheduler::notify_for(vm, args[0].as_obj())?;
    Ok(JValue::Null)
}

fn queue_is_empty(vm: &mut Vm, args: &[JValue]) -> R {
    let empty = match payload(vm, args[0]) {
        Some(Native::BlockingQueue { items, .. }) => items.is_empty(),
        Some(Native::PriorityQueue { items, .. }) => items.is_empty(),
        _ => return Err(npe(vm)),
    };
    Ok(JValue::Int(i32::from(empty)))
}

fn priority_init(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::PriorityQueue { comparator, .. });
    *comparator = args.get(1).copied().unwrap_or(JValue::Null);
    Ok(JValue::Null)
}

fn priority_offer(vm: &mut Vm, args: &[JValue]) -> R {
    let item = args[1];
    if item.is_null_ref() {
        return Err(npe(vm));
    }
    require_payload!(vm, args[0] => Native::PriorityQueue { comparator, items });
    let comparator = *comparator;
    let mut lo = 0;
    let mut hi = items.len();
    if hi >= 20_000 {
        return Err(nat_fatal(JvmError::Fatal("guest queue limit".into())));
    }
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        require_payload!(vm, args[0] => Native::PriorityQueue { items, .. });
        let Some(other) = items.get(mid).copied() else {
            return Err(iae(vm, "queue modified during comparison"));
        };
        let ordering = if comparator.is_null_ref() {
            inv_virt(vm, item, "compareTo", "(Ljava/lang/Object;)I", &[other])?
        } else {
            guest_compare(vm, comparator, item, other)?
        };
        if ordering.as_int() < 0 {
            hi = mid;
        } else {
            lo = mid + 1;
        }
    }
    require_payload!(mut vm, args[0] => Native::PriorityQueue { items, .. });
    if lo > items.len() {
        return Err(iae(vm, "queue modified during comparison"));
    }
    items.insert(lo, item);
    Ok(JValue::Int(1))
}

fn priority_poll(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::PriorityQueue { items, .. });
    Ok(if items.is_empty() {
        JValue::Null
    } else {
        items.remove(0)
    })
}

fn linked_size(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::BlockingQueue { items, .. });
    Ok(JValue::Int(items.len() as i32))
}

fn linked_iterator(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::BlockingQueue { items, .. });
    let snapshot = list_alloc(vm, items.iter().copied().collect())?;
    super::arraylist::list_iterator(vm, &[snapshot])
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/util/concurrent/LinkedBlockingQueue;"]
        instance "put" "(Ljava/lang/Object;)V" => |vm, a| {
            while blocking_offer(vm, a)?.as_int() == 0 {
                if !scheduler::active(vm) {
                    return Err(iae(vm, "full queue requires a running scheduler"));
                }
                scheduler::wait_on(vm, a[0].as_obj())?;
            }
            Ok(JValue::Null)
        };
    ["Ljava/util/concurrent/ConcurrentLinkedQueue;"]
        instance "<init>" "()V" => blocking_init;
        instance "add" "(Ljava/lang/Object;)Z" => rooted_native!(blocking_offer);
        instance "offer" "(Ljava/lang/Object;)Z" => rooted_native!(blocking_offer);
        instance "poll" "()Ljava/lang/Object;" => blocking_poll;
        instance "iterator" "()Ljava/util/Iterator;" => rooted_native!(linked_iterator);
        instance "size" "()I" => linked_size;
        instance "isEmpty" "()Z" => queue_is_empty;
    ["Ljava/util/concurrent/LinkedBlockingQueue;"]
        instance "<init>" ["()V", "(I)V"] => blocking_init;
        instance "offer" "(Ljava/lang/Object;)Z" => rooted_native!(blocking_offer);
        instance "poll" "(JLjava/util/concurrent/TimeUnit;)Ljava/lang/Object;" => rooted_native!(blocking_poll);
        instance "poll" "()Ljava/lang/Object;" => blocking_poll;
        instance "isEmpty" "()Z" => queue_is_empty;
        instance "clear" "()V" => blocking_clear;
    ["Ljava/util/PriorityQueue;"]
        instance "<init>" ["()V", "(Ljava/util/Comparator;)V"] => priority_init;
        instance "add" "(Ljava/lang/Object;)Z" => rooted_native!(priority_offer);
        instance "offer" "(Ljava/lang/Object;)Z" => rooted_native!(priority_offer);
        instance "peek" "()Ljava/lang/Object;" =>
            getter!(PriorityQueue { items, .. } => items.first().copied().unwrap_or(JValue::Null));
        instance "poll" "()Ljava/lang/Object;" => priority_poll;
        instance "isEmpty" "()Z" => queue_is_empty;
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn polled_value_survives_collection_while_waking_waiters() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let class = vm
            .ensure_class_by_desc("Ljava/util/concurrent/LinkedBlockingQueue;")
            .unwrap();
        let queue = JValue::Obj(vm.alloc_instance(class).unwrap());
        inv_virt(&mut vm, queue, "<init>", "()V", &[]).unwrap();
        let unit = super::super::timeunit::lazy_timeunit_nanoseconds(&mut vm);
        let waiter = scheduler::EntryPoint {
            roots: vec![queue.as_obj()],
            body: Box::new(move |vm| {
                scheduler::wait_on(vm, queue.as_obj())?;
                vm.gc(&[]);
                Ok(JValue::Null)
            }),
        };
        let consumer = scheduler::EntryPoint {
            roots: vec![queue.as_obj(), unit.as_obj()],
            body: Box::new(move |vm| {
                // A new value is not protected by the entry generation. The
                // queue releases its reference before notify transfers control.
                let value = opaque_object(vm, "Ljava/lang/Object;")?;
                let Some(Native::BlockingQueue { items, .. }) = payload_mut(vm, queue) else {
                    panic!("expected blocking queue");
                };
                items.push_back(value);
                let item = inv_virt(
                    vm,
                    queue,
                    "poll",
                    "(JLjava/util/concurrent/TimeUnit;)Ljava/lang/Object;",
                    &[JValue::Long(1), unit],
                )?;
                assert_eq!(item, value);
                assert!(matches!(payload(vm, item), Some(Native::Opaque)));
                Ok(JValue::Null)
            }),
        };
        scheduler::run_all(
            &mut vm,
            std::sync::Arc::new(|_| panic!("no transport")),
            || {},
            vec![waiter, consumer],
        )
        .unwrap();
    }

    #[test]
    fn concurrent_linked_queue_iterates_and_polls_in_insertion_order() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let class = vm
            .ensure_class_by_desc("Ljava/util/concurrent/ConcurrentLinkedQueue;")
            .unwrap();
        let queue = JValue::Obj(vm.alloc_instance(class).unwrap());
        inv_virt(&mut vm, queue, "<init>", "()V", &[]).unwrap();
        let first = vm.alloc_string("first");
        let second = vm.alloc_string("second");
        for value in [first, second] {
            inv_virt(&mut vm, queue, "add", "(Ljava/lang/Object;)Z", &[value]).unwrap();
        }
        assert_eq!(linked_size(&mut vm, &[queue]).unwrap(), JValue::Int(2));
        assert_eq!(
            super::super::coll_elems(&mut vm, queue).unwrap(),
            [first, second]
        );
        for expected in [first, second, JValue::Null] {
            assert_eq!(
                inv_virt(&mut vm, queue, "poll", "()Ljava/lang/Object;", &[]).unwrap(),
                expected
            );
        }
        assert!(inv_virt(
            &mut vm,
            queue,
            "add",
            "(Ljava/lang/Object;)Z",
            &[JValue::Null]
        )
        .is_err());
    }
}
