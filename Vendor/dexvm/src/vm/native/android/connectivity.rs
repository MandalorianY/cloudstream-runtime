//! Host-provided, immutable transport snapshots for the guest application.
use super::*;

const NETWORK: &str = "Landroid/net/Network;";
const CAPABILITIES: &str = "Landroid/net/NetworkCapabilities;";
// Requirements are guest values, not evidence that a host network exists.
const REQUEST_BITS: &str = "requestedCapabilities";

fn bits(vm: &mut Vm, obj: JValue) -> Result<i64, NatErr> {
    let JValue::Obj(id) = obj else {
        return Err(npe(vm));
    };
    match vm.instance_field(id, REQUEST_BITS) {
        Some(JValue::Long(mask)) => Ok(mask),
        _ => Err(iae(vm, "invalid network request")),
    }
}

fn store(vm: &mut Vm, obj: JValue, mask: i64) -> R {
    let JValue::Obj(id) = obj else {
        return Err(npe(vm));
    };
    if !vm.instance_field_set(id, REQUEST_BITS, JValue::Long(mask)) {
        return Err(iae(vm, "invalid network request storage"));
    }
    Ok(obj)
}

pub(super) fn new_request(vm: &mut Vm, a: &[JValue]) -> R {
    // NOT_RESTRICTED, TRUSTED and NOT_VPN on the guest SDK.
    store(vm, a[0], (1 << 13) | (1 << 14) | (1 << 15))?;
    Ok(JValue::Null)
}

fn bit(vm: &mut Vm, capability: i32) -> Result<i64, NatErr> {
    1i64.checked_shl(capability as u32)
        .ok_or_else(|| iae(vm, "invalid network capability"))
}

pub(super) fn add_capability(vm: &mut Vm, a: &[JValue]) -> R {
    let mask = bits(vm, a[0])? | bit(vm, a[1].as_int())?;
    store(vm, a[0], mask)
}

pub(super) fn remove_capability(vm: &mut Vm, a: &[JValue]) -> R {
    let mask = bits(vm, a[0])? & !bit(vm, a[1].as_int())?;
    store(vm, a[0], mask)
}

pub(super) fn build_request(vm: &mut Vm, a: &[JValue]) -> R {
    let mask = bits(vm, a[0])?;
    let request = alloc(vm, "Landroid/net/NetworkRequest;", Native::Opaque)?;
    store(vm, request, mask)
}

pub(super) fn requested_capability(vm: &mut Vm, a: &[JValue]) -> R {
    let mask = bits(vm, a[0])?;
    let flag = 1i64.checked_shl(a[1].as_int() as u32).unwrap_or_default();
    Ok(JValue::Int(i32::from(mask & flag != 0)))
}

#[test]
fn network_request_builder_snapshots_capabilities() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let builder = vm
        .alloc_native("Landroid/net/NetworkRequest$Builder;", Native::Opaque)
        .unwrap();
    new_request(&mut vm, &[builder]).unwrap();
    let args = [builder, JValue::Int(12)];
    assert_eq!(add_capability(&mut vm, &args).unwrap(), builder);
    let request = inv_virt(
        &mut vm,
        builder,
        "build",
        "()Landroid/net/NetworkRequest;",
        &[],
    )
    .unwrap();
    remove_capability(&mut vm, &args).unwrap();
    assert_eq!(
        requested_capability(&mut vm, &[request, args[1]]).unwrap(),
        JValue::Int(1)
    );
    let next = build_request(&mut vm, &[builder]).unwrap();
    assert_eq!(
        requested_capability(&mut vm, &[next, args[1]]).unwrap(),
        JValue::Int(0)
    );
    assert!(add_capability(&mut vm, &[builder, JValue::Int(-1)]).is_err());
}

