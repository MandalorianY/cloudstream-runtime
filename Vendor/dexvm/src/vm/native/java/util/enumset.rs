//! EnumSet factories and declaration-order mutations. Generic collection operations
//! share Native::Set; retain the declaring class even when the last value is removed.
use super::hashset::*;
use crate::vm::native::*;

const SET: &str = "Ljava/util/RegularEnumSet;";

pub(super) fn is_enum_set(vm: &Vm, set: JValue) -> bool {
    matches!(set, JValue::Obj(id) if vm.str_of(vm.classes[obj_class(vm,id) as usize].descriptor) == SET)
}

pub(super) fn declaring_class(vm: &mut Vm, value: JValue) -> Result<u32, NatErr> {
    if value.is_null_ref() {
        return Err(npe(vm));
    }
    if !matches!(payload(vm, value), Some(Native::Enum { .. })) {
        return Err(cce(vm, "expected enum constant"));
    }
    let class = obj_class(vm, value.as_obj());
    // An enum constant with a body is an instance of an anonymous subclass.
    if let Some(parent) = vm.classes[class as usize].superclass {
        if vm.str_of(vm.classes[parent as usize].descriptor) != "Ljava/lang/Enum;"
            && vm.classes[parent as usize].superclass.is_some_and(|id| {
                vm.str_of(vm.classes[id as usize].descriptor) == "Ljava/lang/Enum;"
            })
        {
            return Ok(parent);
        }
    }
    Ok(class)
}

pub(super) fn insert(vm: &mut Vm, args: &[JValue]) -> R {
    let class = declaring_class(vm, args[1])?;
    let ty = vm
        .instance_field(args[0].as_obj(), "elementType")
        .unwrap_or(JValue::Null);
    if !matches!(payload(vm,ty),Some(Native::ClassObj(ClassOrPrim::Class(c))) if *c == class) {
        return Err(cce(vm, "different enum class"));
    }
    let ordinal = |v| match payload(vm, v) {
        Some(Native::Enum { ordinal, .. }) => *ordinal,
        _ => i32::MAX,
    };
    require_payload!(vm, args[0] => Native::Set(items));
    let Err(index) = items.binary_search_by_key(&ordinal(args[1]), |v| ordinal(*v)) else {
        return Ok(JValue::Int(0));
    };
    require_payload!(mut vm, args[0] => Native::Set(items));
    items.insert(index, args[1]);
    Ok(JValue::Int(1))
}

fn of(vm: &mut Vm, args: &[JValue]) -> R {
    let class = declaring_class(vm, args[0])?;
    let ty = vm.class_obj(class).map_err(nat_fatal)?;
    let set = alloc(vm, SET, Native::Set(Vec::new()))?;
    if !vm.instance_field_set(set.as_obj(), "elementType", ty) {
        return Err(iae(vm, "missing EnumSet element type"));
    }
    for &value in args {
        insert(vm, &[set, value])?;
    }
    Ok(set)
}

macro_rules! enum_factories {
    ($class:expr, $factory:expr, $($args:literal),+) => {
        &[$(ne!($class, "of", concat!("(", $args, ")Ljava/util/EnumSet;"), false, $factory)),+]
    };
}
pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/util/EnumSet;"]
        family enum_factories (
            "Ljava/lang/Enum;",
            "Ljava/lang/Enum;Ljava/lang/Enum;",
            "Ljava/lang/Enum;Ljava/lang/Enum;Ljava/lang/Enum;",
            "Ljava/lang/Enum;Ljava/lang/Enum;Ljava/lang/Enum;Ljava/lang/Enum;",
            "Ljava/lang/Enum;Ljava/lang/Enum;Ljava/lang/Enum;Ljava/lang/Enum;Ljava/lang/Enum;"
        ) => of;
        instance "size" "()I" => SET_SIZE;
        instance "isEmpty" "()Z" => SET_IS_EMPTY;
        instance "contains" "(Ljava/lang/Object;)Z" => set_contains;
        instance "add" ["(Ljava/lang/Object;)Z", "(Ljava/lang/Enum;)Z"] => set_add;
        instance "remove" "(Ljava/lang/Object;)Z" => set_remove;
        instance "clear" "()V" => set_clear;
        instance "iterator" "()Ljava/util/Iterator;" => set_iterator;
        instance "addAll" "(Ljava/util/Collection;)Z" => set_add_all;
        instance "toString" "()Ljava/lang/String;" => set_to_string;
};

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn enum_set_preserves_type_after_clear_and_orders_distinct_constants() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let make = |vm: &mut Vm, class, ordinal| {
            alloc(
                vm,
                class,
                Native::Enum {
                    name: format!("v{ordinal}"),
                    ordinal,
                },
            )
            .unwrap()
        };
        let b = make(&mut vm, "Ljava/lang/Enum;", 1);
        let a = make(&mut vm, "Ljava/lang/Enum;", 0);
        let wrong = make(&mut vm, "Ljava/util/concurrent/TimeUnit;", 0);
        let set = of(&mut vm, &[b, b]).unwrap();
        assert_eq!(set_add(&mut vm, &[set, a]).unwrap(), JValue::Int(1));
        assert!(matches!(payload(&vm,set),Some(Native::Set(v)) if v==&[a,b]));
        set_clear(&mut vm, &[set]).unwrap();
        assert!(set_add(&mut vm, &[set, wrong]).is_err());
        assert!(of(&mut vm, &[JValue::Null]).is_err());
        assert_eq!(set_add(&mut vm, &[set, b]).unwrap(), JValue::Int(1));
    }
}
