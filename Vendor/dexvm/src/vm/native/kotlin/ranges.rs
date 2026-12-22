//! Kotlin ranges and primitive iterator registrations.
use crate::vm::native::*;

pub(super) fn rangeskt_until(vm: &mut Vm, args: &[JValue]) -> R {
    let first = int_of(vm, args[0]);
    let last = int_of(vm, args[1]).saturating_sub(1);
    alloc(
        vm,
        "Lkotlin/ranges/IntRange;",
        Native::IntRange(first, last),
    )
}

pub(super) fn int_range_init(vm: &mut Vm, args: &[JValue]) -> R {
    let first = int_of(vm, args[1]);
    let last = int_of(vm, args[2]);
    require_payload!(mut vm, args[0] => Native::IntRange(dst_first, dst_last));
    *dst_first = first;
    *dst_last = last;
    Ok(JValue::Null)
}

pub(super) fn int_range_get_first(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::IntRange(f, _));
    Ok(JValue::Int(*f))
}

pub(super) fn int_range_get_last(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::IntRange(_, l));
    Ok(JValue::Int(*l))
}

pub(super) fn int_iterator_init(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => n);
    match n {
        Native::IntRange(..) | Native::IntProgressionIterator { .. } => {
            *n = Native::IntProgressionIterator {
                next: 0,
                last: -1,
                step: 1,
                has_next: false,
            }
        }
        _ => return Err(npe(vm)),
    }
    Ok(JValue::Null)
}

pub(super) fn int_iterator_next_int(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::IntProgressionIterator { next, last, step, has_next });
    if !has_next {
        return Err(no_such_elem(vm));
    }
    let v = *next;
    let end = v == *last;
    let following = if end {
        v
    } else {
        v.checked_add(*step)
            .ok_or_else(|| iae(vm, "progression iterator overflow"))?
    };
    if let Some(Native::IntProgressionIterator { next, has_next, .. }) = payload_mut(vm, args[0]) {
        *has_next = !end;
        *next = following;
    }
    Ok(JValue::Int(v))
}

pub(super) fn int_iterator_has_next(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::IntProgressionIterator { has_next, .. });
    Ok(JValue::Int(i32::from(*has_next)))
}
fn progression_iterator(vm: &mut Vm, args: &[JValue]) -> R {
    let (next, last, step) = progression_bounds(vm, args[0])?;
    alloc(
        vm,
        "Lkotlin/collections/IntIterator;",
        Native::IntProgressionIterator {
            next,
            last,
            step,
            has_next: if step > 0 { next <= last } else { next >= last },
        },
    )
}
fn coerce_in<T: Operand>(vm: &mut Vm, args: &[JValue]) -> R {
    let value = T::read(vm, args[0]);
    let min = T::read(vm, args[1]);
    let max = T::read(vm, args[2]);
    if min > max {
        return Err(iae(vm, "cannot coerce a value into an empty range"));
    }
    // Ordinary comparisons preserve signed zero and leave NaN untouched.
    let result = if value < min {
        min
    } else if value > max {
        max
    } else {
        value
    };
    Ok(result.register())
}

pub(super) fn progression_last_element(_vm: &mut Vm, args: &[JValue]) -> R {
    let (first, last, step) = (args[0].as_int(), args[1].as_int(), args[2].as_int());
    if step == 0 {
        return Ok(JValue::Int(last));
    }
    Ok(JValue::Int(if step > 0 {
        last - (last - first).rem_euclid(step)
    } else {
        last + (first - last).rem_euclid(-step)
    }))
}

fn progression_bounds(vm: &mut Vm, v: JValue) -> Result<(i32, i32, i32), NatErr> {
    match payload(vm, v) {
        Some(Native::IntProgression(first, last, step)) => Ok((*first, *last, *step)),
        Some(Native::IntRange(first, last)) => Ok((*first, *last, 1)),
        _ => Err(npe(vm)),
    }
}

pub(super) fn rangeskt_down_to(vm: &mut Vm, args: &[JValue]) -> R {
    let first = int_of(vm, args[0]);
    let last = int_of(vm, args[1]);
    alloc(
        vm,
        "Lkotlin/ranges/IntProgression;",
        Native::IntProgression(first, last, -1),
    )
}

