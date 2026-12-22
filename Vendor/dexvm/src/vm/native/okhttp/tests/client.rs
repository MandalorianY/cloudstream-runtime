use super::*;

#[test]
fn okhttp_builder_direct_constructor_preserves_defaults_and_accepts_settings() {
    let dex = crate::test_fixture();
    let mut ctx = Context::new(&dex).unwrap();
    let builder_class = "Lokhttp3/OkHttpClient$Builder;";
    ctx.call(builder_class, "<init>", &[]).unwrap();
    let builder = JValue::Obj(ctx.last_instance().unwrap());
    let vm = ctx.vm();
    assert!(matches!(
        payload(vm, builder),
        Some(Native::OkHttpBuilder(OkHttpConfig {
            follow_redirects: true,
            ..
        }))
    ));
    vm.invoke_virtual_args(
        builder,
        "followRedirects",
        "(Z)Lokhttp3/OkHttpClient$Builder;",
        vec![JValue::Int(0)],
    )
    .unwrap();
    let client = vm
        .invoke_virtual_args(builder, "build", "()Lokhttp3/OkHttpClient;", vec![])
        .unwrap();
    assert!(matches!(
        payload(vm, client),
        Some(Native::OkHttpClient(OkHttpConfig {
            follow_redirects: false,
            ..
        }))
    ));
}

#[test]
fn okhttp_builder_interceptor_lists() {
    with_vm(|vm| {
        let b = okhttp_client_new_builder(vm, &[]).unwrap();
        let one = s(vm, "interceptor-1");
        let b = okhttp_builder_add_interceptor(vm, &[b, one]).unwrap();
        let two = s(vm, "interceptor-2");
        let b = okhttp_builder_add_interceptor(vm, &[b, two]).unwrap();
        let net = s(vm, "net-1");
        let b = okhttp_builder_add_network_interceptor(vm, &[b, net]).unwrap();

        let inter = okhttp_builder_interceptors(vm, &[b]).unwrap();
        let items: Vec<JValue> = match payload(vm, inter) {
            Some(Native::List(items)) => items.clone(),
            _ => panic!("expected List payload"),
        };
        // The builder retains only the explicitly added interceptors.
        assert_eq!(items.len(), 2);
        let strs: Vec<String> = items.iter().map(|v| jstr(vm, *v).unwrap()).collect();
        assert_eq!(strs, ["interceptor-1", "interceptor-2"]);

        let netlist = okhttp_builder_network_interceptors(vm, &[b]).unwrap();
        let items: Vec<JValue> = match payload(vm, netlist) {
            Some(Native::List(items)) => items.clone(),
            _ => panic!("expected List payload"),
        };
        let strs: Vec<String> = items.into_iter().map(|v| jstr(vm, v).unwrap()).collect();
        assert_eq!(strs, ["net-1"]);

        let _client = okhttp_builder_build(vm, &[b]).unwrap();
    });
}

