use crate::vm::native::*;

const INT: &str = "Ljava/util/concurrent/atomic/AtomicIntegerArray;";
const LONG: &str = "Ljava/util/concurrent/atomic/AtomicLongArray;";

fn init(vm: &mut Vm, receiver: JValue, length: i32, element: &str) -> R {
    if length < 0 {
        return Err(NatErr::Throw(vm.err_neg_arr_size()));
    }
    let JValue::Obj(id) = receiver else {
        return Err(npe(vm));
    };
    vm.check_array_allocation(element, length as usize)
        .map_err(nat_fatal)?;
    vm.arena.objects[id as usize].native =
        Some(Native::Array(ArrayData::new(element, length as usize)));
    Ok(JValue::Null)
}

fn copy_init(vm: &mut Vm, args: &[JValue]) -> R {
    let JValue::Obj(id) = args[0] else {
        return Err(npe(vm));
    };
    let (data, element) = match payload(vm, args[1]) {
        Some(Native::Array(data @ ArrayData::Int(_))) => (data, "I"),
        Some(Native::Array(data @ ArrayData::Long(_))) => (data, "J"),
        _ => return Err(npe(vm)),
    };
    vm.check_array_allocation(element, data.len())
        .map_err(nat_fatal)?;
    vm.arena.objects[id as usize].native = Some(Native::Array(data.clone()));
    Ok(JValue::Null)
}

fn length(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Array(data));
    Ok(JValue::Int(data.len() as i32))
}

fn get(vm: &mut Vm, args: &[JValue]) -> R {
    let index = args[1].as_int();
    require_payload!(vm, args[0] => Native::Array(data));
    match data {
        ArrayData::Int(data) => data.get(index as usize).map(|&value| JValue::Int(value)),
        ArrayData::Long(data) => data.get(index as usize).map(|&value| JValue::Long(value)),
        _ => None,
    }
    .ok_or_else(|| ioobe(vm, index))
}

fn set(vm: &mut Vm, args: &[JValue]) -> R {
    let index = args[1].as_int();
    match payload_mut(vm, args[0]) {
        Some(Native::Array(ArrayData::Int(data))) if (index as usize) < data.len() => {
            data[index as usize] = args[2].as_int();
        }
        Some(Native::Array(ArrayData::Long(data))) if (index as usize) < data.len() => {
            let JValue::Long(value) = args[2] else {
                return Err(npe(vm));
            };
            data[index as usize] = value;
        }
        Some(Native::Array(_)) => return Err(ioobe(vm, index)),
        _ => return Err(npe(vm)),
    }
    Ok(JValue::Null)
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    [INT]
        instance "<init>" "(I)V" => |vm, args| init(vm, args[0], args[1].as_int(), "I");
        instance "<init>" "([I)V" => copy_init;
        instance "length" "()I" => length;
        instance "get" "(I)I" => get;
        instance "set" "(II)V" => set;
    [LONG]
        instance "<init>" "(I)V" => |vm, args| init(vm, args[0], args[1].as_int(), "J");
        instance "<init>" "([J)V" => copy_init;
        instance "length" "()I" => length;
        instance "get" "(I)J" => get;
        instance "set" "(IJ)V" => set;
};
