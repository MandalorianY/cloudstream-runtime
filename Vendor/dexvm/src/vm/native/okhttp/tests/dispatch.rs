use super::*;

mod chain_tests {
    use super::*;
    use crate::vm::native::http::{HttpData, HttpResp};
    use std::rc::Rc;

    static FAKE_TABLE: &[NativeEntry] = &[ne!(
        "Ltest/FakeInterceptor;",
        "intercept",
        "(Lokhttp3/Interceptor$Chain;)Lokhttp3/Response;",
        true,
        fake_intercept
    )];

    fn fake_intercept(vm: &mut Vm, args: &[JValue]) -> R {
        let chain = args[1];
        assert!(matches!(
            payload(vm, chain),
            Some(Native::Chain { pos: 1, .. })
        ));
        let req = chain_request(vm, &[chain])?;
        chain_proceed(vm, &[chain, req])
    }

    #[test]
    fn interceptor_failures_keep_io_identity_and_wrap_guest_exceptions() {
        with_vm(|vm| {
            let io = vm.err_ioe("offline");
            assert!(matches!(interceptor_error(vm, io), NatErr::Throw(id) if id == io));
            let cancel =
                vm.throwable_of("Ljava/util/concurrent/CancellationException;", "cancelled");
            assert!(matches!(interceptor_error(vm, cancel), NatErr::Throw(id) if id == cancel));
            let original = vm.throwable_of("Ljava/lang/IllegalStateException;", "extension");
            let NatErr::Throw(id) = interceptor_error(vm, original) else {
                panic!()
            };
            let class = vm.object_class(JValue::Obj(id)).unwrap();
            assert_eq!(vm.class_desc_str(class), "java.io.IOException");
            assert!(matches!(payload(vm, JValue::Obj(id)),
                Some(Native::Throwable { cause, .. }) if *cause == JValue::Obj(original)));
        });
    }

    #[test]
    fn interceptor_chain_runs_before_host() {
        with_vm(|vm| {
            for entry in FAKE_TABLE {
                vm.register_native(*entry).unwrap();
            }
            vm.http = Some(Rc::new(|request: &HttpData| {
                assert_eq!(request.follow_redirects, Some(false));
                Ok(HttpResp::ok_bytes(vec![9, 8, 7]))
            }));
            let b = alloc(
                vm,
                "Lokhttp3/OkHttpClient$Builder;",
                Native::OkHttpBuilder(OkHttpConfig::default()),
            )
            .unwrap();
            let fake = alloc(vm, "Ltest/FakeInterceptor;", Native::Opaque).unwrap();
            let b = okhttp_builder_add_interceptor(vm, &[b, fake]).unwrap();
            let b = okhttp_builder_follow_redirects(vm, &[b, JValue::Int(0)]).unwrap();
            let client = okhttp_builder_build(vm, &[b]).unwrap();
            let rb = alloc(
                vm,
                "Lokhttp3/Request$Builder;",
                Native::RequestBuilder {
                    url: String::new(),
                    method: String::new(),
                    headers: Vec::new(),
                    body: None,
                },
            )
            .unwrap();
            let url = s(vm, "https://img.example/a");
            let rb = request_builder_url(vm, &[rb, url]).unwrap();
            let req = request_builder_build(vm, &[rb]).unwrap();
            let call = okhttp_client_new_call(vm, &[client, req]).unwrap();
            let resp = okhttp_call_execute(vm, &[call]).unwrap();
            let bytes = match payload(vm, resp) {
                Some(Native::Response { body: Some(b), .. }) => b.bytes().unwrap().to_vec(),
                _ => panic!("expected byte body"),
            };
            assert_eq!(bytes, vec![9, 8, 7]);
            let rq = response_request(vm, &[resp]).unwrap();
            let u = request_url(vm, &[rq]).unwrap();
            let us = http_url_to_string(vm, &[u]).unwrap();
            let us = jstr(vm, us).unwrap();
            assert_eq!(us, "https://img.example/a");
        });
    }

