//! Host shims for the OkHttp network stack used by extensions.
//! Requests use the injected host HTTP callback; clients and builders retain
//! interceptor lists and redirect policy across client copies.

pub(crate) const HEADERS: &str = "Lokhttp3/Headers;";
pub(crate) const RESPONSE: &str = "Lokhttp3/Response;";
pub(crate) const REQUEST: &str = "Lokhttp3/Request;";
pub(crate) const HTTP_URL: &str = "Lokhttp3/HttpUrl;";

use log::{debug, warn};

use super::http_cookie::{self as cookie, http_url_parts};
use super::java::{form_decode, form_encode};
use super::*;
use crate::vm::object::{OkHttpConfig, ResponseContent};

// The host transport does not perform guest proxy authentication. Opting
// out is supported, but never silently accept a custom challenge callback.
fn proxy_authenticator(vm: &mut Vm, a: &[JValue]) -> R {
    let owner = vm.intern("Lokhttp3/Authenticator;");
    let name = vm.intern("NONE");
    let none = vm.static_field_get(crate::vm::FieldRef {
        class_desc: owner, name, ty: owner,
    }).map_err(nat_fatal)?;
    if a[1].is_null_ref() {
        return Err(npe(vm));
    }
    if a[1] != none {
        return Err(uoe(vm, "custom proxy authentication is not supported"));
    }
    Ok(a[0])
}

mod multipart;
mod websocket;
pub(crate) use multipart::multipart_form_type;
pub(crate) use multipart::TABLE as MULTIPART_TABLE;

mod request_payload;
use request_payload::{request_body_bytes, request_parts};
mod requests;
use requests::*;
mod headers;
use headers::*;
mod cookies;
use cookies::*;
mod response;
mod guest_body;
pub(crate) use response::resp_body_bytes;
#[cfg(test)]
pub(crate) use response::response_body_companion_create_source;
use response::*;
mod url;
use url::*;
pub(crate) use url::{has_uri_scheme, http_resolve};
mod url_builder;
use url_builder::*;
mod client;
use client::*;
mod cache_control;
use cache_control::*;
pub(crate) use cache_control::{lazy_cache_control_force_cache, lazy_cache_control_force_network};
mod call;
use call::*;
mod body;
use body::*;

fn protocol_string(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Enum { ordinal, .. });
    let names = [
        "http/1.0",
        "http/1.1",
        "spdy/3.1",
        "h2",
        "h2_prior_knowledge",
        "quic",
    ];
    let Some(name) = names.get(*ordinal as usize) else {
        return Err(iae(vm, "invalid protocol"));
    };
    Ok(vm.alloc_string(name))
}

pub(crate) fn credentials_basic_default(vm: &mut Vm, args: &[JValue]) -> R {
    let (user, pass) = match (jstr(vm, args[1]), jstr(vm, args[2])) {
        (Ok(user), Ok(pass)) => (user, pass),
        _ => return Err(npe(vm)),
    };
    use base64::engine::general_purpose::STANDARD;
    use base64::Engine as _;
    let token = STANDARD.encode(format!("{user}:{pass}"));
    Ok(new_str(vm, &format!("Basic {token}")))
}

