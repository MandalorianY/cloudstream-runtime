//! Client and builder configuration, dispatcher, DNS and connection pools.

use super::*;

pub(super) fn okhttp_client_new_builder(vm: &mut Vm, args: &[JValue]) -> R {
    // A copy must share even a lazily materialized default pool.
    if let Some(client) = args
        .first()
        .filter(|v| matches!(payload(vm, **v), Some(Native::OkHttpClient(_))))
    {
        client_pool(vm, &[*client])?;
    }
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
    let mut config = OkHttpConfig::default();
    snapshot_selector(vm, &mut config)?;
    vm.arena.objects[id as usize].native = Some(Native::OkHttpClient(config));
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
    snapshot_selector(vm, &mut config)?;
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
    let id = receiver_id(vm, args)?;
    vm.arena.objects[id as usize].native = Some(Native::GuestPool(0));
    Ok(JValue::Null)
}

pub(super) fn evict_all(vm: &mut Vm, args: &[JValue]) -> R {
    // One id per eviction, never a guest-defined header or a global pool
    // flush. In-flight requests keep the transport they were submitted on.
    use std::sync::atomic::{AtomicU32, Ordering};
    static NEXT: AtomicU32 = AtomicU32::new(1);
    let Ok(epoch) = NEXT.try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
    else {
        return Err(ioe(vm, "connection pool generation exhausted"));
    };
    require_payload!(mut vm,args[0]=>Native::GuestPool(current));
    *current = epoch;
    Ok(JValue::Null)
}

// Only retain the guest factory; the host always owns server trust.
pub(super) fn builder_tls_factory(vm: &mut Vm, args: &[JValue]) -> R {
    let JValue::Obj(factory) = args[1] else {
        return Err(npe(vm));
    };
    if args[2].is_null_ref() {
        return Err(npe(vm));
    }
    require_payload!(mut vm, args[0] => Native::OkHttpBuilder(config));
    config.tls_factory = std::num::NonZeroU32::new(factory + 1);
    Ok(args[0])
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
    let pool = alloc(vm, "Lokhttp3/ConnectionPool;", Native::GuestPool(0))?;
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
    config.dns = proxy::reference(args[1]);
    Ok(args[0])
}

pub(super) fn okhttp_client_dns(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::OkHttpClient(config));
    if config.dns.is_some() {
        return Ok(proxy::value(config.dns));
    }
    let dns = singleton(vm, "Lokhttp3/Dns;", "SYSTEM")?;
    require_payload!(mut vm, args[0] => Native::OkHttpClient(config));
    config.dns = proxy::reference(dns);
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

pub(super) fn builder_selector(vm: &mut Vm, args: &[JValue]) -> R {
    if args[1].is_null_ref() {
        return Err(npe(vm));
    }
    let base = vm
        .ensure_class_by_desc("Ljava/net/ProxySelector;")
        .map_err(nat_fatal)?;
    if !matches!(args[1], JValue::Obj(id) if vm.is_assignable(obj_class(vm,id),base).map_err(nat_fatal)?)
    {
        return Err(iae(vm, "invalid proxy selector"));
    }
    require_payload!(mut vm, args[0] => Native::OkHttpBuilder(config));
    config.proxy_selector = proxy::reference(args[1]);
    Ok(args[0])
}

fn singleton(vm: &mut Vm, class: &str, name: &str) -> R {
    let ty = vm.intern(class);
    let name = vm.intern(name);
    vm.static_field_get(crate::vm::FieldRef {
        class_desc: ty,
        name,
        ty,
    })
    .map_err(nat_fatal)
}

// Snapshot guest configuration at build time. An explicit proxy always wins;
// VM-local selector objects cannot change the host broker's routing policy.
fn snapshot_selector(vm: &mut Vm, config: &mut OkHttpConfig) -> Result<(), NatErr> {
    if config.proxy.is_none() {
        if config.proxy_selector.is_some() {
            return Ok(());
        }
        let default = vm
            .invoke_static(
                "Ljava/net/ProxySelector;",
                "getDefault",
                "()Ljava/net/ProxySelector;",
                vec![],
            )
            .map_err(nat_fatal)?;
        if !default.is_null_ref() {
            config.proxy_selector = proxy::reference(default);
            return Ok(());
        }
    }
    let fallback = singleton(vm, "Lokhttp3/internal/proxy/NullProxySelector;", "INSTANCE")?;
    config.proxy_selector = proxy::reference(fallback);
    Ok(())
}

pub(super) fn direct_routes(vm: &mut Vm, args: &[JValue]) -> R {
    if args[1].is_null_ref() {
        return Err(iae(vm, "uri must not be null"));
    }
    let direct = singleton(vm, "Ljava/net/Proxy;", "NO_PROXY")?;
    list_alloc(vm, vec![direct])
}