// The host supplies a snapshot, not an OS subscription. Dispatch only a matching
// active path during registration. Never infer validation or metering status.
// The top bit is reserved for the active-path marker, not a transport.
const ACTIVE: i32 = i32::MIN;
fn path_capabilities(transports: i32) -> i64 {
    let mut attributes = (1 << 13) | (1 << 14);
    if transports & ACTIVE != 0 {
        attributes |= 1 << 12;
    }
    if transports & (1 << 4) == 0 {
        attributes | (1 << 15)
    } else {
        attributes
    }
}

pub(super) fn has_capability(vm: &mut Vm, a: &[JValue]) -> R {
    let Some(Native::IntBox(mask)) = payload(vm, a[0]) else {
        return Err(iae(vm, "invalid network capabilities"));
    };
    let flag = 1i64.checked_shl(a[1].as_int() as u32).unwrap_or_default();
    Ok(JValue::Int(i32::from(path_capabilities(*mask) & flag != 0)))
}

pub(super) fn metered(vm: &mut Vm, _: &[JValue]) -> R {
    let path = snapshot(vm)?;
    match (path["active"].as_i64(), path["metered"].as_bool()) {
        (Some(-1), _) => Ok(JValue::Int(1)),
        (Some(0..=2147483647), Some(value)) => Ok(JValue::Int(value.into())),
        _ => Err(ioe(vm, "network path cost unavailable")),
    }
}

pub(super) fn register_default(vm: &mut Vm, a: &[JValue]) -> R {
    // Match the actual default path, including a VPN. An ordinary builder
    // would incorrectly add NOT_VPN. Null marks a default registration.
    register_snapshot(vm, a[0], JValue::Null, a[1], 0)
}

pub(super) fn register(vm: &mut Vm, a: &[JValue]) -> R {
    let (manager, request, callback) = (a[0], a[1], a[2]);
    if request.is_null_ref() {
        return Err(npe(vm));
    }
    let wanted = bits(vm, request)?;
    register_snapshot(vm, manager, request, callback, wanted)
}

fn register_snapshot(
    vm: &mut Vm,
    manager: JValue,
    request: JValue,
    callback: JValue,
    wanted: i64,
) -> R {
    if callback.is_null_ref() {
        return Err(npe(vm));
    }
    let path = active(vm, &[])?;
    require_payload!(mut vm, manager => Native::Map(listeners));
    if listeners.len() >= 100 || listeners.iter().any(|(key, _)| *key == callback) {
        return Err(iae(vm, "duplicate or excessive network callback"));
    }
    listeners.push((callback, request));
    if let Some(Native::IntBox(mask)) = payload(vm, path) {
        if path_capabilities(*mask) & wanted == wanted {
            vm.retain_native_values(&[path]);
            inv_virt(
                vm,
                callback,
                "onAvailable",
                "(Landroid/net/Network;)V",
                &[path],
            )?;
            if matches!(payload(vm, manager),Some(Native::Map(items)) if items.contains(&(callback, request)))
            {
                let caps = capabilities(vm, &[manager, path])?;
                inv_virt(
                    vm,
                    callback,
                    "onCapabilitiesChanged",
                    "(Landroid/net/Network;Landroid/net/NetworkCapabilities;)V",
                    &[path, caps],
                )?;
            }
        }
    }
    Ok(JValue::Null)
}

pub(super) fn unregister(vm: &mut Vm, a: &[JValue]) -> R {
    require_payload!(mut vm, a[0] => Native::Map(listeners));
    let Some(i) = listeners.iter().position(|(key, _)| *key == a[1]) else {
        return Err(iae(vm, "unknown network callback"));
    };
    listeners.swap_remove(i);
    Ok(JValue::Null)
}

