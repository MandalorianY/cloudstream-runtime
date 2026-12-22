//! TLS client identity snapshots. Trust always remains with the host.
use crate::vm::native::*;

pub(crate) fn client_identity(vm: &Vm, factory: JValue) -> Option<Vec<Vec<u8>>> {
    #[cfg(feature = "java")]
    if let Some(Native::ClientManager(Some(identity))) = payload(vm, factory) {
        return Some(
            std::iter::once(identity.key.to_vec())
                .chain(identity.chain.iter().cloned())
                .collect(),
        );
    }
    let _ = (vm, factory);
    None
}

fn initialize(vm: &mut Vm, a: &[JValue]) -> R {
    #[cfg(feature = "java")]
    {
        let key = if a[1].is_null_ref() {
            None
        } else {
            require_payload!(vm,a[1]=>Native::Array(ArrayData::Obj(items)));
            match items.as_slice() {
                [] => None,
                [manager] if matches!(payload(vm, *manager), Some(Native::ClientManager(_))) => {
                    require_payload!(vm,*manager=>Native::ClientManager(key));
                    key.clone()
                }
                _ => return Err(iae(vm, "Unsupported key manager")),
            }
        };
        if key.is_some() && !a[2].is_null_ref() {
            require_payload!(vm,a[2]=>Native::Array(ArrayData::Obj(managers)));
            if !matches!(managers.as_slice(), [JValue::Obj(id)] if vm.str_of(vm.classes[vm.arena.objects[*id as usize].class as usize].descriptor)=="Lorg/dexvm/security/SystemTrustManager;")
            {
                return Err(iae(vm, "Client identity requires system trust"));
            }
        }
        vm.arena.objects[a[0].as_obj() as usize].native = Some(Native::ClientManager(key));
        vm.arena.update_payload_size(a[0].as_obj());
    }
    #[cfg(not(feature = "java"))]
    if !a[1].is_null_ref() {
        return Err(iae(vm, "Unsupported key manager"));
    }
    Ok(JValue::Null)
}

fn socket_factory(vm: &mut Vm, a: &[JValue]) -> R {
    let class = "Ljavax/net/ssl/SSLSocketFactory;";
    #[cfg(feature = "java")]
    if let Some(Native::ClientManager(key)) = payload(vm, a[0]) {
        return alloc(vm, class, Native::ClientManager(key.clone()));
    }
    let _ = a;
    opaque_object(vm, class)
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljavax/net/ssl/SSLContext;"]
        static "getInstance" "(Ljava/lang/String;)Ljavax/net/ssl/SSLContext;" => |vm, _| opaque_object(vm, "Ljavax/net/ssl/SSLContext;");
        instance "getSocketFactory" "()Ljavax/net/ssl/SSLSocketFactory;" => socket_factory;
        instance "init" "([Ljavax/net/ssl/KeyManager;[Ljavax/net/ssl/TrustManager;Ljava/security/SecureRandom;)V" => initialize;
};