pub(super) fn progression_step(vm: &mut Vm, args: &[JValue]) -> R {
    let (first, last, old_step) = progression_bounds(vm, args[0])?;
    let step = int_of(vm, args[1]);
    if step <= 0 {
        return Err(NatErr::Throw(vm.throwable_of(
            "Ljava/lang/IllegalArgumentException;",
            format!("Step must be positive, was: {step}"),
        )));
    }
    // Real Kotlin `IntProgression.step`: the direction follows the
    // original progression and the last element is recomputed so the
    // stepped progression covers only values reachable by the new step
    // (e.g. `(0 until 20).step(5)` has last 15, not 19).
    let step = if old_step > 0 { step } else { -step };
    let new_last = if step > 0 {
        if first >= last {
            last
        } else {
            last - (last - first).rem_euclid(step)
        }
    } else if first <= last {
        last
    } else {
        last + (first - last).rem_euclid(-step)
    };
    alloc(
        vm,
        "Lkotlin/ranges/IntProgression;",
        Native::IntProgression(first, new_last, step),
    )
}

pub(super) fn progression_reversed(vm: &mut Vm, args: &[JValue]) -> R {
    let (first, last, step) = progression_bounds(vm, args[0])?;
    if step == i32::MIN {
        return Err(guest_exception(
            vm,
            "Ljava/lang/ArithmeticException;",
            "step overflow",
        ));
    }
    alloc(
        vm,
        "Lkotlin/ranges/IntProgression;",
        Native::IntProgression(last, first, -step),
    )
}

pub(super) fn progression_get_last(vm: &mut Vm, args: &[JValue]) -> R {
    let (_, last, _) = progression_bounds(vm, args[0])?;
    Ok(JValue::Int(last))
}

fn progression_bound_box(vm: &mut Vm, v: JValue, pick_last: bool) -> R {
    let (first, last, _) = progression_bounds(vm, v)?;
    box_value::<i32>(vm, if pick_last { last } else { first })
}

pub(super) fn char_range_init(vm: &mut Vm, args: &[JValue]) -> R {
    let first = int_of(vm, args[1]);
    let last = int_of(vm, args[2]);
    require_payload!(mut vm, args[0] => Native::CharRange(dst_first, dst_last));
    *dst_first = first;
    *dst_last = last;
    Ok(JValue::Null)
}

pub(super) fn long_range_init(vm: &mut Vm, args: &[JValue]) -> R {
    let first = long_of(vm, args[1]);
    let last = long_of(vm, args[2]);
    require_payload!(mut vm, args[0] => Native::LongRange(dst_first, dst_last));
    *dst_first = first;
    *dst_last = last;
    Ok(JValue::Null)
}

pub(super) fn rangeskt_until_long(vm: &mut Vm, args: &[JValue]) -> R {
    let first = long_of(vm, args[0]);
    let (first, last) = match long_of(vm, args[1]).checked_sub(1) {
        Some(last) => (first, last),
        None => (1, 0),
    };
    alloc(
        vm,
        "Lkotlin/ranges/LongRange;",
        Native::LongRange(first, last),
    )
}

pub(super) fn rangeskt_random(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::IntRange(first, last));
    if first > last {
        return Err(guest_exception(
            vm,
            "Ljava/lang/IllegalArgumentException;",
            "empty random range",
        ));
    }
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    Ok(JValue::Int(
        first + (seed % (last - first + 1) as u32) as i32,
    ))
}

fn ordered_upper_bound<T: PartialOrd>(value: T, maximum: T) -> T {
    // Kotlin uses an ordered comparison, preserving NaN and signed zero.
    if value > maximum {
        maximum
    } else {
        value
    }
}

fn coerce_in_long(vm: &mut Vm, args: &[JValue]) -> R {
    let lower = long_of(vm, args[1]);
    let upper = long_of(vm, args[2]);
    if lower > upper {
        return Err(iae(vm, "empty coercion range"));
    }
    Ok(JValue::Long(long_of(vm, args[0]).clamp(lower, upper)))
}
fn coerce_in_closed_range(vm: &mut Vm, args: &[JValue]) -> R {
    let value = int_of(vm, args[0]);
    let start = vm
        .invoke_virtual(args[1], "getStart", "()Ljava/lang/Comparable;")
        .map_err(nat_fatal)
        .map(|v| int_of(vm, v))?;
    let end = vm
        .invoke_virtual(args[1], "getEndInclusive", "()Ljava/lang/Comparable;")
        .map_err(nat_fatal)
        .map(|v| int_of(vm, v))?;
    Ok(JValue::Int(value.max(start).min(end)))
}

