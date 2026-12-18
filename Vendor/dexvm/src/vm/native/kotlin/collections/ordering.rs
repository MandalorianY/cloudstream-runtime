//! Ordering, selection, and numeric reductions.

use super::*;

pub(super) fn collections_sum_int(vm: &mut Vm, args: &[JValue]) -> R {
    with_elements(vm, args[0], |vm, items| {
        items.iter().try_fold(0i32, |sum, &item| {
            (!item.is_null_ref()).then(|| sum.wrapping_add(int_of(vm, item)))
        })
    })?
    .map(JValue::Int)
    .ok_or_else(|| npe(vm))
}

pub(in super::super) fn sort_with_comparator(
    vm: &mut Vm,
    values: &mut [JValue],
    comparator: JValue,
) -> Result<(), NatErr> {
    vm.check_array_allocation("Ljava/lang/Object;", values.len())
        .map_err(nat_fatal)?;
    let floor = vm.arena.generation;
    let mut collect_at = vm.arena.live_count().saturating_add(1024);
    sort_snapshot(vm, values, |vm, left, right| {
        if vm.arena.live_count() >= collect_at {
            // The input handles predate the sort. Reclaim temporary objects from completed comparisons.
            vm.collect_since(floor, &[]);
            collect_at = vm.arena.live_count().saturating_add(1024);
        }
        let result = guest_compare(vm, comparator, left, right)?;
        Ok(int_of(vm, result).cmp(&0))
    })
}

/// Shared random-index picker: `nextInt(n)` through the Random receiver.
pub(in super::super) fn kotlin_random_index(
    vm: &mut Vm,
    random: JValue,
    n: i32,
) -> Result<i32, NatErr> {
    if n <= 0 {
        return Err(iae(vm, "Random range is empty."));
    }
    let r = inv_virt(vm, random, "nextInt", "(I)I", &[JValue::Int(n)])?;
    Ok(int_of(vm, r).max(0).min(n - 1))
}

pub(in super::super) fn collections_random_or_null(vm: &mut Vm, args: &[JValue]) -> R {
    let items = coll_elems(vm, args[0])?;
    if items.is_empty() {
        return Ok(JValue::Null);
    }
    let index = kotlin_random_index(vm, args[1], items.len() as i32)?;
    Ok(items[index as usize])
}

pub(in super::super) fn collections_sort_with_mut(vm: &mut Vm, args: &[JValue]) -> R {
    let mut values = match payload(vm, args[0]) {
        Some(Native::List(items)) => items.clone(),
        _ => return Err(iae(vm, "not a mutable list")),
    };
    sort_with_comparator(vm, &mut values, args[1])?;
    let Some(Native::List(dst)) = payload_mut(vm, args[0]) else {
        return Err(iae(vm, "not a mutable list"));
    };
    *dst = values;
    Ok(JValue::Null)
}

pub(in super::super) fn collections_max_or_null(vm: &mut Vm, args: &[JValue]) -> R {
    select_extreme(vm, args[0], Ordering::Less, java_cmp, false)
}

pub(in super::super) fn collections_min_or_null(vm: &mut Vm, args: &[JValue]) -> R {
    select_extreme(vm, args[0], Ordering::Greater, java_cmp, false)
}

pub(super) fn required_extreme<const MAX: bool>(vm: &mut Vm, args: &[JValue]) -> R {
    let order = if MAX {
        Ordering::Less
    } else {
        Ordering::Greater
    };
    let best = select_extreme(vm, args[0], order, java_cmp, true)?;
    if MAX && best.is_null() {
        return Err(no_such_elem(vm));
    }
    Ok(best)
}

pub(super) fn shuffled_with_random(vm: &mut Vm, args: &[JValue]) -> R {
    if args[1].is_null_ref() {
        return Err(npe(vm));
    }
    let mut items = coll_elems(vm, args[0])?;
    vm.retain_native_values(&items);
    for i in (1..items.len()).rev() {
        let j = kotlin_random_index(vm, args[1], (i + 1) as i32)?;
        items.swap(i, j as usize);
    }
    list_alloc(vm, items)
}

