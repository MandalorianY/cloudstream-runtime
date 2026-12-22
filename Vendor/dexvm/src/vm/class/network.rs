//! OkHttp and its builders and supporting classes.

use super::*;

pub(super) const HTTP: &[ShimDef] = shim_classes! {
    feature = "okhttp" => {
        // okhttp host shims
        shim!(class "Lokhttp3/internal/proxy/NullProxySelector;" extends "Ljava/net/ProxySelector;" flags (ACC_FINAL) statics {
            "INSTANCE" => Opaque();
        }),
        shim!(interface "Lokhttp3/Interceptor;"),
        shim!(interface "Lokhttp3/Interceptor$Chain;"),
        shim!(class "Lokhttp3/OkHttpClient;" implements ["Ljava/io/Closeable;", "Ljava/lang/Cloneable;"]),
        shim!(class "Lokhttp3/ConnectionPool;" flags (ACC_FINAL)),
        shim!(class "Lokhttp3/OkHttpClient$Builder;"),
        shim!(class "Lokhttp3/CompressionInterceptor;" extends "Lokhttp3/Interceptor;"),
        shim!(
            "Lokhttp3/CompressionInterceptor$DecompressionAlgorithm;",
            None,
            &[],
            0
        ),
        shim!(class "Lokhttp3/brotli/BrotliInterceptor;" extends "Lokhttp3/Interceptor;"),
        shim!(class "Lokhttp3/brotli/Brotli;" statics {
            "INSTANCE" => Opaque();
        }),
        shim!(class "Lokhttp3/Gzip;" statics {
            "INSTANCE" => Opaque();
        }),
        shim!(class "Lokhttp3/zstd/Zstd;" statics {
            "INSTANCE" => Opaque();
        }),
        shim!(class "Lokhttp3/FormBody;" extends "Lokhttp3/RequestBody;"),
        shim!(class "Lokio/Okio;"),
        shim!(interface "Lokio/Source;" extends ["Ljava/io/Closeable;"]),
        shim!(interface "Lokio/BufferedSource;" extends ["Lokio/Source;", "Ljava/io/Closeable;"]),
        shim!(interface "Lokio/Sink;" extends ["Ljava/io/Closeable;", "Ljava/io/Flushable;"]),
        shim!(interface "Lokio/BufferedSink;" extends ["Lokio/Sink;"]),
        shim!(class "Lokio/Buffer;" implements ["Lokio/BufferedSource;", "Lokio/BufferedSink;", "Ljava/io/Closeable;"]),
        shim!(class "Lokio/ByteString;" statics {
            "Companion": "Lokio/ByteString$Companion;" => Opaque();
        }),
        shim!(class "Lokio/Options;" implements ["Ljava/util/List;"] statics {
            "Companion": "Lokio/Options$Companion;" => Opaque();
        }),
        shim!(class "Lokio/ByteStreams;"),
        shim!(class "Lokio/ByteStreamsKt;"),
        shim!(class "Lokhttp3/FormBody$Builder;"),
        shim!("Lokhttp3/Protocol;", Some("Ljava/lang/Enum;"), &[], 0, [
            sdef!("HTTP_1_0", "Lokhttp3/Protocol;", ShimValue::Lazy(|vm| {
                let class = vm.ensure_class_by_desc("Lokhttp3/Protocol;").expect("registered Protocol");
                JValue::Obj(vm.alloc_with_payload(class, Some(crate::vm::object::Native::Enum { name: "HTTP_1_0".into(), ordinal: 0 })))
            })),
            sdef!("HTTP_1_1", "Lokhttp3/Protocol;", ShimValue::Lazy(|vm| {
                let class = vm.ensure_class_by_desc("Lokhttp3/Protocol;").expect("registered Protocol");
                JValue::Obj(vm.alloc_with_payload(class, Some(crate::vm::object::Native::Enum { name: "HTTP_1_1".into(), ordinal: 1 })))
            })),
            sdef!("SPDY_3", "Lokhttp3/Protocol;", ShimValue::Lazy(|vm| {
                let class = vm.ensure_class_by_desc("Lokhttp3/Protocol;").expect("registered Protocol");
                JValue::Obj(vm.alloc_with_payload(class, Some(crate::vm::object::Native::Enum { name: "SPDY_3".into(), ordinal: 2 })))
            })),
            sdef!("HTTP_2", "Lokhttp3/Protocol;", ShimValue::Lazy(|vm| {
                let class = vm.ensure_class_by_desc("Lokhttp3/Protocol;").expect("registered Protocol");
                JValue::Obj(vm.alloc_with_payload(class, Some(crate::vm::object::Native::Enum { name: "HTTP_2".into(), ordinal: 3 })))
            })),
            sdef!("H2_PRIOR_KNOWLEDGE", "Lokhttp3/Protocol;", ShimValue::Lazy(|vm| {
                let class = vm.ensure_class_by_desc("Lokhttp3/Protocol;").expect("registered Protocol");
                JValue::Obj(vm.alloc_with_payload(class, Some(crate::vm::object::Native::Enum { name: "H2_PRIOR_KNOWLEDGE".into(), ordinal: 4 })))
            })),
            sdef!("QUIC", "Lokhttp3/Protocol;", ShimValue::Lazy(|vm| {
                let class = vm.ensure_class_by_desc("Lokhttp3/Protocol;").expect("registered Protocol");
                JValue::Obj(vm.alloc_with_payload(class, Some(crate::vm::object::Native::Enum { name: "QUIC".into(), ordinal: 5 })))
            }))
        ]),
        shim!(class "Lokhttp3/HttpUrl;" statics {
            "Companion": "Lokhttp3/HttpUrl$Companion;" => Opaque();
        }),
        shim!(class "Lokhttp3/HttpUrl$Companion;"),
        shim!(class "Lokhttp3/HttpUrl$Builder;"),
        shim!(class "Lokhttp3/MediaType;" statics {
            "Companion": "Lokhttp3/MediaType$Companion;" => Opaque();
        }),
        shim!(class "Lokhttp3/MediaType$Companion;"),
        shim!(interface "Lokhttp3/Callback;"),
        shim!(class "Lokhttp3/Headers;" implements ["Ljava/lang/Iterable;"] statics {
            "Companion": "Lokhttp3/Headers$Companion;" => Opaque();
        }),
        shim!(class "Lokhttp3/RequestBody;" statics {
            "Companion": "Lokhttp3/RequestBody$Companion;" => Opaque();
        }),
        shim!(class "Lokhttp3/RequestBody$Companion;"),
        shim!(class "Lokhttp3/CacheControl;" statics {
            "FORCE_NETWORK" => Lazy(native::lazy_cache_control_force_network);
            "FORCE_CACHE" => Lazy(native::lazy_cache_control_force_cache);
        }),
        shim!(class "Lokhttp3/Request$Builder;"),
        shim!(class "Lokhttp3/Request;"),
        shim!(class "Lokhttp3/Call;"),
        shim!(class "Lokhttp3/Response;" implements ["Ljava/io/Closeable;"] fields { guestBody: "Lokhttp3/ResponseBody;"; }),
        shim!(class "Lokhttp3/ResponseBody;" implements ["Ljava/io/Closeable;"] statics {
            "Companion": "Lokhttp3/ResponseBody$Companion;" => Opaque();
        } fields { guestBodyState: int; }),
    }
};

