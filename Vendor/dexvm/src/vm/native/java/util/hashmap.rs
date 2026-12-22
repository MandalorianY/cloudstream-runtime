use log::debug;

use crate::vm::native::*;

// ---- java.util.HashMap ----

pub(crate) fn map_init(vm: &mut Vm, args: &[JValue]) -> R {
    let entries = if args.len() > 1 && !args[1].is_null() {
        match payload(vm, args[1]) {
            Some(Native::Map(src) | Native::WeakMap(src)) => src.clone(),
            _ => Vec::new(),
        }
    } else {
        Vec::new()
    };
    let Some(n) = payload_mut(vm, args[0]) else {
        debug!("MAP_INIT: no payload for {:?} args={}", args[0], args.len());
        return Err(npe(vm));
    };
    match n {
        Native::Map(dst) | Native::WeakMap(dst) => *dst = entries,
        other => {
            debug!(
                "MAP_INIT: wrong payload variant {:?}",
                std::mem::discriminant(other)
            );
            return Err(npe(vm));
        }
    }
    Ok(JValue::Null)
}

pub(crate) fn map_size(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Map(entries) | Native::WeakMap(entries));
    Ok(JValue::Int(entries.len() as i32))
}

pub(crate) fn map_is_empty(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Map(entries) | Native::WeakMap(entries));
    Ok(JValue::Int(i32::from(entries.is_empty())))
}

// Java maps select identity or hash/equality by receiver. Kotlin map copies
// compare keys directly and retain the first equal key's object and position.
#[derive(Clone, Copy)]
pub(crate) enum KeyPolicy {
    Identity,
    Hashed,
    Equality,
}

type Entry = (JValue, JValue);

impl KeyPolicy {
    fn for_map(vm: &Vm, map: JValue) -> Self {
        if identity_map(vm, map) {
            Self::Identity
        } else {
            Self::Hashed
        }
    }

    pub(crate) fn position(
        self,
        vm: &mut Vm,
        entries: &[Entry],
        key: JValue,
    ) -> Result<Option<usize>, NatErr> {
        if matches!(self, Self::Identity) {
            return Ok(entries.iter().position(|&(candidate, _)| candidate == key));
        }
        let hash = matches!(self, Self::Hashed).then(|| java_hash(vm, key));
        for (i, &(candidate, _)) in entries.iter().enumerate() {
            if hash.is_some_and(|h| java_hash(vm, candidate) != h) {
                continue;
            }
            if java_equals(vm, candidate, key)? {
                return Ok(Some(i));
            }
        }
        Ok(None)
    }

    pub(crate) fn merge(
        self,
        vm: &mut Vm,
        out: &mut Vec<Entry>,
        extra: impl IntoIterator<Item = Entry>,
    ) -> Result<(), NatErr> {
        for (key, value) in extra {
            match self.position(vm, out, key)? {
                Some(i) if matches!(self, Self::Equality) => out[i].1 = value,
                Some(i) => out[i] = (key, value),
                None => out.push((key, value)),
            }
        }
        Ok(())
    }
}

fn snapshot(vm: &mut Vm, receiver: JValue) -> Result<Vec<Entry>, NatErr> {
    require_payload!(vm, receiver => Native::Map(entries) | Native::WeakMap(entries));
    Ok(entries.clone())
}

fn identity_map(vm: &Vm, map: JValue) -> bool {
    vm.object_class(map).is_some_and(|class| {
        vm.str_of(vm.classes[class as usize].descriptor) == "Ljava/util/IdentityHashMap;"
    })
}

fn lookup(vm: &mut Vm, args: &[JValue], trace: bool) -> Result<Option<JValue>, NatErr> {
    let entries = snapshot(vm, args[0])?;
    if trace && vm.trace_enabled && matches!(args[1], JValue::Int(0)) {
        let keys: Vec<_> = entries.iter().map(|(key, _)| format!("{key:?}")).collect();
        eprintln!(
            "DEXVM_TRACE map_get query=Int(0) n={} keys={keys:?}",
            entries.len()
        );
    }
    let index = KeyPolicy::for_map(vm, args[0]).position(vm, &entries, args[1])?;
    Ok(index.map(|i| entries[i].1))
}

