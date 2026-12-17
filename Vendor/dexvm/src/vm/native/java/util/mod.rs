use crate::vm::native::*;

// Keep receiver checks exact even when the storage layout is shared.
macro_rules! collection_storage {
    ($variant:ident, $size:ident, $empty:ident, $clear:ident) => {
        pub(crate) const $size: NativeFn = getter!($variant(items) => JValue::Int(items.len() as i32));
        pub(crate) const $empty: NativeFn = getter!($variant(items) => JValue::Int(items.is_empty().into()));
        pub(crate) fn $clear(vm: &mut Vm, args: &[JValue]) -> R {
            require_payload!(mut vm, args[0] => Native::$variant(items));
            items.clear();
            Ok(JValue::Null)
        }
    };
}

mod arraydeque;
pub(crate) use arraydeque::{
    deque_add, deque_add_first, deque_add_last, deque_end, deque_init, deque_peek, DEQUE_IS_EMPTY,
    DEQUE_SIZE,
};
mod arraylist;
mod arrays;
mod atomic;
mod atomic_array;
mod base64;
mod calendar;
mod collections;
mod linkedlist;
mod queues;
pub(crate) use collections::{reverse_list, sort_snapshot};
mod completable_future;
mod condition;
mod count_down_latch;
mod currency;
mod date;
mod enummap;
mod enumset;
mod hashmap;
mod hashset;
mod inflater;
mod iterator;
mod linkedhashmap;
mod list_iterator;
mod locale;
mod map_entry;
mod objects;
mod optional;
mod random;
mod reentrant_lock;
mod regex;
pub(crate) use regex::matcher::java_replacement;
pub(crate) use regex::pattern::cached_java_pattern;
#[cfg(test)]
pub(crate) use regex::pattern::compile_java_pattern;
mod resourcebundle;
mod thread_pool;
pub(crate) mod timer;
mod timeunit;
mod timezone;
mod treemap;
pub(crate) use treemap::sorted_map_copy;
mod weak_hashmap;
pub(crate) use timeunit::*;
mod uuid;
mod zip_stream;

pub(crate) use arraylist::*;
pub(crate) use hashmap::*;
pub(crate) use hashset::*;
pub(crate) use iterator::*;
pub(crate) use locale::*;
pub(crate) use reentrant_lock::*;

// ---------------------------------------------------------------------------
// shared collection helpers
// ---------------------------------------------------------------------------

pub(super) fn format_elements(vm: &mut Vm, items: Vec<JValue>) -> R {
    vm.retain_native_values(&items);
    let mut text = String::from("[");
    for (index, item) in items.into_iter().enumerate() {
        if index != 0 {
            text.push_str(", ");
        }
        text.push_str(&to_string_of(vm, item)?);
    }
    text.push(']');
    Ok(vm.alloc_owned_string(text))
}

// Always materialize the source before mutating the destination, including
// self-addition. Guest-defined collections must observe their own add method.
pub(crate) fn add_via_guest(vm: &mut Vm, dst: JValue, items: Vec<JValue>) -> R {
    vm.retain_native_values(&items);
    let mut changed = false;
    for item in items {
        let added = inv_virt(vm, dst, "add", "(Ljava/lang/Object;)Z", &[item])?;
        changed |= int_of(vm, added) != 0;
    }
    Ok(JValue::Int(changed.into()))
}

pub(crate) fn append_elements(vm: &mut Vm, dst: JValue, items: Vec<JValue>) -> R {
    if dst.is_null_ref() {
        return Err(npe(vm));
    }
    if items.is_empty() {
        return Ok(JValue::Int(0));
    }
    match payload_mut(vm, dst) {
        Some(Native::List(values)) => {
            values.extend(items);
            Ok(JValue::Int(1))
        }
        Some(Native::Set(_)) => hashset::extend_set(vm, dst, items),
        _ => add_via_guest(vm, dst, items),
    }
}

fn stored_elements(vm: &Vm, v: JValue) -> Option<&[JValue]> {
    match payload(vm, v)? {
        Native::List(items)
        | Native::Set(items)
        | Native::ArrayDeque(items)
        | Native::PriorityQueue { items, .. }
        | Native::Array(ArrayData::Obj(items)) => Some(items),
        _ => None,
    }
}

/// Read native storage in place. Guest callbacks require a snapshot (coll_elems)
/// because they can mutate the source or trigger collection during traversal.
pub(crate) fn with_elements<T>(
    vm: &mut Vm,
    source: JValue,
    read: impl FnOnce(&Vm, &[JValue]) -> T,
) -> Result<T, NatErr> {
    if let Some(items) = stored_elements(vm, source) {
        return Ok(read(vm, items));
    }
    let items = materialize_iterable(vm, source)?;
    Ok(read(vm, &items))
}

pub(crate) fn collection_len(vm: &mut Vm, source: JValue) -> Result<usize, NatErr> {
    with_elements(vm, source, |_, items| items.len())
}