#[test]
fn default_path_uses_cost_signal_and_registers_independently_of_vpn() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let manager = vm
        .alloc_native("Landroid/net/ConnectivityManager;", Native::Map(vec![]))
        .unwrap();
    let callback = vm
        .alloc_native(
            "Landroid/net/ConnectivityManager$NetworkCallback;",
            Native::Opaque,
        )
        .unwrap();
    for (active, cost, expected) in [(16, true, 1), (16, false, 0), (-1, false, 1)] {
        vm.environment = Some(std::sync::Arc::new(move |_| {
            Ok(serde_json::json!({"active":active,"metered":cost}))
        }));
        assert_eq!(
            inv_virt(&mut vm, manager, "isActiveNetworkMetered", "()Z", &[]).unwrap(),
            JValue::Int(expected)
        );
    }
    vm.environment = Some(std::sync::Arc::new(|_| {
        Ok(serde_json::json!({"active":16}))
    }));
    assert!(metered(&mut vm, &[]).is_err());
    let args = [manager, callback];
    inv_virt(
        &mut vm,
        manager,
        "registerDefaultNetworkCallback",
        "(Landroid/net/ConnectivityManager$NetworkCallback;)V",
        &[callback],
    )
    .unwrap();
    assert!(register_default(&mut vm, &args).is_err());
    unregister(&mut vm, &args).unwrap();
    assert!(unregister(&mut vm, &args).is_err());
}

#[test]
fn network_request_callbacks_are_scoped_and_reversible() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let service = vm.alloc_string("connectivity");
    let args = [JValue::Null, service];
    assert!(context_system_service(&mut vm, &args)
        .unwrap()
        .is_null_ref());
    vm.environment = Some(std::sync::Arc::new(|_| {
        Ok(serde_json::json!({"active":2,"available":[2]}))
    }));
    let manager = context_system_service(&mut vm, &args).unwrap();
    let callback = vm
        .alloc_native(
            "Landroid/net/ConnectivityManager$NetworkCallback;",
            Native::Opaque,
        )
        .unwrap();
    let builder = vm
        .alloc_native("Landroid/net/NetworkRequest$Builder;", Native::Opaque)
        .unwrap();
    new_request(&mut vm, &[builder]).unwrap();
    let request = build_request(&mut vm, &[builder]).unwrap();
    register(&mut vm, &[manager, request, callback]).unwrap();
    assert!(register(&mut vm, &[manager, request, callback]).is_err());
    unregister(&mut vm, &[manager, callback]).unwrap();
    assert!(unregister(&mut vm, &[manager, callback]).is_err());
    assert_eq!(path_capabilities(2) & (1 << 12), 0);
    assert_ne!(path_capabilities(ACTIVE | 2) & (1 << 12), 0);
    assert_eq!(path_capabilities(16) & (1 << 15), 0);
    assert_eq!(path_capabilities(2) & (1 << 16), 0);
}

fn snapshot(vm: &mut Vm) -> Result<serde_json::Value, NatErr> {
    crate::vm::browser::request(vm, serde_json::json!({"op":"networkPaths"}))
}
fn network(vm: &mut Vm, mask: i64, active: bool, path: &serde_json::Value) -> R {
    if !(0..=i32::MAX as i64).contains(&mask) {
        return Err(iae(vm, "invalid network mask"));
    }
    let network = alloc(
        vm,
        NETWORK,
        Native::IntBox(mask as i32 | if active { ACTIVE } else { 0 }),
    )?;
    let speed = if active {
        match &path["downstreamKbps"] {
            serde_json::Value::Null => 0,
            v => v
                .as_u64()
                .and_then(|n| i32::try_from(n).ok())
                .ok_or_else(|| ioe(vm, "invalid downstream bandwidth"))?,
        }
    } else {
        0
    };
    widget_state::store(vm, &[network, JValue::Int(speed)], "downstreamKbps")?;
    Ok(network)
}
pub(super) fn active(vm: &mut Vm, _: &[JValue]) -> R {
    let path = snapshot(vm)?;
    match path["active"].as_i64() {
        Some(-1) => Ok(JValue::Null),
        Some(mask) => network(vm, mask, true, &path),
        None => Err(ioe(vm, "network path unavailable")),
    }
}
pub(super) fn all(vm: &mut Vm, _: &[JValue]) -> R {
    let data = snapshot(vm)?;
    let Some(paths) = data["available"].as_array().filter(|v| v.len() <= 128) else {
        return Err(ioe(vm, "invalid network list"));
    };
    let mut list = Vec::new();
    for path in paths {
        let mask = path.as_i64().ok_or_else(|| ioe(vm, "invalid path"))?;
        list.push(network(
            vm,
            mask,
            data["active"].as_i64() == Some(mask),
            &data,
        )?);
    }
    object_array(vm, NETWORK, list)
}
pub(super) fn capabilities(vm: &mut Vm, a: &[JValue]) -> R {
    if a[1].is_null_ref() {
        return Ok(JValue::Null);
    }
    let Some(Native::IntBox(mask)) = payload(vm, a[1]) else {
        return Err(iae(vm, "invalid network"));
    };
    let caps = alloc(vm, CAPABILITIES, Native::IntBox(*mask))?;
    let speed = widget_state::read(vm, &a[1..], "downstreamKbps")?;
    widget_state::store(vm, &[caps, speed], "downstreamKbps")?;
    Ok(caps)
}
pub(super) fn has_transport(vm: &mut Vm, a: &[JValue]) -> R {
    let Some(Native::IntBox(mask)) = payload(vm, a[0]) else {
        return Err(iae(vm, "invalid network capabilities"));
    };
    let bit = 1i32.checked_shl(a[1].as_int() as u32).unwrap_or_default();
    Ok(JValue::Int(i32::from(mask & !ACTIVE & bit != 0)))
}