pub(in super::super) fn collections_shuffled(vm: &mut Vm, args: &[JValue]) -> R {
    let mut items = coll_elems(vm, args[0])?;
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos()) as u64;
    let mut state = seed
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    for i in (1..items.len()).rev() {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let j = (state % (i as u64 + 1)) as usize;
        items.swap(i, j);
    }
    list_alloc(vm, items)
}

pub(in super::super) fn collections_binary_search_default(vm: &mut Vm, args: &[JValue]) -> R {
    let items = coll_elems(vm, args[0])?;
    let key = args[1];
    let mask = int_of(vm, args[4]);
    let from = if mask & 2 != 0 {
        0
    } else {
        int_of(vm, args[2]).max(0) as usize
    };
    let to = if mask & 4 != 0 {
        items.len()
    } else {
        int_of(vm, args[3]).max(0) as usize
    };
    let mut lo = from;
    let mut hi = to;
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        match java_cmp(vm, items[mid], key)? {
            Ordering::Less => lo = mid + 1,
            Ordering::Greater => hi = mid,
            Ordering::Equal => {
                let mut first = mid;
                while first > from && java_cmp(vm, items[first - 1], key)? == Ordering::Equal {
                    first -= 1;
                }
                return Ok(JValue::Int(first as i32));
            }
        }
    }
    Ok(JValue::Int(-(lo as i32) - 1))
}

pub(super) fn double_extreme(
    vm: &mut Vm,
    source: JValue,
    max: bool,
) -> Result<Option<f64>, NatErr> {
    with_elements(vm, source, |vm, items| {
        items
            .iter()
            .map(|&item| double_of(vm, item))
            .reduce(|a, b| {
                if a.is_nan() || b.is_nan() {
                    f64::NAN
                } else if a == 0.0 && b == 0.0 {
                    // Kotlin orders -0.0 below +0.0, independent of operand order.
                    f64::from_bits(if max {
                        a.to_bits() & b.to_bits()
                    } else {
                        a.to_bits() | b.to_bits()
                    })
                } else if max {
                    a.max(b)
                } else {
                    a.min(b)
                }
            })
    })
}

pub(super) fn collections_max_double_or_null(vm: &mut Vm, args: &[JValue]) -> R {
    match double_extreme(vm, args[0], true)? {
        Some(value) => box_value::<f64>(vm, value),
        None => Ok(JValue::Null),
    }
}

pub(super) fn average_int(vm: &mut Vm, args: &[JValue]) -> R {
    with_elements(vm, args[0], |vm, values| {
        let sum: f64 = values.iter().map(|&v| f64::from(int_of(vm, v))).sum();
        JValue::Double(sum / values.len() as f64)
    })
}

fn select_extreme(
    vm: &mut Vm,
    collection: JValue,
    replace_on: Ordering,
    compare: impl Fn(&mut Vm, JValue, JValue) -> Result<Ordering, NatErr>,
    required: bool,
) -> R {
    let snapshot = coll_elems(vm, collection)?;
    vm.retain_native_values(&snapshot);
    let mut values = snapshot.into_iter();
    let Some(mut best) = values.next() else {
        return if required {
            Err(no_such_elem(vm))
        } else {
            Ok(JValue::Null)
        };
    };
    for value in values {
        if compare(vm, best, value)? == replace_on {
            best = value;
        }
    }
    Ok(best)
}

pub(super) fn extreme<const MAX: bool>(vm: &mut Vm, args: &[JValue]) -> R {
    let replace_on = if MAX {
        Ordering::Less
    } else {
        Ordering::Greater
    };
    select_extreme(
        vm,
        args[0],
        replace_on,
        |vm, best, value| {
            let cmp = guest_compare(vm, args[1], best, value)?;
            Ok(int_of(vm, cmp).cmp(&0))
        },
        false,
    )
}