pub(crate) fn map_get(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(lookup(vm, args, true)?.unwrap_or(JValue::Null))
}

pub(crate) fn map_get_default(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(lookup(vm, args, false)?.unwrap_or(args[2]))
}

pub(crate) fn map_put(vm: &mut Vm, args: &[JValue]) -> R {
    if super::enummap::matches(vm, args[0]) {
        return super::enummap::put(vm, args);
    }
    let mut out = snapshot(vm, args[0])?;
    let replaced = match KeyPolicy::for_map(vm, args[0]).position(vm, &out, args[1])? {
        Some(i) => std::mem::replace(&mut out[i].1, args[2]),
        None => {
            out.push((args[1], args[2]));
            JValue::Null
        }
    };
    require_payload!(mut vm, args[0] => Native::Map(dst) | Native::WeakMap(dst));
    *dst = out;
    Ok(replaced)
}

pub(crate) fn map_put_all(vm: &mut Vm, args: &[JValue]) -> R {
    let src = match payload(vm, args[1]) {
        Some(Native::Map(src) | Native::WeakMap(src)) => src.clone(),
        _ => return Err(iae(vm, "not a map")),
    };
    if super::enummap::matches(vm, args[0]) {
        for (k, v) in src {
            super::enummap::put(vm, &[args[0], k, v])?;
        }
        return Ok(JValue::Null);
    }
    let mut out = snapshot(vm, args[0])?;
    KeyPolicy::for_map(vm, args[0]).merge(vm, &mut out, src)?;
    require_payload!(mut vm, args[0] => Native::Map(dst) | Native::WeakMap(dst));
    *dst = out;
    Ok(JValue::Null)
}

pub(crate) fn map_put_if_absent(vm: &mut Vm, args: &[JValue]) -> R {
    let old = map_get(vm, args)?;
    if old.is_null_ref() {
        map_put(vm, args)?;
    }
    Ok(old)
}

enum Remapping {
    Compute,
    IfAbsent,
    IfPresent,
    Merge,
}

fn map_compute<const CONCURRENT: bool>(vm: &mut Vm, args: &[JValue]) -> R {
    remap_entry::<CONCURRENT>(vm, args, Remapping::Compute)
}

fn map_compute_if_absent<const CONCURRENT: bool>(vm: &mut Vm, args: &[JValue]) -> R {
    remap_entry::<CONCURRENT>(vm, args, Remapping::IfAbsent)
}

#[cfg(test)]
#[test]
fn compute_if_absent_calls_the_factory_only_for_a_missing_key() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let map = alloc(
        &mut vm,
        "Ljava/util/concurrent/ConcurrentHashMap;",
        Native::Map(vec![]),
    )
    .unwrap();
    vm.register_native(ne!(
        "Lfixture/MapDefault;",
        "apply",
        "(Ljava/lang/Object;)Ljava/lang/Object;",
        true,
        |vm, _| { Ok(new_str(vm, "computed")) }
    ))
    .unwrap();
    let factory = alloc(&mut vm, "Lfixture/MapDefault;", Native::Opaque).unwrap();
    let key = new_str(&mut vm, "key");
    let signature = "(Ljava/lang/Object;Ljava/util/function/Function;)Ljava/lang/Object;";
    let first = vm
        .invoke_virtual_args(map, "computeIfAbsent", signature, vec![key, factory])
        .unwrap();
    let second = vm
        .invoke_virtual_args(map, "computeIfAbsent", signature, vec![key, factory])
        .unwrap();
    assert_eq!(jstr(&mut vm, first).unwrap(), "computed");
    assert_eq!(first, second);
}