#[test]
fn active_and_available_networks_take_independent_snapshots() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    vm.environment = Some(std::sync::Arc::new(|envelope| {
        assert_eq!(envelope["command"]["op"], "networkPaths");
        Ok(serde_json::json!({"active":18,"available":[18,1]}))
    }));
    let service = vm.alloc_string("connectivity");
    let manager = context_system_service(&mut vm, &[JValue::Null, service]).unwrap();
    let route = inv_virt(
        &mut vm,
        manager,
        "getActiveNetwork",
        "()Landroid/net/Network;",
        &[],
    )
    .unwrap();
    let caps = capabilities(&mut vm, &[manager, route]).unwrap();
    for (transport, expected) in [(1, 1), (4, 1), (0, 0), (-1, 0), (31, 0), (33, 0)] {
        assert_eq!(
            has_transport(&mut vm, &[caps, JValue::Int(transport)]).unwrap(),
            JValue::Int(expected)
        );
    }
    let networks = all(&mut vm, &[manager]).unwrap();
    assert!(
        matches!(payload(&vm,networks),Some(Native::Array(ArrayData::Obj(list))) if list.len()==2)
    );
    vm.environment = Some(std::sync::Arc::new(|_| {
        Ok(serde_json::json!({"active":-1,"available":[]}))
    }));
    assert!(active(&mut vm, &[manager]).unwrap().is_null_ref());
}

// The host snapshot exposes transport classes, never resolver addresses.
// Only guest-owned LinkProperties can contain caller-supplied DNS servers.
pub(super) fn properties(vm: &mut Vm, a: &[JValue]) -> R {
    if a[1].is_null_ref() {
        return Ok(JValue::Null);
    }
    require_payload!(vm,a[1]=>Native::IntBox(_));
    let out = opaque_object(vm, "Landroid/net/LinkProperties;")?;
    clear(vm, &[out])?;
    Ok(out)
}
pub(super) fn clear(vm: &mut Vm, a: &[JValue]) -> R {
    widget_state::store(vm, &[a[0], JValue::Null], "privateDnsName")?;
    widget_state::store(vm, &[a[0], JValue::Null], "dns")
}
pub(super) fn set_dns(vm: &mut Vm, a: &[JValue]) -> R {
    let iter = inv_virt(vm, a[1], "iterator", "()Ljava/util/Iterator;", &[])?;
    vm.retain_native_values(&[iter]);
    let mut servers = Vec::new();
    for _ in 0..=128 {
        if !inv_virt(vm, iter, "hasNext", "()Z", &[])?.truthy() {
            let list = alloc(vm, "Ljava/util/ArrayList;", Native::List(servers))?;
            return widget_state::store(vm, &[a[0], list], "dns");
        }
        let address = inv_virt(vm, iter, "next", "()Ljava/lang/Object;", &[])?;
        if address.is_null_ref() {
            return Err(npe(vm));
        }
        vm.retain_native_values(&[address]);
        if !servers.contains(&address) {
            servers.push(address)
        }
    }
    Err(iae(vm, "too many DNS entries"))
}
pub(super) fn dns(vm: &mut Vm, a: &[JValue]) -> R {
    let servers = widget_state::read(vm, a, "dns")?;
    let values = match payload(vm, servers) {
        Some(Native::List(values)) => values.clone(),
        _ => vec![],
    };
    alloc(vm, "Ljava/util/ArrayList;", Native::List(values))
}

