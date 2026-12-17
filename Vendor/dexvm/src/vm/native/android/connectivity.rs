//! Host-provided, immutable transport snapshots for the guest application.
use super::*;

const NETWORK: &str = "Landroid/net/Network;";
const CAPABILITIES: &str = "Landroid/net/NetworkCapabilities;";
fn snapshot(vm: &mut Vm) -> Result<serde_json::Value, NatErr> {
    crate::vm::browser::request(vm, serde_json::json!({"op":"networkPaths"}))
}
fn network(vm: &mut Vm, mask: i64) -> R {
    if !(0..=i32::MAX as i64).contains(&mask) {
        return Err(iae(vm, "invalid network mask"));
    }
    alloc(vm, NETWORK, Native::IntBox(mask as i32))
}
pub(super) fn active(vm: &mut Vm, _: &[JValue]) -> R {
    match snapshot(vm)?["active"].as_i64() {
        Some(-1) => Ok(JValue::Null),
        Some(mask) => network(vm, mask),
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
        list.push(network(vm, mask)?);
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
    alloc(vm, CAPABILITIES, Native::IntBox(*mask))
}
pub(super) fn has_transport(vm: &mut Vm, a: &[JValue]) -> R {
    let Some(Native::IntBox(mask)) = payload(vm, a[0]) else {
        return Err(iae(vm, "invalid network capabilities"));
    };
    let bit = 1i32.checked_shl(a[1].as_int() as u32).unwrap_or_default();
    Ok(JValue::Int(i32::from(mask & bit != 0)))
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
    for (transport, expected) in [(1, 1), (4, 1), (0, 0), (-1, 0), (33, 0)] {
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
