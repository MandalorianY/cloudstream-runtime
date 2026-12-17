//! java.util.Arrays host shims.

use crate::vm::native::*;

fn arrays_stream(vm: &mut Vm, args: &[JValue]) -> R {
    if !matches!(payload(vm, args[0]), Some(Native::Array(ArrayData::Obj(_)))) {
        return Err(npe(vm));
    }
    alloc(
        vm,
        "Ljava/util/stream/Stream;",
        Native::ArrayStream(Some(args[0])),
    )
}

fn stream_any_match(vm: &mut Vm, args: &[JValue]) -> R {
    if args[1].is_null_ref() {
        return Err(npe(vm));
    }
    require_payload!(mut vm, args[0] => Native::ArrayStream(array));
    let Some(array) = array.take() else {
        return Err(guest_exception(
            vm,
            "Ljava/lang/IllegalStateException;",
            "stream has already been consumed",
        ));
    };
    vm.retain_native_values(&[array]);
    require_payload!(vm, array => Native::Array(ArrayData::Obj(items)));
    for index in 0..items.len() {
        require_payload!(vm, array => Native::Array(ArrayData::Obj(items)));
        let item = items[index];
        if !inv_virt(vm, args[1], "test", "(Ljava/lang/Object;)Z", &[item])?.is_zero() {
            return Ok(JValue::Int(1));
        }
    }
    Ok(JValue::Int(0))
}

// ---------------------------------------------------------------------------
// java.util.Arrays (all static)
// ---------------------------------------------------------------------------

pub(crate) fn arrays_as_list(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Array(ArrayData::Obj(items)));
    let items = items.clone();
    alloc(vm, "Ljava/util/ArrayList;", Native::List(items))
}

fn copy_array(
    vm: &mut Vm,
    source: JValue,
    bounds: impl FnOnce(&mut Vm, usize) -> Result<(usize, usize), NatErr>,
) -> R {
    require_payload!(vm, source => Native::Array(data));
    let src_len = data.len();
    let cid = vm.object_class(source).ok_or_else(|| npe(vm))?;
    let Some(elem) = vm
        .str_of(vm.classes[cid as usize].descriptor)
        .strip_prefix('[')
    else {
        return Err(npe(vm));
    };
    let elem = elem.to_owned();
    let (start, len) = bounds(vm, src_len)?;
    vm.check_array_allocation(&elem, len).map_err(nat_fatal)?;
    let mut dst = ArrayData::new(&elem, len);
    require_payload!(vm, source => Native::Array(data));
    for i in 0..len.min(src_len - start) {
        dst.set(i, data.get(start + i));
    }
    alloc_arr(vm, &elem, len, move || dst)
}

pub(crate) fn arrays_copy_of(vm: &mut Vm, args: &[JValue]) -> R {
    copy_array(vm, args[0], |vm, _| {
        let n = int_of(vm, args[1]);
        if n < 0 {
            return Err(NatErr::Throw(vm.err_neg_arr_size()));
        }
        Ok((0, n as usize))
    })
}

pub(crate) fn arrays_copy_of_range(vm: &mut Vm, args: &[JValue]) -> R {
    copy_array(vm, args[0], |vm, len| {
        let from = int_of(vm, args[1]);
        let to = int_of(vm, args[2]);
        if from < 0 || to < from || to as usize > len {
            return Err(aioobe(vm, to, len as i32));
        }
        Ok((from as usize, (to - from) as usize))
    })
}

fn arrays_fill_range<const OBJECT: bool>(vm: &mut Vm, args: &[JValue]) -> R {
    let from = int_of(vm, args[1]);
    let to = int_of(vm, args[2]);
    let value = args[3];
    require_payload!(mut vm, args[0] => Native::Array(values));
    if OBJECT && !matches!(values, ArrayData::Obj(_)) {
        return Err(npe(vm));
    }
    let len = values.len();
    if from > to {
        return Err(iae(
            vm,
            if OBJECT {
                "reversed array range"
            } else {
                "fromIndex > toIndex"
            },
        ));
    }
    if from < 0 || to as usize > len {
        return Err(aioobe(vm, if from < 0 { from } else { to }, len as i32));
    }
    values.fill(from as usize..to as usize, value);
    Ok(JValue::Null)
}

#[cfg(test)]
#[test]
fn byte_fill_only_mutates_the_requested_range() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let bytes = alloc_arr(&mut vm, "B", 4, || ArrayData::Byte(vec![5; 4])).unwrap();
    let fill = |vm: &mut Vm, start, end| {
        vm.invoke_static(
            "Ljava/util/Arrays;",
            "fill",
            "([BIIB)V",
            vec![bytes, JValue::Int(start), JValue::Int(end), JValue::Int(-1)],
        )
    };
    fill(&mut vm, 1, 3).unwrap();
    assert!(
        matches!(payload(&vm, bytes), Some(Native::Array(ArrayData::Byte(data))) if data == &[5, -1, -1, 5])
    );
    assert!(fill(&mut vm, 3, 1).is_err());
    assert!(fill(&mut vm, 0, 5).is_err());
}

