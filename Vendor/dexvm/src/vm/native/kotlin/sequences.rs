//! Kotlin sequence bridge registrations.
use crate::vm::native::*;

use super::collections::{
    collections_first_or_null, collections_join_to_string_default, collections_last_or_null,
    collections_max_or_null, collections_to_list_iterable as sequence_to_list, setskt_to_set,
    CollectionOutput,
};

fn sequence_plus<const SINGLE: bool>(vm: &mut Vm, args: &[JValue]) -> R {
    let mut values = coll_elems(vm, args[0])?;
    if SINGLE {
        values.push(args[1]);
    } else {
        values.extend(coll_elems(vm, args[1])?);
    }
    if values.len() > 20000 {
        return Err(iae(vm, "sequence limit"));
    }
    SequenceOutput::finish(vm, values)
}
pub(super) fn sequence_as_sequence(vm: &mut Vm, args: &[JValue]) -> R {
    let values = coll_elems(vm, args[0])?;
    SequenceOutput::finish(vm, values)
}

fn iterator_as_sequence(vm: &mut Vm, args: &[JValue]) -> R {
    if args[0].is_null_ref() {
        return Err(npe(vm));
    }
    // Do not inspect or advance the iterator here. It may execute guest code,
    // and callers may have already consumed some of its elements.
    alloc(
        vm,
        "Lkotlin/sequences/Sequence;",
        Native::IteratorSequence {
            iterator: Some(args[0]),
        },
    )
}

fn sequence_iterator(vm: &mut Vm, args: &[JValue]) -> R {
    if args[0].is_null_ref() {
        return Err(npe(vm));
    }
    if let Some(Native::GeneratorSequence { block }) = payload(vm, args[0]) {
        let block = *block;
        let iterator = alloc(
            vm,
            "Lkotlin/sequences/SequenceBuilderIterator;",
            Native::GeneratorIterator {
                block: Some(block),
                scope: JValue::Null,
                continuation: JValue::Null,
                delegate: None,
                next: None,
                done: false,
                failed: false,
            },
        )?;
        let scope = alloc(
            vm,
            "Lkotlin/sequences/SequenceScope;",
            Native::GeneratorScope { iterator },
        )?;
        if let Some(Native::GeneratorIterator { scope: target, .. }) = payload_mut(vm, iterator) {
            *target = scope;
        }
        return Ok(iterator);
    }
    if let Some(Native::IteratorSequence { iterator }) = payload_mut(vm, args[0]) {
        if let Some(iterator) = iterator.take() {
            return Ok(iterator);
        }
        return Err(guest_exception(
            vm,
            "Ljava/lang/IllegalStateException;",
            "This sequence can be consumed only once.",
        ));
    }
    list_iterator(vm, args)
}

fn sequence_none(vm: &mut Vm, args: &[JValue]) -> R {
    if args[0].is_null_ref() {
        return Err(npe(vm));
    }
    let iterator = inv_virt(vm, args[0], "iterator", "()Ljava/util/Iterator;", &[])?;
    vm.retain_native_values(&[iterator]);
    let available = inv_virt(vm, iterator, "hasNext", "()Z", &[])?;
    Ok(JValue::Int(i32::from(available.is_zero())))
}

fn sequence_first(vm: &mut Vm, args: &[JValue]) -> R {
    let iterator = sequence_iterator(vm, args)?;
    let available = inv_virt(vm, iterator, "hasNext", "()Z", &[])?;
    if available.is_zero() {
        return Err(guest_exception(
            vm,
            "Ljava/util/NoSuchElementException;",
            "Sequence is empty.",
        ));
    }
    inv_virt(vm, iterator, "next", "()Ljava/lang/Object;", &[])
}
fn sequence_single_or_null(vm: &mut Vm, args: &[JValue]) -> R {
    if args[0].is_null_ref() {
        return Err(npe(vm));
    }
    let iterator = inv_virt(vm, args[0], "iterator", "()Ljava/util/Iterator;", &[])?;
    vm.retain_native_values(&[iterator]);
    if inv_virt(vm, iterator, "hasNext", "()Z", &[])?.is_zero() {
        return Ok(JValue::Null);
    }
    let first = inv_virt(vm, iterator, "next", "()Ljava/lang/Object;", &[])?;
    vm.retain_native_values(&[first]);
    if inv_virt(vm, iterator, "hasNext", "()Z", &[])?.is_zero() {
        Ok(first)
    } else {
        Ok(JValue::Null)
    }
}
fn map_values(vm: &mut Vm, args: &[JValue], skip_nulls: bool) -> R {
    let values = coll_elems(vm, args[0])?;
    let mut out = if skip_nulls {
        Vec::new()
    } else {
        Vec::with_capacity(values.len())
    };
    for value in values {
        let mapped = invoke_one(vm, args[1], value)?;
        if !skip_nulls || !mapped.is_null_ref() {
            out.push(mapped);
        }
    }
    SequenceOutput::finish(vm, out)
}

