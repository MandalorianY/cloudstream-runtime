//! Preserve the key class across clear() and keep all Map views in enum order.
use super::enumset::declaring_class;
use crate::vm::native::*;

const MAP: &str = "Ljava/util/EnumMap;";

pub(super) const TABLE: &[NativeEntry] = binding_table! {
    [MAP]
        instance "<init>" "(Ljava/lang/Class;)V" => init;
        instance "put" "(Ljava/lang/Enum;Ljava/lang/Object;)Ljava/lang/Object;" => map_put;
        instance "putAll" "(Ljava/util/Map;)V" => map_put_all;
        instance "clear" "()V" => map_clear;
        instance "keySet" "()Ljava/util/Set;" => map_keys;
        instance "values" "()Ljava/util/Collection;" => map_values;
        instance "entrySet" "()Ljava/util/Set;" => map_entries;
        instance "containsValue" "(Ljava/lang/Object;)Z" => map_contains_value;
};

pub(super) fn matches(vm: &Vm, v: JValue) -> bool {
    vm.object_class(v)
        .is_some_and(|id| vm.str_of(vm.classes[id as usize].descriptor) == MAP)
}

pub(super) fn init(vm: &mut Vm, a: &[JValue]) -> R {
    if a[1].is_null_ref() {
        return Err(npe(vm));
    }
    let Some(Native::ClassObj(ClassOrPrim::Class(c))) = payload(vm, a[1]) else {
        return Err(cce(vm, "expected enum type"));
    };
    if !vm.classes[*c as usize]
        .superclass
        .is_some_and(|id| vm.str_of(vm.classes[id as usize].descriptor) == "Ljava/lang/Enum;")
    {
        return Err(cce(vm, "not an enum class"));
    }
    if !vm.instance_field_set(a[0].as_obj(), "keyType", a[1]) {
        return Err(iae(vm, "missing EnumMap key type"));
    }
    Ok(JValue::Null)
}

pub(super) fn put(vm: &mut Vm, a: &[JValue]) -> R {
    let class = declaring_class(vm, a[1])?;
    let ty = vm
        .instance_field(a[0].as_obj(), "keyType")
        .unwrap_or(JValue::Null);
    if !matches!(payload(vm,ty),Some(Native::ClassObj(ClassOrPrim::Class(c))) if *c == class) {
        return Err(cce(vm, "different enum class"));
    }
    let ordinal = |v| match payload(vm, v) {
        Some(Native::Enum { ordinal, .. }) => *ordinal,
        _ => i32::MAX,
    };
    require_payload!(vm, a[0] => Native::Map(items));
    let slot = items.binary_search_by_key(&ordinal(a[1]), |(k, _)| ordinal(*k));
    require_payload!(mut vm, a[0] => Native::Map(items));
    match slot {
        Ok(i) => Ok(std::mem::replace(&mut items[i].1, a[2])),
        Err(i) => {
            items.insert(i, (a[1], a[2]));
            vm.arena.update_payload_size(a[0].as_obj());
            Ok(JValue::Null)
        }
    }
}

#[test]
fn enum_order_and_key_type_survive_clear() {
    use super::hashmap::*;
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let name = "Ljava/lang/Character$UnicodeScript;";
    let class = vm.ensure_class_by_desc(name).unwrap();
    let ty = vm.class_obj(class).unwrap();
    let map = alloc(&mut vm, MAP, Native::Map(vec![])).unwrap();
    vm.invoke_virtual_args(map, "<init>", "(Ljava/lang/Class;)V", vec![ty])
        .unwrap();
    let a = alloc(
        &mut vm,
        name,
        Native::Enum {
            name: "LATIN".into(),
            ordinal: 1,
        },
    )
    .unwrap();
    let b = alloc(
        &mut vm,
        name,
        Native::Enum {
            name: "GREEK".into(),
            ordinal: 2,
        },
    )
    .unwrap();
    map_put(&mut vm, &[map, b, a]).unwrap();
    map_put(&mut vm, &[map, a, b]).unwrap();
    assert!(matches!(payload(&vm,map),Some(Native::Map(items)) if items[0].0==a));
    assert_eq!(map_put(&mut vm, &[map, b, JValue::Null]).unwrap(), a);
    map_clear(&mut vm, &[map]).unwrap();
    assert!(map_put(&mut vm, &[map, ty, b]).is_err());
    assert!(map_put(&mut vm, &[map, JValue::Null, b]).is_err());
    map_put(&mut vm, &[map, a, b]).unwrap();
    assert_eq!(map_get(&mut vm, &[map, a]).unwrap(), b);
}