#[cfg(test)]
#[test]
fn hash_map_remapping_respects_nullable_entries_and_callback_results() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let merge =
        "(Ljava/lang/Object;Ljava/lang/Object;Ljava/util/function/BiFunction;)Ljava/lang/Object;";
    let compute = "(Ljava/lang/Object;Ljava/util/function/BiFunction;)Ljava/lang/Object;";
    vm.register_native(ne!(
        "Lfixture/Combine;",
        "apply",
        "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
        true,
        |vm, args| {
            if args[1].is_null_ref() || args[2].is_null_ref() {
                return Ok(JValue::Null);
            }
            let left = jstr(vm, args[1])?;
            let right = jstr(vm, args[2])?;
            Ok(new_str(vm, &format!("{left}:{right}")))
        }
    ))
    .unwrap();
    let callback = alloc(&mut vm, "Lfixture/Combine;", Native::Opaque).unwrap();
    let a = new_str(&mut vm, "a");
    let b = new_str(&mut vm, "b");
    let null = JValue::Null;
    for class in ["Ljava/util/HashMap;", "Ljava/util/LinkedHashMap;"] {
        let map = alloc(&mut vm, class, Native::Map(vec![])).unwrap();
        let first = vm
            .invoke_virtual_args(map, "merge", merge, vec![null, a, callback])
            .unwrap();
        assert_eq!(first, a);
        let joined = vm
            .invoke_virtual_args(map, "merge", merge, vec![null, b, callback])
            .unwrap();
        assert_eq!(jstr(&mut vm, joined).unwrap(), "a:b");
        assert!(vm
            .invoke_virtual_args(map, "merge", merge, vec![null, null, callback])
            .is_err());
        assert!(vm
            .invoke_virtual_args(map, "merge", merge, vec![a, b, null])
            .is_err());
        assert_eq!(map_get(&mut vm, &[map, null]).unwrap(), joined);
        vm.invoke_virtual_args(map, "computeIfPresent", compute, vec![null, callback])
            .unwrap();
        assert_eq!(map_size(&mut vm, &[map]).unwrap(), JValue::Int(0));
        map_put(&mut vm, &[map, a, null]).unwrap();
        vm.invoke_virtual_args(map, "compute", compute, vec![a, callback])
            .unwrap();
        assert_eq!(map_size(&mut vm, &[map]).unwrap(), JValue::Int(0));
        map_put(&mut vm, &[map, a, null]).unwrap();
        map_put_if_absent(&mut vm, &[map, a, b]).unwrap();
        assert_eq!(map_get(&mut vm, &[map, a]).unwrap(), b);
    }
    let concurrent = alloc(
        &mut vm,
        "Ljava/util/concurrent/ConcurrentHashMap;",
        Native::Map(vec![]),
    )
    .unwrap();
    assert!(vm
        .invoke_virtual_args(concurrent, "merge", merge, vec![null, a, callback])
        .is_err());
}

fn map_compute_if_present<const CONCURRENT: bool>(vm: &mut Vm, args: &[JValue]) -> R {
    remap_entry::<CONCURRENT>(vm, args, Remapping::IfPresent)
}

fn map_merge<const CONCURRENT: bool>(vm: &mut Vm, args: &[JValue]) -> R {
    remap_entry::<CONCURRENT>(vm, args, Remapping::Merge)
}

