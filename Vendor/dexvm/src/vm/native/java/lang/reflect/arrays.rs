//! Reflective array allocation and element access.

use super::*;

pub(super) fn reflected_array<T>(
    vm: &mut Vm,
    value: JValue,
    read: impl FnOnce(&ArrayData) -> T,
) -> Result<T, NatErr> {
    if value.is_null_ref() {
        return Err(npe(vm));
    }
    match payload(vm, value) {
        Some(Native::Array(data)) => Ok(read(data)),
        _ => Err(iae(vm, "not an array")),
    }
}

pub(super) fn array_get(vm: &mut Vm, args: &[JValue]) -> R {
    let index = args[1].as_int();
    let result = reflected_array(vm, args[0], |data| {
        if index as usize >= data.len() {
            Err(data.len())
        } else {
            Ok((data.elem_desc(), data.get(index as usize)))
        }
    })?;
    let (desc, value) = result.map_err(|length| aioobe(vm, index, length as i32))?;
    box_reflection_value(vm, desc, value)
}

pub(super) fn array_new_instance(vm: &mut Vm, args: &[JValue]) -> R {
    let count = int_of(vm, args[1]);
    if count < 0 {
        return Err(NatErr::Throw(vm.err_neg_arr_size()));
    }
    if count > 1_000_000 {
        return Err(NatErr::Fatal(crate::vm::error::JvmError::Resolution(
            "array exceeds runtime limit".into(),
        )));
    }
    let descriptor = match payload(vm, args[0]) {
        Some(Native::ClassObj(ClassOrPrim::Class(class))) => vm
            .str_of(vm.classes[*class as usize].descriptor)
            .to_string(),
        Some(Native::ClassObj(ClassOrPrim::Primitive(code))) if *code != b'V' => {
            (*code as char).to_string()
        }
        _ => return Err(npe(vm)),
    };
    alloc_arr(vm, &descriptor, count as usize, || {
        ArrayData::new(&descriptor, count as usize)
    })
}