fn filter_values(vm: &mut Vm, args: &[JValue], keep_matches: bool) -> R {
    let items = coll_elems(vm, args[0])?;
    let (out, _) = filter_snapshot(vm, items, |vm, value| {
        let result = invoke_one(vm, args[1], value)?;
        Ok((int_of(vm, result) != 0) == keep_matches)
    })?;
    SequenceOutput::finish(vm, out)
}

fn filter_is_instance(vm: &mut Vm, args: &[JValue]) -> R {
    let class = java::class_cop(vm, args[1])
        .cloned()
        .ok_or_else(|| npe(vm))?;
    let items = coll_elems(vm, args[0])?;
    let (out, _) = filter_snapshot(vm, items, |vm, value| match (&class, value) {
        (ClassOrPrim::Class(target), JValue::Obj(id)) => vm
            .is_assignable(obj_class(vm, id), *target)
            .map_err(nat_fatal),
        _ => Ok(false),
    })?;
    SequenceOutput::finish(vm, out)
}

fn sequence_map_indexed(vm: &mut Vm, args: &[JValue]) -> R {
    let values = coll_elems(vm, args[0])?;
    let f = args[1];
    let mut out = Vec::with_capacity(values.len());
    for (i, value) in values.into_iter().enumerate() {
        out.push(inv_virt(
            vm,
            f,
            "invoke",
            "(ILjava/lang/Object;)Ljava/lang/Object;",
            &[JValue::Int(i as i32), value],
        )?);
    }
    SequenceOutput::finish(vm, out)
}
const SEQ_CLASS: &str = "Lkotlin/sequences/Sequence;";

struct SequenceOutput;
impl CollectionOutput for SequenceOutput {
    fn finish(vm: &mut Vm, items: Vec<JValue>) -> R {
        alloc(vm, SEQ_CLASS, Native::List(items))
    }
}

fn sequence_distinct_by(vm: &mut Vm, args: &[JValue]) -> R {
    let values = coll_elems(vm, args[0])?;
    let mut keys = Vec::new();
    let (out, _) = filter_snapshot(vm, values, |vm, value| {
        let key = invoke_one(vm, args[1], value)?;
        if find_equal(vm, &keys, key, false)?.is_some() {
            return Ok(false);
        }
        keys.push(key);
        Ok(true)
    })?;
    SequenceOutput::finish(vm, out)
}
fn sequence_take(vm: &mut Vm, args: &[JValue]) -> R {
    let n = int_of(vm, args[1]).max(0) as usize;
    let mut values = coll_elems(vm, args[0])?;
    values.truncate(n);
    SequenceOutput::finish(vm, values)
}
fn sequence_take_while(vm: &mut Vm, args: &[JValue]) -> R {
    let values = coll_elems(vm, args[0])?;
    let f = args[1];
    let mut out = Vec::new();
    for value in values {
        let keep = invoke_one(vm, f, value)?;
        if int_of(vm, keep) == 0 {
            break;
        }
        out.push(value);
    }
    SequenceOutput::finish(vm, out)
}
fn sequence_element_at(vm: &mut Vm, args: &[JValue]) -> R {
    let idx = int_of(vm, args[1]);
    let values = coll_elems(vm, args[0])?;
    if idx < 0 || idx as usize >= values.len() {
        return Err(NatErr::Throw(vm.throwable_of(
            "Ljava/lang/IndexOutOfBoundsException;",
            format!("index {idx}"),
        )));
    }
    Ok(values[idx as usize])
}
fn sequence_to_collection(vm: &mut Vm, args: &[JValue]) -> R {
    let values = coll_elems(vm, args[0])?;
    append_elements(vm, args[1], values)?;
    Ok(args[1])
}
const CAP: usize = 100_000;
fn sequence_generate_with_seed(vm: &mut Vm, args: &[JValue]) -> R {
    let seed = args[0];
    let f = args[1];
    let mut out = Vec::new();
    let mut cur = seed;
    while !cur.is_null_ref() && out.len() < CAP {
        out.push(cur);
        cur = invoke_one(vm, f, cur)?;
    }
    SequenceOutput::finish(vm, out)
}
fn sequence_generate(vm: &mut Vm, args: &[JValue]) -> R {
    let f = args[0];
    let mut out = Vec::new();
    loop {
        let v = inv_virt(vm, f, "invoke", "()Ljava/lang/Object;", &[])?;
        if v.is_null_ref() || out.len() >= CAP {
            break;
        }
        out.push(v);
    }
    SequenceOutput::finish(vm, out)
}