/// `CharIterator.nextChar()` — cursor is a CharRange payload (mirrors the
/// IntIterator handling).
fn char_iterator_next_char(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::CharRange(f, l));
    if f > l {
        return Err(no_such_elem(vm));
    }
    let v = *f;
    if let Some(Native::CharRange(f2, _)) = payload_mut(vm, args[0]) {
        *f2 += 1;
    }
    Ok(JValue::Int(v))
}

fn int_range_contains(vm: &mut Vm, args: &[JValue]) -> R {
    let (first, last, step) = progression_bounds(vm, args[0])?;
    let value = int_of(vm, args[1]);
    Ok(JValue::Int(i32::from(
        step > 0 && value >= first && value <= last,
    )))
}
fn random_long_range(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => &Native::LongRange(first, last));
    if first > last {
        return Err(no_such_elem(vm));
    }
    if first == i64::MIN && last == i64::MAX {
        return inv_virt(vm, args[1], "nextLong", "()J", &[]);
    }
    // nextLong excludes the upper endpoint. Shift the interval when MAX is included.
    let shift = i64::from(last == i64::MAX);
    let bounds = [JValue::Long(first - shift), JValue::Long(last - shift + 1)];
    let result = inv_virt(vm, args[1], "nextLong", "(JJ)J", &bounds)?;
    Ok(JValue::Long(long_of(vm, result).wrapping_add(shift)))
}

const FLOAT_RANGE: &str = "Lkotlin/ranges/ClosedFloatRange;";
const DOUBLE_RANGE: &str = "Lkotlin/ranges/ClosedDoubleRange;";
fn bounds(vm: &mut Vm, v: JValue) -> Result<(f64, f64), NatErr> {
    if let Some(Native::List(values)) = payload(vm, v) {
        if let [JValue::Double(start), JValue::Double(end)] = values.as_slice() {
            return Ok((*start, *end));
        }
    }
    Err(iae(vm, "invalid floating-point range"))
}
fn contains_double(vm: &mut Vm, a: &[JValue]) -> R {
    if a[1].is_null_ref() {
        return Err(npe(vm));
    }
    let (start, end) = bounds(vm, a[0])?;
    let value = double_of(vm, a[1]);
    Ok(JValue::Int(i32::from(start <= value && value <= end)))
}
fn endpoint<const FLOAT: bool>(vm: &mut Vm, v: JValue, first: bool) -> R {
    let (start, end) = bounds(vm, v)?;
    let value = if first { start } else { end };
    if FLOAT {
        box_value::<f32>(vm, value as f32)
    } else {
        box_value::<f64>(vm, value)
    }
}
fn floating_range(vm: &mut Vm, a: &[JValue], class: &str) -> R {
    let bounds = vec![
        JValue::Double(double_of(vm, a[0])),
        JValue::Double(double_of(vm, a[1])),
    ];
    alloc(vm, class, Native::List(bounds))
}

