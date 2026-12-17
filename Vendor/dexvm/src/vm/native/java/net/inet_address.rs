//! java.net.InetAddress shim for literal IP addresses and unresolved names.
//! DNS and network access stay with the host transport.

use crate::vm::native::*;
use std::net::IpAddr;

const INET_ADDRESS: &str = "Ljava/net/InetAddress;";

const BINDING: &str = "Ljava/net/InterfaceAddress;";
const INTERFACE: &str = "Ljava/net/NetworkInterface;";

impl Vm {
    /// Publish addresses in this VM's network namespace only. The transport
    /// owner chooses what is visible; no NIC discovery or socket access here.
    pub fn publish_guest_address(&mut self, name: &str, address: IpAddr, prefix: u8) -> bool {
        let address = address.to_canonical();
        if prefix > (if address.is_ipv4() { 32 } else { 128 })
            || name.is_empty()
            || name.len() > 64
            || name == "lo"
            || address.is_unspecified()
            || address.is_loopback()
            || address.is_multicast()
        {
            return false;
        }
        if let Some((_, ips)) = self.guest_interfaces.iter_mut().find(|(n, _)| n == name) {
            if ips.len() >= 32 || ips.iter().any(|(ip, _)| *ip == address) {
                return false;
            }
            ips.push((address, prefix));
        } else {
            if self.guest_interfaces.len() >= 32 {
                return false;
            }
            self.guest_interfaces
                .push((name.to_owned(), vec![(address, prefix)]));
        }
        true
    }
}

fn address_object(vm: &mut Vm, address: IpAddr) -> R {
    let address = address.to_canonical();
    let class = match address {
        IpAddr::V4(_) => "Ljava/net/Inet4Address;",
        IpAddr::V6(_) => "Ljava/net/Inet6Address;",
    };
    alloc(vm, class, Native::Str(address.to_string()))
}

fn get_by_name(vm: &mut Vm, args: &[JValue]) -> R {
    let host = jstr(vm, args[0])?;
    match parse_literal(&host) {
        Some(address) => address_object(vm, address),
        None => alloc(vm, INET_ADDRESS, Native::Str(host)),
    }
}

fn enumeration(vm: &mut Vm, values: Vec<JValue>) -> R {
    let list = alloc(vm, "Ljava/util/ArrayList;", Native::List(values))?;
    alloc(
        vm,
        "Ljava/util/Enumeration;",
        Native::Iter(IterKind::List {
            list: list.as_obj(),
            idx: 0,
        }),
    )
}

fn network_interfaces(vm: &mut Vm, _: &[JValue]) -> R {
    let mut values = Vec::new();
    if vm.guest_listeners.is_some() {
        values.push(alloc(vm, INTERFACE, Native::Str("lo".into()))?);
    }
    for i in 0..vm.guest_interfaces.len() {
        let name = vm.guest_interfaces[i].0.clone();
        values.push(alloc(vm, INTERFACE, Native::Str(name))?);
    }
    enumeration(vm, values)
}

fn interface_addresses<const BINDINGS: bool>(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Str(name));
    let ips = if name == "lo" && vm.guest_listeners.is_some() {
        vec![(IpAddr::V4(std::net::Ipv4Addr::LOCALHOST), 8)]
    } else {
        vm.guest_interfaces
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, ips)| ips.clone())
            .unwrap_or_default()
    };
    let mut values = Vec::with_capacity(ips.len());
    for (address, prefix) in ips {
        values.push(if BINDINGS {
            alloc(vm, BINDING, Native::InterfaceAddress(address, prefix))?
        } else {
            address_object(vm, address)?
        });
    }
    if BINDINGS {
        alloc(vm, "Ljava/util/ArrayList;", Native::List(values))
    } else {
        enumeration(vm, values)
    }
}

fn binding(vm: &mut Vm, obj: JValue) -> Result<(IpAddr, u8), NatErr> {
    require_payload!(vm, obj => Native::InterfaceAddress(ip, prefix));
    Ok((*ip, *prefix))
}

fn broadcast(vm: &mut Vm, args: &[JValue]) -> R {
    let (IpAddr::V4(ip), prefix) = binding(vm, args[0])? else {
        return Ok(JValue::Null);
    };
    if ip.is_loopback() || prefix >= 31 {
        return Ok(JValue::Null);
    }
    let mask = u32::MAX.checked_shr(prefix.into()).unwrap_or_default();
    address_object(vm, IpAddr::V4((u32::from(ip) | mask).into()))
}

fn get_by_address(vm: &mut Vm, args: &[JValue]) -> R {
    let address = match payload(vm, args[0]) {
        Some(Native::Array(ArrayData::Byte(bytes))) if bytes.len() == 4 => {
            IpAddr::from(std::array::from_fn::<_, 4, _>(|i| bytes[i] as u8))
        }
        Some(Native::Array(ArrayData::Byte(bytes))) if bytes.len() == 16 => {
            IpAddr::from(std::array::from_fn::<_, 16, _>(|i| bytes[i] as u8))
        }
        _ => {
            return Err(guest_exception(
                vm,
                "Ljava/net/UnknownHostException;",
                "invalid IP address length",
            ))
        }
    };
    address_object(vm, address)
}

