//! Cache-control directives, parsing and builders.

use super::*;

/// `Request.cacheControl()` — parses the request's `Cache-Control` header
/// into a real CacheControl (max-age in seconds, -1 when absent).
pub(super) fn request_cache_control(vm: &mut Vm, args: &[JValue]) -> R {
    let headers =
        require_payload!(vm, args[0] => Native::Request { headers, .. } => headers.clone());
    let mut max_age = -1i64;
    let mut no_cache = false;
    for (k, v) in &headers {
        if k.eq_ignore_ascii_case("Cache-Control") {
            for part in v.split(',') {
                let part = part.trim();
                if part.eq_ignore_ascii_case("no-cache") || part.eq_ignore_ascii_case("no-store") {
                    no_cache = true;
                }
                if let Some(rest) = part.strip_prefix("max-age=") {
                    if let Ok(n) = rest.trim().parse::<i64>() {
                        max_age = n;
                    }
                }
            }
        }
    }
    alloc(
        vm,
        "Lokhttp3/CacheControl;",
        Native::CacheControl {
            max_age,
            no_cache,
            no_store: match payload(vm, args[0]) {
                Some(Native::CacheControlBuilder { no_store, .. }) => *no_store,
                _ => false,
            },
            max_stale: match payload(vm, args[0]) {
                Some(Native::CacheControlBuilder { max_stale, .. }) => *max_stale,
                _ => 0,
            },
        },
    )
}

pub(super) fn cache_control_no_cache(vm: &mut Vm, args: &[JValue]) -> R {
    let no_cache =
        require_payload!(vm, args[0] => Native::CacheControl { no_cache, .. } => *no_cache);
    Ok(JValue::Int(i32::from(no_cache)))
}

/// `CacheControl$Builder.<init>()` — fresh builder, max-age in seconds.
pub(super) fn cache_control_builder_init(vm: &mut Vm, args: &[JValue]) -> R {
    let state = Native::CacheControlBuilder {
        max_age: -1,
        no_cache: false,
        no_store: false,
        max_stale: -1,
    };
    if let Some(JValue::Obj(this)) = args.first().copied() {
        vm.arena.objects[this as usize].native = Some(state);
        Ok(JValue::Null)
    } else {
        alloc(vm, "Lokhttp3/CacheControl$Builder;", state)
    }
}

/// `CacheControl$Builder.maxAge-LRDsOJo(J)` — kotlin.time.Duration is the
/// inline long; the VM stores raw milliseconds, so translate to seconds.
pub(super) fn cache_control_builder_max_age_unit(vm: &mut Vm, args: &[JValue]) -> R {
    let value = int_of(vm, args[1]);
    if value < 0 {
        return Err(iae(vm, "maxAge < 0"));
    }
    let seconds = vm
        .invoke_virtual_args(
            args[2],
            "toSeconds",
            "(J)J",
            vec![JValue::Long(value as i64)],
        )
        .map_err(nat_fatal)?
        .as_long()
        .min(i32::MAX as i64);
    require_payload!(mut vm, args[0] => Native::CacheControlBuilder { max_age, .. });
    *max_age = seconds;
    Ok(args[0])
}

pub(super) fn cache_control_builder_max_age(vm: &mut Vm, args: &[JValue]) -> R {
    let millis = long_of(vm, args[1]);
    require_payload!(mut vm, args[0] => Native::CacheControlBuilder { max_age, .. });
    *max_age = millis / 1000;
    Ok(args[0])
}

/// `CacheControl$Builder.build()` — materialize the parsed CacheControl.
pub(super) fn cache_control_builder_build(vm: &mut Vm, args: &[JValue]) -> R {
    let max_age =
        require_payload!(vm, args[0] => Native::CacheControlBuilder { max_age, .. } => *max_age);
    alloc(
        vm,
        "Lokhttp3/CacheControl;",
        Native::CacheControl {
            max_age,
            no_cache: match payload(vm, args[0]) {
                Some(Native::CacheControlBuilder { no_cache, .. }) => *no_cache,
                _ => return Err(npe(vm)),
            },
            no_store: match payload(vm, args[0]) {
                Some(Native::CacheControlBuilder { no_store, .. }) => *no_store,
                _ => false,
            },
            max_stale: match payload(vm, args[0]) {
                Some(Native::CacheControlBuilder { max_stale, .. }) => *max_stale,
                _ => 0,
            },
        },
    )
}

pub(crate) fn lazy_cache_control_force_network(vm: &mut Vm) -> JValue {
    alloc(
        vm,
        "Lokhttp3/CacheControl;",
        Native::CacheControl {
            max_age: -1,
            no_cache: true,
            no_store: false,
            max_stale: -1,
        },
    )
    .expect("CacheControl alloc")
}

pub(crate) fn lazy_cache_control_force_cache(vm: &mut Vm) -> JValue {
    alloc(
        vm,
        "Lokhttp3/CacheControl;",
        Native::CacheControl {
            max_age: -1,
            no_cache: false,
            no_store: false,
            max_stale: i64::MAX,
        },
    )
    .expect("CacheControl alloc")
}

pub(super) fn cache_control_builder_no_cache(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::CacheControlBuilder { no_cache, .. });
    *no_cache = true;
    Ok(args[0])
}

pub(super) fn cache_control_builder_max_stale(vm: &mut Vm, args: &[JValue]) -> R {
    let value = long_of(vm, args[1]).max(0);
    require_payload!(mut vm, args[0] => Native::CacheControlBuilder { max_stale, .. });
    *max_stale = value;
    Ok(args[0])
}
