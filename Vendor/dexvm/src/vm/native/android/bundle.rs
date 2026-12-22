//! Per-instance string-keyed Android containers. No external storage access.
use super::*;

fn store(vm: &mut Vm, args: &[JValue], value: JValue) -> R {
    vm.retain_native_values(&[value]);
    map_put(vm, &[args[0], args[1], value])?;
    Ok(JValue::Null)
}

fn remove(vm: &mut Vm, args: &[JValue]) -> R {
    map_remove(vm, args)?;
    Ok(JValue::Null)
}

fn put_reference(vm: &mut Vm, args: &[JValue]) -> R {
    store(
        vm,
        args,
        if args[2].is_null_ref() {
            JValue::Null
        } else {
            args[2]
        },
    )
}

fn get_string(vm: &mut Vm, args: &[JValue]) -> R {
    let value = map_get(vm, args)?;
    Ok(if peek_str(vm, value).is_some() {
        value
    } else {
        args.get(2).copied().unwrap_or(JValue::Null)
    })
}

// Keep the primitive type tag: getInt on a Boolean must return the supplied
// default, not the VM's usual integer coercion of true to 1.
fn put<T: Operand>(vm: &mut Vm, args: &[JValue]) -> R {
    let value = box_value(vm, T::read(vm, args[2]))?;
    store(vm, args, value)
}

fn get<T: Operand + Default>(vm: &mut Vm, args: &[JValue]) -> R {
    let value = map_get(vm, args)?;
    Ok(unbox_exact(vm, T::DESC, value)
        .or_else(|| args.get(2).copied())
        .unwrap_or_else(|| T::default().register()))
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Landroid/content/ContentValues;"]
        instance "<init>" "()V" => map_init;
        instance "size" "()I" => map_size;
        instance "clear" "()V" => map_clear;
        instance "containsKey" "(Ljava/lang/String;)Z" => rooted_native!(map_contains_key);
        instance "remove" "(Ljava/lang/String;)V" => rooted_native!(remove);
        instance "get" "(Ljava/lang/String;)Ljava/lang/Object;" => rooted_native!(map_get);
        instance "put" ["(Ljava/lang/String;Ljava/lang/String;)V", "(Ljava/lang/String;Ljava/lang/Integer;)V"] => rooted_native!(put_reference);
    ["Landroid/os/Bundle;"]
        instance "<init>" ["()V", "(Landroid/os/Bundle;)V"] => map_init;
        instance "size" "()I" => map_size;
        instance "clear" "()V" => map_clear;
        instance "containsKey" "(Ljava/lang/String;)Z" => rooted_native!(map_contains_key);
        instance "get" "(Ljava/lang/String;)Ljava/lang/Object;" => rooted_native!(map_get);
        instance "remove" "(Ljava/lang/String;)V" => rooted_native!(remove);
        instance "putString" "(Ljava/lang/String;Ljava/lang/String;)V" => rooted_native!(put_reference);
        instance "getString" "(Ljava/lang/String;)Ljava/lang/String;" => rooted_native!(get_string);
        instance "getString" "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;" => rooted_native!(get_string);
        instance "putBoolean" "(Ljava/lang/String;Z)V" => rooted_native!(put::<bool>);
        instance "getBoolean" "(Ljava/lang/String;)Z" => rooted_native!(get::<bool>);
        instance "getBoolean" "(Ljava/lang/String;Z)Z" => rooted_native!(get::<bool>);
        instance "putInt" "(Ljava/lang/String;I)V" => rooted_native!(put::<i32>);
        instance "getInt" "(Ljava/lang/String;)I" => rooted_native!(get::<i32>);
        instance "getInt" "(Ljava/lang/String;I)I" => rooted_native!(get::<i32>);
        instance "putDouble" "(Ljava/lang/String;D)V" => rooted_native!(put::<f64>);
        instance "getDouble" "(Ljava/lang/String;)D" => rooted_native!(get::<f64>);
        instance "getDouble" "(Ljava/lang/String;D)D" => rooted_native!(get::<f64>);
        instance "putLong" "(Ljava/lang/String;J)V" => rooted_native!(put::<i64>);
        instance "getLong" "(Ljava/lang/String;)J" => rooted_native!(get::<i64>);
        instance "getLong" "(Ljava/lang/String;J)J" => rooted_native!(get::<i64>);
};

#[test]
fn content_values_preserve_boxed_values_until_replaced_or_cleared() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let class = vm
        .ensure_class_by_desc("Landroid/content/ContentValues;")
        .unwrap();
    let values = JValue::Obj(vm.alloc_instance(class).unwrap());
    vm.invoke_virtual(values, "<init>", "()V").unwrap();
    let key = vm.alloc_string("key");
    let number = box_value(&mut vm, 7i32).unwrap();
    let text = vm.alloc_string("seven");
    for (ty, value) in [("Integer", number), ("String", text)] {
        let sig = format!("(Ljava/lang/String;Ljava/lang/{ty};)V");
        vm.invoke_virtual_args(values, "put", &sig, vec![key, value])
            .unwrap();
        let read = vm
            .invoke_virtual_args(
                values,
                "get",
                "(Ljava/lang/String;)Ljava/lang/Object;",
                vec![key],
            )
            .unwrap();
        assert_eq!(read, value);
        assert_eq!(
            vm.invoke_virtual(values, "size", "()I").unwrap(),
            JValue::Int(1)
        );
    }
    vm.invoke_virtual(values, "clear", "()V").unwrap();
    assert_eq!(
        vm.invoke_virtual(values, "size", "()I").unwrap(),
        JValue::Int(0)
    );
}