#[test]
fn link_metadata_is_scoped_to_the_active_snapshot() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    vm.environment = Some(std::sync::Arc::new(|_| {
        Ok(serde_json::json!({"active":2,"available":[2,1],"downstreamKbps":3400}))
    }));
    let manager = opaque_object(&mut vm, "Landroid/net/ConnectivityManager;").unwrap();
    let route = active(&mut vm, &[]).unwrap();
    vm.environment = Some(std::sync::Arc::new(|_| {
        Ok(serde_json::json!({"active":1,"available":[1]}))
    }));
    let speed = |vm: &mut Vm, route| {
        let caps = capabilities(vm, &[manager, route]).unwrap();
        inv_virt(vm, caps, "getLinkDownstreamBandwidthKbps", "()I", &[]).unwrap()
    };
    assert_eq!(speed(&mut vm, route), JValue::Int(3400));
    let other = active(&mut vm, &[]).unwrap();
    assert_eq!(speed(&mut vm, other), JValue::Int(0));
    let props = inv_virt(
        &mut vm,
        manager,
        "getLinkProperties",
        "(Landroid/net/Network;)Landroid/net/LinkProperties;",
        &[route],
    )
    .unwrap();
    assert_eq!(
        inv_virt(
            &mut vm,
            props,
            "getPrivateDnsServerName",
            "()Ljava/lang/String;",
            &[]
        )
        .unwrap(),
        JValue::Null
    );
    let list = inv_virt(&mut vm, props, "getDnsServers", "()Ljava/util/List;", &[]).unwrap();
    assert_eq!(
        inv_virt(&mut vm, list, "size", "()I", &[]).unwrap(),
        JValue::Int(0)
    );
    let raw = byte_array(&mut vm, vec![192, 0, 2, 1]).unwrap();
    let address = vm
        .invoke_static(
            "Ljava/net/InetAddress;",
            "getByAddress",
            "([B)Ljava/net/InetAddress;",
            vec![raw],
        )
        .unwrap();
    inv_virt(&mut vm, list, "add", "(Ljava/lang/Object;)Z", &[address]).unwrap();
    inv_virt(
        &mut vm,
        props,
        "setDnsServers",
        "(Ljava/util/Collection;)V",
        &[list],
    )
    .unwrap();
    inv_virt(&mut vm, list, "clear", "()V", &[]).unwrap();
    let saved = inv_virt(&mut vm, props, "getDnsServers", "()Ljava/util/List;", &[]).unwrap();
    assert_eq!(
        inv_virt(
            &mut vm,
            saved,
            "get",
            "(I)Ljava/lang/Object;",
            &[JValue::Int(0)]
        )
        .unwrap(),
        address
    );
    inv_virt(&mut vm, props, "clear", "()V", &[]).unwrap();
    let empty = inv_virt(&mut vm, props, "getDnsServers", "()Ljava/util/List;", &[]).unwrap();
    assert_eq!(
        inv_virt(&mut vm, empty, "size", "()I", &[]).unwrap(),
        JValue::Int(0)
    );
    assert!(inv_virt(
        &mut vm,
        manager,
        "getLinkProperties",
        "(Landroid/net/Network;)Landroid/net/LinkProperties;",
        &[JValue::Null]
    )
    .unwrap()
    .is_null_ref());
}
