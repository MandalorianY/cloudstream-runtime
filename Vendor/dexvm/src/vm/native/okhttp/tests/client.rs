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