    #[test]
    fn empty_chain_skips_interceptors() {
        with_vm(|vm| {
            vm.http = Some(Rc::new(|_r: &HttpData| Ok(HttpResp::ok_bytes(vec![1]))));
            let b = alloc(
                vm,
                "Lokhttp3/OkHttpClient$Builder;",
                Native::OkHttpBuilder(OkHttpConfig::default()),
            )
            .unwrap();
            let client = okhttp_builder_build(vm, &[b]).unwrap();
            let rb = alloc(
                vm,
                "Lokhttp3/Request$Builder;",
                Native::RequestBuilder {
                    url: String::new(),
                    method: String::new(),
                    headers: Vec::new(),
                    body: None,
                },
            )
            .unwrap();
            let url = s(vm, "https://x/f");
            let rb = request_builder_url(vm, &[rb, url]).unwrap();
            let req = request_builder_build(vm, &[rb]).unwrap();
            let call = okhttp_client_new_call(vm, &[client, req]).unwrap();
            let resp = okhttp_call_execute(vm, &[call]).unwrap();
            assert!(matches!(
                payload(vm, resp),
                Some(Native::Response { code: 200, body: Some(b), .. })
                    if b.bytes().is_some_and(|bytes| bytes.as_slice() == [1])
            ));
        });
    }
}

#[test]
fn redirect_policy_survives_client_copy_and_does_not_mutate_original() {
    use crate::vm::native::http::{HttpData, HttpResp};
    use std::{cell::RefCell, rc::Rc};
    with_vm(|vm| {
        let observed = Rc::new(RefCell::new(Vec::new()));
        let captured = Rc::clone(&observed);
        vm.http = Some(Rc::new(move |request: &HttpData| {
            captured.borrow_mut().push(request.follow_redirects);
            Ok(HttpResp::ok("ok"))
        }));
        let builder = okhttp_client_new_builder(vm, &[]).unwrap();
        let builder = okhttp_builder_follow_redirects(vm, &[builder, JValue::Int(0)]).unwrap();
        let original = okhttp_builder_build(vm, &[builder]).unwrap();
        let copy = okhttp_client_new_builder(vm, &[original]).unwrap();
        let unchanged = okhttp_builder_build(vm, &[copy]).unwrap();
        let copy = okhttp_builder_follow_redirects(vm, &[copy, JValue::Int(1)]).unwrap();
        let enabled = okhttp_builder_build(vm, &[copy]).unwrap();
        let request = request_of(vm, "https://example.com/player", "GET");
        for client in [original, unchanged, enabled, original] {
            let call = okhttp_client_new_call(vm, &[client, request]).unwrap();
            okhttp_call_execute(vm, &[call]).unwrap();
        }
        assert_eq!(
            *observed.borrow(),
            [Some(false), Some(false), Some(true), Some(false)]
        );
    });
}

#[test]
fn a_redirect_exposes_the_final_request_without_reintroducing_stripped_headers() {
    use crate::vm::native::http::{HttpResp, RedirectRequest};
    with_vm(|vm| {
        let destination = "https://cdn.example/media/playlist";
        vm.http = Some(std::rc::Rc::new(move |_| {
            let mut reply = HttpResp::ok("private-trace-fixture-body");
            reply.message = "private-trace-fixture-reason".into();
            reply
                .headers
                .push(("Set-Cookie".into(), "private-trace-fixture-cookie".into()));
            reply.redirect = Some(RedirectRequest {
                url: destination.into(),
                method: "GET".into(),
                header_names: vec!["accept".into()],
            });
            Ok(reply)
        }));
        let request = request_of(
            vm,
            "https://video.example/start?private-trace-fixture-query",
            "POST",
        );
        let Some(Native::Request { headers, .. }) = payload_mut(vm, request) else {
            panic!("request");
        };
        headers.extend([
            ("Authorization".into(), "private-trace-fixture-auth".into()),
            ("Accept".into(), "text/plain".into()),
        ]);
        let response = host_execute(vm, request, true, JValue::Null).unwrap();
        let Some(Native::Response {
            request: final_request,
            ..
        }) = payload(vm, response)
        else {
            panic!("response");
        };
        let final_request = *final_request;
        let (url, method, headers, body) = request_parts(vm, final_request).unwrap();
        assert_eq!(url, destination);
        assert_eq!(method, "GET");
        assert_eq!(headers, [("Accept".into(), "text/plain".into())]);
        assert!(body.is_none());
        assert_eq!(request_parts(vm, request).unwrap().2.len(), 2);
    });
}

#[test]
fn http_trace_emits_counts_without_dumping_private_content() {
    // The subprocess isolates the opt-in environment from parallel tests and
    // exercises the real logging path with an in-memory HTTP response.
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "a_redirect_exposes_the_final_request_without_reintroducing_stripped_headers",
            "--nocapture",
        ])
        .env("DEXVM_TRACE", "1")
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed;"));
    let trace = String::from_utf8_lossy(&output.stderr);
    assert!(!trace.contains("private-trace-fixture"));
    assert!(!trace.contains("video.example"));
    assert!(!trace.contains("Authorization"));
    assert!(trace.contains("DEXVM_TRACE http request: headers=2"));
    assert!(trace.contains("DEXVM_TRACE http response: status=200 headers=1"));
}

