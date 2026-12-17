//! Guest view models are rooted in their lifecycle owner's store, never a VM global.
use super::widget_state::{read, store};
use crate::vm::native::*;

const MODEL: &str = "Landroidx/lifecycle/ViewModel;";
const STORE: &str = "Landroidx/lifecycle/ViewModelStore;";
const PROVIDER: &str = "Landroidx/lifecycle/ViewModelProvider;";

fn init_store(vm: &mut Vm, a: &[JValue]) -> R {
    let entries = alloc(vm, "Ljava/util/HashMap;", Native::Map(Vec::new()))?;
    store(vm, &[a[0], entries], "entries")
}

fn clear_model(vm: &mut Vm, value: JValue) -> R {
    if !value.is_null_ref() && read(vm, &[value], "cleared")?.is_zero() {
        store(vm, &[value, JValue::Int(1)], "cleared")?;
        inv_virt(vm, value, "onCleared", "()V", &[])?;
    }
    Ok(JValue::Null)
}

fn clear_store(vm: &mut Vm, a: &[JValue]) -> R {
    let entries = read(vm, a, "entries")?;
    require_payload!(mut vm, entries => Native::Map(items));
    let values: Vec<_> = std::mem::take(items)
        .into_iter()
        .map(|(_, value)| value)
        .collect();
    vm.retain_native_values(&values);
    for value in values {
        clear_model(vm, value)?;
    }
    Ok(JValue::Null)
}

fn init_provider(vm: &mut Vm, a: &[JValue]) -> R {
    let owner = a[1];
    let entries = inv_virt(
        vm,
        owner,
        "getViewModelStore",
        "()Landroidx/lifecycle/ViewModelStore;",
        &[],
    )?;
    if entries.is_null_ref() {
        return Err(npe(vm));
    }
    store(vm, &[a[0], entries], "models")?;
    if let Some(factory) = a.get(2) {
        store(vm, &[a[0], *factory], "factory")?;
    }
    Ok(JValue::Null)
}

fn model(vm: &mut Vm, a: &[JValue]) -> R {
    let token = a[a.len() - 1];
    let Some(Native::ClassObj(ClassOrPrim::Class(class))) = payload(vm, token) else {
        return Err(iae(vm, "expected a ViewModel class"));
    };
    let class = *class;
    let base = vm.ensure_class_by_desc(MODEL).map_err(nat_fatal)?;
    if !vm.is_assignable(class, base).map_err(nat_fatal)? {
        return Err(iae(vm, "not a ViewModel"));
    }
    let key = if a.len() == 3 { a[1] } else { token };
    if key.is_null_ref() {
        return Err(npe(vm));
    }
    let models = read(vm, a, "models")?;
    let entries = read(vm, &[models], "entries")?;
    let old = map_get(vm, &[entries, key])?;
    if !old.is_null_ref()
        && vm
            .is_assignable(obj_class(vm, old.as_obj()), class)
            .map_err(nat_fatal)?
    {
        return Ok(old);
    }
    let factory = read(vm, a, "factory")?;
    let value = if factory.is_null_ref() {
        vm.ensure_class_initialized(class).map_err(nat_fatal)?;
        let value = JValue::Obj(vm.alloc_instance(class).map_err(nat_fatal)?);
        vm.retain_native_values(&[value]);
        inv_virt(vm, value, "<init>", "()V", &[])?;
        value
    } else {
        inv_virt(
            vm,
            factory,
            "create",
            "(Ljava/lang/Class;)Landroidx/lifecycle/ViewModel;",
            &[token],
        )?
    };
    if value.is_null_ref()
        || !vm
            .is_assignable(obj_class(vm, value.as_obj()), class)
            .map_err(nat_fatal)?
    {
        return Err(iae(vm, "factory returned a different ViewModel type"));
    }
    map_put(vm, &[entries, key, value])?;
    clear_model(vm, old)?;
    Ok(value)
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    [MODEL]
        instance "<init>" "()V" => |vm, a| store(
            vm,
            &[a[0], JValue::Int(0)],
            "cleared"
        );
        instance "onCleared" "()V" => |vm, a| store(
            vm,
            &[a[0], JValue::Int(1)],
            "cleared"
        );
    [STORE]
        instance "<init>" "()V" => init_store;
        instance "clear" "()V" => rooted_native!(clear_store);
    [PROVIDER]
        instance "<init>" "(Landroidx/lifecycle/ViewModelStoreOwner;)V" => rooted_native!(init_provider);
        instance "<init>" "(Landroidx/lifecycle/ViewModelStoreOwner;Landroidx/lifecycle/ViewModelProvider$Factory;)V" => rooted_native!(init_provider);
        instance "get" "(Ljava/lang/Class;)Landroidx/lifecycle/ViewModel;" => rooted_native!(model);
        instance "get" "(Ljava/lang/String;Ljava/lang/Class;)Landroidx/lifecycle/ViewModel;" => rooted_native!(model);
};

#[test]
fn view_model_has_store_scoped_identity_until_cleared() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let class = vm.ensure_class_by_desc(MODEL).unwrap();
    let token = vm.class_obj(class).unwrap();
    let provider = alloc(&mut vm, PROVIDER, Native::Opaque).unwrap();
    let models = alloc(&mut vm, STORE, Native::Opaque).unwrap();
    init_store(&mut vm, &[models]).unwrap();
    store(&mut vm, &[provider, models], "models").unwrap();
    let args = [provider, token];
    let original = model(&mut vm, &args).unwrap();
    assert_eq!(model(&mut vm, &args).unwrap(), original);
    clear_store(&mut vm, &[models]).unwrap();
    assert_eq!(
        read(&mut vm, &[original], "cleared").unwrap(),
        JValue::Int(1)
    );
    assert_ne!(model(&mut vm, &args).unwrap(), original);
}
