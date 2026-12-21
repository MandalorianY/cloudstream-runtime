//! Character and CharSequence collection operations.

use super::*;

pub(super) fn stringskt_char_list(vm: &mut Vm, args: &[JValue]) -> R {
    let text = charseq_of(vm, args[0])?;
    let count = text.encode_utf16().count();
    vm.check_array_allocation("Ljava/lang/Character;", count)
        .map_err(nat_fatal)?;
    let mut chars = Vec::with_capacity(count);
    for unit in text.encode_utf16() {
        chars.push(box_value::<u16>(vm, unit)?);
    }
    list_alloc(vm, chars)
}

pub(super) fn chars_from_array(vm: &mut Vm, value: JValue) -> Result<Vec<char>, NatErr> {
    match payload(vm, value) {
        Some(Native::Array(ArrayData::Char(chars))) => Ok(chars
            .iter()
            .map(|value| char::from_u32(u32::from(*value)).unwrap_or('\u{fffd}'))
            .collect()),
        _ => Err(npe(vm)),
    }
}

pub(super) fn stringskt_chunked(vm: &mut Vm, args: &[JValue]) -> R {
    let s = charseq_of(vm, args[0])?;
    let size = int_of(vm, args[1]);
    if size <= 0 {
        return Err(iae(vm, format!("Size must be greater than zero: {size}")));
    }
    let chunks: Vec<String> = s
        .chars()
        .collect::<Vec<_>>()
        .chunks(size as usize)
        .map(|c| c.iter().collect::<String>())
        .collect();
    let mut items = Vec::new();
    for c in chunks {
        items.push(new_str(vm, &c));
    }
    list_alloc(vm, items)
}

pub(super) fn stringskt_first(vm: &mut Vm, args: &[JValue]) -> R {
    let s = charseq_of(vm, args[0])?;
    let Some(ch) = s.chars().next() else {
        return Err(guest_exception(
            vm,
            "Ljava/util/NoSuchElementException;",
            "Char sequence is empty.",
        ));
    };
    Ok(JValue::Int(ch as u32 as i32))
}

pub(super) fn stringskt_last(vm: &mut Vm, args: &[JValue]) -> R {
    let s = charseq_of(vm, args[0])?;
    let Some(ch) = s.chars().next_back() else {
        return Err(guest_exception(
            vm,
            "Ljava/util/NoSuchElementException;",
            "Char sequence is empty.",
        ));
    };
    Ok(JValue::Int(ch as u32 as i32))
}

pub(super) fn stringskt_zip(vm: &mut Vm, args: &[JValue]) -> R {
    let left = charseq_of(vm, args[0])?;
    let right = charseq_of(vm, args[1])?;
    let count = left
        .encode_utf16()
        .count()
        .min(right.encode_utf16().count());
    vm.check_array_allocation("Lkotlin/Pair;", count)
        .map_err(nat_fatal)?;
    let mut pairs = Vec::with_capacity(count);
    for (left, right) in left.encode_utf16().zip(right.encode_utf16()) {
        let left = box_value::<u16>(vm, left)?;
        let right = box_value::<u16>(vm, right)?;
        pairs.push(alloc(vm, "Lkotlin/Pair;", Native::Pair(left, right))?);
    }
    list_alloc(vm, pairs)
}

/// `StringsKt.withIndex(CharSequence)` — materializes a List of
/// kotlin.collections.IndexedValue (payload: Pair(index, boxed char)).
pub(super) fn stringskt_with_index(vm: &mut Vm, args: &[JValue]) -> R {
    let s = charseq_of(vm, args[0])?;
    let mut items = Vec::new();
    for (index, ch) in s.chars().enumerate() {
        let value = box_value::<u16>(vm, ch as u16)?;
        items.push(alloc(
            vm,
            "Lkotlin/collections/IndexedValue;",
            Native::Pair(JValue::Int(index as i32), value),
        )?);
    }
    list_alloc(vm, items)
}

pub(super) fn indexed_value_get_index(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Pair(index, _));
    Ok(*index)
}

pub(super) fn indexed_value_get_value(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Pair(_, value));
    Ok(*value)
}

pub(super) fn stringskt_slice(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    let (first, last) = match payload(vm, args[1]) {
        Some(Native::IntRange(f, l)) => (*f as usize, *l as usize),
        _ => return Err(npe(vm)),
    };
    let chars: Vec<char> = s.chars().collect();
    let start = first.min(chars.len());
    let end = (last + 1).min(chars.len());
    let out: String = if start <= end {
        chars[start..end].iter().collect()
    } else {
        String::new()
    };
    Ok(new_str(vm, &out))
}

/// `StringsKt.random(CharSequence, Random)` — random char or throw.
pub(super) fn stringskt_random(vm: &mut Vm, args: &[JValue]) -> R {
    let s = charseq_of(vm, args[0])?;
    let chars: Vec<char> = s.chars().collect();
    if chars.is_empty() {
        return Err(guest_exception(
            vm,
            "Ljava/util/NoSuchElementException;",
            "Char sequence is empty.",
        ));
    }
    let index = super::super::collections::kotlin_random_index(vm, args[1], chars.len() as i32)?;
    Ok(JValue::Int(chars[index as usize] as u32 as i32))
}

// kotlin.text.HexFormat
// ---------------------------------------------------------------------------

#[test]
fn char_sequence_mutable_list_uses_utf16_units() {
    with_vm(|vm| {
        let source = vm.alloc_string("a🎬");
        let list = vm
            .invoke_static(
                "Lkotlin/text/StringsKt;",
                "toMutableList",
                "(Ljava/lang/CharSequence;)Ljava/util/List;",
                vec![source],
            )
            .unwrap();
        assert_eq!(coll_elems(vm, list).unwrap().len(), 3);
        vm.invoke_virtual(list, "clear", "()V").unwrap();
        assert!(coll_elems(vm, list).unwrap().is_empty());
        assert_eq!(peek_str(vm, source), Some("a🎬"));
    });
}