#[test]
fn proxy_routes_survive_client_copy_and_url_connection() {
    use crate::vm::native::http::{HttpData, HttpResp};
    use std::{cell::RefCell, rc::Rc};
    with_vm(|vm| {
        let captured = Rc::new(RefCell::new(Vec::new()));
        let observations = Rc::clone(&captured);
        vm.http = Some(Rc::new(move |request: &HttpData| {
            assert_eq!(request.url, "https://example.com/player");
            observations.borrow_mut().push(request.proxy.clone());
            Ok(HttpResp::ok("ok"))
        }));
        let address = alloc(vm, "Ljava/net/InetSocketAddress;", Native::Opaque).unwrap();
        let host = vm.alloc_string("proxy.example");
        let init = "(Ljava/lang/String;I)V";
        assert!(vm
            .invoke_virtual_args(address, "<init>", init, vec![host, JValue::Int(-1)])
            .is_err());
        vm.invoke_virtual_args(address, "<init>", init, vec![host, JValue::Int(8080)])
            .unwrap();
        let inet = alloc(
            vm,
            "Ljava/net/InetAddress;",
            Native::Str("proxy.example".into()),
        )
        .unwrap();
        let other = alloc(vm, "Ljava/net/InetSocketAddress;", Native::Opaque).unwrap();
        vm.invoke_virtual_args(
            other,
            "<init>",
            "(Ljava/net/InetAddress;I)V",
            vec![inet, JValue::Int(8080)],
        )
        .unwrap();
        let value = vm
            .invoke_virtual_args(other, "getHostString", "()Ljava/lang/String;", vec![])
            .unwrap();
        assert_eq!(jstr(vm, value).unwrap(), "proxy.example");
        let types = vm.ensure_class_by_desc("Ljava/net/Proxy$Type;").unwrap();
        let make = |vm: &mut Vm, index: usize| {
            let kind = vm.classes[types as usize].statics[index];
            let proxy = alloc(vm, "Ljava/net/Proxy;", Native::Opaque).unwrap();
            vm.invoke_virtual_args(
                proxy,
                "<init>",
                "(Ljava/net/Proxy$Type;Ljava/net/SocketAddress;)V",
                vec![kind, if index == 2 { other } else { address }],
            )
            .unwrap();
            proxy
        };
        let http = make(vm, 1);
        let socks = make(vm, 2);
        let builder = okhttp_client_new_builder(vm, &[]).unwrap();
        let signature = "(Ljava/net/Proxy;)Lokhttp3/OkHttpClient$Builder;";
        vm.invoke_virtual_args(builder, "proxy", signature, vec![http])
            .unwrap();
        let original = okhttp_builder_build(vm, &[builder]).unwrap();
        let copy = okhttp_client_new_builder(vm, &[original]).unwrap();
        let cloned = okhttp_builder_build(vm, &[copy]).unwrap();
        let direct = proxy::direct(vm);
        vm.invoke_virtual_args(copy, "proxy", signature, vec![direct])
            .unwrap();
        let reset = okhttp_builder_build(vm, &[copy]).unwrap();
        let request = request_of(vm, "https://example.com/player", "GET");
        for client in [original, cloned, reset, original] {
            let call = okhttp_client_new_call(vm, &[client, request]).unwrap();
            okhttp_call_execute(vm, &[call]).unwrap();
        }
        let url = alloc(
            vm,
            "Ljava/net/URL;",
            Native::URI("https://example.com/player".into()),
        )
        .unwrap();
        let connection = vm
            .invoke_virtual_args(
                url,
                "openConnection",
                "(Ljava/net/Proxy;)Ljava/net/URLConnection;",
                vec![socks],
            )
            .unwrap();
        vm.invoke_virtual_args(connection, "getResponseCode", "()I", vec![])
            .unwrap();
        let observed = captured.borrow();
        let kinds: Vec<_> = observed
            .iter()
            .map(|route| route.as_ref().map(|p| p.kind))
            .collect();
        assert_eq!(
            kinds,
            [
                Some("http"),
                Some("http"),
                None,
                Some("http"),
                Some("socks5")
            ]
        );
        assert!(observed
            .iter()
            .flatten()
            .all(|p| p.host == "proxy.example" && p.port == 8080));
    });
}