fn remap_entry<const CONCURRENT: bool>(vm: &mut Vm, args: &[JValue], mode: Remapping) -> R {
    let (map, key) = (args[0], args[1]);
    let function = *args.last().ok_or_else(|| npe(vm))?;
    if (CONCURRENT && key.is_null_ref()) || function.is_null_ref() {
        return Err(npe(vm));
    }
    let old = map_get(vm, &[map, key])?;
    vm.retain_native_values(&[old]);
    let signature = "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;";
    let next = match mode {
        Remapping::IfAbsent if !old.is_null_ref() => return Ok(old),
        Remapping::IfAbsent => inv_virt(
            vm,
            function,
            "apply",
            "(Ljava/lang/Object;)Ljava/lang/Object;",
            &[key],
        )?,
        Remapping::IfPresent if old.is_null_ref() => return Ok(JValue::Null),
        Remapping::Merge => {
            let incoming = args[2];
            if incoming.is_null_ref() {
                return Err(npe(vm));
            }
            if old.is_null_ref() {
                incoming
            } else {
                inv_virt(vm, function, "apply", signature, &[old, incoming])?
            }
        }
        _ => inv_virt(vm, function, "apply", signature, &[key, old])?,
    };
    vm.retain_native_values(&[next]);
    // Apply can call back into the guest. Keep the current map and reject a
    // conflicting change to this entry without rerunning the callback.
    if map_get(vm, &[map, key])? != old {
        return Err(guest_exception(
            vm,
            "Ljava/lang/IllegalStateException;",
            "map entry changed during remapping",
        ));
    }
    if next.is_null_ref() {
        // compute removes even a present null mapping; computeIfAbsent
        // leaves that mapping intact when its factory returns null.
        if !old.is_null_ref() || matches!(mode, Remapping::Compute) {
            map_remove(vm, &[map, key])?;
        }
    } else {
        map_put(vm, &[map, key, next])?;
    }
    Ok(next)
}

pub(crate) fn map_contains_key(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(JValue::Int(lookup(vm, args, false)?.is_some().into()))
}

pub(crate) fn map_contains_value(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Map(entries) | Native::WeakMap(entries));
    let entries = entries.clone();
    let target = args[1];
    let identity = identity_map(vm, args[0]);
    for (_, v) in &entries {
        let matches_value = if identity {
            *v == target
        } else {
            java_equals(vm, *v, target)?
        };
        if matches_value {
            return Ok(JValue::Int(1));
        }
    }
    Ok(JValue::Int(0))
}

pub(crate) fn map_remove(vm: &mut Vm, args: &[JValue]) -> R {
    let mut entries = snapshot(vm, args[0])?;
    let policy = KeyPolicy::for_map(vm, args[0]);
    let conditional = args.get(2);
    let absent = if conditional.is_some() {
        JValue::Int(0)
    } else {
        JValue::Null
    };
    let Some(i) = policy.position(vm, &entries, args[1])? else {
        return Ok(absent);
    };
    let value = entries[i].1;
    if let Some(&expected) = conditional {
        let matches = match policy {
            KeyPolicy::Identity => value == expected,
            _ => java_equals(vm, value, expected)?,
        };
        if !matches {
            return Ok(absent);
        }
    }
    entries.remove(i);
    require_payload!(mut vm, args[0] => Native::Map(dst) | Native::WeakMap(dst));
    *dst = entries;
    Ok(if conditional.is_some() {
        JValue::Int(1)
    } else {
        value
    })
}

pub(crate) fn map_clear(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::Map(dst) | Native::WeakMap(dst));
    dst.clear();
    Ok(JValue::Null)
}

pub(crate) fn map_keys(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Map(entries) | Native::WeakMap(entries));
    let keys: Vec<JValue> = entries.iter().map(|(k, _)| *k).collect();
    set_alloc(vm, keys)
}

pub(crate) fn map_values(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Map(entries) | Native::WeakMap(entries));
    let vals: Vec<JValue> = entries.iter().map(|(_, v)| *v).collect();
    if identity_map(vm, args[0]) {
        list_alloc(vm, vals)
    } else {
        set_alloc(vm, vals)
    }
}

pub(crate) fn map_entries(vm: &mut Vm, args: &[JValue]) -> R {
    let map = args[0];
    if let Some(Native::WeakMap(entries)) = payload(vm, map) {
        let keys = entries.iter().map(|(key, _)| *key).collect::<Vec<_>>();
        let mut out = Vec::with_capacity(keys.len());
        for key in keys {
            out.push(alloc(
                vm,
                "Ljava/util/Map$Entry;",
                Native::WeakMapEntry { map, key },
            )?);
        }
        return set_alloc(vm, out);
    }
    let map_id = map.as_obj();
    require_payload!(vm, map => Native::Map(entries));
    let entries = entries.len();
    let mut out = Vec::with_capacity(entries);
    for i in 0..entries {
        let entry = alloc(
            vm,
            "Ljava/util/Map$Entry;",
            Native::MapEntry {
                map: map_id,
                idx: i,
            },
        )?;
        out.push(entry);
    }
    set_alloc(vm, out)
}

