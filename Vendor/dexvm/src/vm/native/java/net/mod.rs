//! java.net host shims.

use crate::vm::native::*;

mod connection;
mod cookie_manager;
mod guest_listener;
mod http_socket;
mod inet_address;
#[cfg(feature = "okhttp")]
pub(crate) use inet_address::get_by_name as resolve_inet_address;
pub(crate) mod proxy;
mod uri;
mod url;
pub(crate) use cookie_manager::{accept_all_cookies, accept_no_cookies, accept_original_cookies};
#[cfg(feature = "okhttp")]
pub(crate) use url::form_decode;
#[cfg(any(feature = "android", feature = "okhttp"))]
pub(crate) use url::form_encode;
pub(crate) use url::form_text;

// A guest selector is VM-local state. It never changes the host broker's routing.
fn selector_field(vm: &mut Vm) -> crate::vm::FieldRef {
    let descriptor = vm.intern("Ljava/net/ProxySelector;");
    crate::vm::FieldRef {
        class_desc: descriptor,
        name: vm.intern("theProxySelector"),
        ty: descriptor,
    }
}

fn default_selector(vm: &mut Vm, _: &[JValue]) -> R {
    let field = selector_field(vm);
    vm.static_field_get(field).map_err(nat_fatal)
}

fn set_default_selector(vm: &mut Vm, args: &[JValue]) -> R {
    let value = if args[0].is_null_ref() {
        JValue::Null
    } else {
        let base = vm
            .ensure_class_by_desc("Ljava/net/ProxySelector;")
            .map_err(nat_fatal)?;
        if !matches!(args[0], JValue::Obj(id) if vm.is_assignable(obj_class(vm, id), base).map_err(nat_fatal)?)
        {
            return Err(iae(vm, "invalid proxy selector"));
        }
        args[0]
    };
    let field = selector_field(vm);
    vm.static_field_put(field, value).map_err(nat_fatal)?;
    Ok(JValue::Null)
}

#[test]
fn proxy_selector_is_vm_local_and_survives_collection() {
    const CLASS: &str = "Ljava/net/ProxySelector;";
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let mut other = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let selector = vm.alloc_native(CLASS, Native::Opaque).unwrap();
    let set = |vm: &mut Vm, value| {
        vm.invoke_static(
            CLASS,
            "setDefault",
            "(Ljava/net/ProxySelector;)V",
            vec![value],
        )
        .unwrap()
    };
    let get = |vm: &mut Vm| {
        vm.invoke_static(CLASS, "getDefault", "()Ljava/net/ProxySelector;", vec![])
            .unwrap()
    };
    set(&mut vm, selector);
    vm.gc(&[]);
    assert_eq!(get(&mut vm), selector);
    assert!(vm.arena.get(selector.as_obj()).is_some());
    assert!(get(&mut other).is_null_ref());
    set(&mut vm, JValue::Null);
    assert!(get(&mut vm).is_null_ref());
}

const PROXY_SELECTION: &[NativeEntry] = binding_table! {
    ["Ljava/net/ProxySelector;"]
        instance "<init>" "()V" => return_void;
        static "getDefault" "()Ljava/net/ProxySelector;" => default_selector;
        static "setDefault" "(Ljava/net/ProxySelector;)V" => set_default_selector;
};

/// All java.net native tables, grouped for `register`.
pub(crate) const NET_TABLE: &[&[NativeEntry]] = &[
    inet_address::TABLE,
    proxy::TABLE,
    uri::TABLE,
    url::TABLE,
    connection::TABLE,
    cookie_manager::TABLE,
    guest_listener::TABLE,
    http_socket::TABLE,
    PROXY_SELECTION,
];