fn sequence_builder(vm: &mut Vm, args: &[JValue]) -> R {
    if args[0].is_null_ref() {
        return Err(npe(vm));
    }
    alloc(
        vm,
        "Lkotlin/sequences/Sequence;",
        Native::GeneratorSequence { block: args[0] },
    )
}
fn sequence_yield_all(vm: &mut Vm, args: &[JValue]) -> R {
    let source = inv_virt(vm, args[1], "iterator", "()Ljava/util/Iterator;", &[])?;
    vm.retain_native_values(&[source]);
    if inv_virt(vm, source, "hasNext", "()Z", &[])?.as_int() == 0 {
        return Ok(lazy_unit_instance(vm));
    }
    let first = inv_virt(vm, source, "next", "()Ljava/lang/Object;", &[])?;
    let suspended = sequence_yield(vm, &[args[0], first, args[2]])?;
    if let Some(Native::GeneratorScope { iterator }) = payload(vm, args[0]) {
        let it = *iterator;
        if let Some(Native::GeneratorIterator { delegate, .. }) = payload_mut(vm, it) {
            *delegate = Some(source);
        }
    }
    Ok(suspended)
}

fn sequence_yield(vm: &mut Vm, args: &[JValue]) -> R {
    let iterator =
        require_payload!(vm, args[0] => Native::GeneratorScope { iterator } => *iterator);
    match payload_mut(vm, iterator) {
        Some(Native::GeneratorIterator {
            continuation,
            next,
            failed,
            ..
        }) => {
            *continuation = args[2];
            *next = Some(args[1]);
            *failed = false;
        }
        _ => return Err(npe(vm)),
    }
    vm.invoke_static(
        "Lkotlin/coroutines/intrinsics/IntrinsicsKt;",
        "getCOROUTINE_SUSPENDED",
        "()Ljava/lang/Object;",
        vec![],
    )
    .map_err(nat_fatal)
}
fn generator_has_next(vm: &mut Vm, args: &[JValue]) -> R {
    let (block, scope, continuation, source) = match payload_mut(vm, args[0]) {
        Some(Native::GeneratorIterator {
            block,
            scope,
            continuation,
            delegate,
            next,
            done,
            failed,
        }) => {
            if next.is_some() {
                return Ok(JValue::Int(1));
            }
            if *done {
                return Ok(JValue::Int(0));
            }
            if *failed {
                return Err(NatErr::Throw(vm.err_ise("sequence iterator failed")));
            }
            *failed = true;
            (block.take(), *scope, *continuation, *delegate)
        }
        _ => return Err(npe(vm)),
    };
    // Drain yieldAll lazily before resuming the suspended outer generator.
    if let Some(source) = source {
        let value = if inv_virt(vm, source, "hasNext", "()Z", &[])?.as_int() != 0 {
            Some(inv_virt(vm, source, "next", "()Ljava/lang/Object;", &[])?)
        } else {
            None
        };
        if let Some(Native::GeneratorIterator {
            delegate,
            next,
            failed,
            ..
        }) = payload_mut(vm, args[0])
        {
            if value.is_some() {
                *next = value;
                *failed = false;
                return Ok(JValue::Int(1));
            }
            *delegate = None;
        }
    }
    if let Some(block) = block {
        inv_virt(
            vm,
            block,
            "invoke",
            "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
            &[scope, JValue::Null],
        )?;
    } else {
        let unit = lazy_unit_instance(vm);
        inv_virt(
            vm,
            continuation,
            "invokeSuspend",
            "(Ljava/lang/Object;)Ljava/lang/Object;",
            &[unit],
        )?;
    }
    match payload_mut(vm, args[0]) {
        Some(Native::GeneratorIterator {
            next, done, failed, ..
        }) => {
            *failed = false;
            if next.is_none() {
                *done = true;
            }
            Ok(JValue::Int(i32::from(next.is_some())))
        }
        _ => Err(npe(vm)),
    }
}
fn generator_next(vm: &mut Vm, args: &[JValue]) -> R {
    if generator_has_next(vm, args)?.as_int() == 0 {
        return Err(guest_exception(
            vm,
            "Ljava/util/NoSuchElementException;",
            "sequence exhausted",
        ));
    }
    require_payload!(mut vm, args[0] => Native::GeneratorIterator { next, .. });
    Ok(next.take().unwrap_or(JValue::Null))
}
pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Lkotlin/sequences/SequencesKt;"]
        static "flattenSequenceOfIterable" "(Lkotlin/sequences/Sequence;)Lkotlin/sequences/Sequence;" => SequenceOutput::flatten;
        static "sequence" "(Lkotlin/jvm/functions/Function2;)Lkotlin/sequences/Sequence;" => sequence_builder;
    ["Lkotlin/sequences/SequenceScope;"]
        instance "yieldAll" "(Ljava/lang/Iterable;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;" => rooted_native!(sequence_yield_all);
        instance "yield" "(Ljava/lang/Object;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;" => sequence_yield;
    ["Lkotlin/sequences/SequenceBuilderIterator;"]
        instance "hasNext" "()Z" => generator_has_next;
        instance "next" "()Ljava/lang/Object;" => generator_next;
    ["Lkotlin/sequences/SequencesKt;"]
        static "flatMap" "(Lkotlin/sequences/Sequence;Lkotlin/jvm/functions/Function1;)Lkotlin/sequences/Sequence;" =>
            |vm, a| SequenceOutput::expand(vm, a, |vm, v| invoke_one(vm, a[1], v), Some(20_000));
        static "plus" "(Lkotlin/sequences/Sequence;Lkotlin/sequences/Sequence;)Lkotlin/sequences/Sequence;" => sequence_plus::<false>;
        static "plus" "(Lkotlin/sequences/Sequence;Ljava/lang/Object;)Lkotlin/sequences/Sequence;" => sequence_plus::<true>;
        static "zipWithNext" "(Lkotlin/sequences/Sequence;)Lkotlin/sequences/Sequence;" => SequenceOutput::adjacent_pairs;
        static "sequenceOf" "(Ljava/lang/Object;)Lkotlin/sequences/Sequence;" =>
            |vm, args| SequenceOutput::finish(vm, vec![args[0]]);
        static "toMutableList" "(Lkotlin/sequences/Sequence;)Ljava/util/List;" => rooted_native!(sequence_to_list);
        static "none" "(Lkotlin/sequences/Sequence;)Z" => rooted_native!(sequence_none);
    ["Lkotlin/sequences/Sequence;"] instance "iterator" "()Ljava/util/Iterator;" => sequence_iterator;
    ["Lkotlin/sequences/SequencesKt;"]
        static "asSequence" "(Ljava/util/Iterator;)Lkotlin/sequences/Sequence;" => iterator_as_sequence;
        static "map" "(Lkotlin/sequences/Sequence;Lkotlin/jvm/functions/Function1;)Lkotlin/sequences/Sequence;" => |vm, a| map_values(vm, a, false);
        static "filter" "(Lkotlin/sequences/Sequence;Lkotlin/jvm/functions/Function1;)Lkotlin/sequences/Sequence;" =>
            |vm, args| filter_values(vm, args, true);
        static "toList" "(Lkotlin/sequences/Sequence;)Ljava/util/List;" => sequence_to_list;
        static "mapIndexed" "(Lkotlin/sequences/Sequence;Lkotlin/jvm/functions/Function2;)Lkotlin/sequences/Sequence;" => sequence_map_indexed;
        static "mapNotNull" "(Lkotlin/sequences/Sequence;Lkotlin/jvm/functions/Function1;)Lkotlin/sequences/Sequence;" => |vm, a| map_values(vm, a, true);
        static "filterNot" "(Lkotlin/sequences/Sequence;Lkotlin/jvm/functions/Function1;)Lkotlin/sequences/Sequence;" =>
            |vm, args| filter_values(vm, args, false);
        static "filterIsInstance" "(Lkotlin/sequences/Sequence;Ljava/lang/Class;)Lkotlin/sequences/Sequence;" => rooted_native!(filter_is_instance);
        static "filterNotNull" "(Lkotlin/sequences/Sequence;)Lkotlin/sequences/Sequence;" => SequenceOutput::filter_not_null;
        static "distinct" "(Lkotlin/sequences/Sequence;)Lkotlin/sequences/Sequence;" => SequenceOutput::distinct;
        static "distinctBy" "(Lkotlin/sequences/Sequence;Lkotlin/jvm/functions/Function1;)Lkotlin/sequences/Sequence;" => sequence_distinct_by;
        static "sortedDescending" "(Lkotlin/sequences/Sequence;)Lkotlin/sequences/Sequence;" => rooted_native!(SequenceOutput::sorted::<true>);
        static "sorted" "(Lkotlin/sequences/Sequence;)Lkotlin/sequences/Sequence;" => rooted_native!(SequenceOutput::sorted::<false>);
        static "sortedWith" "(Lkotlin/sequences/Sequence;Ljava/util/Comparator;)Lkotlin/sequences/Sequence;" => SequenceOutput::sorted_with;
        static "take" "(Lkotlin/sequences/Sequence;I)Lkotlin/sequences/Sequence;" => sequence_take;
        static "drop" "(Lkotlin/sequences/Sequence;I)Lkotlin/sequences/Sequence;" => |vm, args| {
            let n = int_of(vm, args[1]).max(0) as usize;
            let values = coll_elems(vm, args[0])?;
            SequenceOutput::finish(vm, values.into_iter().skip(n).collect())
        };
        static "takeWhile" "(Lkotlin/sequences/Sequence;Lkotlin/jvm/functions/Function1;)Lkotlin/sequences/Sequence;" => sequence_take_while;
        static "flatten" "(Lkotlin/sequences/Sequence;)Lkotlin/sequences/Sequence;" => SequenceOutput::flatten;
        static "flatMapIterable" "(Lkotlin/sequences/Sequence;Lkotlin/jvm/functions/Function1;)Lkotlin/sequences/Sequence;" =>
            |vm, a| SequenceOutput::expand(vm, a, |vm, v| invoke_one(vm, a[1], v), None);
        static "zip" "(Lkotlin/sequences/Sequence;Lkotlin/sequences/Sequence;)Lkotlin/sequences/Sequence;" => SequenceOutput::zip;
        static "zip" "(Lkotlin/sequences/Sequence;Lkotlin/sequences/Sequence;Lkotlin/jvm/functions/Function2;)Lkotlin/sequences/Sequence;" => SequenceOutput::zip;
        static "sequenceOf" "([Ljava/lang/Object;)Lkotlin/sequences/Sequence;" => |vm, args| {
            let values = coll_elems(vm, args[0])?;
            SequenceOutput::finish(vm, values)
        };
        static "emptySequence" "()Lkotlin/sequences/Sequence;" => |vm, _| SequenceOutput::finish(vm, Vec::new());
        static "asIterable" "(Lkotlin/sequences/Sequence;)Ljava/lang/Iterable;" => return_first;
        static "count" "(Lkotlin/sequences/Sequence;)I" => |vm, args| Ok(JValue::Int(collection_len(vm, args[0])? as i32));
        static "elementAt" "(Lkotlin/sequences/Sequence;I)Ljava/lang/Object;" => sequence_element_at;
        static "first" "(Lkotlin/sequences/Sequence;)Ljava/lang/Object;" => sequence_first;
        static "firstOrNull" "(Lkotlin/sequences/Sequence;)Ljava/lang/Object;" => collections_first_or_null;
        static "lastOrNull" "(Lkotlin/sequences/Sequence;)Ljava/lang/Object;" => collections_last_or_null;
        static "singleOrNull" "(Lkotlin/sequences/Sequence;)Ljava/lang/Object;" => rooted_native!(sequence_single_or_null);
        static "maxOrNull" "(Lkotlin/sequences/Sequence;)Ljava/lang/Comparable;" => collections_max_or_null;
        static "toSet" "(Lkotlin/sequences/Sequence;)Ljava/util/Set;" => setskt_to_set;
        static "toSortedSet" "(Lkotlin/sequences/Sequence;)Ljava/util/SortedSet;" => setskt_to_set;
        static "toCollection" "(Lkotlin/sequences/Sequence;Ljava/util/Collection;)Ljava/util/Collection;" => rooted_native!(sequence_to_collection);
        static "joinToString$default" "(Lkotlin/sequences/Sequence;Ljava/lang/CharSequence;Ljava/lang/CharSequence;Ljava/lang/CharSequence;ILjava/lang/CharSequence;Lkotlin/jvm/functions/Function1;ILjava/lang/Object;)Ljava/lang/String;" => collections_join_to_string_default;
        static "generateSequence" "(Ljava/lang/Object;Lkotlin/jvm/functions/Function1;)Lkotlin/sequences/Sequence;" => sequence_generate_with_seed;
        static "generateSequence" "(Lkotlin/jvm/functions/Function0;)Lkotlin/sequences/Sequence;" => sequence_generate;
};

#[cfg(all(test, feature = "kotlin"))]
#[path = "sequences_tests.rs"]
mod tests;
