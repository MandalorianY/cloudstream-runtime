//! Client and builder configuration, dispatcher, DNS and connection pools.

use super::*;

pub(super) fn okhttp_client_new_builder(vm: &mut Vm, args: &[JValue]) -> R {
    let config = match args.first().and_then(|client| payload(vm, *client)) {
        Some(Native::OkHttpClient(config)) => config.clone(),
        _ => OkHttpConfig::default(),
    };
    alloc(
        vm,
        "Lokhttp3/OkHttpClient$Builder;",
        Native::OkHttpBuilder(config),
    )
}

pub(super) fn okhttp_client_init(vm: &mut Vm, args: &[JValue]) -> R {
    let JValue::Obj(id) = args[0] else {
        return Err(npe(vm));
    };
    vm.arena.objects[id as usize].native = Some(Native::OkHttpClient(OkHttpConfig::default()));
    Ok(JValue::Null)
}

pub(super) fn okhttp_builder_init(vm: &mut Vm, args: &[JValue]) -> R {
    let JValue::Obj(id) = args[0] else {
        return Err(npe(vm));
    };
    vm.arena.objects[id as usize].native = Some(Native::OkHttpBuilder(OkHttpConfig::default()));
    Ok(JValue::Null)
}

pub(super) fn okhttp_builder_follow_redirects(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::OkHttpBuilder(config));
    config.follow_redirects = matches!(args[1], JValue::Int(value) if value != 0);
    Ok(args[0])
}

pub(super) fn okhttp_builder_add_interceptor(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::OkHttpBuilder(OkHttpConfig { interceptors, .. }));
    interceptors.push(args[1]);
    Ok(args[0])
}

pub(super) fn okhttp_builder_add_network_interceptor(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::OkHttpBuilder(OkHttpConfig { network_interceptors, .. }));
    network_interceptors.push(args[1]);
    Ok(args[0])
}

pub(super) fn okhttp_builder_interceptors(vm: &mut Vm, args: &[JValue]) -> R {
    let items = require_payload!(vm, args[0] => Native::OkHttpBuilder(config) => config.interceptors.clone());
    list_alloc(vm, items)
}

pub(super) fn okhttp_builder_network_interceptors(vm: &mut Vm, args: &[JValue]) -> R {
    let items = require_payload!(vm, args[0] => Native::OkHttpBuilder(config) =>
        config.network_interceptors.clone());
    list_alloc(vm, items)
}

pub(super) fn okhttp_builder_build(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::OkHttpBuilder(config));
    let mut config = config.clone();
    if config.dispatcher.is_null_ref() {
        config.dispatcher = alloc(vm, "Lokhttp3/Dispatcher;", default_dispatcher())?;
        require_payload!(mut vm, args[0] => Native::OkHttpBuilder(builder));
        builder.dispatcher = config.dispatcher;
    }
    alloc(vm, "Lokhttp3/OkHttpClient;", Native::OkHttpClient(config))
}

// The host owns transport reuse. Keep the guest pool identity across newBuilder().
pub(super) fn pool_init(vm: &mut Vm, args: &[JValue]) -> R {
    if args.len() > 1 {
        if args[3].is_null_ref() {
            return Err(npe(vm));
        }
        if args[2].as_long() <= 0 {
            return Err(iae(vm, "keepAliveDuration must be positive"));
        }
    }
    Ok(JValue::Null)
}

pub(super) fn builder_pool(vm: &mut Vm, args: &[JValue]) -> R {
    if args[1].is_null_ref() {
        return Err(npe(vm));
    }
    require_payload!(mut vm, args[0] => Native::OkHttpBuilder(config));
    config.connection_pool = std::num::NonZeroU32::new(args[1].as_obj() + 1);
    Ok(args[0])
}

pub(super) fn client_pool(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::OkHttpClient(config));
    if let Some(pool) = config.connection_pool {
        return Ok(JValue::Obj(pool.get() - 1));
    }
    let pool = opaque_object(vm, "Lokhttp3/ConnectionPool;")?;
    require_payload!(mut vm, args[0] => Native::OkHttpClient(config));
    config.connection_pool = std::num::NonZeroU32::new(pool.as_obj() + 1);
    Ok(pool)
}

pub(super) fn okhttp_builder_dispatcher(vm: &mut Vm, args: &[JValue]) -> R {
    if args[1].is_null_ref() {
        return Err(npe(vm));
    }
    require_payload!(mut vm, args[0] => Native::OkHttpBuilder(config));
    config.dispatcher = args[1];
    Ok(args[0])
}

pub(super) fn okhttp_client_dispatcher(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::OkHttpClient(config));
    Ok(config.dispatcher)
}

pub(super) fn okhttp_builder_dns(vm: &mut Vm, args: &[JValue]) -> R {
    if args[1].is_null_ref() {
        return Err(npe(vm));
    }
    require_payload!(mut vm, args[0] => Native::OkHttpBuilder(config));
    config.dns = args[1];
    Ok(args[0])
}

pub(super) fn okhttp_client_dns(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::OkHttpClient(config));
    if !config.dns.is_null_ref() {
        return Ok(config.dns);
    }
    let dns = opaque_object(vm, "Lokhttp3/Dns;")?;
    require_payload!(mut vm, args[0] => Native::OkHttpClient(config));
    config.dns = dns;
    Ok(dns)
}

pub(super) fn cache_init(vm: &mut Vm, args: &[JValue]) -> R {
    let this = receiver_id(vm, args)?;
    vm.arena.objects[this as usize].native = Some(Native::Cache { closed: false });
    warn!("Lokhttp3/Cache: on-disk response caching is not implemented");
    Ok(JValue::Null)
}

pub(super) fn default_dispatcher() -> Native {
    Native::Dispatcher {
        executor: JValue::Null,
        max_requests: 64,
        max_requests_per_host: 5,
    }
}

pub(super) fn dispatcher_executor(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Dispatcher { executor, .. });
    if !executor.is_null_ref() {
        return Ok(*executor);
    }
    let service = vm
        .invoke_static(
            "Ljava/util/concurrent/Executors;",
            "newCachedThreadPool",
            "()Ljava/util/concurrent/ExecutorService;",
            vec![],
        )
        .map_err(nat_fatal)?;
    require_payload!(mut vm, args[0] => Native::Dispatcher { executor, .. });
    *executor = service;
    Ok(service)
}

pub(super) fn dispatcher_max_requests(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Dispatcher { max_requests, .. });
    Ok(JValue::Int(*max_requests))
}

pub(super) fn dispatcher_init(vm: &mut Vm, args: &[JValue]) -> R {
    initialize_receiver!(vm, args, default_dispatcher())
}

pub(super) fn dispatcher_set_max_requests(vm: &mut Vm, args: &[JValue]) -> R {
    let value = int_of(vm, args[1]);
    if value < 1 {
        return Err(iae(vm, "maximum requests must be positive"));
    }
    require_payload!(mut vm, args[0] => Native::Dispatcher { max_requests, .. });
    *max_requests = value;
    Ok(JValue::Null)
}

pub(super) fn dispatcher_set_max_requests_per_host(vm: &mut Vm, args: &[JValue]) -> R {
    let value = int_of(vm, args[1]);
    if value < 1 {
        return Err(iae(vm, "maximum requests must be positive"));
    }
    match payload_mut(vm, args[0]) {
        Some(Native::Dispatcher {
            max_requests_per_host,
            ..
        }) => *max_requests_per_host = value,
        _ => return Err(npe(vm)),
    }
    Ok(JValue::Null)
}
