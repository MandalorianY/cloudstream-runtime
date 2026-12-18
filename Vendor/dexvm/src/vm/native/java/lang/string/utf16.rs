//! Java UTF-16 indexing, comparison, and code-point operations.

use super::*;

pub(crate) fn string_char_at(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(s) = peek_str(vm, args[0]) else {
        return Err(npe(vm));
    };
    let i = int_of(vm, args[1]);
    if i < 0 {
        return Err(sioobe(vm, format!("String index out of range: {i}")));
    }
    match char_at(s, i as usize) {
        Some(c) => Ok(JValue::Int(i32::from(c))),
        None => Err(sioobe(vm, format!("String index out of range: {i}"))),
    }
}

pub(super) fn string_code_points(vm: &mut Vm, args: &[JValue]) -> R {
    if peek_str(vm, args[0]).is_none() {
        return Err(npe(vm));
    }
    alloc(
        vm,
        "Ljava/util/stream/IntStream;",
        Native::ArrayStream(Some(args[0])),
    )
}

pub(super) fn code_points_to_array(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::ArrayStream(source));
    let Some(source) = source.take() else {
        return Err(guest_exception(
            vm,
            "Ljava/lang/IllegalStateException;",
            "stream has already been consumed",
        ));
    };
    let Some(text) = peek_str(vm, source) else {
        return Err(npe(vm));
    };
    let len = if text.is_ascii() {
        text.len()
    } else {
        text.chars().count()
    };
    vm.check_array_allocation("I", len).map_err(nat_fatal)?;
    let Some(text) = peek_str(vm, source) else {
        return Err(npe(vm));
    };
    let points = text.chars().map(|point| point as i32).collect();
    alloc_arr(vm, "I", len, move || ArrayData::Int(points))
}

pub(super) fn string_code_point_at(vm: &mut Vm, args: &[JValue]) -> R {
    let index = int_of(vm, args[1]);
    let Some(text) = peek_str(vm, args[0]) else {
        return Err(npe(vm));
    };
    let code_point = usize::try_from(index).ok().and_then(|index| {
        if text.is_ascii() {
            return text.as_bytes().get(index).copied().map(i32::from);
        }
        let mut units = text.encode_utf16().skip(index);
        let first = units.next()?;
        let scalar = char::decode_utf16(std::iter::once(first).chain(units.take(1))).next()?;
        Some(scalar.map_or(i32::from(first), |character| character as i32))
    });
    code_point
        .map(JValue::Int)
        .ok_or_else(|| sioobe(vm, format!("String index out of range: {index}")))
}

pub(crate) fn string_equals(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(s) = peek_str(vm, args[0]) else {
        return Err(npe(vm));
    };
    let t = peek_str(vm, args[1]);
    Ok(JValue::Int(i32::from(t.is_some_and(|t| t == s))))
}

pub(crate) fn string_hash_code(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(s) = peek_str(vm, args[0]) else {
        return Err(npe(vm));
    };
    let mut h: i64 = 0;
    for u in s.encode_utf16() {
        h = (h * 31 + i64::from(u)) & 0xFFFF_FFFF;
    }
    Ok(JValue::Int(h as i32))
}

pub(crate) fn string_substring(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    let begin = int_of(vm, args[1]);
    let end = if args.len() > 2 {
        int_of(vm, args[2])
    } else {
        u16len(&s) as i32
    };
    let v = u16(&s);
    if begin < 0 || end < begin || end as usize > v.len() {
        return Err(sioobe(
            vm,
            format!("begin {begin}, end {end}, length {}", v.len()),
        ));
    }
    Ok(new_str(vm, &u16str(&v[begin as usize..end as usize])))
}

// Java offsets are UTF-16 code units, including offsets inside a surrogate
// pair. Traverse only the requested range without allocating two u16 buffers.
pub(super) fn matching_region(left: &str, a: i32, right: &str, b: i32, length: i32) -> bool {
    if a < 0 || b < 0 {
        return false;
    }
    if length <= 0 {
        return i64::from(a) + i64::from(length) <= left.encode_utf16().count() as i64
            && i64::from(b) + i64::from(length) <= right.encode_utf16().count() as i64;
    }
    let mut left = left.encode_utf16().skip(a as usize);
    let mut right = right.encode_utf16().skip(b as usize);
    (0..length).all(|_| matches!((left.next(), right.next()), (Some(x), Some(y)) if x == y))
}

