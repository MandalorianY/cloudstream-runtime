//! Guest route values only. DNS, connection policy and transport stay on the host.
use crate::vm::native::{http::HttpProxy, *};

const TYPE: &str = "Ljava/net/Proxy$Type;";
const ADDRESS: &str = "Ljava/net/InetSocketAddress;";
const PROXY: &str = "Ljava/net/Proxy;";

/// Store a nullable arena edge without expanding the per-object slot.
pub(crate) fn reference(value: JValue) -> Option<std::num::NonZeroU32> {
    match value {
        JValue::Obj(id) => std::num::NonZeroU32::new(id + 1),
        _ => None,
    }
}
pub(crate) fn value(reference: Option<std::num::NonZeroU32>) -> JValue {
    reference.map_or(JValue::Null, |v| JValue::Obj(v.get() - 1))
}

fn field(vm: &mut Vm, receiver: JValue, key: &str) -> R {
    vm.instance_field(receiver.as_obj(), key)
        .ok_or_else(|| iae(vm, "invalid route object"))
}
pub(super) fn endpoint(vm: &mut Vm, addr: JValue) -> Result<(String, i32), NatErr> {
    if !vm
        .object_class(addr)
        .is_some_and(|id| vm.str_of(vm.classes[id as usize].descriptor) == ADDRESS)
    {
        return Err(iae(vm, "expected InetSocketAddress"));
    }
    let hostname = field(vm, addr, "hostname")?;
    let host = jstr(vm, hostname)?;
    let JValue::Int(port) = field(vm, addr, "port")? else {
        return Err(iae(vm, "invalid port"));
    };
    Ok((host, port))
}
fn address_init(vm: &mut Vm, a: &[JValue]) -> R {
    let host = jstr(vm, a[1])?;
    if host.is_empty() || host.len() > 255 || !(0..=65535).contains(&a[2].as_int()) {
        return Err(iae(vm, "invalid endpoint"));
    }
    let id = a[0].as_obj();
    if !vm.instance_field_set(id, "hostname", a[1]) || !vm.instance_field_set(id, "port", a[2]) {
        return Err(iae(vm, "invalid address storage"));
    }
    Ok(JValue::Null)
}
fn inet_init(vm: &mut Vm, a: &[JValue]) -> R {
    let host = if a[1].is_null_ref() {
        "0.0.0.0".to_owned()
    } else {
        jstr(vm, a[1])?
    };
    let name = new_str(vm, &host);
    address_init(vm, &[a[0], name, a[2]])
}
fn unresolved(vm: &mut Vm, a: &[JValue]) -> R {
    let result = alloc(vm, ADDRESS, Native::Opaque)?;
    address_init(vm, &[result, a[0], a[1]])?;
    Ok(result)
}
fn proxy_init(vm: &mut Vm, a: &[JValue]) -> R {
    if !matches!(payload(vm, a[1]), Some(Native::Enum { ordinal: 1 | 2, .. }))
        || !vm
            .object_class(a[2])
            .is_some_and(|id| vm.str_of(vm.classes[id as usize].descriptor) == ADDRESS)
    {
        return Err(iae(
            vm,
            "expected HTTP or SOCKS and an internet socket address",
        ));
    }
    if !vm.instance_field_set(a[0].as_obj(), "type", a[1])
        || !vm.instance_field_set(a[0].as_obj(), "address", a[2])
    {
        return Err(iae(vm, "invalid proxy storage"));
    }
    Ok(JValue::Null)
}
pub(crate) fn direct(vm: &mut Vm) -> JValue {
    let Ok(class) = vm.ensure_class_by_desc(TYPE) else {
        return JValue::Null;
    };
    let ty = vm.classes[class as usize].statics[0];
    let Ok(proxy) = alloc(vm, PROXY, Native::Opaque) else {
        return JValue::Null;
    };
    vm.instance_field_set(proxy.as_obj(), "type", ty);
    proxy
}
pub(crate) fn route(vm: &mut Vm, proxy: JValue) -> Result<Option<HttpProxy>, NatErr> {
    if proxy.is_null_ref() {
        return Ok(None);
    }
    let ty = field(vm, proxy, "type")?;
    let kind = match payload(vm, ty) {
        Some(Native::Enum { ordinal: 0, .. }) => return Ok(None),
        Some(Native::Enum { ordinal: 1, .. }) => "http",
        Some(Native::Enum { ordinal: 2, .. }) => "socks5",
        _ => return Err(iae(vm, "invalid proxy type")),
    };
    let addr = field(vm, proxy, "address")?;
    let hostname = field(vm, addr, "hostname")?;
    let host = jstr(vm, hostname)?;
    let host = host
        .strip_prefix('[')
        .and_then(|v| v.strip_suffix(']'))
        .unwrap_or(&host);
    let port = field(vm, addr, "port")?.as_int();
    if !(1..=65535).contains(&port)
        || host.is_empty()
        || !(host.parse::<std::net::Ipv6Addr>().is_ok()
            || host
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-')))
    {
        return Err(iae(vm, "invalid proxy endpoint"));
    }
    Ok(Some(HttpProxy {
        kind,
        host: host.to_owned(),
        port: port as u16,
    }))
}
fn values(vm: &mut Vm, _: &[JValue]) -> R {
    let id = vm.ensure_class_by_desc(TYPE).map_err(nat_fatal)?;
    let items = vm.classes[id as usize].statics.clone();
    object_array(vm, TYPE, items)
}
pub(super) const TABLE: &[NativeEntry] = binding_table! {
    [ADDRESS]
        instance "<init>" "(Ljava/net/InetAddress;I)V" => inet_init;
        instance "<init>" "(I)V" => |vm,a| inet_init(vm, &[a[0], JValue::Null, a[1]]);
    [TYPE] static "values" "()[Ljava/net/Proxy$Type;" => values;
    [ADDRESS]
        instance "<init>" "(Ljava/lang/String;I)V" => address_init;
        static "createUnresolved" "(Ljava/lang/String;I)Ljava/net/InetSocketAddress;" => unresolved;
        instance "getPort" "()I" => |vm, a| field(
            vm, a[0], "port"
        );
        instance "getHostString" "()Ljava/lang/String;" => |vm, a| field(vm, a[0], "hostname");
        instance "getHostName" "()Ljava/lang/String;" => |vm, a| field(vm, a[0], "hostname");
    [PROXY]
        instance "<init>" "(Ljava/net/Proxy$Type;Ljava/net/SocketAddress;)V" => proxy_init;
        instance "type" "()Ljava/net/Proxy$Type;" => |vm, a| {
            field(vm, a[0], "type")
        };
        instance "address" "()Ljava/net/SocketAddress;" => |vm, a| field(vm, a[0], "address");
};

#[test]
fn compatibility_port_only_is_a_wildcard_value() {
    with_vm(|vm| {
        let addr = opaque_object(vm, ADDRESS).unwrap();
        for port in [-1, 0, 65535, 65536] {
            let result = inv_virt(vm, addr, "<init>", "(I)V", &[JValue::Int(port)]);
            assert_eq!(result.is_ok(), (0..=65535).contains(&port));
            if result.is_ok() {
                let host =
                    inv_virt(vm, addr, "getHostString", "()Ljava/lang/String;", &[]).unwrap();
                assert_eq!(jstr(vm, host).unwrap(), "0.0.0.0");
                assert_eq!(
                    inv_virt(vm, addr, "getPort", "()I", &[]).unwrap(),
                    JValue::Int(port)
                );
            }
        }
    });
}