fn range_is_empty(vm: &mut Vm, a: &[JValue]) -> R {
    let (start, end) = bounds(vm, a[0])?;
    Ok(JValue::Int(i32::from(
        start.is_nan() || end.is_nan() || start > end,
    )))
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Lkotlin/ranges/RangesKt;"]
        static "rangeTo" "(FF)Lkotlin/ranges/ClosedFloatingPointRange;" => |vm, a| floating_range(vm,a,FLOAT_RANGE);
        static "rangeTo" "(DD)Lkotlin/ranges/ClosedFloatingPointRange;" => |vm, a| floating_range(vm,a,DOUBLE_RANGE);
    ["Lkotlin/ranges/ClosedFloatingPointRange;"] instance "contains" "(Ljava/lang/Comparable;)Z" => contains_double;
    [DOUBLE_RANGE]
        instance "contains" ["(Ljava/lang/Comparable;)Z", "(D)Z"] => contains_double;
        instance "getStart" "()Ljava/lang/Comparable;" => |vm,a|endpoint::<false>(vm,a[0],true);
        instance "getEndInclusive" "()Ljava/lang/Comparable;" => |vm,a|endpoint::<false>(vm,a[0],false);
        instance "lessThanOrEquals" "(Ljava/lang/Comparable;Ljava/lang/Comparable;)Z" => |vm,a|Ok(JValue::Int(i32::from(double_of(vm,a[1])<=double_of(vm,a[2]))));
        instance "isEmpty" "()Z" => range_is_empty;
    [FLOAT_RANGE]
        instance "contains" ["(Ljava/lang/Comparable;)Z", "(F)Z"] => contains_double;
        instance "getStart" "()Ljava/lang/Comparable;" => |vm,a|endpoint::<true>(vm,a[0],true);
        instance "getEndInclusive" "()Ljava/lang/Comparable;" => |vm,a|endpoint::<true>(vm,a[0],false);
        instance "lessThanOrEquals" "(Ljava/lang/Comparable;Ljava/lang/Comparable;)Z" => |vm,a|Ok(JValue::Int(i32::from(double_of(vm,a[1])<=double_of(vm,a[2]))));
        instance "isEmpty" "()Z" => range_is_empty;
    ["Lkotlin/ranges/RangesKt;"] static "random" "(Lkotlin/ranges/LongRange;Lkotlin/random/Random;)J" => random_long_range;
    ["Lkotlin/ranges/LongRange;"]
        instance "contains" "(J)Z" => |vm, args| {
            require_payload!(vm, args[0] => Native::LongRange(first, last));
            let value = long_of(vm, args[1]);
            Ok(JValue::Int((*first <= value && value <= *last).into()))
        };
    ["Lkotlin/ranges/RangesKt;"]
        static "until" "(IJ)Lkotlin/ranges/LongRange;" => rangeskt_until_long;
        static "until" "(JI)Lkotlin/ranges/LongRange;" => rangeskt_until_long;
        static "coerceAtLeast" "(FF)F" => |vm, args| {
            let value = float_of(vm, args[0]);
            let low = float_of(vm, args[1]);
            Ok(JValue::Float(if value < low { low } else { value }))
        };
        static "coerceIn" "(JJJ)J" => coerce_in_long;
        static "coerceAtMost" "(JJ)J" => typed!(|a: i64, b: i64| a.min(b));
        static "coerceAtMost" "(DD)D" =>
            |vm, args| Ok(JValue::Double(ordered_upper_bound(double_of(vm, args[0]), double_of(vm, args[1]))));
        static "coerceAtMost" "(FF)F" =>
            |vm, args| Ok(JValue::Float(ordered_upper_bound(float_of(vm, args[0]), float_of(vm, args[1]))));
        static "coerceIn" "(FFF)F" => coerce_in::<f32>;
        static "coerceIn" "(DDD)D" => coerce_in::<f64>;
    ["Lkotlin/ranges/IntProgression;"]
        instance "iterator" ["()Lkotlin/collections/IntIterator;", "()Ljava/util/Iterator;"] => progression_iterator;
    ["Lkotlin/collections/IntIterator;"]
        instance "next" "()Ljava/lang/Object;" => |vm, args| {
            let value = int_iterator_next_int(vm, args)?;
            box_value::<i32>(vm, value.as_int())
        };
    ["Lkotlin/ranges/IntRange;"] instance "contains" "(I)Z" => int_range_contains;
    ["Lkotlin/ranges/RangesKt;"]
        static "coerceIn" "(III)I" => coerce_in::<i32>;
        static "coerceIn" "(ILkotlin/ranges/ClosedRange;)I" => coerce_in_closed_range;
        static "coerceAtLeast" "(II)I" => |_, args| Ok(JValue::Int(args[0].as_int().max(args[1].as_int())));
        static "coerceAtLeast" "(JJ)J" => typed!(|a: i64, b: i64| a.max(b));
        static "coerceAtMost" "(II)I" => |_, args| Ok(JValue::Int(args[0].as_int().min(args[1].as_int())));
        static "downTo" "(II)Lkotlin/ranges/IntProgression;" => rangeskt_down_to;
        static "step" "(Lkotlin/ranges/IntProgression;I)Lkotlin/ranges/IntProgression;" => progression_step;
        static "reversed" "(Lkotlin/ranges/IntProgression;)Lkotlin/ranges/IntProgression;" => progression_reversed;
        static "until" "(JJ)Lkotlin/ranges/LongRange;" => rangeskt_until_long;
        static "random" "(Lkotlin/ranges/IntRange;Lkotlin/random/Random;)I" => rangeskt_random;
    ["Lkotlin/ranges/IntProgression;"]
        instance "getFirst" "()I" => |vm, args| {
            let (first, _, _) = progression_bounds(vm, args[0])?;
            Ok(JValue::Int(first))
        };
        instance "getLast" "()I" => progression_get_last;
        instance "getStep" "()I" => |vm, args| {
            let (_, _, step) = progression_bounds(vm, args[0])?;
            Ok(JValue::Int(step))
        };
        instance "getStart" "()Ljava/lang/Comparable;" => |vm, args| progression_bound_box(vm, args[0], false);
        instance "getEndInclusive" "()Ljava/lang/Comparable;" => |vm, args| progression_bound_box(vm, args[0], true);
    ["Lkotlin/ranges/CharRange;"]
        instance "<init>" "(CC)V" => char_range_init;
        instance "getFirst" "()C" => getter!(CharRange(f, _) => JValue::Int(*f));
        instance "getLast" "()C" => getter!(CharRange(_, l) => JValue::Int(*l));
    ["Lkotlin/ranges/LongRange;"]
        instance "<init>" "(JJ)V" => long_range_init;
        instance "getFirst" "()J" => getter!(LongRange(f, _) => JValue::Long(*f));
        instance "getLast" "()J" => getter!(LongRange(_, l) => JValue::Long(*l));
    ["Lkotlin/internal/ProgressionUtilKt;"] static "getProgressionLastElement" "(III)I" => progression_last_element;
    ["Lkotlin/ranges/IntRange;"]
        instance "<init>" "(II)V" => int_range_init;
        instance "getFirst" "()I" => int_range_get_first;
        instance "getLast" "()I" => int_range_get_last;
    ["Lkotlin/ranges/RangesKt;"] static "until" "(II)Lkotlin/ranges/IntRange;" => rangeskt_until;
    ["Lkotlin/collections/IntIterator;"]
        instance "<init>" "()V" => int_iterator_init;
        instance "nextInt" "()I" => int_iterator_next_int;
        instance "hasNext" "()Z" => int_iterator_has_next;
    ["Lkotlin/collections/CharIterator;"] instance "nextChar" "()C" => char_iterator_next_char;
};