pub(super) fn string_region_matches(vm: &mut Vm, args: &[JValue]) -> R {
    let left = jstr(vm, args[0])?;
    let right = jstr(vm, args[2])?;
    let matched = matching_region(
        &left,
        args[1].as_int(),
        &right,
        args[3].as_int(),
        args[4].as_int(),
    );
    Ok(JValue::Int(i32::from(matched)))
}

pub(crate) fn string_starts_with(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    let p = jstr(vm, args[1])?;
    let Some(offset) = args.get(2) else {
        return Ok(JValue::Int(i32::from(s.starts_with(&p))));
    };
    let off = int_of(vm, *offset) as usize;
    let sv = u16(&s);
    let pv = u16(&p);
    let result = sv.get(off..).is_some_and(|suffix| {
        if args
            .get(3)
            .is_some_and(|ignore_case| ignore_case.as_int() != 0)
        {
            suffix.get(..pv.len()).is_some_and(|region| {
                String::from_utf16_lossy(region).to_lowercase() == p.to_lowercase()
            })
        } else {
            suffix.starts_with(&pv)
        }
    });
    Ok(JValue::Int(i32::from(result)))
}

pub(crate) fn string_index_of_char(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    let c = int_of(vm, args[1]) as u16;
    let from = if args.len() > 2 {
        int_of(vm, args[2]).max(0) as usize
    } else {
        0
    };
    let v = u16(&s);
    let idx = v
        .iter()
        .enumerate()
        .skip(from)
        .find(|&(_, &u)| u == c)
        .map(|(i, _)| i);
    Ok(JValue::Int(idx.map_or(-1, |i| i as i32)))
}

pub(crate) fn string_last_index_of_char(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    let c = int_of(vm, args[1]) as u16;
    let from = if args.len() > 2 {
        int_of(vm, args[2])
    } else {
        u16len(&s) as i32 - 1
    };
    let v = u16(&s);
    if v.is_empty() {
        return Ok(JValue::Int(-1));
    }
    let mut i = (from.max(0) as usize).min(v.len() - 1);
    let idx = loop {
        if v[i] == c {
            break i;
        }
        if i == 0 {
            break usize::MAX;
        }
        i -= 1;
    };
    Ok(JValue::Int(if idx == usize::MAX { -1 } else { idx as i32 }))
}

pub(crate) fn string_last_index_of_str(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    let n = jstr(vm, args[1])?;
    let from = if args.len() > 2 {
        i64::from(int_of(vm, args[2]))
    } else {
        u16len(&s) as i64 - u16len(&n) as i64 + 1
    };
    Ok(JValue::Int(
        u16_last_index_of(&s, &n, from).map_or(-1, |i| i as i32),
    ))
}

pub(crate) fn string_compare_to_ignore_case(vm: &mut Vm, args: &[JValue]) -> R {
    fn fold(c: char) -> char {
        let mut uppercase = c.to_uppercase();
        let upper = uppercase
            .next()
            .filter(|_| uppercase.next().is_none())
            .unwrap_or(c);
        upper.to_lowercase().next().unwrap_or(upper)
    }
    let s = jstr(vm, args[0])?.chars().map(fold).collect::<String>();
    let t = jstr(vm, args[1])?.chars().map(fold).collect::<String>();
    Ok(JValue::Int(utf16_cmp(&s, &t)))
}

pub(crate) fn lazy_string_case_insensitive_order(vm: &mut Vm) -> JValue {
    opaque_object(vm, "Ljava/lang/String$CaseInsensitiveComparator;").unwrap_or(JValue::Null)
}

pub(super) fn case_insensitive_compare(vm: &mut Vm, args: &[JValue]) -> R {
    for value in &args[1..3] {
        if value.is_null_ref() {
            return Err(npe(vm));
        }
        if peek_str(vm, *value).is_none() {
            return Err(guest_exception(
                vm,
                "Ljava/lang/ClassCastException;",
                "Expected a String for case-insensitive comparison",
            ));
        }
    }
    string_compare_to_ignore_case(vm, &args[1..3])
}

pub(crate) fn string_index_of_str(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    let n = jstr(vm, args[1])?;
    let from = if args.len() > 2 {
        int_of(vm, args[2]).max(0) as usize
    } else {
        0
    };
    Ok(JValue::Int(
        u16_index_of(&s, &n, from).map_or(-1, |i| i as i32),
    ))
}