pub(crate) fn map_to_string(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Map(entries) | Native::WeakMap(entries));
    let entries = entries.clone();
    let mut s = String::from("{");
    for (i, (k, v)) in entries.iter().enumerate() {
        if i > 0 {
            s.push_str(", ");
        }
        s.push_str(&to_string_of(vm, *k)?);
        s.push('=');
        s.push_str(&to_string_of(vm, *v)?);
    }
    s.push('}');
    Ok(new_str(vm, &s))
}

// Both maps implement the same operations. Only the concurrent variant
// accepts a concurrency level and rejects nulls in remapping callbacks.
macro_rules! hash_map_table {
    ($class:literal $(, concurrent = $concurrent:literal)? $(, constructor = $sig:literal)? $(, ordered = $ordered:literal)?) => {
        binding_table! {
            [$class]
                $(instance "<init>" $sig => map_init;)?
                instance "<init>" "()V" => map_init;
                instance "<init>" "(I)V" => map_init;
                instance "<init>" "(IF)V" => map_init;
                $(instance "<init>" $ordered => map_init;)?
                instance "<init>" "(Ljava/util/Map;)V" => map_init;
                instance "size" "()I" => map_size;
                instance "isEmpty" "()Z" => map_is_empty;
                instance "get" "(Ljava/lang/Object;)Ljava/lang/Object;" => map_get;
                instance "getOrDefault" "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;" => map_get_default;
                instance "put" "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;" => map_put;
                instance "putAll" "(Ljava/util/Map;)V" => map_put_all;
                instance "putIfAbsent" "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;" => map_put_if_absent;
                $(instance "compute" "(Ljava/lang/Object;Ljava/util/function/BiFunction;)Ljava/lang/Object;" => rooted_native!(map_compute::<$concurrent>);
                instance "computeIfAbsent" "(Ljava/lang/Object;Ljava/util/function/Function;)Ljava/lang/Object;" => rooted_native!(map_compute_if_absent::<$concurrent>);
                instance "computeIfPresent" "(Ljava/lang/Object;Ljava/util/function/BiFunction;)Ljava/lang/Object;" => rooted_native!(map_compute_if_present::<$concurrent>);
                instance "merge" "(Ljava/lang/Object;Ljava/lang/Object;Ljava/util/function/BiFunction;)Ljava/lang/Object;" => rooted_native!(map_merge::<$concurrent>);)?
                instance "containsKey" "(Ljava/lang/Object;)Z" => map_contains_key;
                instance "containsValue" "(Ljava/lang/Object;)Z" => map_contains_value;
                instance "remove" "(Ljava/lang/Object;)Ljava/lang/Object;" => map_remove;
                instance "remove" "(Ljava/lang/Object;Ljava/lang/Object;)Z" => map_remove;
                instance "clear" "()V" => map_clear;
                instance "keySet" "()Ljava/util/Set;" => map_keys;
                instance "values" "()Ljava/util/Collection;" => map_values;
                instance "entrySet" "()Ljava/util/Set;" => map_entries;
                instance "toString" "()Ljava/lang/String;" => map_to_string;
        }
    };
}

pub(super) use hash_map_table;

pub(crate) const TABLE: &[NativeEntry] = hash_map_table!("Ljava/util/HashMap;", concurrent = false);

pub(crate) const IDENTITY_TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/util/IdentityHashMap;"]
        instance "<init>" ["()V", "(I)V"] => map_init;
        instance "containsKey" "(Ljava/lang/Object;)Z" => map_contains_key;
        instance "get" "(Ljava/lang/Object;)Ljava/lang/Object;" => map_get;
        instance "put" "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;" => map_put;
        instance "remove" "(Ljava/lang/Object;)Ljava/lang/Object;" => map_remove;
        instance "values" "()Ljava/util/Collection;" => map_values;
};