#[test]
fn dispatcher_is_shared_by_client_copies_and_can_be_replaced_on_the_builder() {
    with_vm(|vm| {
        let builder = okhttp_client_new_builder(vm, &[]).unwrap();
        let client = okhttp_builder_build(vm, &[builder]).unwrap();
        let dispatcher = okhttp_client_dispatcher(vm, &[client]).unwrap();
        let signature = "()Ljava/util/concurrent/ExecutorService;";
        let service = vm
            .invoke_virtual_args(dispatcher, "executorService", signature, vec![])
            .unwrap();
        vm.gc(&[client.as_obj()]);
        assert_eq!(
            vm.invoke_virtual_args(dispatcher, "executorService", signature, vec![])
                .unwrap(),
            service
        );
        assert_eq!(
            vm.invoke_virtual_args(service, "isShutdown", "()Z", vec![])
                .unwrap(),
            JValue::Int(0)
        );
        vm.invoke_virtual_args(service, "shutdown", "()V", vec![])
            .unwrap();
        assert_eq!(
            vm.invoke_virtual_args(service, "isTerminated", "()Z", vec![])
                .unwrap(),
            JValue::Int(1)
        );
        assert!(vm
            .invoke_virtual_args(service, "execute", "(Ljava/lang/Runnable;)V", vec![client])
            .is_err());
        assert_eq!(
            dispatcher_max_requests(vm, &[dispatcher]).unwrap(),
            JValue::Int(64)
        );
        dispatcher_set_max_requests(vm, &[dispatcher, JValue::Int(12)]).unwrap();
        let copy_builder = okhttp_client_new_builder(vm, &[client]).unwrap();
        let copy = okhttp_builder_build(vm, &[copy_builder]).unwrap();
        assert_eq!(okhttp_client_dispatcher(vm, &[copy]).unwrap(), dispatcher);
        assert_eq!(
            dispatcher_max_requests(vm, &[dispatcher]).unwrap(),
            JValue::Int(12)
        );
        let replacement = alloc(vm, "Lokhttp3/Dispatcher;", default_dispatcher()).unwrap();
        let other = vm
            .invoke_virtual_args(replacement, "executorService", signature, vec![])
            .unwrap();
        assert_ne!(other, service);
        assert_eq!(
            vm.invoke_virtual_args(other, "isShutdown", "()Z", vec![])
                .unwrap(),
            JValue::Int(0)
        );
        okhttp_builder_dispatcher(vm, &[copy_builder, replacement]).unwrap();
        let replaced = okhttp_builder_build(vm, &[copy_builder]).unwrap();
        assert_eq!(
            okhttp_client_dispatcher(vm, &[replaced]).unwrap(),
            replacement
        );
        assert_eq!(okhttp_client_dispatcher(vm, &[client]).unwrap(), dispatcher);
    });
}

#[test]
fn client_dns_returns_the_default_and_preserves_a_builder_override() {
    with_vm(|vm| {
        let class = vm.ensure_class_by_desc("Lokhttp3/OkHttpClient;").unwrap();
        let client = JValue::Obj(vm.alloc_instance(class).unwrap());
        okhttp_client_init(vm, &[client]).unwrap();
        let default = okhttp_client_dns(vm, &[client]).unwrap();
        assert!(!default.is_null_ref());

        let builder = okhttp_client_new_builder(vm, &[client]).unwrap();
        let copy = okhttp_builder_build(vm, &[builder]).unwrap();
        assert_eq!(okhttp_client_dns(vm, &[copy]).unwrap(), default);

        let custom = alloc(vm, "Lokhttp3/Dns;", Native::Opaque).unwrap();
        okhttp_builder_dns(vm, &[builder, custom]).unwrap();
        let configured = okhttp_builder_build(vm, &[builder]).unwrap();
        assert_eq!(okhttp_client_dns(vm, &[configured]).unwrap(), custom);
        assert_eq!(okhttp_client_dns(vm, &[client]).unwrap(), default);
    });
}

#[test]
fn explicit_connection_pool_is_retained_when_cloning_a_client() {
    with_vm(|vm| {
        let builder = alloc(
            vm,
            "Lokhttp3/OkHttpClient$Builder;",
            Native::OkHttpBuilder(OkHttpConfig::default()),
        )
        .unwrap();
        let pool = alloc(vm, "Lokhttp3/ConnectionPool;", Native::Opaque).unwrap();
        assert_eq!(builder_pool(vm, &[builder, pool]).unwrap(), builder);
        let client = okhttp_builder_build(vm, &[builder]).unwrap();
        let copy = okhttp_client_new_builder(vm, &[client]).unwrap();
        let second = okhttp_builder_build(vm, &[copy]).unwrap();
        assert_eq!(client_pool(vm, &[second]).unwrap(), pool);
        assert!(builder_pool(vm, &[builder, JValue::Null]).is_err());
    });
}

#[test]
fn builder_accepts_explicitly_disabled_proxy_and_origin_authentication() {
    with_vm(|vm| {
        let none =
            crate::vm::native::test_support::singleton(vm, "Lokhttp3/Authenticator;", "NONE");
        let builder = opaque_object(vm, "Lokhttp3/OkHttpClient$Builder;").unwrap();
        vm.invoke_virtual(builder, "<init>", "()V").unwrap();
        for method in ["proxyAuthenticator", "authenticator"] {
            assert_eq!(
                vm.invoke_virtual_args(
                    builder,
                    method,
                    "(Lokhttp3/Authenticator;)Lokhttp3/OkHttpClient$Builder;",
                    vec![none]
                )
                .unwrap(),
                builder
            );
        }
    })
}

