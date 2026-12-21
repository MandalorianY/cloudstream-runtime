//! Shared list/sequence transforms and join formatting.

use super::*;

/// Eager operations share traversal; the declared result type chooses the guest wrapper.
pub(in super::super) trait CollectionOutput {
    fn finish(vm: &mut Vm, items: Vec<JValue>) -> R;

    fn adjacent_pairs(vm: &mut Vm, args: &[JValue]) -> R {
        let mut out = Vec::new();
        for pair in coll_elems(vm, args[0])?.windows(2) {
            out.push(alloc(vm, "Lkotlin/Pair;", Native::Pair(pair[0], pair[1]))?);
        }
        Self::finish(vm, out)
    }

    fn sorted<const DESCENDING: bool>(vm: &mut Vm, args: &[JValue]) -> R {
        let mut items = coll_elems(vm, args[0])?;
        sort_snapshot(vm, &mut items, |vm, a, b| {
            if DESCENDING {
                java_cmp(vm, b, a)
            } else {
                java_cmp(vm, a, b)
            }
        })?;
        Self::finish(vm, items)
    }

    fn sorted_with(vm: &mut Vm, args: &[JValue]) -> R {
        let mut items = coll_elems(vm, args[0])?;
        sort_with_comparator(vm, &mut items, args[1])?;
        Self::finish(vm, items)
    }

    fn distinct(vm: &mut Vm, args: &[JValue]) -> R {
        let items = ordered_unique(vm, args[0])?;
        Self::finish(vm, items)
    }

    fn filter_not_null(vm: &mut Vm, args: &[JValue]) -> R {
        let mut items = coll_elems(vm, args[0])?;
        items.retain(|v| !v.is_null_ref());
        Self::finish(vm, items)
    }

    fn flatten(vm: &mut Vm, args: &[JValue]) -> R {
        Self::expand(vm, args, |_, value| Ok(value), None)
    }

    fn expand(
        vm: &mut Vm,
        args: &[JValue],
        map: impl Fn(&mut Vm, JValue) -> R,
        limit: Option<usize>,
    ) -> R {
        let mut out = Vec::new();
        for value in coll_elems(vm, args[0])? {
            let nested = map(vm, value)?;
            out.extend(coll_elems(vm, nested)?);
            if limit.is_some_and(|max| out.len() > max) {
                return Err(iae(vm, "sequence limit"));
            }
        }
        Self::finish(vm, out)
    }

    fn zip(vm: &mut Vm, args: &[JValue]) -> R {
        let left = coll_elems(vm, args[0])?;
        let right = coll_elems(vm, args[1])?;
        let mut out = Vec::with_capacity(left.len().min(right.len()));
        for (x, y) in left.into_iter().zip(right) {
            out.push(match args.get(2) {
                Some(&transform) => invoke_two(vm, transform, x, y)?,
                None => alloc(vm, "Lkotlin/Pair;", Native::Pair(x, y))?,
            });
        }
        Self::finish(vm, out)
    }
}

pub(in super::super) struct ListOutput;
impl CollectionOutput for ListOutput {
    fn finish(vm: &mut Vm, items: Vec<JValue>) -> R {
        list_alloc(vm, items)
    }
}

pub(super) fn trace_classes(vm: &Vm, values: &[JValue]) -> String {
    values
        .iter()
        .map(|value| match value {
            JValue::Obj(id) => vm
                .class_desc_str(vm.arena.objects[*id as usize].class)
                .rsplit('/')
                .next()
                .unwrap_or("?")
                .to_owned(),
            other => format!("{other:?}"),
        })
        .collect::<Vec<_>>()
        .join(",")
}

pub(in super::super) fn collections_join_to_string_default(vm: &mut Vm, args: &[JValue]) -> R {
    let items = coll_elems(vm, args[0])?;
    join_to_string_with_items(vm, &items, args)
}

/// Shared joinToString machinery over an explicit item list; `args` carry
/// the trailing `$default` parameters (separator, prefix, postfix, limit,
/// truncated, transform).
pub(super) fn join_to_string_with_items(vm: &mut Vm, items: &[JValue], args: &[JValue]) -> R {
    let mask = if args.len() > 7 {
        int_of(vm, args[7])
    } else {
        0
    };
    let has = |bit: i32| (mask >> bit) & 1 == 0;
    let separator = if has(0) {
        charseq_of(vm, args[1])?
    } else {
        ", ".to_string()
    };
    let prefix = if has(1) {
        charseq_of(vm, args[2])?
    } else {
        String::new()
    };
    let postfix = if has(2) {
        charseq_of(vm, args[3])?
    } else {
        String::new()
    };
    let limit = if has(3) { int_of(vm, args[4]) } else { -1 };
    let truncated = if has(4) {
        charseq_of(vm, args[5])?
    } else {
        "...".to_string()
    };
    let transform = if has(5) { args[6] } else { JValue::Null };
    if vm.trace_enabled {
        eprintln!(
            "DEXTRACE join_to_string: n={} mask={} sep_null={} first={:?}",
            items.len(),
            mask,
            args[1].is_null_ref(),
            items.first()
        );
    }
    let mut out = String::new();
    out.push_str(&prefix);
    let n = items.len();
    let cut = limit >= 0 && (n as i32) > limit;
    let shown = if cut { limit as usize } else { n };
    for (i, v) in items.iter().take(shown).enumerate() {
        if i > 0 {
            out.push_str(&separator);
        }
        let s = if transform.is_null_ref() {
            to_string_of(vm, *v)?
        } else {
            let r = invoke_one(vm, transform, *v)?;
            charseq_of(vm, r)?
        };
        out.push_str(&s);
    }
    if cut {
        out.push_str(&separator);
        out.push_str(&truncated);
    }
    out.push_str(&postfix);
    Ok(new_str(vm, &out))
}

pub(in super::super) fn collections_chunked(vm: &mut Vm, args: &[JValue]) -> R {
    let size = int_of(vm, args[1]);
    if size <= 0 {
        return Err(iae(vm, format!("Size must be greater than zero: {size}")));
    }
    let items = coll_elems(vm, args[0])?;
    let mut out = Vec::new();
    for chunk in items.chunks(size as usize) {
        out.push(list_alloc(vm, chunk.to_vec())?);
    }
    list_alloc(vm, out)
}

pub(in super::super) fn collections_with_index(vm: &mut Vm, args: &[JValue]) -> R {
    let items = coll_elems(vm, args[0])?;
    let mut out = Vec::new();
    for (index, value) in items.into_iter().enumerate() {
        out.push(alloc(
            vm,
            "Lkotlin/collections/IndexedValue;",
            Native::Pair(JValue::Int(index as i32), value),
        )?);
    }
    list_alloc(vm, out)
}

pub(in super::super) fn collections_windowed_default(vm: &mut Vm, args: &[JValue]) -> R {
    let items = coll_elems(vm, args[0])?;
    let size = int_of(vm, args[1]).max(1) as usize;
    let step = int_of(vm, args[2]).max(1) as usize;
    let partial = int_of(vm, args[5]) & 8 != 0 || int_of(vm, args[3]) != 0;
    let mut out = Vec::new();
    let mut i = 0;
    while i < items.len() {
        let end = i + size;
        if end <= items.len() || partial {
            out.push(list_alloc(vm, items[i..end.min(items.len())].to_vec())?);
        }
        i += step;
    }
    list_alloc(vm, out)
}

pub(super) fn adjacent_pairs(vm: &mut Vm, args: &[JValue]) -> R {
    ListOutput::adjacent_pairs(vm, args)
}