pub(crate) fn coll_elems(vm: &mut Vm, v: JValue) -> Result<Vec<JValue>, NatErr> {
    match stored_elements(vm, v) {
        Some(items) => Ok(items.to_vec()),
        None => materialize_iterable(vm, v),
    }
}

fn materialize_iterable(vm: &mut Vm, v: JValue) -> Result<Vec<JValue>, NatErr> {
    match v {
        JValue::Obj(_) => match payload(vm, v) {
            Some(Native::IteratorSequence { .. } | Native::GeneratorSequence { .. }) => {
                let iterator = inv_virt(vm, v, "iterator", "()Ljava/util/Iterator;", &[])?;
                iterator_elems(vm, iterator)
            }
            Some(Native::IntRange(..) | Native::IntProgression(..)) => {
                let iterator =
                    inv_virt(vm, v, "iterator", "()Lkotlin/collections/IntIterator;", &[])?;
                iterator_elems(vm, iterator)
            }
            Some(Native::CharRange(first, last)) => {
                let (first, last) = (*first, *last);
                (first..=last).map(|c| box_value(vm, c as u16)).collect()
            }
            Some(Native::LongRange(first, last)) => {
                Ok((*first..=*last).map(JValue::Long).collect())
            }
            #[cfg(feature = "jsoup")]
            Some(Native::JsoupElements { doc, ids }) => {
                let doc = doc.clone();
                let ids = ids.clone();
                ids.into_iter()
                    .map(|id| {
                        alloc(
                            vm,
                            "Lorg/jsoup/nodes/Element;",
                            Native::JsoupElement {
                                doc: doc.clone(),
                                id,
                            },
                        )
                    })
                    .collect()
            }
            _ => {
                let cid = vm.object_class(v).ok_or_else(|| npe(vm))?;
                let iterable = vm
                    .ensure_class_by_desc("Ljava/lang/Iterable;")
                    .map_err(nat_fatal)?;
                if vm.is_assignable(cid, iterable).map_err(nat_fatal)? {
                    let iterator = inv_virt(vm, v, "iterator", "()Ljava/util/Iterator;", &[])?;
                    return iterator_elems(vm, iterator);
                }
                if std::env::var("DEXVM_TRACE").is_ok() {
                    let payload_desc = payload(vm, v)
                        .map(|p| {
                            let name = match p {
                                Native::List(_) => "List",
                                Native::Set(_) => "Set",
                                Native::ArrayDeque(_) => "ArrayDeque",
                                Native::Json(_) => "Json",
                                Native::Str(_) => "Str",
                                Native::Opaque => "Opaque",
                                _ => "other",
                            };
                            name.to_string()
                        })
                        .unwrap_or_else(|| "none".to_string());
                    eprintln!(
                        "DEXTRACE coll_elems fail: value={v:?} class={} payload={payload_desc}",
                        if let JValue::Obj(o) = v {
                            let cls = vm.arena.objects[o as usize].class;
                            vm.class_desc_str(cls)
                        } else {
                            "-".into()
                        }
                    );
                }
                Err(iae(vm, "not a collection"))
            }
        },
        JValue::Null => Err(npe(vm)),
        _ => Err(iae(vm, "not a collection")),
    }
}

pub(crate) fn iterator_elems(vm: &mut Vm, iterator: JValue) -> Result<Vec<JValue>, NatErr> {
    let mut values = Vec::new();
    while !inv_virt(vm, iterator, "hasNext", "()Z", &[])?.is_zero() {
        if values.len() >= 20_000 {
            return Err(NatErr::Fatal(JvmError::Resolution(
                "collection iteration limit".into(),
            )));
        }
        values.push(inv_virt(vm, iterator, "next", "()Ljava/lang/Object;", &[])?);
    }
    Ok(values)
}

/// Run callbacks against a snapshot. Commit only after every callback succeeds.
pub(crate) fn filter_snapshot(
    vm: &mut Vm,
    mut items: Vec<JValue>,
    mut keep: impl FnMut(&mut Vm, JValue) -> Result<bool, NatErr>,
) -> Result<(Vec<JValue>, bool), NatErr> {
    let len = items.len();
    let mut dst = 0;
    for src in 0..len {
        if keep(vm, items[src])? {
            items[dst] = items[src];
            dst += 1;
        }
    }
    items.truncate(dst);
    Ok((items, dst != len))
}

/// Equality can dispatch guest code; the search key must remain the receiver.
pub(crate) fn contains_key_value(
    vm: &mut Vm,
    items: &[JValue],
    key: JValue,
) -> Result<bool, NatErr> {
    for &candidate in items {
        if java_equals(vm, key, candidate)? {
            return Ok(true);
        }
    }
    Ok(false)
}