#[test]
fn endpoint_pool_eviction_is_shared_only_by_copies() {
    with_vm(|vm| {
        let b = okhttp_client_new_builder(vm, &[]).unwrap();
        let one = okhttp_builder_build(vm, &[b]).unwrap();
        let copy = okhttp_client_new_builder(vm, &[one]).unwrap();
        let two = okhttp_builder_build(vm, &[copy]).unwrap();
        let pool = client_pool(vm, &[one]).unwrap();
        inv_virt(vm, pool, "evictAll", "()V", &[]).unwrap();
        assert_eq!(pool, client_pool(vm, &[two]).unwrap());
        let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let log = seen.clone();
        vm.http = Some(std::rc::Rc::new(move |req| {
            log.borrow_mut().push(req.pool_epoch);
            Ok(crate::vm::native::http::HttpResp::ok("ok"))
        }));
        let other = okhttp_client_new_builder(vm, &[]).unwrap();
        let other = okhttp_builder_build(vm, &[other]).unwrap();
        for (index, client) in [one, two, other, two].into_iter().enumerate() {
            if index == 3 {
                inv_virt(vm, pool, "evictAll", "()V", &[]).unwrap();
            }
            let req = request_of(vm, "https://media.example/", "GET");
            let call = okhttp_client_new_call(vm, &[client, req]).unwrap();
            okhttp_call_execute(vm, &[call]).unwrap();
        }
        let epochs = seen.borrow();
        assert_ne!(epochs[0], 0);
        assert_eq!(epochs[0], epochs[1]);
        assert_eq!(epochs[2], 0);
        assert_ne!(epochs[1], epochs[3]);
    });
}
#[test]
fn endpoint_dns_system_is_shared_and_returns_typed_addresses() {
    with_vm(|vm| {
        let b = okhttp_client_new_builder(vm, &[]).unwrap();
        let client = okhttp_builder_build(vm, &[b]).unwrap();
        let dns = crate::vm::native::test_support::singleton(vm, "Lokhttp3/Dns;", "SYSTEM");
        assert_eq!(okhttp_client_dns(vm, &[client]).unwrap(), dns);
        let host = s(vm, "127.0.0.1");
        let list = inv_virt(
            vm,
            dns,
            "lookup",
            "(Ljava/lang/String;)Ljava/util/List;",
            &[host],
        )
        .unwrap();
        assert!(matches!(payload(vm,list),Some(Native::List(items)) if items.len()==1));
    });
}

