//! java.util.Map$Entry host shims.

use crate::vm::native::*;

// ---- java.util.Map$Entry / java.util.Iterator ----

pub(crate) fn entry_get_key(vm: &mut Vm, args: &[JValue]) -> R {
    if let Some(Native::WeakMapEntry { key, .. }) = payload(vm, args[0]) {
        return Ok(*key);
    }
    require_payload!(vm, args[0] => Native::MapEntry { map, idx });
    require_payload!(vm, JValue::Obj(*map) => Native::Map(entries));
    match entries.get(*idx) {
        Some((k, _)) => Ok(*k),
        None => Ok(JValue::Null),
    }
}

pub(crate) fn entry_get_value(vm: &mut Vm, args: &[JValue]) -> R {
    if let Some(Native::WeakMapEntry { map, key }) = payload(vm, args[0]) {
        return super::weak_hashmap::with_live_entries(vm, &[*map, *key], map_get);
    }
    require_payload!(vm, args[0] => Native::MapEntry { map, idx });
    require_payload!(vm, JValue::Obj(*map) => Native::Map(entries));
    match entries.get(*idx) {
        Some((_, v)) => Ok(*v),
        None => Ok(JValue::Null),
    }
}

pub(crate) fn entry_set_value(vm: &mut Vm, args: &[JValue]) -> R {
    if let Some(Native::WeakMapEntry { map, key }) = payload(vm, args[0]) {
        return super::weak_hashmap::with_live_entries(vm, &[*map, *key, args[1]], map_put);
    }
    let (map, idx) = match payload(vm, args[0]) {
        Some(Native::MapEntry { map, idx }) => (*map, *idx),
        _ => return Err(npe(vm)),
    };
    let old = match payload(vm, JValue::Obj(map)) {
        Some(Native::Map(entries)) => entries.get(idx).map(|(_, v)| *v).unwrap_or(JValue::Null),
        _ => return Err(npe(vm)),
    };
    let val = args[1];
    let Some(n) = payload_mut(vm, JValue::Obj(map)) else {
        return Err(npe(vm));
    };
    match n {
        Native::Map(dst) => {
            if let Some(e) = dst.get_mut(idx) {
                e.1 = val;
            }
        }
        _ => return Err(npe(vm)),
    }
    Ok(old)
}

/// Native methods for Ljava/util/Map$Entry;
pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/util/Map$Entry;"]
        instance "getKey" "()Ljava/lang/Object;" => entry_get_key;
        instance "getValue" "()Ljava/lang/Object;" => entry_get_value;
        instance "setValue" "(Ljava/lang/Object;)Ljava/lang/Object;" => entry_set_value;
};