pub(super) const HTTP_BUILDERS: &[ShimDef] = shim_classes! {
    feature = "okhttp" => {
        // audit gap shim classes (okhttp)
        shim!(class "Lokhttp3/Cache;"),
        shim!(class "Lokhttp3/Cookie;" statics {
            "Companion": "Lokhttp3/Cookie$Companion;" => Opaque();
        }),
        shim!(class "Lokhttp3/Cookie$Companion;"),
        shim!(class "Lokhttp3/Cookie$Builder;"),
        shim!(
            "Lokhttp3/CookieJar;",
            None,
            &[],
            ACC_INTERFACE | ACC_ABSTRACT,
            [sdef!("NO_COOKIES", "Lokhttp3/CookieJar;", ShimValue::Lazy(|vm| native::opaque_inst(vm, "Lokhttp3/CookieJar;")))]
        ),
        shim!(class "Lokhttp3/Authenticator;" flags (ACC_PUBLIC | ACC_INTERFACE | ACC_ABSTRACT) statics {
            "NONE" => Opaque();
        }),
        shim!(class "Lokhttp3/Credentials;"),
        shim!(class "Lokhttp3/WebSocket;" flags (ACC_PUBLIC | ACC_INTERFACE | ACC_ABSTRACT)),
        shim!(class "Lokhttp3/WebSocketListener;" flags (ACC_PUBLIC | ACC_ABSTRACT)),
        shim!(class "Ldexvm/internal/HostWebSocket;" implements ["Lokhttp3/WebSocket;", "Ljava/lang/Runnable;"] flags (ACC_FINAL)),
        shim!(class "Lokhttp3/Dispatcher;"),
        shim!("Lokhttp3/Dns;", None, &[], ACC_INTERFACE | ACC_ABSTRACT, [
            sdef!("SYSTEM", "Lokhttp3/Dns;", ShimValue::Lazy(|vm| native::opaque_inst(vm, "Lokhttp3/Dns;")))
        ]),
        shim!(class "Lokhttp3/Headers$Companion;"),
        shim!(class "Lokhttp3/MultipartBody$Builder;"),
        shim!(class "Lokhttp3/MultipartBody;" extends "Lokhttp3/RequestBody;" flags (ACC_FINAL) statics {
            "FORM": "Lokhttp3/MediaType;" => Lazy(native::okhttp::multipart_form_type);
        }),
        shim!(class "Lokhttp3/ResponseBody$Companion;"),
        shim!(class "Lokhttp3/internal/_UtilCommonKt;"),
        // audit gap shim classes (okio)
        shim!(class "Lokio/ByteString$Companion;"),
        shim!(class "Lokio/ForwardingSource;"),
        shim!(class "Lokio/InflaterSource;"),
        shim!(class "Lokio/CipherSource;"),
    }
};