#[test]
fn long_random_includes_max_without_overflow() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let rng = alloc(&mut vm, "Lkotlin/random/Random$Default;", Native::Opaque).unwrap();
    for x in [i64::MIN, 0, i64::MAX] {
        let range = alloc(
            &mut vm,
            "Lkotlin/ranges/LongRange;",
            Native::LongRange(x, x),
        )
        .unwrap();
        assert_eq!(
            random_long_range(&mut vm, &[range, rng]).unwrap(),
            JValue::Long(x)
        );
    }
    let empty = rangeskt_until_long(&mut vm, &[JValue::Int(0), JValue::Long(i64::MIN)]).unwrap();
    assert!(random_long_range(&mut vm, &[empty, rng]).is_err());
}

#[test]
fn closed_double_range_includes_endpoints_and_excludes_nan() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let range = vm
        .invoke_static(
            "Lkotlin/ranges/RangesKt;",
            "rangeTo",
            "(DD)Lkotlin/ranges/ClosedFloatingPointRange;",
            vec![JValue::Double(-0.25), JValue::Double(1.5)],
        )
        .unwrap();
    for (number, expected) in [(-0.25, 1), (1.5, 1), (1.6, 0), (f64::NAN, 0)] {
        let value = box_value::<f64>(&mut vm, number).unwrap();
        assert_eq!(
            inv_virt(
                &mut vm,
                range,
                "contains",
                "(Ljava/lang/Comparable;)Z",
                &[value]
            )
            .unwrap(),
            JValue::Int(expected)
        );
    }
}

#[test]
fn long_until_int_widens_before_subtracting() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let range = vm
        .invoke_static(
            "Lkotlin/ranges/RangesKt;",
            "until",
            "(JI)Lkotlin/ranges/LongRange;",
            vec![JValue::Long(i64::MIN), JValue::Int(i32::MIN)],
        )
        .unwrap();
    assert!(matches!(
        payload(&vm, range),
        Some(Native::LongRange(i64::MIN, -2147483649))
    ));
}
