//! Portable Android value objects. No file or host access.
use super::*;

const SPARSE: &str = "Landroid/util/SparseArray;";
const RATIONAL: &str = "Landroid/util/Rational;";
const FORMATTER: &str = "Landroid/text/format/Formatter;";

// Keep integer keys unboxed and ordered. Native::Map already traces reference
// values through GC; its generic Java key policy is not used for this type.
fn position(vm: &mut Vm, a: &[JValue]) -> Result<Result<usize, usize>, NatErr> {
    let key = a[1].as_int();
    require_payload!(vm, a[0] => Native::Map(entries));
    Ok(entries.binary_search_by_key(&key, |(k, _)| k.as_int()))
}

fn put(vm: &mut Vm, a: &[JValue]) -> R {
    let index = position(vm, a)?;
    require_payload!(mut vm, a[0] => Native::Map(entries));
    match index {
        Ok(i) => entries[i].1 = a[2],
        Err(i) => entries.insert(i, (JValue::Int(a[1].as_int()), a[2])),
    }
    Ok(JValue::Null)
}

fn remove(vm: &mut Vm, a: &[JValue]) -> R {
    if let Ok(i) = position(vm, a)? {
        require_payload!(mut vm, a[0] => Native::Map(entries));
        entries.remove(i);
    }
    Ok(JValue::Null)
}

fn get(vm: &mut Vm, a: &[JValue]) -> R {
    let Ok(i) = position(vm, a)? else {
        return Ok(a.get(2).copied().unwrap_or(JValue::Null));
    };
    require_payload!(vm, a[0] => Native::Map(entries));
    Ok(entries[i].1)
}

fn at<const KEY: bool>(vm: &mut Vm, a: &[JValue]) -> R {
    let i = a[1].as_int();
    require_payload!(vm, a[0] => Native::Map(entries));
    let Some(&(key, value)) = entries.get(i as usize) else {
        return Err(ioobe(vm, i));
    };
    Ok(if KEY { key } else { value })
}

// Normalize in wider registers so negating MIN_VALUE cannot trap.
fn rational(vm: &mut Vm, a: &[JValue]) -> R {
    let (mut n, mut d) = (i64::from(a[1].as_int()), i64::from(a[2].as_int()));
    if d < 0 {
        n = -n;
        d = -d;
    }
    let (mut x, mut y) = (n.abs(), d);
    while y != 0 {
        (x, y) = (y, x % y);
    }
    let divisor = x.max(1);
    let n = i32::try_from(n / divisor).map_err(|_| iae(vm, "rational numerator overflow"))?;
    let d = i32::try_from(d / divisor).map_err(|_| iae(vm, "rational denominator overflow"))?;
    widget_state::store(vm, &[a[0], JValue::Int(n)], "numerator")?;
    widget_state::store(vm, &[a[0], JValue::Int(d)], "denominator")
}

fn parts(vm: &Vm, value: JValue) -> Option<(i32, i32)> {
    let JValue::Obj(id) = value else { return None };
    let class = vm.arena.get(id)?.class;
    if vm.str_of(vm.classes[class as usize].descriptor) != RATIONAL {
        return None;
    }
    Some((
        vm.instance_field(id, "numerator")?.as_int(),
        vm.instance_field(id, "denominator")?.as_int(),
    ))
}

fn pair(vm: &mut Vm, a: &[JValue]) -> Result<(i32, i32), NatErr> {
    parts(vm, a[0]).ok_or_else(|| npe(vm))
}

fn numeric(vm: &mut Vm, a: &[JValue]) -> Result<f64, NatErr> {
    let (n, d) = pair(vm, a)?;
    Ok(f64::from(n) / f64::from(d))
}

fn compare(vm: &mut Vm, a: &[JValue]) -> R {
    let (n, d) = pair(vm, a)?;
    let (m, k) = parts(vm, a[1]).ok_or_else(|| npe(vm))?;
    let order = if d == 0 || k == 0 {
        // NaN sorts last, above positive infinity.
        let rank = |n, d| match (n, d) {
            (-1, 0) => -1,
            (1, 0) => 1,
            (0, 0) => 2,
            _ => 0,
        };
        rank(n, d).cmp(&rank(m, k))
    } else {
        (i64::from(n) * i64::from(k)).cmp(&(i64::from(m) * i64::from(d)))
    };
    Ok(JValue::Int(order as i32))
}

