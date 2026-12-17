use crate::vm::native::*;

// Guest hashCode, equals, and toString may allocate or call back into the VM.
// Keep the values borrowed by this operation valid until it returns.
pub(super) fn with_live_entries(
    vm: &mut Vm,
    args: &[JValue],
    operation: fn(&mut Vm, &[JValue]) -> R,
) -> R {
    let mut roots = args.to_vec();
    for arg in args {
        if let Some(Native::WeakMap(entries)) = payload(vm, *arg) {
            roots.extend(entries.iter().flat_map(|(key, value)| [*key, *value]));
        }
    }
    vm.with_native_roots(&roots, |vm, _| operation(vm, args))
}

macro_rules! live {
    ($op:ident) => {
        |vm, args| with_live_entries(vm, args, $op)
    };
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/util/WeakHashMap;"]
        instance "<init>" ["()V", "(I)V", "(IF)V", "(Ljava/util/Map;)V"] => live!(map_init);
        instance "size" "()I" => map_size;
        instance "isEmpty" "()Z" => map_is_empty;
        instance "clear" "()V" => map_clear;
        instance "get" "(Ljava/lang/Object;)Ljava/lang/Object;" => live!(map_get);
        instance "getOrDefault" "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;" => live!(map_get_default);
        instance "put" "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;" => live!(map_put);
        instance "putAll" "(Ljava/util/Map;)V" => live!(map_put_all);
        instance "containsKey" "(Ljava/lang/Object;)Z" => live!(map_contains_key);
        instance "containsValue" "(Ljava/lang/Object;)Z" => live!(map_contains_value);
        instance "remove" "(Ljava/lang/Object;)Ljava/lang/Object;" => live!(map_remove);
        instance "keySet" "()Ljava/util/Set;" => live!(map_keys);
        instance "values" "()Ljava/util/Collection;" => live!(map_values);
        instance "entrySet" "()Ljava/util/Set;" => live!(map_entries);
        instance "toString" "()Ljava/lang/String;" => live!(map_to_string);
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collection_preserves_live_and_null_keys_and_drops_collected_keys() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let map = alloc(
            &mut vm,
            "Ljava/util/WeakHashMap;",
            Native::WeakMap(Vec::new()),
        )
        .unwrap();
        let expired = vm.alloc_string("expired");
        let kept = vm.alloc_string("kept");
        let value = vm.alloc_string("value");
        for key in [expired, kept, JValue::Null] {
            with_live_entries(&mut vm, &[map, key, value], map_put).unwrap();
        }
        assert_eq!(map_size(&mut vm, &[map]).unwrap(), JValue::Int(3));
        vm.gc(&[map.as_obj(), kept.as_obj()]);
        assert_eq!(map_size(&mut vm, &[map]).unwrap(), JValue::Int(2));
        let fresh = vm.alloc_string("expired");
        assert_eq!(
            with_live_entries(&mut vm, &[map, fresh], map_get).unwrap(),
            JValue::Null
        );
        assert_eq!(
            with_live_entries(&mut vm, &[map, JValue::Null], map_get).unwrap(),
            value
        );
        assert_eq!(
            with_live_entries(&mut vm, &[map, kept], map_get).unwrap(),
            value
        );
    }
}
