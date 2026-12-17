//! SDK edit distance runs as bounded native arithmetic, rather than spending
//! the interpreter allowance on every cell of extractor-domain comparisons.
use dexvm::vm::error::JvmError;
use dexvm::vm::native::{NatErr, NativeEntry};
use dexvm::vm::object::{ArrayData, Native};
use dexvm::vm::value::JValue;
use dexvm::vm::Vm;

fn string_units(vm: &Vm, value: JValue) -> Result<Vec<u16>, NatErr> {
    let JValue::Obj(id) = value else {
        return Err(NatErr::Fatal(JvmError::Resolution(
            "invalid edit-distance string".into(),
        )));
    };
    match &vm.arena.objects[id as usize].native {
        Some(Native::Str(value)) => {
            let units: Vec<u16> = value.encode_utf16().take(65_537).collect();
            if units.len() > 65_536 {
                return Err(NatErr::Fatal(JvmError::Fatal(
                    "edit-distance input limit exceeded".into(),
                )));
            }
            Ok(units)
        }
        _ => Err(NatErr::Fatal(JvmError::Resolution(
            "invalid edit-distance string".into(),
        ))),
    }
}

fn edit_distance(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    vm.execution.check().map_err(NatErr::Fatal)?;
    let left = string_units(vm, args[0])?;
    let right = string_units(vm, args[1])?;
    let substitution = if args[2].as_int() == 0 { 1 } else { 2 };
    distance(vm, &left, &right, substitution).map(JValue::Int)
}

fn distance(vm: &mut Vm, left: &[u16], right: &[u16], substitution: i32) -> Result<i32, NatErr> {
    let (left, right) = if left.len() <= right.len() {
        (left, right)
    } else {
        (right, left)
    };
    // Bound temporary storage and work even if an extension supplies arbitrary text.
    if right.len() > 65_536 || left.len().saturating_mul(right.len()) > 4_000_000 {
        return Err(NatErr::Fatal(JvmError::Fatal(
            "edit-distance input limit exceeded".into(),
        )));
    }
    // The row is scratch space and is dropped before returning to the guest.
    vm.execution
        .check_allocation((left.len() + 1) * 4)
        .map_err(NatErr::Fatal)?;
    let mut row: Vec<i32> = (0..=left.len()).map(|index| index as i32).collect();
    for (outer, b) in right.iter().enumerate() {
        vm.execution.check().map_err(NatErr::Fatal)?;
        let mut diagonal = row[0];
        row[0] = outer as i32 + 1;
        for (inner, a) in left.iter().enumerate() {
            if inner & 1023 == 0 {
                vm.execution.check().map_err(NatErr::Fatal)?;
            }
            let above = row[inner + 1];
            let replaced = diagonal + if a == b { 0 } else { substitution };
            row[inner + 1] = replaced.min(above + 1).min(row[inner] + 1);
            diagonal = above;
        }
    }
    Ok(row[left.len()])
}

fn edit_ops(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    vm.execution.check().map_err(NatErr::Fatal)?;
    let left = string_units(vm, args[0])?;
    let right = string_units(vm, args[1])?;
    let operations = alignment(vm, &left, &right)?;
    let operation_class = vm
        .ensure_class_by_desc("Lcom/lagradost/cloudstream3/utils/EditOp;")
        .map_err(NatErr::Fatal)?;
    let enum_desc = vm.intern("Lcom/lagradost/cloudstream3/utils/EditType;");
    let mut values = Vec::with_capacity(operations.len());
    for (kind, source, destination) in operations.into_iter().rev() {
        let name = vm.intern(kind);
        let kind = vm
            .static_field_get(dexvm::vm::FieldRef {
                class_desc: enum_desc,
                name,
                ty: enum_desc,
            })
            .map_err(NatErr::Fatal)?;
        let value = JValue::Obj(vm.alloc_instance(operation_class).map_err(NatErr::Fatal)?);
        vm.invoke_virtual_args(
            value,
            "<init>",
            "(Lcom/lagradost/cloudstream3/utils/EditType;II)V",
            vec![
                kind,
                JValue::Int(source as i32),
                JValue::Int(destination as i32),
            ],
        )
        .map_err(NatErr::Fatal)?;
        values.push(value);
    }
    let array_class = vm
        .ensure_class_by_desc("[Lcom/lagradost/cloudstream3/utils/EditOp;")
        .map_err(NatErr::Fatal)?;
    Ok(JValue::Obj(vm.arena.alloc(
        array_class,
        vec![],
        Some(Native::Array(ArrayData::Obj(values))),
    )))
}

