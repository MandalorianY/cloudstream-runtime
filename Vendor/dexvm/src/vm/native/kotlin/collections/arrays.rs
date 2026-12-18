//! Array transformations and Kotlin-specific bounds rules.

use super::*;

pub(in super::super) fn arrayskt_reversed_bytes(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Array(ArrayData::Byte(bytes)));
    let reversed = bytes.iter().rev().copied().collect::<Vec<_>>();
    alloc_arr(vm, "B", reversed.len(), || ArrayData::Byte(reversed))
}

pub(in super::super) fn arrayskt_plus_bytes(vm: &mut Vm, args: &[JValue]) -> R {
    let mut left =
        require_payload!(vm, args[0] => Native::Array(ArrayData::Byte(values)) => values.clone());
    require_payload!(vm, args[1] => Native::Array(ArrayData::Byte(right)));
    left.extend_from_slice(right);
    alloc_arr(vm, "B", left.len(), move || ArrayData::Byte(left))
}

// Kotlin clamps both bounds; Java Arrays.copyOfRange rejects invalid ranges.
pub(super) fn clamped_copy(vm: &mut Vm, args: &[JValue]) -> R {
    let from = int_of(vm, args[1]).max(0) as usize;
    let to = int_of(vm, args[2]).max(0) as usize;
    require_payload!(vm, args[0] => Native::Array(data));
    let end = to.min(data.len());
    let range = from.min(end)..end;
    let (element, copy) = match data {
        ArrayData::Byte(bytes) => ("B", ArrayData::Byte(bytes[range].to_vec())),
        ArrayData::Int(ints) => ("I", ArrayData::Int(ints[range].to_vec())),
        _ => return Err(npe(vm)),
    };
    alloc_arr(vm, element, copy.len(), move || copy)
}

pub(in super::super) fn arrayskt_int_to_list(vm: &mut Vm, args: &[JValue]) -> R {
    let values = require_payload!(vm, args[0] => Native::Array(ArrayData::Int(v)) =>
        v.iter().map(|x| JValue::Int(*x)).collect());
    list_alloc(vm, values)
}

// kotlin.collections audit-gap bridges
// ---------------------------------------------------------------------------

pub(super) fn primitive_array<T>(
    vm: &mut Vm,
    source: JValue,
    descriptor: &str,
    convert: impl Fn(&Vm, JValue) -> Option<T>,
    wrap: impl FnOnce(Vec<T>) -> ArrayData,
) -> R {
    let values = with_elements(vm, source, |vm, items| {
        items
            .iter()
            .map(|&item| convert(vm, item))
            .collect::<Option<Vec<_>>>()
    })?
    .ok_or_else(|| npe(vm))?;
    alloc_arr(vm, descriptor, values.len(), move || wrap(values))
}

pub(super) fn collections_to_boolean_array(vm: &mut Vm, args: &[JValue]) -> R {
    primitive_array(
        vm,
        args[0],
        "Z",
        |vm, v| (!v.is_null_ref()).then(|| bool_of(vm, v)),
        ArrayData::Bool,
    )
}

// Snapshot before boxing: guest allocation can move storage. Preserve the
// primitive wrapper type for callbacks (Byte and Character are not Integer).
fn boxed_prefix<T: ArrayElement + GuestPrimitive>(
    vm: &mut Vm,
    array: JValue,
    limit: usize,
) -> Result<Vec<JValue>, NatErr> {
    require_payload!(vm, array => Native::Array(data));
    let Some(values) = T::slice(data) else {
        return Err(npe(vm));
    };
    let snapshot = values[..limit.min(values.len())].to_vec();
    snapshot
        .into_iter()
        .map(|value| box_value(vm, value))
        .collect()
}

pub(super) fn join_array<T: ArrayElement + GuestPrimitive>(vm: &mut Vm, args: &[JValue]) -> R {
    let items = boxed_prefix::<T>(vm, args[0], usize::MAX)?;
    join_to_string_with_items(vm, &items, args)
}

fn append_reference_array(vm: &mut Vm, left: JValue, tail: &[JValue]) -> R {
    require_payload!(vm, left => Native::Array(ArrayData::Obj(values)));
    let len = values.len().saturating_add(tail.len());
    let class = vm.object_class(left).ok_or_else(|| npe(vm))?;
    let descriptor = vm.str_of(vm.classes[class as usize].descriptor).to_owned();
    let component = descriptor.strip_prefix('[').ok_or_else(|| npe(vm))?;
    vm.execution.check().map_err(nat_fatal)?;
    vm.check_array_allocation(component, len)
        .map_err(nat_fatal)?;

    // Kotlin copies the left array with its actual JVM class before appending.
    // Validate new stores against that component, not the erased signature.
    let mut component_class = None;
    for (i, &item) in tail.iter().enumerate() {
        if i % 256 == 0 {
            vm.execution.check().map_err(nat_fatal)?;
        }
        if item.is_null_ref() {
            continue;
        }
        let target = match component_class {
            Some(target) => target,
            None => {
                let target = vm.ensure_class_by_desc(component).map_err(nat_fatal)?;
                component_class = Some(target);
                target
            }
        };
        let actual = match item {
            JValue::Obj(id) => vm.arena.get(id).map(|object| object.class),
            _ => None,
        };
        if !matches!(actual, Some(actual) if vm.is_assignable(actual, target).map_err(nat_fatal)?) {
            return Err(NatErr::Throw(vm.throwable_of(
                "Ljava/lang/ArrayStoreException;",
                "incompatible array element",
            )));
        }
    }

    require_payload!(vm, left => Native::Array(ArrayData::Obj(values)));
    let mut result = Vec::with_capacity(len);
    result.extend_from_slice(values);
    result.extend_from_slice(tail);
    Ok(JValue::Obj(vm.arena.alloc(
        class,
        Vec::new(),
        Some(Native::Array(ArrayData::Obj(result))),
    )))
}