pub(crate) fn arrays_fill_byte(vm: &mut Vm, args: &[JValue]) -> R {
    let value = int_of(vm, args[1]) as i8;
    require_payload!(mut vm, args[0] => Native::Array(ArrayData::Byte(values)));
    values.fill(value);
    Ok(JValue::Null)
}

pub(crate) fn prim_ordering(a: JValue, b: JValue) -> Ordering {
    match (a, b) {
        (JValue::Int(x), JValue::Int(y)) => x.cmp(&y),
        (JValue::Long(x), JValue::Long(y)) => x.cmp(&y),
        (JValue::Int(x), JValue::Long(y)) => (x as i64).cmp(&y),
        (JValue::Long(x), JValue::Int(y)) => x.cmp(&(y as i64)),
        (JValue::Float(x), JValue::Float(y)) => match (x.is_nan(), y.is_nan()) {
            (true, true) => Ordering::Equal,
            (true, false) => Ordering::Greater,
            (false, true) => Ordering::Less,
            _ => x.partial_cmp(&y).unwrap_or(Ordering::Equal),
        },
        (JValue::Double(x), JValue::Double(y)) => match (x.is_nan(), y.is_nan()) {
            (true, true) => Ordering::Equal,
            (true, false) => Ordering::Greater,
            (false, true) => Ordering::Less,
            _ => x.partial_cmp(&y).unwrap_or(Ordering::Equal),
        },
        _ => Ordering::Equal,
    }
}

fn sort_array(
    vm: &mut Vm,
    array: JValue,
    compare: impl FnMut(&mut Vm, JValue, JValue) -> Result<Ordering, NatErr>,
) -> R {
    require_payload!(vm, array => Native::Array(data));
    let mut items = data.snapshot();
    super::collections::sort_snapshot(vm, &mut items, compare)?;
    require_payload!(mut vm, array => Native::Array(dst));
    for (i, value) in items.into_iter().enumerate() {
        dst.set(i, value);
    }
    Ok(JValue::Null)
}

pub(crate) fn elem_fmt(v: JValue) -> String {
    match v {
        JValue::Int(i) => i.to_string(),
        JValue::Long(l) => l.to_string(),
        JValue::Float(f) => fmt_f32(f),
        JValue::Double(d) => fmt_f64(d),
        _ => format!("{v:?}"),
    }
}

pub(crate) fn arrays_to_string(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Array(data));
    let elem = data.elem_desc();
    let items = data.snapshot();
    let parts: Vec<String> = items
        .iter()
        .map(|v| match *v {
            JValue::Null => "null".to_string(),
            JValue::Obj(_) => to_string_of(vm, *v).unwrap_or_else(|_| "null".to_string()),
            v => {
                if elem == "C" {
                    char::from_u32(int_of(vm, v) as u32)
                        .map(|c| c.to_string())
                        .unwrap_or_else(|| "\u{0}".to_string())
                } else if elem == "Z" {
                    if int_of(vm, v) != 0 {
                        "true".to_string()
                    } else {
                        "false".to_string()
                    }
                } else {
                    elem_fmt(v)
                }
            }
        })
        .collect();
    Ok(new_str(vm, &format!("[{}]", parts.join(", "))))
}

pub(crate) fn arrays_fill(vm: &mut Vm, args: &[JValue]) -> R {
    let v = args[1];
    require_payload!(mut vm, args[0] => Native::Array(data));
    data.fill(0..data.len(), v);
    Ok(JValue::Null)
}

pub(crate) fn arrays_equals(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Array(a));
    require_payload!(vm, args[1] => Native::Array(b));
    if a.len() != b.len() {
        return Ok(JValue::Int(0));
    }
    let (av, bv) = (a.snapshot(), b.snapshot());
    for i in 0..av.len() {
        if !java_equals(vm, av[i], bv[i])? {
            return Ok(JValue::Int(0));
        }
    }
    Ok(JValue::Int(1))
}

fn arrays_hash_code(vm: &mut Vm, args: &[JValue]) -> R {
    let values: Vec<JValue> = match payload(vm, args[0]) {
        Some(Native::Array(data)) => data.snapshot(),
        _ => return Ok(JValue::Int(0)),
    };
    let mut hash = 1_i32;
    for value in values {
        hash = hash.wrapping_mul(31).wrapping_add(java_hash(vm, value));
    }
    Ok(JValue::Int(hash))
}