#[cfg(test)]
#[test]
fn identity_map_keeps_distinct_references_with_equal_values() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let map = alloc(&mut vm, "Ljava/util/IdentityHashMap;", Native::Map(vec![])).unwrap();
    let first = alloc(&mut vm, "Ljava/lang/String;", Native::Str("key".into())).unwrap();
    let second = alloc(&mut vm, "Ljava/lang/String;", Native::Str("key".into())).unwrap();
    map_put(&mut vm, &[map, first, JValue::Int(1)]).unwrap();
    map_put(&mut vm, &[map, second, JValue::Int(2)]).unwrap();
    assert_eq!(map_get(&mut vm, &[map, first]).unwrap(), JValue::Int(1));
    assert_eq!(map_remove(&mut vm, &[map, second]).unwrap(), JValue::Int(2));
    assert_eq!(
        map_contains_key(&mut vm, &[map, second]).unwrap(),
        JValue::Int(0)
    );
}

// A guest subclass can implement these primitives without any host map storage.
fn abstract_contains_value(vm: &mut Vm, args: &[JValue]) -> R {
    if matches!(
        payload(vm, args[0]),
        Some(Native::Map(_) | Native::WeakMap(_))
    ) {
        return map_contains_value(vm, args);
    }
    let entries = inv_virt(vm, args[0], "entrySet", "()Ljava/util/Set;", &[])?;
    vm.retain_native_values(&[entries]);
    let items = coll_elems(vm, entries)?;
    vm.retain_native_values(&items);
    for entry in items {
        let value = inv_virt(vm, entry, "getValue", "()Ljava/lang/Object;", &[])?;
        if java_equals(vm, args[1], value)? {
            return Ok(JValue::Int(1));
        }
    }
    Ok(JValue::Int(0))
}

fn abstract_default<const REMOVE: bool>(vm: &mut Vm, args: &[JValue]) -> R {
    let sig = "(Ljava/lang/Object;)Ljava/lang/Object;";
    let value = inv_virt(vm, args[0], "get", sig, &args[1..2])?;
    if value.is_null_ref()
        && inv_virt(
            vm,
            args[0],
            "containsKey",
            "(Ljava/lang/Object;)Z",
            &args[1..2],
        )?
        .is_zero()
    {
        return Ok(if REMOVE { JValue::Int(0) } else { args[2] });
    }
    if !REMOVE {
        return Ok(value);
    }
    if !java_equals(vm, value, args[2])? {
        return Ok(JValue::Int(0));
    }
    inv_virt(vm, args[0], "remove", sig, &args[1..2])?;
    Ok(JValue::Int(1))
}

/// Fallback for classes that extend `AbstractMap` directly (or via a
/// concrete Map that doesn't override these) and still carry a `Native::Map`
/// payload from their own `<init>`.
pub(crate) const ABSTRACT_MAP_TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/util/AbstractMap;"]
        instance "getOrDefault" "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;" => rooted_native!(abstract_default::<false>);
        instance "containsValue" "(Ljava/lang/Object;)Z" => rooted_native!(abstract_contains_value);
        instance "remove" "(Ljava/lang/Object;Ljava/lang/Object;)Z" => rooted_native!(abstract_default::<true>);
        instance "size" "()I" => map_size;
        instance "isEmpty" "()Z" => map_is_empty;
        instance "get" "(Ljava/lang/Object;)Ljava/lang/Object;" => map_get;
        instance "put" "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;" => map_put;
        instance "containsKey" "(Ljava/lang/Object;)Z" => map_contains_key;
        instance "remove" "(Ljava/lang/Object;)Ljava/lang/Object;" => map_remove;
};

pub(crate) const CHM_TABLE: &[NativeEntry] = hash_map_table!(
    "Ljava/util/concurrent/ConcurrentHashMap;",
    concurrent = true,
    constructor = "(IFI)V"
);