fn rational_string(vm: &mut Vm, a: &[JValue]) -> R {
    let text = match pair(vm, a)? {
        (0, 0) => "NaN".to_owned(),
        (-1, 0) => "-Infinity".to_owned(),
        (1, 0) => "Infinity".to_owned(),
        (n, d) => format!("{n}/{d}"),
    };
    Ok(vm.alloc_owned_string(text))
}

// Android O+ uses SI prefixes. Format in the VM's en-US resource locale,
// with decimal half-up rounding and no filesystem access.
fn file_size<const SHORT: bool>(vm: &mut Vm, a: &[JValue]) -> R {
    if a[0].is_null_ref() {
        return Ok(vm.alloc_string(""));
    }
    let bytes = a[1].as_long();
    let size = u128::from(bytes.unsigned_abs());
    const UNITS: [&str; 6] = ["B", "kB", "MB", "GB", "TB", "PB"];
    let mut unit = 0;
    let mut scale = 1u128;
    while unit + 1 < UNITS.len() && size > 900 * scale {
        unit += 1;
        scale *= 1000;
    }
    let digits = if unit == 0 || size >= 100 * scale || SHORT && size >= 10 * scale {
        0
    } else if SHORT && size >= scale {
        1
    } else {
        2
    };
    let factor = 10u128.pow(digits);
    let rounded = (size * factor + scale / 2) / scale;
    let sign = if bytes < 0 { "-" } else { "" };
    let whole = rounded / factor;
    let frac = if digits == 0 {
        String::new()
    } else {
        format!(".{:0width$}", rounded % factor, width = digits as usize)
    };
    Ok(vm.alloc_owned_string(format!("{sign}{whole}{frac} {}", UNITS[unit])))
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    [SPARSE]
        instance "<init>" ["()V", "(I)V"] => map_init;
        instance "size" "()I" => map_size;
        instance "clear" "()V" => map_clear;
        instance "put" "(ILjava/lang/Object;)V" => put;
        instance "append" "(ILjava/lang/Object;)V" => put;
        instance "remove" "(I)V" => remove;
        instance "delete" "(I)V" => remove;
        instance "get" ["(I)Ljava/lang/Object;", "(ILjava/lang/Object;)Ljava/lang/Object;"] => get;
        instance "keyAt" "(I)I" => at::<true>;
        instance "valueAt" "(I)Ljava/lang/Object;" => at::<false>;
    [RATIONAL]
        instance "<init>" "(II)V" => rational;
        instance "getNumerator" "()I" => |vm, a| widget_state::read(vm, a, "numerator");
        instance "getDenominator" "()I" => |vm, a| widget_state::read(vm, a, "denominator");
        instance "isNaN" "()Z" => |vm, a| Ok(JValue::Int(i32::from(pair(vm, a)? == (0, 0))));
        instance "isInfinite" "()Z" => |vm, a| Ok(JValue::Int(i32::from(numeric(vm, a)?.is_infinite())));
        instance "isFinite" "()Z" => |vm, a| Ok(JValue::Int(i32::from(pair(vm, a)?.1 != 0)));
        instance "isZero" "()Z" => |vm, a| Ok(JValue::Int(i32::from(pair(vm, a)? == (0, 1))));
        instance "doubleValue" "()D" => |vm, a| Ok(JValue::Double(numeric(vm, a)?));
        instance "floatValue" "()F" => |vm, a| Ok(JValue::Float(numeric(vm, a)? as f32));
        instance "intValue" "()I" => |vm, a| Ok(JValue::Int(numeric(vm, a)? as i32));
        instance "longValue" "()J" => |vm, a| Ok(JValue::Long(numeric(vm, a)? as i64));
        instance "compareTo" ["(Landroid/util/Rational;)I", "(Ljava/lang/Object;)I"] => compare;
        instance "equals" "(Ljava/lang/Object;)Z" => |vm, a| Ok(JValue::Int(i32::from(Some(pair(vm, a)?) == parts(vm, a[1]))));
        instance "hashCode" "()I" => |vm, a| {
            let (n, d) = pair(vm, a)?;
            Ok(JValue::Int(n.rotate_left(16) ^ d))
        };
        instance "toString" "()Ljava/lang/String;" => rational_string;
    [FORMATTER]
        static "formatFileSize" "(Landroid/content/Context;J)Ljava/lang/String;" => file_size::<false>;
        static "formatShortFileSize" "(Landroid/content/Context;J)Ljava/lang/String;" => file_size::<true>;
};