pub(in super::super) fn arrayskt_plus_all(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Array(ArrayData::Obj(_)));
    let tail = coll_elems(vm, args[1])?;
    append_reference_array(vm, args[0], &tail)
}

pub(in super::super) fn arrayskt_plus_elem(vm: &mut Vm, args: &[JValue]) -> R {
    append_reference_array(vm, args[0], &args[1..2])
}

pub(in super::super) fn arrayskt_plus_byte_elem(vm: &mut Vm, args: &[JValue]) -> R {
    let mut left =
        require_payload!(vm, args[0] => Native::Array(ArrayData::Byte(values)) => values.clone());
    left.push(int_of(vm, args[1]) as i8);
    alloc_arr(vm, "B", left.len(), move || ArrayData::Byte(left))
}

pub(in super::super) fn arrayskt_sum_int(vm: &mut Vm, args: &[JValue]) -> R {
    let sum = require_payload!(vm, args[0] => Native::Array(ArrayData::Int(values)) =>
        values.iter().copied().fold(0i32, i32::wrapping_add));
    Ok(JValue::Int(sum))
}

fn slice_bounds(vm: &mut Vm, range: JValue) -> Result<(usize, usize), NatErr> {
    require_payload!(vm, range => Native::IntRange(first, last));
    Ok((*first as usize, (i64::from(*last) + 1).max(0) as usize))
}

pub(in super::super) fn arrayskt_slice_obj(vm: &mut Vm, args: &[JValue]) -> R {
    let (first, last) = slice_bounds(vm, args[1])?;
    let slice = with_elements(vm, args[0], |_, items| {
        let end = last.min(items.len());
        items[first.min(end)..end].to_vec()
    })?;
    list_alloc(vm, slice)
}

pub(in super::super) fn arrayskt_slice_array_bytes(vm: &mut Vm, args: &[JValue]) -> R {
    let (first, last) = slice_bounds(vm, args[1])?;
    require_payload!(vm, args[0] => Native::Array(ArrayData::Byte(data)));
    let end = last.min(data.len());
    let slice = data[first.min(end)..end].to_vec();
    alloc_arr(vm, "B", slice.len(), move || ArrayData::Byte(slice))
}

/// Plain and default-argument overloads share the same bounds policy.
pub(super) fn copy_into<T: ArrayElement>(vm: &mut Vm, args: &[JValue]) -> R {
    let (src, dst) = (args[0], args[1]);
    require_payload!(vm, src => Native::Array(a));
    require_payload!(vm, dst => Native::Array(b));
    let (Some(a), Some(b)) = (T::slice(a), T::slice(b)) else {
        return Err(npe(vm));
    };
    let (src_len, dst_len) = (a.len(), b.len());
    let mask = args.get(5).map_or(0, |&v| int_of(vm, v));
    let index = |i: usize, bit, default| {
        if mask & bit != 0 {
            default
        } else {
            int_of(vm, args[i]).max(0) as usize
        }
    };
    let offset = index(2, 2, 0);
    let start = index(3, 4, 0);
    let end = index(4, 8, src_len).min(src_len);
    let len = end
        .saturating_sub(start)
        .min(dst_len.saturating_sub(offset));
    copy_array_region(vm, src, start, dst, offset, len)?;
    Ok(dst)
}

pub(super) fn fill_default<T: ArrayElement>(vm: &mut Vm, args: &[JValue], value: JValue) -> R {
    let mask = int_of(vm, args[4]);
    let from = if mask & 2 != 0 {
        0
    } else {
        int_of(vm, args[2]).max(0) as usize
    };
    let to = if mask & 4 != 0 {
        usize::MAX
    } else {
        int_of(vm, args[3]).max(0) as usize
    };
    require_payload!(mut vm, args[0] => Native::Array(data));
    if T::slice(data).is_none() {
        return Err(npe(vm));
    }
    let end = to.min(data.len());
    data.fill(from.min(end)..end, value);
    Ok(JValue::Null)
}

pub(super) fn boxed_list<T: ArrayElement + GuestPrimitive>(
    vm: &mut Vm,
    array: JValue,
    limit: usize,
) -> R {
    let items = boxed_prefix::<T>(vm, array, limit)?;
    list_alloc(vm, items)
}

pub(super) fn arrayskt_take_objects(vm: &mut Vm, args: &[JValue]) -> R {
    let count = usize::try_from(int_of(vm, args[1])).map_err(|_| iae(vm, "negative item count"))?;
    let items = coll_elems(vm, args[0])?;
    list_alloc(vm, items.into_iter().take(count).collect())
}

// kotlin.collections.SetsKt audit-gap bridges
// ---------------------------------------------------------------------------

pub(super) fn arrays_require_no_nulls(vm: &mut Vm, args: &[JValue]) -> R {
    if with_elements(vm, args[0], |_, values| {
        values.iter().any(JValue::is_null_ref)
    })? {
        return Err(iae(vm, "null element in array"));
    }
    Ok(args[0])
}
