use super::*;

#[test]
fn websocket_guest_callbacks_are_ordered_and_isolated() {
    use serde_json::json;
    use std::sync::{Arc, Mutex};
    with_vm(|vm| {
        let requests = Arc::new(Mutex::new(Vec::new()));
        let log = requests.clone();
        let counters = Mutex::new(std::collections::HashMap::<String, usize>::new());
        vm.websocket = Some(Arc::new(move |envelope| {
            assert_eq!(envelope["capability"], "websocket");
            let c = &envelope["command"];
            log.lock().unwrap().push(c.clone());
            let id = c["id"].as_str().unwrap_or("");
            Ok(match c["op"].as_str().unwrap() {
                "connect" => json!({"kind":"connecting","id":c["url"]}),
                "poll" => {
                    let mut counts = counters.lock().unwrap();
                    let n = counts.entry(id.to_owned()).or_default();
                    *n += 1;
                    match *n {
                        1 => json!({"kind":"open","headers":[["Upgrade","websocket"]]}),
                        2 => json!({"kind":"text","text":id}),
                        _ => json!({"kind":"closed","code":1000,"text":"done"}),
                    }
                }
                "text" | "close" | "cancel" => json!({"kind":"accepted"}),
                _ => panic!(),
            })
        }));
        let subclass = "Lfixture/SocketListener;";
        let base = vm.ensure_class_by_desc(websocket::LISTENER).unwrap();
        let child = vm.define_host_class(subclass).unwrap();
        vm.classes[child as usize].superclass = Some(base);
        vm.register_native(ne!(
            subclass,
            "onMessage",
            "(Lokhttp3/WebSocket;Ljava/lang/String;)V",
            true,
            |vm, a| {
                let text = jstr(vm, a[2])?;
                let req = inv_virt(vm, a[1], "request", "()Lokhttp3/Request;", &[])?;
                assert!(matches!(payload(vm,req), Some(Native::Request{url,..}) if url==&text));
                assert_eq!(
                    inv_virt(vm, a[1], "send", "(Ljava/lang/String;)Z", &[a[2]])?,
                    JValue::Int(1)
                );
                let Some(Native::List(values)) = payload_mut(vm, a[0]) else {
                    panic!()
                };
                values.push(a[2]);
                Ok(JValue::Null)
            }
        ))
        .unwrap();
        let builder = okhttp_client_new_builder(vm, &[]).unwrap();
        let client = okhttp_builder_build(vm, &[builder]).unwrap();
        let mut pairs = Vec::new();
        for path in ["one", "two"] {
            let req = request_of(vm, &format!("wss://public.example/{path}"), "GET");
            let listener = alloc(vm, subclass, Native::List(vec![])).unwrap();
            let socket = vm
                .invoke_virtual_args(
                    client,
                    "newWebSocket",
                    "(Lokhttp3/Request;Lokhttp3/WebSocketListener;)Lokhttp3/WebSocket;",
                    vec![req, listener],
                )
                .unwrap();
            pairs.push((socket, listener));
        }
        vm.gc(&[]);
        for _ in 0..6 {
            let call = vm.deferred.remove(0);
            vm.invoke_virtual_args(call.runnable, "run", "()V", vec![])
                .unwrap();
        }
        assert!(vm.deferred.is_empty());
        for (socket, listener) in pairs {
            assert!(matches!(payload(vm,listener),Some(Native::List(values)) if values.len()==1));
            let value = vm.alloc_string("late");
            assert_eq!(
                vm.invoke_virtual_args(socket, "send", "(Ljava/lang/String;)Z", vec![value])
                    .unwrap(),
                JValue::Int(0)
            );
        }
        assert_eq!(
            requests
                .lock()
                .unwrap()
                .iter()
                .filter(|c| c["op"] == "text")
                .count(),
            2
        );
    })
}

#[test]
fn websocket_cooperative_worker_completes_while_caller_waits() {
    use serde_json::json;
    use std::sync::Arc;
    with_vm(|vm| {
        let callback = Arc::new(|envelope: &serde_json::Value| {
            let cmd = &envelope["command"];
            Ok(match cmd["op"].as_str().unwrap() {
                "connect" => json!({"kind":"connecting","id":"fixture"}),
                "poll" => json!({"kind":"closed","code":1000,"text":"done"}),
                _ => panic!(),
            })
        });
        vm.websocket = Some(callback);
        let result = crate::vm::scheduler::run(
            vm,
            Arc::new(|_| unreachable!()),
            || {},
            |vm| {
                let req = request_of(vm, "wss://public.example/test", "GET");
                let listener = alloc(vm, websocket::LISTENER, Native::Opaque).unwrap();
                let builder = okhttp_client_new_builder(vm, &[]).unwrap();
                let client = okhttp_builder_build(vm, &[builder]).unwrap();
                let socket = vm.invoke_virtual_args(
                    client,
                    "newWebSocket",
                    "(Lokhttp3/Request;Lokhttp3/WebSocketListener;)Lokhttp3/WebSocket;",
                    vec![req, listener],
                )?;
                // Equivalent to a guest register retained across yields.
                vm.with_native_roots(&[socket], |vm, _| {
                    for _ in 0..100 {
                        assert!(matches!(
                            payload(vm, socket),
                            Some(Native::HostWebSocket { .. })
                        ));
                        if matches!(
                            payload(vm, socket),
                            Some(Native::HostWebSocket { finished: true, .. })
                        ) {
                            return Ok(JValue::Int(1));
                        }
                        crate::vm::scheduler::sleep(
                            vm,
                            std::time::Instant::now() + std::time::Duration::from_millis(5),
                        )
                        .unwrap();
                    }
                    Ok(JValue::Int(0))
                })
                .map_err(|e| panic!("{e:?}"))
            },
        )
        .unwrap();
        assert_eq!(result, JValue::Int(1));
    })
}