#[cfg(test)]
mod tests {
    use super::*;

    fn create(vm: &mut Vm, desc: &str, sig: &str, args: Vec<JValue>) -> JValue {
        let class = vm.ensure_class_by_desc(desc).unwrap();
        let instance = JValue::Obj(vm.alloc_instance(class).unwrap());
        vm.invoke_virtual_args(instance, "<init>", sig, args)
            .unwrap();
        instance
    }

    #[test]
    fn sparse_arrays_are_sorted_by_signed_keys_and_keep_nullable_values_alive() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let array = create(&mut vm, SPARSE, "(I)V", vec![JValue::Int(i32::MAX)]);
        let value = vm.alloc_string("kept");
        let replaced = vm.alloc_string("replaced");
        for (key, object) in [(3, replaced), (-9, value), (3, JValue::Null)] {
            vm.invoke_virtual_args(
                array,
                "put",
                "(ILjava/lang/Object;)V",
                vec![JValue::Int(key), object],
            )
            .unwrap();
        }
        vm.gc(&[array.as_obj()]);
        assert_eq!(peek_str(&vm, value), Some("kept"));
        assert!(payload(&vm, replaced).is_none());
        assert_eq!(
            vm.invoke_virtual(array, "size", "()I").unwrap(),
            JValue::Int(2)
        );
        let at = |vm: &mut Vm, index| {
            vm.invoke_virtual_args(
                array,
                "valueAt",
                "(I)Ljava/lang/Object;",
                vec![JValue::Int(index)],
            )
        };
        assert_eq!(at(&mut vm, 0).unwrap(), value);
        assert!(at(&mut vm, 1).unwrap().is_null_ref());
        vm.invoke_virtual_args(array, "remove", "(I)V", vec![JValue::Int(-9)])
            .unwrap();
        assert!(at(&mut vm, 0).unwrap().is_null_ref());
        assert!(at(&mut vm, 1).is_err());
    }

    #[test]
    fn rational_reduces_signs_and_preserves_nonfinite_values() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        for (n, d, expected) in [
            (2, -6, "-1/3"),
            (0, -2, "0/1"),
            (-3, 0, "-Infinity"),
            (0, 0, "NaN"),
        ] {
            let value = create(
                &mut vm,
                RATIONAL,
                "(II)V",
                vec![JValue::Int(n), JValue::Int(d)],
            );
            let text = vm
                .invoke_virtual(value, "toString", "()Ljava/lang/String;")
                .unwrap();
            assert_eq!(peek_str(&vm, text), Some(expected));
            let JValue::Double(result) = vm.invoke_virtual(value, "doubleValue", "()D").unwrap()
            else {
                panic!()
            };
            let actual = f64::from(n) / f64::from(d);
            assert!(result == actual || result.is_nan() && actual.is_nan());
        }
    }

    #[test]
    fn rational_comparison_uses_exact_cross_products_and_nan_sorts_last() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let mut value = |n, d| {
            create(
                &mut vm,
                RATIONAL,
                "(II)V",
                vec![JValue::Int(n), JValue::Int(d)],
            )
        };
        let lower = value(i32::MAX - 2, i32::MAX - 1);
        let higher = value(i32::MAX - 1, i32::MAX);
        let infinity = value(5, 0);
        let nan = value(0, 0);
        for (lhs, rhs) in [(lower, higher), (higher, infinity), (infinity, nan)] {
            let order = vm
                .invoke_virtual_args(lhs, "compareTo", "(Landroid/util/Rational;)I", vec![rhs])
                .unwrap();
            assert_eq!(order, JValue::Int(-1));
        }
    }

    #[test]
    fn file_sizes_use_decimal_units_and_short_precision() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let context = prefs_ctx(&mut vm, &[]).unwrap();
        for (size, full, short) in [
            (900, "900 B", "900 B"),
            (1234, "1.23 kB", "1.2 kB"),
            (-12_345_000, "-12.35 MB", "-12 MB"),
        ] {
            for (method, expected) in [("formatFileSize", full), ("formatShortFileSize", short)] {
                let result = vm
                    .invoke_static(
                        FORMATTER,
                        method,
                        "(Landroid/content/Context;J)Ljava/lang/String;",
                        vec![context, JValue::Long(size)],
                    )
                    .unwrap();
                assert_eq!(peek_str(&vm, result), Some(expected));
            }
        }
    }
}