pub(crate) const OKHTTP_TABLE: &[NativeEntry] = binding_table! {
    ["Lokhttp3/OkHttpClient;"]
        instance "newWebSocket" "(Lokhttp3/Request;Lokhttp3/WebSocketListener;)Lokhttp3/WebSocket;" => rooted_native!(websocket::connect);
    [websocket::HOST] instance "run" "()V" => rooted_native!(websocket::run);
    ["Lokhttp3/WebSocket;"]
        instance "request" "()Lokhttp3/Request;" => websocket::request;
        instance "send" "(Ljava/lang/String;)Z" => rooted_native!(websocket::text);
        instance "send" "(Lokio/ByteString;)Z" => rooted_native!(websocket::binary);
        instance "close" "(ILjava/lang/String;)Z" => rooted_native!(websocket::close);
        instance "cancel" "()V" => rooted_native!(websocket::cancel);
    [websocket::LISTENER]
        instance "<init>" "()V" => websocket::default_callback;
        instance "onOpen" "(Lokhttp3/WebSocket;Lokhttp3/Response;)V" => websocket::default_callback;
        instance "onMessage" "(Lokhttp3/WebSocket;Ljava/lang/String;)V" => websocket::default_callback;
        instance "onMessage" "(Lokhttp3/WebSocket;Lokio/ByteString;)V" => websocket::default_callback;
        instance "onClosing" "(Lokhttp3/WebSocket;ILjava/lang/String;)V" => websocket::default_callback;
        instance "onClosed" "(Lokhttp3/WebSocket;ILjava/lang/String;)V" => websocket::default_callback;
        instance "onFailure" "(Lokhttp3/WebSocket;Ljava/lang/Throwable;Lokhttp3/Response;)V" => websocket::default_callback;
    ["Lokhttp3/OkHttpClient;"]
        #[cfg(feature = "okhttp")]
        instance "newCall" "(Lokhttp3/Request;)Lokhttp3/Call;" => okhttp_client_new_call;
    ["Lokhttp3/Call;"]
        instance "execute" "()Lokhttp3/Response;" => rooted_native!(okhttp_call_execute);
        instance "enqueue" "(Lokhttp3/Callback;)V" => rooted_native!(okhttp_call_enqueue);
    ["Lokhttp3/Request$Builder;"]
        instance "<init>" "()V" => request_builder_init;
        instance "url" "(Ljava/lang/String;)Lokhttp3/Request$Builder;" => request_builder_url;
        instance "method" "(Ljava/lang/String;Lokhttp3/RequestBody;)Lokhttp3/Request$Builder;" => request_builder_method;
        instance "header" "(Ljava/lang/String;Ljava/lang/String;)Lokhttp3/Request$Builder;" => request_builder_header;
        instance "addHeader" "(Ljava/lang/String;Ljava/lang/String;)Lokhttp3/Request$Builder;" => request_builder_add_header;
        instance "headers" "(Lokhttp3/Headers;)Lokhttp3/Request$Builder;" => request_builder_headers;
        instance "cacheControl" "(Lokhttp3/CacheControl;)Lokhttp3/Request$Builder;" => request_builder_cache_control;
        instance "tag" "(Ljava/lang/Class;)Lokhttp3/Request$Builder;" => return_first;
        instance "tag" "(Ljava/lang/Class;Ljava/lang/Object;)Lokhttp3/Request$Builder;" => return_first;
        instance "build" "()Lokhttp3/Request;" => request_builder_build;
    ["Lokhttp3/Request;"] instance "cacheControl" "()Lokhttp3/CacheControl;" => request_cache_control;
    ["Lokhttp3/CacheControl;"]
        instance "maxAgeSeconds" "()I" => |vm, args| {
            let max_age = require_payload!(vm, args[0] => Native::CacheControl { max_age, .. } => *max_age);
            Ok(JValue::Int(max_age as i32))
        };
        instance "noCache" "()Z" => cache_control_no_cache;
    ["Lokhttp3/CacheControl$Builder;"]
        instance "<init>" "()V" => cache_control_builder_init;
        instance "maxAge" "(ILjava/util/concurrent/TimeUnit;)Lokhttp3/CacheControl$Builder;" => cache_control_builder_max_age_unit;
        instance "maxAge-LRDsOJo" "(J)Lokhttp3/CacheControl$Builder;" => cache_control_builder_max_age;
        instance "build" "()Lokhttp3/CacheControl;" => cache_control_builder_build;
    ["Lokhttp3/Request;"]
        instance "newBuilder" "()Lokhttp3/Request$Builder;" => request_new_builder;
        instance "url" "()Lokhttp3/HttpUrl;" => request_url;
        instance "method" "()Ljava/lang/String;" => request_method;
        instance "header" "(Ljava/lang/String;)Ljava/lang/String;" => request_header;
        instance "tag" "(Ljava/lang/Class;)Ljava/lang/Object;" => return_void;
    ["Lokhttp3/Headers$Builder;"]
        instance "<init>" "()V" => headers_builder_init;
        instance "add" "(Ljava/lang/String;Ljava/lang/String;)Lokhttp3/Headers$Builder;" => headers_builder_add;
        instance "set" "(Ljava/lang/String;Ljava/lang/String;)Lokhttp3/Headers$Builder;" => headers_builder_set;
        instance "removeAll" "(Ljava/lang/String;)Lokhttp3/Headers$Builder;" =>
            |vm, args| edit_headers(vm, args, HeaderEdit::Remove, header_fields);
        instance "build" "()Lokhttp3/Headers;" => headers_builder_build;
    ["Lokhttp3/Headers;"]
        instance "newBuilder" "()Lokhttp3/Headers$Builder;" => headers_new_builder;
        instance "size" "()I" => headers_size;
        instance "get" "(Ljava/lang/String;)Ljava/lang/String;" => headers_get;
        instance "getDate" "(Ljava/lang/String;)Ljava/util/Date;" => headers_date;
        instance "values" "(Ljava/lang/String;)Ljava/util/List;" => headers_values;
        instance "toString" "()Ljava/lang/String;" => headers_to_string;
    ["Lokhttp3/Cookie$Companion;"] instance "parseAll" "(Lokhttp3/HttpUrl;Lokhttp3/Headers;)Ljava/util/List;" => cookie_parse_all;
    ["Lokhttp3/Cookie;"]
        static "parseAll" "(Lokhttp3/HttpUrl;Lokhttp3/Headers;)Ljava/util/List;" => cookie_parse_all;
        instance "domain" "()Ljava/lang/String;" => cookie_domain;
        instance "path" "()Ljava/lang/String;" => |vm, args| {
            require_payload!(vm, args[0] => Native::Cookie { scope, .. });
            let path = scope.as_ref().map_or("/", |scope| scope.path.as_str()).to_owned();
            Ok(vm.alloc_string(&path))
        };
    ["Lokhttp3/HttpUrl$Companion;"] instance "defaultPort" "(Ljava/lang/String;)I" => http_url_default_port;
    ["Lokhttp3/HttpUrl;"] static "defaultPort" "(Ljava/lang/String;)I" => http_url_default_port;
    ["Lokhttp3/Cookie$Companion;"] instance "parse" "(Lokhttp3/HttpUrl;Ljava/lang/String;)Lokhttp3/Cookie;" => cookie_companion_parse;
    ["Lokhttp3/Cookie;"] static "parse" "(Lokhttp3/HttpUrl;Ljava/lang/String;)Lokhttp3/Cookie;" => cookie_parse_static;
    ["Lokhttp3/Response;"]
        instance "code" "()I" => response_code;
        instance "message" "()Ljava/lang/String;" => response_message;
        instance "isSuccessful" "()Z" => response_is_successful;
        instance "headers" "()Lokhttp3/Headers;" => |vm, args| {
            require_payload!(vm, args[0] => Native::Response { headers, .. });
            alloc(vm, HEADERS, Native::Headers(headers.clone()))
        };
        instance "header" "(Ljava/lang/String;)Ljava/lang/String;" => response_header;
        static "header$default" "(Lokhttp3/Response;Ljava/lang/String;Ljava/lang/String;ILjava/lang/Object;)Ljava/lang/String;" => response_header;
        instance "body" "()Lokhttp3/ResponseBody;" => response_body;
        instance "request" "()Lokhttp3/Request;" => response_request;
        instance "close" "()V" => rooted_native!(response_close);
    ["Lokhttp3/ResponseBody;"]
        instance "<init>" "()V" => guest_body::init;
        instance "string" "()Ljava/lang/String;" => rooted_native!(response_body_string);
        instance "byteStream" "()Ljava/io/InputStream;" => rooted_native!(response_body_bytes_stream);
        instance "bytes" "()[B" => rooted_native!(response_body_bytes_arr);
        instance "contentLength" "()J" => response_body_len;
        instance "close" "()V" => rooted_native!(response_close);
        instance "source" "()Lokio/BufferedSource;" => okio_source_response_body;
    ["Lokhttp3/Interceptor$Chain;"]
        instance "request" "()Lokhttp3/Request;" => chain_request;
        instance "proceed" "(Lokhttp3/Request;)Lokhttp3/Response;" => rooted_native!(chain_proceed);
        instance "call" "()Lokhttp3/Call;" => chain_call;
    ["Lokhttp3/Call;"]
        instance "isCanceled" "()Z" => call_is_canceled;
        instance "cancel" "()V" => call_cancel;
        instance "timeout" "()Lokhttp3/Timeout;" => call_timeout;
    ["Lokhttp3/Timeout;"]
        instance "timeout" "(J)Lokhttp3/Timeout;" => timeout_timeout;
        instance "timeoutMillis" "()J" => timeout_timeout_millis;
    ["Lokhttp3/Response;"] instance "priorResponse" "()Lokhttp3/Response;" => response_prior_response;
    ["Lokhttp3/Interceptor$Chain;"] instance "connection" "()Lokhttp3/Connection;" => return_void;
    ["Lokhttp3/Response;"] instance "newBuilder" "()Lokhttp3/Response$Builder;" => response_new_builder;
    ["Lokhttp3/Response$Builder;"]
        instance "<init>" "()V" => response_builder_init;
        instance "body" "(Lokhttp3/ResponseBody;)Lokhttp3/Response$Builder;" => |vm, args| {
            require_payload!(mut vm, args[0] => Native::ResponseBuilder { body, .. });
            *body = Some(args[1]);
            Ok(args[0])
        };
        instance "addHeader" "(Ljava/lang/String;Ljava/lang/String;)Lokhttp3/Response$Builder;" =>
            |vm, args| edit_headers(vm, args, HeaderEdit::Append, response_fields);
        instance "header" "(Ljava/lang/String;Ljava/lang/String;)Lokhttp3/Response$Builder;" => response_builder_header;
        instance "code" "(I)Lokhttp3/Response$Builder;" => response_builder_code;
        instance "message" "(Ljava/lang/String;)Lokhttp3/Response$Builder;" => response_builder_message;
        instance "priorResponse" "(Lokhttp3/Response;)Lokhttp3/Response$Builder;" => response_builder_prior_response;
        instance "build" "()Lokhttp3/Response;" => response_builder_build;
    ["Lokhttp3/HttpUrl;"] instance "host" "()Ljava/lang/String;" => http_url_host;
    ["Lokhttp3/CompressionInterceptor;"]
        instance "<init>" "([Lokhttp3/CompressionInterceptor$DecompressionAlgorithm;)V" => return_void;
        instance "intercept" INTERCEPT_SIG => interceptor_pass_through;
    ["Lokhttp3/brotli/BrotliInterceptor;"] instance "intercept" INTERCEPT_SIG => interceptor_pass_through;
    ["Lokhttp3/HttpUrl;"]
        instance "scheme" "()Ljava/lang/String;" => http_url_scheme;
        instance "username" "()Ljava/lang/String;" => |vm, a| url_userinfo(vm, a[0], false);
        instance "password" "()Ljava/lang/String;" => |vm, a| url_userinfo(vm, a[0], true);
        instance "querySize" "()I" => |vm, a| url_query_at(vm, a, false);
        instance "queryParameterName" "(I)Ljava/lang/String;" => |vm, a| url_query_at(vm, a, false);
        instance "queryParameterValue" "(I)Ljava/lang/String;" => |vm, a| url_query_at(vm, a, true);
    ["Lokhttp3/Protocol;"] instance "toString" "()Ljava/lang/String;" => protocol_string;
    ["Lokhttp3/HttpUrl;"]
        instance "queryParameter" "(Ljava/lang/String;)Ljava/lang/String;" => http_url_query_parameter;
        instance "pathSegments" "()Ljava/util/List;" => http_url_path_segments;
        instance "encodedPath" "()Ljava/lang/String;" => http_url_encoded_path;
        instance "fragment" "()Ljava/lang/String;" => http_url_fragment;
        instance "port" "()I" => http_url_port;
        instance "toString" "()Ljava/lang/String;" => http_url_to_string;
    ["Lokhttp3/HttpUrl$Companion;"] instance "get" "(Ljava/lang/String;)Lokhttp3/HttpUrl;" => okhttp_http_url_parse;
    ["Lokhttp3/MediaType$Companion;"]
        instance "get" "(Ljava/lang/String;)Lokhttp3/MediaType;" => |vm, args| {
            let mt = jstr(vm, args[1])?;
            alloc(vm, "Lokhttp3/MediaType;", Native::Str(mt))
        };
    ["Lokhttp3/OkHttpClient;"] instance "<init>" "()V" => okhttp_client_init;
    ["Lokhttp3/ConnectionPool;"]
        instance "evictAll" "()V" => evict_all;
        instance "<init>" ["()V", "(IJLjava/util/concurrent/TimeUnit;)V"] => pool_init;
    ["Lokhttp3/OkHttpClient$Builder;"] instance "connectionPool" "(Lokhttp3/ConnectionPool;)Lokhttp3/OkHttpClient$Builder;" => builder_pool;
    ["Lokhttp3/OkHttpClient;"]
        instance "connectionPool" "()Lokhttp3/ConnectionPool;" => client_pool;
        instance "newBuilder" "()Lokhttp3/OkHttpClient$Builder;" => okhttp_client_new_builder;
    ["Lokhttp3/OkHttpClient$Builder;"]
        instance "<init>" "()V" => okhttp_builder_init;
        instance "addInterceptor" "(Lokhttp3/Interceptor;)Lokhttp3/OkHttpClient$Builder;" => okhttp_builder_add_interceptor;
        instance "addNetworkInterceptor" "(Lokhttp3/Interceptor;)Lokhttp3/OkHttpClient$Builder;" => okhttp_builder_add_network_interceptor;
        instance "interceptors" "()Ljava/util/List;" => okhttp_builder_interceptors;
        instance "networkInterceptors" "()Ljava/util/List;" => okhttp_builder_network_interceptors;
        instance "build" "()Lokhttp3/OkHttpClient;" => okhttp_builder_build;
    ["Lokhttp3/FormBody$Builder;"]
        instance "<init>" "(Ljava/nio/charset/Charset;ILkotlin/jvm/internal/DefaultConstructorMarker;)V" => okhttp_form_builder_init;
        instance "add" "(Ljava/lang/String;Ljava/lang/String;)Lokhttp3/FormBody$Builder;" => okhttp_form_builder_add;
        instance "build" "()Lokhttp3/FormBody;" => okhttp_form_builder_build;
    ["Lokhttp3/HttpUrl$Companion;"] instance "parse" "(Ljava/lang/String;)Lokhttp3/HttpUrl;" => okhttp_http_url_parse;
    ["Lokhttp3/HttpUrl;"] instance "newBuilder" "()Lokhttp3/HttpUrl$Builder;" => okhttp_http_url_new_builder;
    ["Lokhttp3/HttpUrl$Builder;"]
        instance "<init>" "()V" => http_url_builder_init;
        instance "addQueryParameter" "(Ljava/lang/String;Ljava/lang/String;)Lokhttp3/HttpUrl$Builder;" => okhttp_http_url_builder_add_query;
        instance "addPathSegment" "(Ljava/lang/String;)Lokhttp3/HttpUrl$Builder;" => okhttp_http_url_builder_add_path_segment;
        instance "addPathSegments" "(Ljava/lang/String;)Lokhttp3/HttpUrl$Builder;" => okhttp_http_url_builder_add_path_segments;
        instance "setPathSegment" "(ILjava/lang/String;)Lokhttp3/HttpUrl$Builder;" => okhttp_http_url_builder_set_path_segment;
        instance "fragment" "(Ljava/lang/String;)Lokhttp3/HttpUrl$Builder;" => okhttp_http_url_builder_fragment;
    ["Lokhttp3/RequestBody$Companion;"]
        instance "create" "(Lokhttp3/MediaType;Ljava/lang/String;)Lokhttp3/RequestBody;" =>
            |vm, args| request_body_create_string(vm, &[args[0], args[2], args[1]]);
        instance "create" "(Ljava/lang/String;Lokhttp3/MediaType;)Lokhttp3/RequestBody;" => request_body_create_string;
    ["Lokhttp3/Request$Builder;"]
        instance "post" "(Lokhttp3/RequestBody;)Lokhttp3/Request$Builder;" => |vm, a| set_request_method(vm, a[0], "POST".into(), Some(a[1]));
    ["Lokhttp3/HttpUrl$Builder;"]
        instance "addEncodedQueryParameter" "(Ljava/lang/String;Ljava/lang/String;)Lokhttp3/HttpUrl$Builder;" => okhttp_http_url_builder_add_query;
        instance "setQueryParameter" "(Ljava/lang/String;Ljava/lang/String;)Lokhttp3/HttpUrl$Builder;" => okhttp_http_url_builder_set_query;
        instance "build" "()Lokhttp3/HttpUrl;" => okhttp_http_url_builder_build;
    ["Lokhttp3/Request$Builder;"] instance "url" "(Lokhttp3/HttpUrl;)Lokhttp3/Request$Builder;" => okhttp_request_builder_url;
    ["Lokhttp3/HttpUrl$Builder;"] instance "toString" "()Ljava/lang/String;" => okhttp_http_url_builder_to_string;
    // ---- audit-gap natives: companions, cookies, HttpUrl building, client config ----
    ["Lokhttp3/ResponseBody$Companion;"]
        instance "create" "(Lokio/BufferedSource;Lokhttp3/MediaType;J)Lokhttp3/ResponseBody;" => response_body_companion_create_source;
        instance "create" "([BLokhttp3/MediaType;)Lokhttp3/ResponseBody;" => |vm, args| {
            let bytes = bytes_of(vm, args[1]).ok_or_else(|| npe(vm))?;
            build_response_body(vm, bytes, args[2])
        };
        instance "create" "(Ljava/lang/String;Lokhttp3/MediaType;)Lokhttp3/ResponseBody;" => |vm, args| {
            let s = jstr(vm, args[1])?;
            build_response_body(vm, s.into_bytes(), args[2])
        };
        static "create$default" "(Lokhttp3/ResponseBody$Companion;Lokio/BufferedSource;Lokhttp3/MediaType;JILjava/lang/Object;)Lokhttp3/ResponseBody;" =>
            |vm, args| response_body_companion_create_source(vm, &[args[0], args[1], args[2], args[3]]);
    ["Lokhttp3/RequestBody$Companion;"]
        instance "create" "([BLokhttp3/MediaType;)Lokhttp3/RequestBody;" => request_body_companion_create_bytes;
        static "create$default" "(Lokhttp3/RequestBody$Companion;[BLokhttp3/MediaType;IIILjava/lang/Object;)Lokhttp3/RequestBody;" => request_body_companion_create_bytes_default;
        static "create$default" "(Lokhttp3/RequestBody$Companion;Ljava/lang/String;Lokhttp3/MediaType;ILjava/lang/Object;)Lokhttp3/RequestBody;" => request_body_companion_create_string_default;
    ["Lokhttp3/Cookie;"]
        instance "name" "()Ljava/lang/String;" => cookie_name;
        instance "value" "()Ljava/lang/String;" => cookie_value;
        instance "toString" "()Ljava/lang/String;" => cookie_to_string;
        instance "expiresAt" "()J" => cookie_expires_at;
        instance "matches" "(Lokhttp3/HttpUrl;)Z" => cookie_matches;
    ["Lokhttp3/CookieJar;"]
        instance "loadForRequest" "(Lokhttp3/HttpUrl;)Ljava/util/List;" => cookie_jar_load_for_request;
        instance "saveFromResponse" "(Lokhttp3/HttpUrl;Ljava/util/List;)V" => return_void;
    ["Lokhttp3/Cookie$Builder;"]
        instance "<init>" "()V" => cookie_builder_init;
        instance "build" "()Lokhttp3/Cookie;" => cookie_builder_build;
        instance "name" "(Ljava/lang/String;)Lokhttp3/Cookie$Builder;" => |vm, args| cookie_builder_set(vm, args, false);
        instance "value" "(Ljava/lang/String;)Lokhttp3/Cookie$Builder;" => |vm, args| cookie_builder_set(vm, args, true);
        instance "domain" "(Ljava/lang/String;)Lokhttp3/Cookie$Builder;" => |_vm, args| {
            warn!("Cookie$Builder.domain(): cookie attributes are not modeled");
            Ok(args[0])
        };
        instance "path" "(Ljava/lang/String;)Lokhttp3/Cookie$Builder;" => |_vm, args| {
            warn!("Cookie$Builder.path(): cookie attributes are not modeled");
            Ok(args[0])
        };
        instance "expiresAt" "(J)Lokhttp3/Cookie$Builder;" => |_vm, args| {
            warn!("Cookie$Builder.expiresAt(): cookie attributes are not modeled");
            Ok(args[0])
        };
    ["Lokhttp3/Headers$Companion;"]
        instance "of" "([Ljava/lang/String;)Lokhttp3/Headers;" => headers_companion_of_array;
        instance "of" "(Ljava/util/Map;)Lokhttp3/Headers;" => headers_companion_of_map;
    ["Lokhttp3/Headers$Builder;"]
        instance "add" "(Ljava/lang/String;)Lokhttp3/Headers$Builder;" => headers_builder_add_line;
        instance "addAll" "(Lokhttp3/Headers;)Lokhttp3/Headers$Builder;" => headers_builder_add_all;
    ["Lokhttp3/Headers;"]
        instance "iterator" "()Ljava/util/Iterator;" => headers_iterator;
        instance "names" "()Ljava/util/Set;" => headers_names;
        instance "toMultimap" "()Ljava/util/Map;" => headers_to_multimap;
    ["Lokhttp3/Credentials;"]
        static "basic$default" "(Ljava/lang/String;Ljava/lang/String;Ljava/nio/charset/Charset;ILjava/lang/Object;)Ljava/lang/String;" => credentials_basic_default;
    ["Lokhttp3/Cache;"]
        instance "<init>" "(Ljava/io/File;J)V" => cache_init;
        instance "close" "()V" => |vm, args| {
            require_payload!(mut vm, args[0] => Native::Cache { closed });
            *closed = true;
            Ok(JValue::Null)
        };
    ["Lokhttp3/Dispatcher;"]
        instance "executorService" "()Ljava/util/concurrent/ExecutorService;" => rooted_native!(dispatcher_executor);
        instance "<init>" "()V" => dispatcher_init;
        instance "getMaxRequests" "()I" => dispatcher_max_requests;
        instance "getMaxRequestsPerHost" "()I" =>
            getter!(Dispatcher { max_requests_per_host, .. } => JValue::Int(*max_requests_per_host));
        instance "setMaxRequests" "(I)V" => dispatcher_set_max_requests;
        instance "setMaxRequestsPerHost" "(I)V" => dispatcher_set_max_requests_per_host;
    ["Lokhttp3/Dns;"]
        instance "lookup" "(Ljava/lang/String;)Ljava/util/List;" => |vm, args| {
            if args[1].is_null_ref(){return Err(npe(vm));}
            let addr=super::java::resolve_inet_address(vm,&args[1..])?;
            list_alloc(vm, vec![addr])
        };
    ["Lokhttp3/internal/_UtilCommonKt;"] static "closeQuietly" "(Ljava/io/Closeable;)V" => return_void;
    ["Lokhttp3/OkHttpClient;"]
        instance "cookieJar" "()Lokhttp3/CookieJar;" => okhttp_client_cookie_jar;
        instance "interceptors" "()Ljava/util/List;" => |vm, args| {
            let items = require_payload!(vm, args[0] => Native::OkHttpClient(config) => config.interceptors.clone());
            list_alloc(vm, items)
        };
    ["Lokhttp3/OkHttpClient$Builder;"]
        instance "callTimeout" "(JLjava/util/concurrent/TimeUnit;)Lokhttp3/OkHttpClient$Builder;" => return_first;
        instance "connectTimeout" "(JLjava/util/concurrent/TimeUnit;)Lokhttp3/OkHttpClient$Builder;" => return_first;
        instance "readTimeout" "(JLjava/util/concurrent/TimeUnit;)Lokhttp3/OkHttpClient$Builder;" => return_first;
        instance "writeTimeout" "(JLjava/util/concurrent/TimeUnit;)Lokhttp3/OkHttpClient$Builder;" => return_first;
        instance "readTimeout-LRDsOJo" "(J)Lokhttp3/OkHttpClient$Builder;" => return_first;
        instance "connectTimeout-LRDsOJo" "(J)Lokhttp3/OkHttpClient$Builder;" => return_first;
        instance "writeTimeout-LRDsOJo" "(J)Lokhttp3/OkHttpClient$Builder;" => return_first;
        instance "callTimeout-LRDsOJo" "(J)Lokhttp3/OkHttpClient$Builder;" => return_first;
        instance "proxy" "(Ljava/net/Proxy;)Lokhttp3/OkHttpClient$Builder;" => |vm, args| {
            require_payload!(mut vm, args[0] => Native::OkHttpBuilder(config));
            config.proxy = proxy::reference(args[1]);
            Ok(args[0])
        };
    ["Lokhttp3/OkHttpClient;"] instance "proxy" "()Ljava/net/Proxy;" => getter!(OkHttpClient(config) => proxy::value(config.proxy));
    ["Lokhttp3/OkHttpClient$Builder;"]
        instance "followRedirects" "(Z)Lokhttp3/OkHttpClient$Builder;" => okhttp_builder_follow_redirects;
        instance "followSslRedirects" "(Z)Lokhttp3/OkHttpClient$Builder;" => return_first;
        instance "retryOnConnectionFailure" "(Z)Lokhttp3/OkHttpClient$Builder;" => return_first;
        instance "hostnameVerifier" "(Ljavax/net/ssl/HostnameVerifier;)Lokhttp3/OkHttpClient$Builder;" => return_first;
        instance "sslSocketFactory" "(Ljavax/net/ssl/SSLSocketFactory;Ljavax/net/ssl/X509TrustManager;)Lokhttp3/OkHttpClient$Builder;" => builder_tls_factory;
        instance "cookieJar" "(Lokhttp3/CookieJar;)Lokhttp3/OkHttpClient$Builder;" => return_first;
        instance "proxySelector" "(Ljava/net/ProxySelector;)Lokhttp3/OkHttpClient$Builder;" => builder_selector;
    ["Lokhttp3/OkHttpClient;"]
        instance "proxySelector" "()Ljava/net/ProxySelector;" => getter!(OkHttpClient(config) => proxy::value(config.proxy_selector));
    ["Lokhttp3/internal/proxy/NullProxySelector;"]
        instance "select" "(Ljava/net/URI;)Ljava/util/List;" => direct_routes;
        // The direct-only selector has no route history to invalidate.
        instance "connectFailed" "(Ljava/net/URI;Ljava/net/SocketAddress;Ljava/io/IOException;)V" => return_void;
    ["Lokhttp3/OkHttpClient;"] instance "dns" "()Lokhttp3/Dns;" => okhttp_client_dns;
    ["Lokhttp3/OkHttpClient$Builder;"]
        instance "dns" "(Lokhttp3/Dns;)Lokhttp3/OkHttpClient$Builder;" => okhttp_builder_dns;
        instance "cache" "(Lokhttp3/Cache;)Lokhttp3/OkHttpClient$Builder;" => return_first;
    ["Lokhttp3/OkHttpClient;"] instance "dispatcher" "()Lokhttp3/Dispatcher;" => okhttp_client_dispatcher;
    ["Lokhttp3/OkHttpClient$Builder;"]
        instance "dispatcher" "(Lokhttp3/Dispatcher;)Lokhttp3/OkHttpClient$Builder;" => okhttp_builder_dispatcher;
        instance "proxyAuthenticator" "(Lokhttp3/Authenticator;)Lokhttp3/OkHttpClient$Builder;" => proxy_authenticator;
        instance "authenticator" "(Lokhttp3/Authenticator;)Lokhttp3/OkHttpClient$Builder;" => return_first;
        instance "protocols" "(Ljava/util/List;)Lokhttp3/OkHttpClient$Builder;" => return_first;
    ["Lokhttp3/Response$Builder;"]
        instance "protocol" "(Lokhttp3/Protocol;)Lokhttp3/Response$Builder;" => return_first;
        instance "removeHeader" "(Ljava/lang/String;)Lokhttp3/Response$Builder;" =>
            |vm, args| edit_headers(vm, args, HeaderEdit::Remove, response_fields);
        instance "request" "(Lokhttp3/Request;)Lokhttp3/Response$Builder;" => |vm, args| {
            require_payload!(mut vm, args[0] => Native::ResponseBuilder { request, .. });
            *request = Some(args[1]);
            Ok(args[0])
        };
        instance "headers" "(Lokhttp3/Headers;)Lokhttp3/Response$Builder;" => response_builder_headers;
    ["Lokhttp3/Response;"]
        instance "peekBody" "(J)Lokhttp3/ResponseBody;" => rooted_native!(response_peek_body);
        instance "isRedirect" "()Z" => |vm, args| {
            let code = require_payload!(vm, args[0] => Native::Response { code, .. } => *code);
            Ok(JValue::Int(i32::from((300..400).contains(&code))))
        };
        instance "headers" "(Ljava/lang/String;)Ljava/util/List;" => response_headers_string;
        instance "header" "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;" => response_header;
    ["Lokhttp3/ResponseBody;"] instance "contentType" "()Lokhttp3/MediaType;" => response_body_content_type;
    ["Lokhttp3/HttpUrl;"]
        instance "queryParameterNames" "()Ljava/util/Set;" => http_url_query_parameter_names;
        instance "queryParameterValues" "(Ljava/lang/String;)Ljava/util/List;" => http_url_query_parameter_values;
        instance "resolve" "(Ljava/lang/String;)Lokhttp3/HttpUrl;" => http_url_resolve;
        instance "pathSize" "()I" => http_url_path_size;
        instance "encodedQuery" "()Ljava/lang/String;" => http_url_encoded_query;
        instance "encodedPathSegments" "()Ljava/util/List;" => http_url_path_segments;
        instance "query" "()Ljava/lang/String;" => http_url_query;
        instance "topPrivateDomain" "()Ljava/lang/String;" => |vm, args| {
            let host = http_url_host_opt(vm, args[0]).unwrap_or_default();
            let domain = host.strip_prefix("www.").unwrap_or(&host).to_string();
            Ok(new_str(vm, &domain))
        };
        instance "url" "()Ljava/net/URL;" => |vm, args| {
            require_payload!(vm, args[0] => Native::HttpUrl(url));
            let url = url.clone();
            alloc(vm, "Ljava/net/URL;", Native::URI(url))
        };
        instance "encodedFragment" "()Ljava/lang/String;" => http_url_encoded_fragment;
        instance "isHttps" "()Z" => http_url_is_https;
        instance "uri" "()Ljava/net/URI;" => |vm, args| {
            let s = require_payload!(vm, args[0] => Native::HttpUrl(url) => url.clone());
            alloc(vm, "Ljava/net/URI;", Native::URI(s))
        };
        instance "newBuilder" "(Ljava/lang/String;)Lokhttp3/HttpUrl$Builder;" => http_url_new_builder_string;
    ["Lokhttp3/HttpUrl$Builder;"]
        instance "addEncodedPathSegments" "(Ljava/lang/String;)Lokhttp3/HttpUrl$Builder;" => http_url_builder_add_encoded_path_segments;
        instance "addEncodedPathSegment" "(Ljava/lang/String;)Lokhttp3/HttpUrl$Builder;" => http_url_builder_add_encoded_path_segment;
        instance "encodedPath" "(Ljava/lang/String;)Lokhttp3/HttpUrl$Builder;" => http_url_builder_encoded_path;
        instance "host" "(Ljava/lang/String;)Lokhttp3/HttpUrl$Builder;" => http_url_builder_host;
        instance "port" "(I)Lokhttp3/HttpUrl$Builder;" => http_url_builder_port;
        instance "removeAllQueryParameters" "(Ljava/lang/String;)Lokhttp3/HttpUrl$Builder;" => http_url_builder_remove_all_query_parameters;
        instance "setEncodedQueryParameter" "(Ljava/lang/String;Ljava/lang/String;)Lokhttp3/HttpUrl$Builder;" => http_url_builder_set_encoded_query_parameter;
        instance "removePathSegment" "(I)Lokhttp3/HttpUrl$Builder;" => http_url_builder_remove_path_segment;
        instance "query" "(Ljava/lang/String;)Lokhttp3/HttpUrl$Builder;" => http_url_builder_query;
        instance "encodedQuery" "(Ljava/lang/String;)Lokhttp3/HttpUrl$Builder;" => http_url_builder_encoded_query;
        instance "scheme" "(Ljava/lang/String;)Lokhttp3/HttpUrl$Builder;" => http_url_builder_scheme;
    ["Lokhttp3/MediaType$Companion;"] instance "parse" "(Ljava/lang/String;)Lokhttp3/MediaType;" => media_type_companion_parse;
    ["Lokhttp3/MediaType;"]
        instance "type" "()Ljava/lang/String;" => |vm, args| {
            let s = jstr(vm, args[0])?;
            let t = s.split('/').next().unwrap_or(&s).to_string();
            Ok(new_str(vm, &t))
        };
        instance "charset" "(Ljava/nio/charset/Charset;)Ljava/nio/charset/Charset;" => media_type_charset;
        instance "charset" "()Ljava/nio/charset/Charset;" => media_type_charset;
        static "charset$default" "(Lokhttp3/MediaType;Ljava/nio/charset/Charset;ILjava/lang/Object;)Ljava/nio/charset/Charset;" => |vm, args| {
            let fallback = if args[2].as_int() & 1 != 0 { JValue::Null } else { args[1] };
            media_type_charset(vm, &[args[0], fallback])
        };
        instance "subtype" "()Ljava/lang/String;" => |vm, args| {
            let s = jstr(vm, args[0])?;
            let st = s.split(';').next().unwrap_or("").split('/').nth(1).unwrap_or("").to_ascii_lowercase();
            Ok(new_str(vm, &st))
        };
    ["Lokhttp3/Request;"]
        instance "headers" "()Lokhttp3/Headers;" => |vm, args| {
            let headers = require_payload!(vm, args[0] => Native::Request { headers, .. } => headers.clone());
            alloc(vm, HEADERS, Native::Headers(headers))
        };
        instance "body" "()Lokhttp3/RequestBody;" => getter!(Request { body, .. } => body.unwrap_or(JValue::Null));
        instance "tag" ["()Ljava/lang/Object;", "(Lkotlin/reflect/KClass;)Ljava/lang/Object;"] => return_void;
    ["Lokhttp3/Request$Builder;"]
        instance "removeHeader" "(Ljava/lang/String;)Lokhttp3/Request$Builder;" =>
            |vm, args| edit_headers(vm, args, HeaderEdit::Remove, request_fields);
        instance "head" "()Lokhttp3/Request$Builder;" => |vm, a| set_request_method(vm, a[0], "HEAD".into(), None);
        instance "get" "()Lokhttp3/Request$Builder;" => |vm, a| set_request_method(vm, a[0], "GET".into(), None);
        instance "patch" "(Lokhttp3/RequestBody;)Lokhttp3/Request$Builder;" => request_builder_patch;
        instance "put" "(Lokhttp3/RequestBody;)Lokhttp3/Request$Builder;" => |vm, a| set_request_method(vm, a[0], "PUT".into(), Some(a[1]));
        static "delete$default" "(Lokhttp3/Request$Builder;Lokhttp3/RequestBody;ILjava/lang/Object;)Lokhttp3/Request$Builder;" => |vm, a| set_request_method(vm, a[0], "DELETE".into(), Some(a[1]));
        instance "tag" "(Ljava/lang/Object;)Lokhttp3/Request$Builder;" => return_first;
        instance "tag" "(Lkotlin/reflect/KClass;Ljava/lang/Object;)Lokhttp3/Request$Builder;" => return_first;
    ["Lokhttp3/FormBody$Builder;"]
        instance "addEncoded" "(Ljava/lang/String;Ljava/lang/String;)Lokhttp3/FormBody$Builder;" => okhttp_form_builder_add_encoded;
    ["Lokhttp3/FormBody;"]
        instance "value" "(I)Ljava/lang/String;" => form_body_value;
        instance "name" "(I)Ljava/lang/String;" => form_body_name;
        instance "size" "()I" => getter!(FormBody(fields) => JValue::Int(fields.len() as i32));
        instance "contentLength" "()J" => form_body_content_length;
        instance "contentType" "()Lokhttp3/MediaType;" => form_body_content_type;
    ["Lokhttp3/RequestBody;"]
        instance "contentLength" "()J" => request_body_content_length;
        instance "contentType" "()Lokhttp3/MediaType;" => request_body_content_type;
        instance "writeTo" "(Lokio/BufferedSink;)V" => request_body_write_to;
    ["Lokhttp3/CacheControl$Builder;"]
        instance "maxStale-LRDsOJo" "(J)Lokhttp3/CacheControl$Builder;" => cache_control_builder_max_stale;
        instance "maxStale" "(ILjava/util/concurrent/TimeUnit;)Lokhttp3/CacheControl$Builder;" => cache_control_builder_max_stale;
        instance "noCache" "()Lokhttp3/CacheControl$Builder;" => cache_control_builder_no_cache;
        instance "noStore" "()Lokhttp3/CacheControl$Builder;" => |vm, args| {
            require_payload!(mut vm, args[0] => Native::CacheControlBuilder { no_store, .. });
            *no_store = true;
            Ok(args[0])
        };
};

#[cfg(test)]
mod tests;

#[test]
fn patch_builder_preserves_body_identity_and_rejects_null() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let builder = request_builder_init(&mut vm, &[]).unwrap();
    let body = alloc(
        &mut vm,
        "Lokhttp3/RequestBody;",
        Native::RequestBody {
            data: b"{}".to_vec(),
            content_type: Some("application/json".into()),
        },
    )
    .unwrap();
    let result = vm
        .invoke_virtual_args(
            builder,
            "patch",
            "(Lokhttp3/RequestBody;)Lokhttp3/Request$Builder;",
            vec![body],
        )
        .unwrap();
    assert_eq!(result, builder);
    assert!(
        matches!(payload(&vm, builder), Some(Native::RequestBuilder {
        method, body: Some(value), ..
    }) if method == "PATCH" && *value == body)
    );
    assert!(request_builder_patch(&mut vm, &[builder, JValue::Null]).is_err());
}
