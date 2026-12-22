use super::*;
use crate::permission::{NetworkPermission, Permission};
use std::rc::Rc;
const ADDRESS: &str = "Ljava/net/InetSocketAddress;";
fn endpoint(vm: &mut Vm, host: &str, port: i32) -> JValue {
    let addr = opaque_object(vm, ADDRESS).unwrap();
    let host = vm.alloc_string(host);
    inv_virt(
        vm,
        addr,
        "<init>",
        "(Ljava/lang/String;I)V",
        &[host, JValue::Int(port)],
    )
    .unwrap();
    addr
}
fn blank(vm: &mut Vm, cls: &str) -> JValue {
    let s = opaque_object(vm, cls).unwrap();
    inv_virt(vm, s, "<init>", "()V", &[]).unwrap();
    s
}
#[test]
fn endpoint_listener_is_unbound_then_private_and_exclusive() {
    with_vm(|vm| {
        let s = blank(vm, LISTENER);
        let ep = endpoint(vm, "127.0.0.1", 50777);
        let external = endpoint(vm, "192.0.2.1", 50777);
        let bind = "(Ljava/net/SocketAddress;I)V";
        let args = [ep, JValue::Int(5)];
        assert_eq!(port(vm, &[s]).unwrap(), JValue::Int(-1));
        assert!(inv_virt(vm, s, "bind", bind, &args).is_err());
        vm.enable_guest_loopback();
        assert!(inv_virt(vm, s, "bind", bind, &[external, args[1]]).is_err());
        inv_virt(vm, s, "setReuseAddress", "(Z)V", &[JValue::Int(1)]).unwrap();
        inv_virt(vm, s, "setSoTimeout", "(I)V", &[JValue::Int(123)]).unwrap();
        inv_virt(vm, s, "bind", bind, &args).unwrap();
        assert_eq!(port(vm, &[s]).unwrap(), JValue::Int(50777));
        assert_eq!(
            inv_virt(vm, s, "getReuseAddress", "()Z", &[]).unwrap(),
            JValue::Int(1)
        );
        assert_eq!(
            inv_virt(vm, s, "getSoTimeout", "()I", &[]).unwrap(),
            JValue::Int(123)
        );
        assert!(vm.owns_guest_endpoint("http://127.0.0.1:50777/x"));
        let other = blank(vm, LISTENER);
        assert!(inv_virt(vm, other, "bind", bind, &args).is_err());
        assert!(inv_virt(vm, s, "bind", bind, &args).is_err());
        close(vm, &[s]).unwrap();
        assert!(inv_virt(vm, s, "bind", bind, &args).is_err());
        inv_virt(vm, other, "bind", bind, &args).unwrap();
        close(vm, &[s]).unwrap();
        assert!(vm.owns_guest_endpoint("http://127.0.0.1:50777/x"));
    });
}
#[test]
fn endpoint_client_preserves_host_policy_and_deadlines() {
    let vm = &mut Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let s = blank(vm, SOCKET);
    assert!(input(vm, &[s]).is_err());
    let addr = endpoint(vm, "media.example", 80);
    let sig = "(Ljava/net/SocketAddress;I)V";
    let args = [addr, JValue::Int(1700)];
    inv_virt(vm, s, "setKeepAlive", "(Z)V", &[JValue::Int(1)]).unwrap();
    inv_virt(vm, s, "setSoTimeout", "(I)V", &[JValue::Int(3200)]).unwrap();
    assert!(inv_virt(vm, s, "connect", sig, &args).is_err());
    vm.perms
        .grant(Permission::Network(NetworkPermission::Connect(
            "media.example:80".into(),
        )));
    assert!(inv_virt(vm, s, "connect", sig, &[addr, JValue::Int(-1)]).is_err());
    inv_virt(vm, s, "connect", sig, &args).unwrap();
    assert!(inv_virt(vm, s, "connect", sig, &args).is_err());
    assert_eq!(
        inv_virt(vm, s, "getKeepAlive", "()Z", &[]).unwrap(),
        JValue::Int(1)
    );
    let peer = inv_virt(vm, s, "getInetAddress", "()Ljava/net/InetAddress;", &[]).unwrap();
    assert_eq!(jstr(vm, peer).unwrap(), "media.example");
    vm.http = Some(Rc::new(|r| {
        assert_eq!(r.connect_timeout_ms, Some(1700));
        assert_eq!(r.read_timeout_ms, Some(3200));
        assert_eq!(r.url, "http://media.example/demo");
        Ok(crate::vm::native::http::HttpResp::ok("demo"))
    }));
    let stream = output(vm, &[s]).unwrap();
    append_bytes_bounded(
        vm,
        stream,
        b"GET /demo HTTP/1.1\r\nHost: media.example\r\n\r\n",
    )
    .unwrap();
    assert!(!input(vm, &[s]).unwrap().is_null_ref());
    close(vm, &[s]).unwrap();
    assert!(inv_virt(vm, s, "setKeepAlive", "(Z)V", &[JValue::Int(1)]).is_err());
}
#[test]
fn endpoint_dns_literals_have_real_address_bytes() {
    with_vm(|vm| {
        for (host, n) in [("localhost", 4), ("203.0.113.1", 4), ("[2001:db8::1]", 16)] {
            let name = vm.alloc_string(host);
            let result = vm
                .invoke_static(
                    "Ljava/net/InetAddress;",
                    "getAllByName",
                    "(Ljava/lang/String;)[Ljava/net/InetAddress;",
                    vec![name],
                )
                .unwrap();
            let Some(Native::Array(ArrayData::Obj(items))) = payload(vm, result) else {
                panic!()
            };
            assert_eq!(items.len(), 1);
            let addr = items[0];
            let bytes = inv_virt(vm, addr, "getAddress", "()[B", &[]).unwrap();
            assert!(
                matches!(payload(vm,bytes),Some(Native::Array(ArrayData::Byte(bytes))) if bytes.len()==n)
            );
        }
    })
}

#[test]
fn packet_retains_buffer_slice_and_rejects_bad_ranges() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let packet = opaque_object(&mut vm, "Ljava/net/DatagramPacket;").unwrap();
    let data = byte_array(&mut vm, vec![1, 2, 3, 4]).unwrap();
    for (offset, len) in [(-1, 1), (3, 2), (1, i32::MAX)] {
        assert!(inv_virt(
            &mut vm,
            packet,
            "<init>",
            "([BII)V",
            &[data, JValue::Int(offset), JValue::Int(len)]
        )
        .is_err());
    }
    inv_virt(
        &mut vm,
        packet,
        "<init>",
        "([BII)V",
        &[data, JValue::Int(1), JValue::Int(3)],
    )
    .unwrap();
    vm.gc(&[packet.as_obj()]);
    assert_eq!(
        inv_virt(&mut vm, packet, "getData", "()[B", &[]).unwrap(),
        data
    );
    assert_eq!(
        inv_virt(&mut vm, packet, "getOffset", "()I", &[]).unwrap(),
        JValue::Int(1)
    );
    assert_eq!(
        inv_virt(&mut vm, packet, "getLength", "()I", &[]).unwrap(),
        JValue::Int(3)
    );
}