// ---------------------------------------------------------------------------

/// Native methods for Ljava/util/Arrays;
pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/util/Arrays;"]
        static "fill" "([Ljava/lang/Object;IILjava/lang/Object;)V" => arrays_fill_range::<true>;
        static "stream" "([Ljava/lang/Object;)Ljava/util/stream/Stream;" => arrays_stream;
    ["Ljava/util/stream/Stream;"] instance "anyMatch" "(Ljava/util/function/Predicate;)Z" => rooted_native!(stream_any_match);
    ["Ljava/util/Arrays;"]
        static "fill" [
            "([IIII)V", "([BIIB)V", "([CIIC)V", "([SIIS)V", "([JIIJ)V", "([FIIF)V", "([DIID)V", "([ZIIZ)V",
        ] => arrays_fill_range::<false>;
        static "hashCode" ["([Ljava/lang/Object;)I", "([B)I", "([I)I"] => arrays_hash_code;
        static "fill" "([BB)V" => arrays_fill_byte;
        static "asList" "([Ljava/lang/Object;)Ljava/util/List;" => arrays_as_list;
        static "copyOf" [
            "([BI)[B", "([CI)[C", "([SI)[S", "([II)[I", "([JI)[J", "([FI)[F", "([DI)[D", "([ZI)[Z",
            "([Ljava/lang/Object;I)[Ljava/lang/Object;",
        ] => arrays_copy_of;
        static "copyOfRange" [
            "([BII)[B", "([CII)[C", "([SII)[S", "([III)[I", "([JII)[J", "([FII)[F", "([DII)[D", "([ZII)[Z",
            "([Ljava/lang/Object;II)[Ljava/lang/Object;",
        ] => arrays_copy_of_range;
        static "sort" ["([I)V", "([J)V", "([B)V", "([C)V", "([S)V", "([F)V", "([D)V", "([Z)V"] =>
            |vm, args| sort_array(vm, args[0], |_, a, b| Ok(prim_ordering(a, b)));
        static "sort" "([Ljava/lang/Object;)V" => |vm, args| sort_array(vm, args[0], java_cmp);
        static "sort" "([Ljava/lang/Object;Ljava/util/Comparator;)V" =>
            |vm, args| sort_array(vm, args[0], super::collections::comparator(args[1]));
        static "toString" [
            "([B)Ljava/lang/String;", "([C)Ljava/lang/String;", "([S)Ljava/lang/String;", "([I)Ljava/lang/String;",
            "([J)Ljava/lang/String;", "([F)Ljava/lang/String;", "([D)Ljava/lang/String;", "([Z)Ljava/lang/String;",
            "([Ljava/lang/Object;)Ljava/lang/String;",
        ] => arrays_to_string;
        static "fill" [
            "([II)V", "([CC)V", "([SS)V", "([JJ)V", "([FF)V", "([DD)V", "([ZZ)V", "([JI)V", "([BI)V", "([CI)V",
            "([SI)V", "([FI)V", "([DI)V", "([ZI)V", "([Ljava/lang/Object;Ljava/lang/Object;)V",
        ] => arrays_fill;
        static "equals" [
            "([B[B)Z", "([C[C)Z", "([S[S)Z", "([I[I)Z", "([J[J)Z", "([F[F)Z", "([D[D)Z", "([Z[Z)Z",
            "([Ljava/lang/Object;[Ljava/lang/Object;)Z",
        ] => arrays_equals;
};

#[cfg(test)]
mod playback_tests {
    use super::*;
    #[test]
    fn copy_of_keeps_reference_component_type() {
        let dex = crate::test_fixture();
        let mut ctx = crate::Context::new_with(&dex, crate::SandboxOptions::allow_all()).unwrap();
        let vm = ctx.vm();
        let value = new_str(vm, "abc");
        let original =
            alloc_arr(vm, "Ljava/lang/String;", 1, || ArrayData::Obj(vec![value])).unwrap();
        let copy = arrays_copy_of(vm, &[original, JValue::Int(3)]).unwrap();
        let cid = vm.object_class(copy).unwrap();
        assert_eq!(
            vm.str_of(vm.classes[cid as usize].descriptor),
            "[Ljava/lang/String;"
        );
        assert!(
            matches!(payload(vm, copy), Some(Native::Array(ArrayData::Obj(values))) if values == &[value, JValue::Null, JValue::Null])
        );
        let copy = arrays_copy_of_range(vm, &[original, JValue::Int(0), JValue::Int(1)]).unwrap();
        let cid = vm.object_class(copy).unwrap();
        assert_eq!(
            vm.str_of(vm.classes[cid as usize].descriptor),
            "[Ljava/lang/String;"
        );
    }
}