#[test]
fn proxy_selector_snapshots_default_and_retains_explicit_builder_state() {
    with_vm(|vm| {
        let builder = okhttp_client_new_builder(vm, &[]).unwrap();
        let get = |vm: &mut Vm, client| {
            inv_virt(
                vm,
                client,
                "proxySelector",
                "()Ljava/net/ProxySelector;",
                &[],
            )
            .unwrap()
        };
        let set = |vm: &mut Vm, b, value| {
            inv_virt(
                vm,
                b,
                "proxySelector",
                "(Ljava/net/ProxySelector;)Lokhttp3/OkHttpClient$Builder;",
                &[value],
            )
        };
        let selector = "Ljava/net/ProxySelector;";
        let first = okhttp_builder_build(vm, &[builder]).unwrap();
        let fallback = get(vm, first);
        let uri = alloc(vm, "Ljava/net/URI;", Native::Opaque).unwrap();
        let routes = inv_virt(
            vm,
            fallback,
            "select",
            "(Ljava/net/URI;)Ljava/util/List;",
            &[uri],
        )
        .unwrap();
        let route = inv_virt(
            vm,
            routes,
            "get",
            "(I)Ljava/lang/Object;",
            &[JValue::Int(0)],
        )
        .unwrap();
        let proxy = vm.intern("Ljava/net/Proxy;");
        let key = vm.intern("NO_PROXY");
        assert_eq!(
            route,
            vm.static_field_get(crate::vm::FieldRef {
                class_desc: proxy,
                name: key,
                ty: proxy
            })
            .unwrap()
        );
        let default = alloc(vm, selector, Native::Opaque).unwrap();
        vm.invoke_static(
            selector,
            "setDefault",
            "(Ljava/net/ProxySelector;)V",
            vec![default],
        )
        .unwrap();
        let initial = okhttp_builder_build(vm, &[builder]).unwrap();
        let direct = alloc(vm, "Lokhttp3/OkHttpClient;", Native::Opaque).unwrap();
        okhttp_client_init(vm, &[direct]).unwrap();
        assert_eq!(get(vm, direct), default);
        vm.invoke_static(
            selector,
            "setDefault",
            "(Ljava/net/ProxySelector;)V",
            vec![JValue::Null],
        )
        .unwrap();
        assert_eq!(get(vm, initial), default);
        let explicit = alloc(vm, selector, Native::Opaque).unwrap();
        assert!(set(vm, builder, JValue::Null).is_err());
        assert_eq!(set(vm, builder, explicit).unwrap(), builder);
        vm.gc(&[builder.as_obj(), initial.as_obj()]);
        assert!(vm.arena.get(explicit.as_obj()).is_some());
        let copy = okhttp_builder_build(vm, &[builder]).unwrap();
        let next = okhttp_client_new_builder(vm, &[copy]).unwrap();
        let clone = okhttp_builder_build(vm, &[next]).unwrap();
        inv_virt(
            vm,
            next,
            "proxy",
            "(Ljava/net/Proxy;)Lokhttp3/OkHttpClient$Builder;",
            &[route],
        )
        .unwrap();
        let fixed = okhttp_builder_build(vm, &[next]).unwrap();
        assert_eq!(get(vm, fixed), fallback);
        vm.gc(&[clone.as_obj(), initial.as_obj()]);
        assert!(vm.arena.get(explicit.as_obj()).is_some());
        assert!(vm.arena.get(default.as_obj()).is_some());
        assert_eq!(get(vm, clone), explicit);
        assert_eq!(get(vm, initial), default);
    });
}

#[test]
#[cfg(feature = "java")]
fn client_identity_follows_client_copies_not_sibling_requests_or_cleartext() {
    with_vm(|vm| {
        let factory = crate::vm::native::java::test_client_factory(vm);
        let identity = crate::vm::native::java::client_identity(vm, factory).unwrap();
        assert!(identity.len() >= 2);
        let manager = opaque_object(vm, "Ljavax/net/ssl/X509TrustManager;").unwrap();
        let builder = okhttp_client_new_builder(vm, &[]).unwrap();
        let sibling = okhttp_builder_build(vm, &[builder]).unwrap();
        let signature = "(Ljavax/net/ssl/SSLSocketFactory;Ljavax/net/ssl/X509TrustManager;)Lokhttp3/OkHttpClient$Builder;";
        assert_eq!(
            inv_virt(vm, builder, "sslSocketFactory", signature, &[factory, manager]).unwrap(),
            builder
        );
        let client = okhttp_builder_build(vm, &[builder]).unwrap();
        let copy = okhttp_client_new_builder(vm, &[client]).unwrap();
        vm.gc(&[sibling.as_obj(), copy.as_obj()]);
        let copy = okhttp_builder_build(vm, &[copy]).unwrap();
        let count = std::rc::Rc::new(std::cell::Cell::new(0));
        let calls = count.clone();
        vm.http = Some(std::rc::Rc::new(move |req| {
            assert_eq!(req.url, "https://media.example/");
            if calls.get() == 0 {
                assert!(req.client_identity == identity);
                assert!(!format!("{req:?}").contains(&format!("{identity:?}")));
            } else {
                assert!(req.client_identity.is_empty());
            }
            calls.set(calls.get() + 1);
            Ok(crate::vm::native::http::HttpResp::ok("ok"))
        }));
        for client in [copy, sibling] {
            let req = request_of(vm, "https://media.example/", "GET");
            let call = okhttp_client_new_call(vm, &[client, req]).unwrap();
            okhttp_call_execute(vm, &[call]).unwrap();
        }
        let clear = request_of(vm, "http://media.example/", "GET");
        let call = okhttp_client_new_call(vm, &[copy, clear]).unwrap();
        assert!(okhttp_call_execute(vm, &[call]).is_err());
        assert_eq!(count.get(), 2);
    });
}
