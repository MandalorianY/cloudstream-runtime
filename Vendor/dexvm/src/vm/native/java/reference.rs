//! Reference lifetimes are tracked by the VM, not by native pointer identity.
use crate::vm::native::*;

pub(super) fn init(vm: &mut Vm, args: &[JValue]) -> R {
    let JValue::Obj(id) = args[0] else {
        return Err(npe(vm));
    };
    let queue = args.get(2).copied().filter(|v| !v.is_null_ref());
    if let Some(q) = queue {
        if !matches!(payload(vm, q), Some(Native::ReferenceQueue(_))) {
            return Err(iae(vm, "invalid reference queue"));
        }
    }
    vm.arena.objects[id as usize].native = Some(Native::WeakReference {
        referent: (!args[1].is_null_ref()).then_some(args[1]),
        queue,
        enqueued: false,
    });
    Ok(JValue::Null)
}

fn get(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::WeakReference { referent, .. });
    Ok(referent.unwrap_or(JValue::Null))
}

fn clear(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::WeakReference { referent, .. });
    *referent = None;
    Ok(JValue::Null)
}

fn enqueue(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::WeakReference { referent, queue, enqueued });
    *referent = None;
    let Some(q) = queue.take() else {
        return Ok(JValue::Int(0));
    };
    *enqueued = true;
    require_payload!(mut vm, q => Native::ReferenceQueue(entries));
    entries.push_back(args[0]);
    Ok(JValue::Int(1))
}

fn is_enqueued(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::WeakReference { enqueued, .. });
    Ok(JValue::Int(i32::from(*enqueued)))
}

fn queue_init(vm: &mut Vm, args: &[JValue]) -> R {
    let JValue::Obj(id) = args[0] else {
        return Err(npe(vm));
    };
    vm.arena.objects[id as usize].native = Some(Native::ReferenceQueue(Default::default()));
    Ok(JValue::Null)
}

fn poll(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::ReferenceQueue(entries));
    let Some(reference) = entries.pop_front() else {
        return Ok(JValue::Null);
    };
    if let Some(Native::WeakReference { enqueued, .. }) = payload_mut(vm, reference) {
        *enqueued = false;
    }
    Ok(reference)
}

const QUEUE: &str = "Ljava/lang/ref/ReferenceQueue;";
const REF: &str = "Ljava/lang/ref/Reference;";
const WEAK: &str = "Ljava/lang/ref/WeakReference;";

pub(super) const TABLE: &[NativeEntry] = binding_table! {
    [QUEUE]
        instance "<init>" "()V" => queue_init;
        instance "poll" "()Ljava/lang/ref/Reference;" => poll;
    [WEAK] instance "<init>" ["(Ljava/lang/Object;)V", "(Ljava/lang/Object;Ljava/lang/ref/ReferenceQueue;)V"] => init;
    [REF]
        instance "get" "()Ljava/lang/Object;" => get;
        instance "clear" "()V" => clear;
        instance "enqueue" "()Z" => enqueue;
        instance "isEnqueued" "()Z" => is_enqueued;
};

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn weak_reference_does_not_keep_the_referent_alive_or_alias_reused_slots() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let reference = alloc(&mut vm, "Ljava/lang/ref/WeakReference;", Native::Opaque).unwrap();
        let target = vm.alloc_string("weak target");
        init(&mut vm, &[reference, target]).unwrap();
        vm.gc(&[reference.as_obj(), target.as_obj()]);
        assert_eq!(get(&mut vm, &[reference]).unwrap(), target);
        vm.gc(&[reference.as_obj()]);
        assert_eq!(get(&mut vm, &[reference]).unwrap(), JValue::Null);
        let replacement = vm.alloc_string("replacement");
        assert_ne!(get(&mut vm, &[reference]).unwrap(), replacement);
    }

    #[test]
    fn soft_queue_tracks_collection_but_never_requeues_or_resurrects() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let queue = alloc(&mut vm, QUEUE, Native::Opaque).unwrap();
        queue_init(&mut vm, &[queue]).unwrap();
        let reference = alloc(&mut vm, "Ljava/lang/ref/SoftReference;", Native::Opaque).unwrap();
        let target = vm.alloc_string("target");
        init(&mut vm, &[reference, target, queue]).unwrap();
        vm.gc(&[reference.as_obj(), target.as_obj()]);
        assert_eq!(poll(&mut vm, &[queue]).unwrap(), JValue::Null);
        vm.gc(&[reference.as_obj()]);
        assert_eq!(get(&mut vm, &[reference]).unwrap(), JValue::Null);
        assert_eq!(is_enqueued(&mut vm, &[reference]).unwrap(), JValue::Int(1));
        vm.gc(&[queue.as_obj()]);
        assert_eq!(poll(&mut vm, &[queue]).unwrap(), reference);
        assert_eq!(is_enqueued(&mut vm, &[reference]).unwrap(), JValue::Int(0));
        assert_eq!(enqueue(&mut vm, &[reference]).unwrap(), JValue::Int(0));
        assert_eq!(poll(&mut vm, &[queue]).unwrap(), JValue::Null);
    }
}