// Guest equals may re-enter the VM. Search a snapshot in the requested order.
pub(crate) fn find_equal(
    vm: &mut Vm,
    items: impl AsRef<[JValue]>,
    target: JValue,
    reverse: bool,
) -> Result<Option<usize>, NatErr> {
    let mut iter = items.as_ref().iter().copied().enumerate();
    while let Some((index, item)) = if reverse {
        iter.next_back()
    } else {
        iter.next()
    } {
        if java_equals(vm, item, target)? {
            return Ok(Some(index));
        }
    }
    Ok(None)
}

pub(crate) fn extend_unique(
    vm: &mut Vm,
    dst: &mut Vec<JValue>,
    values: impl IntoIterator<Item = JValue>,
) -> Result<(), NatErr> {
    for value in values {
        if find_equal(vm, &*dst, value, false)?.is_none() {
            dst.push(value);
        }
    }
    Ok(())
}

pub(crate) fn list_alloc(vm: &mut Vm, items: Vec<JValue>) -> Result<JValue, NatErr> {
    if std::env::var("DEXVM_TRACE").is_ok()
        && items.iter().any(|v| matches!(v, JValue::Int(i) if *i == 0))
    {
        eprintln!("DEXTRACE list_alloc WITH INT(0): {items:?}");
        if let Some(f) = vm.frames.last() {
            let cls = &vm.classes[f.class as usize];
            let name = cls
                .methods
                .get(f.slot as usize)
                .map(|m| vm.str_of(m.name))
                .unwrap_or("?");
            eprintln!("DEXTRACE   caller: {}.{}", vm.class_desc_str(f.class), name);
        }
        eprintln!("{}", std::backtrace::Backtrace::force_capture());
    }
    alloc(vm, "Ljava/util/ArrayList;", Native::List(items))
}

pub(crate) fn set_alloc(vm: &mut Vm, items: Vec<JValue>) -> Result<JValue, NatErr> {
    alloc(vm, "Ljava/util/HashSet;", Native::Set(items))
}

// ---------------------------------------------------------------------------
// AbstractCollection / AbstractMap: dispatch by backing payload so a List-
// or Set-shaped shim class that falls through to the shared Abstract*
// superclass still resolves to the right concrete implementation.
// ---------------------------------------------------------------------------

pub(super) fn collection_dispatch(
    vm: &mut Vm,
    args: &[JValue],
    list: NativeFn,
    set: NativeFn,
) -> R {
    match payload(vm, args[0]) {
        Some(Native::Set(_)) => set(vm, args),
        _ => list(vm, args),
    }
}

pub(crate) fn coll_generic_contains_all(vm: &mut Vm, args: &[JValue]) -> R {
    let needle = coll_elems(vm, args[1])?;
    let haystack = coll_elems(vm, args[0])?;
    for n in needle {
        if find_equal(vm, &haystack, n, false)?.is_none() {
            return Ok(JValue::Int(0));
        }
    }
    Ok(JValue::Int(1))
}

/// All java.util native tables, grouped for `register`.
fn concurrent_key_set(vm: &mut Vm, _args: &[JValue]) -> R {
    alloc(
        vm,
        "Ljava/util/concurrent/ConcurrentHashMap$KeySetView;",
        Native::Set(vec![]),
    )
}
const CONCURRENT_KEY_TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/util/concurrent/ConcurrentHashMap;"]
        static "newKeySet" "()Ljava/util/concurrent/ConcurrentHashMap$KeySetView;" => concurrent_key_set;
};
pub(crate) const UTIL_TABLE: &[&[NativeEntry]] = &[
    CONCURRENT_KEY_TABLE,
    arraydeque::TABLE,
    arraylist::TABLE,
    linkedlist::TABLE,
    arraylist::COW_TABLE,
    arrays::TABLE,
    atomic::TABLE,
    atomic_array::TABLE,
    currency::TABLE,
    base64::TABLE,
    queues::TABLE,
    calendar::TABLE,
    count_down_latch::TABLE,
    collections::TABLE,
    completable_future::TABLE,
    hashmap::CHM_TABLE,
    hashmap::IDENTITY_TABLE,
    hashmap::ABSTRACT_MAP_TABLE,
    condition::TABLE,
    date::TABLE,
    enummap::TABLE,
    hashmap::TABLE,
    enumset::TABLE,
    hashset::TABLE,
    inflater::TABLE,
    iterator::TABLE,
    list_iterator::TABLE,
    linkedhashmap::TABLE,
    hashset::TREE_TABLE,
    hashset::LINKED_TABLE,
    hashset::COPY_ON_WRITE_TABLE,
    locale::TABLE,
    map_entry::TABLE,
    objects::TABLE,
    optional::TABLE,
    random::TABLE,
    resourcebundle::TABLE,
    reentrant_lock::TABLE,
    regex::matcher::TABLE,
    regex::pattern::TABLE,
    timezone::TABLE,
    thread_pool::TABLE,
    timer::TABLE,
    timeunit::TABLE,
    treemap::TABLE,
    weak_hashmap::TABLE,
    uuid::TABLE,
    zip_stream::TABLE,
];