fn get_host_name(vm: &mut Vm, args: &[JValue]) -> R {
    let host = jstr(vm, args[0])?;
    Ok(new_str(vm, &host))
}

fn literal_address(vm: &mut Vm, receiver: JValue) -> Result<IpAddr, NatErr> {
    require_payload!(vm, receiver => Native::Str(host));
    parse_literal(host).ok_or_else(|| {
        guest_exception(
            vm,
            "Ljava/net/UnknownHostException;",
            "the guest cannot resolve hostnames to IP addresses",
        )
    })
}

fn parse_literal(host: &str) -> Option<IpAddr> {
    let literal = host
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(host);
    literal.parse::<IpAddr>().ok().map(|ip| ip.to_canonical())
}

fn get_address(vm: &mut Vm, args: &[JValue]) -> R {
    let bytes: Vec<i8> = match literal_address(vm, args[0])? {
        IpAddr::V4(address) => address
            .octets()
            .into_iter()
            .map(|byte| byte as i8)
            .collect(),
        IpAddr::V6(address) => address
            .octets()
            .into_iter()
            .map(|byte| byte as i8)
            .collect(),
    };
    alloc_arr(vm, "B", bytes.len(), move || ArrayData::Byte(bytes))
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    [INET_ADDRESS] static "getByAddress" "([B)Ljava/net/InetAddress;" => get_by_address;
    [INTERFACE]
        instance "getDisplayName" "()Ljava/lang/String;" => get_host_name;
        instance "getInterfaceAddresses" "()Ljava/util/List;" => rooted_native!(interface_addresses::<true>);
        instance "isUp" "()Z" => |vm, a| {
            require_payload!(vm, a[0] => Native::Str(name));
            let up = (name == "lo" && vm.guest_listeners.is_some())
                || vm
                    .guest_interfaces
                    .iter()
                    .any(|(n, ips)| n == name && !ips.is_empty());
            Ok(JValue::Int(up.into()))
        };
        instance "isVirtual" "()Z" => |vm, a| {
            require_payload!(vm, a[0] => Native::Str(name));
            let alias = name.split_once(':').is_some_and(|(parent, child)| {
                !child.is_empty() && vm.guest_interfaces.iter().any(|(n, _)| n == parent)
            });
            Ok(JValue::Int(alias.into()))
        };
    [BINDING]
        instance "getNetworkPrefixLength" "()S" => |vm, a| Ok(
            JValue::Int(binding(vm, a[0])?.1.into())
        );
        instance "getAddress" "()Ljava/net/InetAddress;" => |vm, a| {
            let (ip, _) = binding(vm, a[0])?;
            address_object(vm, ip)
        };
        instance "getBroadcast" "()Ljava/net/InetAddress;" => broadcast;
    [INTERFACE]
        static "getNetworkInterfaces" "()Ljava/util/Enumeration;" => rooted_native!(network_interfaces);
        instance "getInetAddresses" "()Ljava/util/Enumeration;" => rooted_native!(interface_addresses::<false>);
        instance "getName" "()Ljava/lang/String;" => get_host_name;
        instance "isLoopback" "()Z" => |vm, a| {
            Ok(JValue::Int(
                matches!(payload(vm, a[0]), Some(Native::Str(n)) if n == "lo").into(),
            ))
        };
    ["Ljava/net/InetAddress;"]
        static "getByName" "(Ljava/lang/String;)Ljava/net/InetAddress;" => get_by_name;
        instance "getHostName" "()Ljava/lang/String;" => get_host_name;
        instance "getHostAddress" "()Ljava/lang/String;" => get_host_name;
    [INET_ADDRESS]
        instance "getAddress" "()[B" => get_address;
        instance "isAnyLocalAddress" "()Z" => |vm, args| {
            Ok(JValue::Int(
                literal_address(vm, args[0])?.is_unspecified().into(),
            ))
        };
        instance "isLoopbackAddress" "()Z" => |vm, args| {
            Ok(JValue::Int(
                literal_address(vm, args[0])?.is_loopback().into(),
            ))
        };
        instance "isMulticastAddress" "()Z" => |vm, args| {
            Ok(JValue::Int(
                literal_address(vm, args[0])?.is_multicast().into(),
            ))
        };
        instance "isLinkLocalAddress" "()Z" => |vm, args| {
            let is_local = match literal_address(vm, args[0])? {
                IpAddr::V4(address) => address.is_link_local(),
                IpAddr::V6(address) => address.is_unicast_link_local(),
            };
            Ok(JValue::Int(is_local.into()))
        };
        instance "isSiteLocalAddress" "()Z" => |vm, args| {
            let is_local = match literal_address(vm, args[0])? {
                IpAddr::V4(address) => address.is_private(),
                IpAddr::V6(address) => (address.segments()[0] & 0xffc0) == 0xfec0,
            };
            Ok(JValue::Int(is_local.into()))
        };
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guest_interfaces_are_typed_isolated_and_snapshotted() {
        fn call(vm: &mut Vm, obj: JValue, name: &str, sig: &str) -> JValue {
            vm.invoke_virtual_args(obj, name, sig, vec![]).unwrap()
        }
        fn next(vm: &mut Vm, it: JValue) -> JValue {
            call(vm, it, "nextElement", "()Ljava/lang/Object;")
        }
        fn all(vm: &mut Vm) -> JValue {
            vm.invoke_static(
                INTERFACE,
                "getNetworkInterfaces",
                "()Ljava/util/Enumeration;",
                vec![],
            )
            .unwrap()
        }
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let initial = all(&mut vm);
        vm.enable_guest_loopback();
        assert!(vm.publish_guest_address("guest0", "192.0.2.3".parse().unwrap(), 24));
        assert!(!vm.publish_guest_address("guest0", "::ffff:192.0.2.3".parse().unwrap(), 24));
        assert!(vm.publish_guest_address("guest0", "2001:db8::8".parse().unwrap(), 64));
        assert_eq!(
            call(&mut vm, initial, "hasMoreElements", "()Z"),
            JValue::Int(0)
        );
        let it = all(&mut vm);
        for (name, ips) in [
            ("lo", vec!["127.0.0.1"]),
            ("guest0", vec!["192.0.2.3", "2001:db8::8"]),
        ] {
            let nic = next(&mut vm, it);
            let label = call(&mut vm, nic, "getName", "()Ljava/lang/String;");
            assert_eq!(jstr(&mut vm, label).unwrap(), name);
            assert_eq!(call(&mut vm, nic, "isUp", "()Z"), JValue::Int(1));
            let bindings = call(&mut vm, nic, "getInterfaceAddresses", "()Ljava/util/List;");
            for (index, ip) in ips.iter().enumerate() {
                let item = vm
                    .invoke_virtual_args(
                        bindings,
                        "get",
                        "(I)Ljava/lang/Object;",
                        vec![JValue::Int(index as i32)],
                    )
                    .unwrap();
                let prefix = call(&mut vm, item, "getNetworkPrefixLength", "()S");
                let broadcast = call(&mut vm, item, "getBroadcast", "()Ljava/net/InetAddress;");
                if *ip == "192.0.2.3" {
                    assert_eq!(prefix, JValue::Int(24));
                    assert_eq!(
                        literal_address(&mut vm, broadcast).unwrap(),
                        IpAddr::from([192, 0, 2, 255])
                    );
                } else {
                    assert!(broadcast.is_null_ref());
                }
                let obj = call(&mut vm, item, "getAddress", "()Ljava/net/InetAddress;");
                let bytes = call(&mut vm, obj, "getAddress", "()[B");
                let restored = vm
                    .invoke_static(
                        INET_ADDRESS,
                        "getByAddress",
                        "([B)Ljava/net/InetAddress;",
                        vec![bytes],
                    )
                    .unwrap();
                assert_eq!(
                    literal_address(&mut vm, restored).unwrap(),
                    ip.parse::<IpAddr>().unwrap()
                );
            }
            let addresses = call(
                &mut vm,
                nic,
                "getInetAddresses",
                "()Ljava/util/Enumeration;",
            );
            for ip in ips {
                let obj = next(&mut vm, addresses);
                let class = vm.arena.get(obj.as_obj()).unwrap().class;
                let v4 = vm.ensure_class_by_desc("Ljava/net/Inet4Address;").unwrap();
                assert_eq!(vm.is_assignable(class, v4).unwrap(), !ip.contains(':'));
                let text = call(&mut vm, obj, "getHostAddress", "()Ljava/lang/String;");
                assert_eq!(jstr(&mut vm, text).unwrap(), ip);
                assert_eq!(
                    call(&mut vm, obj, "isLoopbackAddress", "()Z"),
                    JValue::Int((name == "lo").into())
                );
            }
            assert_eq!(
                call(&mut vm, addresses, "hasMoreElements", "()Z"),
                JValue::Int(0)
            );
        }
        let mut other = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let it = all(&mut other);
        assert_eq!(
            call(&mut other, it, "hasMoreElements", "()Z"),
            JValue::Int(0)
        );
    }

    #[test]
    fn address_bytes_match_the_ip_literal() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        for (host, expected) in [
            ("192.0.2.1", vec![192, 0, 2, 1]),
            (
                "[2001:db8::1]",
                vec![32, 1, 13, 184, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1],
            ),
            ("::ffff:192.0.2.1", vec![192, 0, 2, 1]),
        ] {
            let name = new_str(&mut vm, host);
            let address = get_by_name(&mut vm, &[name]).unwrap();
            let bytes = get_address(&mut vm, &[address]).unwrap();
            assert_eq!(bytes_of(&vm, bytes), Some(expected));
        }
        let name = new_str(&mut vm, "example.invalid");
        let address = get_by_name(&mut vm, &[name]).unwrap();
        assert!(matches!(
            get_address(&mut vm, &[address]),
            Err(NatErr::Throw(_))
        ));
    }
}