type Edit = (&'static str, usize, usize);
fn alignment(vm: &mut Vm, left: &[u16], right: &[u16]) -> Result<Vec<Edit>, NatErr> {
    let prefix = left.iter().zip(right).take_while(|(a, b)| a == b).count();
    let suffix = left[prefix..]
        .iter()
        .rev()
        .zip(right[prefix..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let a = &left[prefix..left.len() - suffix];
    let b = &right[prefix..right.len() - suffix];
    let width = b.len() + 1;
    let cells = (a.len() + 1).saturating_mul(width);
    if cells > 4_000_000 {
        return Err(NatErr::Fatal(JvmError::Fatal(
            "edit-distance input limit exceeded".into(),
        )));
    }
    vm.execution
        .check_allocation(cells * 4 + (a.len() + b.len()) * 2 * std::mem::size_of::<Edit>())
        .map_err(NatErr::Fatal)?;
    let mut costs = vec![0i32; cells];
    for column in 0..width {
        costs[column] = column as i32;
    }
    for row in 1..=a.len() {
        vm.execution.check().map_err(NatErr::Fatal)?;
        costs[row * width] = row as i32;
        for column in 1..width {
            if column & 1023 == 0 {
                vm.execution.check().map_err(NatErr::Fatal)?;
            }
            let index = row * width + column;
            costs[index] = (costs[index - width] + 1)
                .min(costs[index - 1] + 1)
                .min(costs[index - width - 1] + i32::from(a[row - 1] != b[column - 1]));
        }
    }
    // Match the SDK's alignment tie-breaking: continue a run of insertions or
    // deletions first, then prefer equality, substitution, insertion, deletion.
    let (mut row, mut column, mut direction) = (a.len(), b.len(), 0);
    let mut operations = Vec::new();
    while row > 0 || column > 0 {
        vm.execution.check().map_err(NatErr::Fatal)?;
        let index = row * width + column;
        let insert = column > 0 && costs[index] == costs[index - 1] + 1;
        let delete = row > 0 && costs[index] == costs[index - width] + 1;
        let kind = if direction < 0 && insert {
            "INSERT"
        } else if direction > 0 && delete {
            "DELETE"
        } else if row > 0
            && column > 0
            && a[row - 1] == b[column - 1]
            && costs[index] == costs[index - width - 1]
        {
            row -= 1;
            column -= 1;
            direction = 0;
            continue;
        } else if row > 0 && column > 0 && costs[index] == costs[index - width - 1] + 1 {
            "REPLACE"
        } else if insert {
            "INSERT"
        } else if delete {
            "DELETE"
        } else {
            return Err(NatErr::Fatal(JvmError::Fatal(
                "invalid edit alignment".into(),
            )));
        };
        match kind {
            "INSERT" => {
                column -= 1;
                direction = -1;
            }
            "DELETE" => {
                row -= 1;
                direction = 1;
            }
            _ => {
                row -= 1;
                column -= 1;
                direction = 0;
            }
        }
        operations.push((kind, row + prefix, column + prefix));
    }
    Ok(operations)
}

// The SDK calculates this score for every candidate extractor. Keep intermediate
// edit records and candidate windows native, including UTF-16 offsets and ties.
fn partial_ratio(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let mut process = |arg| {
        let value = vm
            .invoke_virtual_args(
                args[3],
                "invoke",
                "(Ljava/lang/Object;)Ljava/lang/Object;",
                vec![arg],
            )
            .map_err(|error| match error {
                JvmError::Uncaught(id) => NatErr::Throw(id),
                other => NatErr::Fatal(other),
            })?;
        string_units(vm, value)
    };
    let left = process(args[1])?;
    let right = process(args[2])?;
    let (short, long) = if left.len() < right.len() {
        (&left, &right)
    } else {
        (&right, &left)
    };
    if short.is_empty() {
        return Ok(JValue::Int(if long.is_empty() { 100 } else { 0 }));
    }
    let edits = alignment(vm, short, long)?;
    let mut starts = Vec::new();
    let (mut a, mut b) = (0, 0usize);
    for (op, x, y) in edits.into_iter().rev() {
        if x > a || y > b {
            starts.push(b.saturating_sub(a));
        }
        a = x + usize::from(op != "INSERT");
        b = y + usize::from(op != "DELETE");
    }
    if a < short.len() || b < long.len() {
        starts.push(b.saturating_sub(a));
    }
    starts.push(long.len() - short.len());
    starts.sort_unstable();
    starts.dedup();
    let mut best = 0.0_f64;
    for start in starts {
        let window = &long[start..(start + short.len()).min(long.len())];
        let total = short.len() + window.len();
        let diff = distance(vm, short, window, 2)?;
        best = best.max((total as f64 - f64::from(diff)) / total as f64);
        if best > 0.995 {
            return Ok(JValue::Int(100));
        }
    }
    Ok(JValue::Int((100.0 * best).round_ties_even() as i32))
}

pub(crate) static TABLE: &[NativeEntry] = &[
    NativeEntry {
        class: "Lcom/lagradost/cloudstream3/utils/LevenshteinKt;",
        name: "levEditDistance",
        sig: "(Ljava/lang/String;Ljava/lang/String;I)I",
        instance: false,
        f: edit_distance,
    },
    NativeEntry {
        class: "Lcom/lagradost/cloudstream3/utils/LevenshteinKt;",
        name: "getEditOps",
        sig: "(Ljava/lang/String;Ljava/lang/String;)[Lcom/lagradost/cloudstream3/utils/EditOp;",
        instance: false,
        f: edit_ops,
    },
    NativeEntry {
        class: "Lcom/lagradost/cloudstream3/utils/Levenshtein;",
        name: "partialRatio",
        sig: "(Ljava/lang/String;Ljava/lang/String;Lkotlin/jvm/functions/Function1;)I",
        instance: true,
        f: partial_ratio,
    },
];

#[cfg(test)]
mod tests {
    use super::*;
    use dexvm::dex::DexFile;

    fn operation_strings(vm: &mut Vm, array: JValue) -> Vec<String> {
        let Some(Native::Array(ArrayData::Obj(values))) =
            &vm.arena.objects[array.as_obj() as usize].native
        else {
            panic!("not an operation array")
        };
        let values = values.clone();
        values
            .into_iter()
            .map(|value| {
                let text = vm
                    .invoke_virtual(value, "toString", "()Ljava/lang/String;")
                    .unwrap();
                let Some(Native::Str(text)) = &vm.arena.objects[text.as_obj() as usize].native
                else {
                    panic!("not an operation string")
                };
                text.clone()
            })
            .collect()
    }

    #[test]
    fn native_alignment_matches_sdk_tie_breaking_and_trimmed_offsets() {
        let dex = DexFile::parse(include_bytes!(
            "../../../Resources/Cloudstream/cloudstream.dex"
        ))
        .unwrap();
        let mut original = Vm::new(vec![dex], Box::new(std::io::sink())).unwrap();
        let mut runtime = crate::Runtime::prepare(
            include_bytes!("../../../Resources/Cloudstream/cloudstream.dex"),
            &[],
        )
        .unwrap();
        for (left, right) in [
            ("", "abc"),
            ("abc", ""),
            ("", ""),
            ("kitten", "sitting"),
            ("prefix-abc-suffix", "prefix-def-suffix"),
            ("ab", "ba"),
            ("😀abc", "😀bac"),
            ("aaabaa", "ababa"),
            ("abcbabc", "ababcab"),
            ("https://host.example", "https://mirror.example/embed/video"),
        ] {
            let a = original.alloc_string(left);
            let b = original.alloc_string(right);
            let expected = original
                .invoke_static(TABLE[1].class, TABLE[1].name, TABLE[1].sig, vec![a, b])
                .unwrap();
            let expected = operation_strings(&mut original, expected);
            let vm = runtime.context.vm();
            let a = vm.alloc_string(left);
            let b = vm.alloc_string(right);
            let actual = vm
                .invoke_static(TABLE[1].class, TABLE[1].name, TABLE[1].sig, vec![a, b])
                .unwrap();
            assert_eq!(
                operation_strings(vm, actual),
                expected,
                "{left:?}, {right:?}"
            );
        }
    }

    #[test]
    fn sdk_partial_ratio_retains_original_match_scores() {
        let sdk = include_bytes!("../../../Resources/Cloudstream/cloudstream.dex");
        let dex = DexFile::parse(sdk).unwrap();
        let mut original = Vm::new(vec![dex], Box::new(std::io::sink())).unwrap();
        let mut runtime = crate::Runtime::prepare(sdk, &[]).unwrap();
        fn score(vm: &mut Vm, left: &str, right: &str) -> JValue {
            vm.budget = 5_000_000;
            let class_desc = vm.intern("Lcom/lagradost/cloudstream3/utils/Levenshtein;");
            let name = vm.intern("INSTANCE");
            let receiver = vm
                .static_field_get(dexvm::vm::FieldRef {
                    class_desc,
                    name,
                    ty: class_desc,
                })
                .unwrap();
            let a = vm.alloc_string(left);
            let b = vm.alloc_string(right);
            vm.invoke_static("Lcom/lagradost/cloudstream3/utils/Levenshtein;", "partialRatio$default",
                "(Lcom/lagradost/cloudstream3/utils/Levenshtein;Ljava/lang/String;Ljava/lang/String;Lkotlin/jvm/functions/Function1;ILjava/lang/Object;)I",
                vec![receiver, a, b, JValue::Null, JValue::Int(4), JValue::Null]).unwrap()
        }
        for (a, b) in [
            ("", "abc"),
            ("abc", ""),
            ("", ""),
            ("kitten", "sitting"),
            ("ab", "ba"),
            ("aaabaa", "ababa"),
            ("😀abc", "😀bac"),
            ("https://host.example", "https://mirror.example/embed/video"),
        ] {
            assert_eq!(
                score(runtime.context.vm(), a, b),
                score(&mut original, a, b),
                "{a:?}, {b:?}"
            );
        }
    }

    #[test]
    fn sdk_bytecode_calls_use_native_distance_with_existing_instruction_limits() {
        let sdk = include_bytes!("../../../Resources/Cloudstream/cloudstream.dex");
        let mut runtime = crate::Runtime::prepare(sdk, &[]).unwrap();
        let vm = runtime.context.vm();
        let class_desc = vm.intern("Lcom/lagradost/cloudstream3/utils/Levenshtein;");
        let name = vm.intern("INSTANCE");
        let receiver = vm
            .static_field_get(dexvm::vm::FieldRef {
                class_desc,
                name,
                ty: class_desc,
            })
            .unwrap();
        let a = vm.alloc_string(&"a".repeat(100));
        let b = vm.alloc_string(&"b".repeat(100));
        vm.budget = 1_000;
        let result = vm
            .invoke_virtual_args(
                receiver,
                "basicRatio",
                "(Ljava/lang/String;Ljava/lang/String;)D",
                vec![a, b],
            )
            .unwrap();
        assert_eq!(result, JValue::Double(0.0));
        assert!(vm.budget > 0);
    }

    #[test]
    fn native_distance_matches_unmodified_sdk_bytecode_including_utf16_and_weighted_substitution() {
        let dex = DexFile::parse(include_bytes!(
            "../../../Resources/Cloudstream/cloudstream.dex"
        ))
        .unwrap();
        let mut interpreted = Vm::new(vec![dex.clone()], Box::new(std::io::sink())).unwrap();
        let mut native = Vm::new(vec![dex], Box::new(std::io::sink())).unwrap();
        for entry in TABLE {
            native.register_native(*entry).unwrap();
        }
        for (left, right) in [
            ("", "abc"),
            ("abc", ""),
            ("kitten", "sitting"),
            ("a", "b"),
            ("prefix-abc-suffix", "prefix-def-suffix"),
            ("😀A", "😀B"),
            ("aaabaa", "ababa"),
            ("https://host.example", "https://mirror.example/embed/video"),
        ] {
            for cost in [0, 1, 3] {
                let a = interpreted.alloc_string(left);
                let b = interpreted.alloc_string(right);
                let expected = interpreted
                    .invoke_static(
                        TABLE[0].class,
                        TABLE[0].name,
                        TABLE[0].sig,
                        vec![a, b, JValue::Int(cost)],
                    )
                    .unwrap();
                let a = native.alloc_string(left);
                let b = native.alloc_string(right);
                let actual = native
                    .invoke_static(
                        TABLE[0].class,
                        TABLE[0].name,
                        TABLE[0].sig,
                        vec![a, b, JValue::Int(cost)],
                    )
                    .unwrap();
                assert_eq!(actual, expected, "{left:?}, {right:?}, cost={cost}");
            }
        }
    }

    #[test]
    fn native_matching_retains_cancellation_and_input_bounds() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let a = vm.alloc_string(&"a".repeat(3000));
        let b = vm.alloc_string(&"b".repeat(3000));
        assert!(edit_distance(&mut vm, &[a, b, JValue::Int(1)]).is_err());
        assert!(edit_ops(&mut vm, &[a, b]).is_err());
        vm.execution.deadline = Some(std::time::Instant::now());
        assert!(edit_distance(&mut vm, &[a, b, JValue::Int(1)]).is_err());
        assert!(edit_ops(&mut vm, &[a, b]).is_err());
    }

    #[test]
    fn repeated_native_matching_releases_scratch_without_consuming_the_guest_heap() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        vm.arena.enforce_limits = true;
        vm.arena.limits.bytes = 1024;
        let left = [b'a' as u16; 16];
        let right = [b'b' as u16; 16];
        for _ in 0..64 {
            assert_eq!(distance(&mut vm, &left, &right, 1).unwrap(), 16);
            assert_eq!(alignment(&mut vm, &left, &right).unwrap().len(), 16);
        }
        vm.execution.memory_pressure = Some(std::rc::Rc::new(|bytes| bytes > 32));
        assert!(distance(&mut vm, &left, &right, 1).is_err());
        assert!(alignment(&mut vm, &left, &right).is_err());
    }
}
