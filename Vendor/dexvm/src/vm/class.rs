//! Resolved classes, methods, and the shim-class registry.
//!
//! Shim classes supply the host-provided JVM surface (`java.lang.*`,
//! A shim class has no bytecode: every method resolves to a native function.

use std::collections::HashMap;
use std::sync::Arc;

use crate::dex::CodeItem;
use crate::vm::native;
use crate::vm::value::JValue;

pub const ACC_PUBLIC: u32 = 0x0001;
pub const ACC_PRIVATE: u32 = 0x0002;
pub const ACC_PROTECTED: u32 = 0x0004;
pub const ACC_STATIC: u32 = 0x0008;
pub const ACC_FINAL: u32 = 0x0010;
pub const ACC_SYNCHRONIZED: u32 = 0x0020;
pub const ACC_VOLATILE: u32 = 0x0040;
pub const ACC_TRANSIENT: u32 = 0x0080;
pub const ACC_NATIVE: u32 = 0x0100;
pub const ACC_INTERFACE: u32 = 0x0200;
pub const ACC_ABSTRACT: u32 = 0x0400;
pub const ACC_SYNTHETIC: u32 = 0x1000;
pub const ACC_ENUM: u32 = 0x4000;

#[derive(Debug, Clone)]
pub struct Method {
    /// Index into `Class::methods`.
    pub slot: u32,
    /// Owning class id.
    pub class: u32,
    /// Interned method name.
    pub name: u32,
    /// Interned full signature `(args)ret`, e.g. `(II)Ljava/lang/String;`.
    pub sig: u32,
    /// Interned return descriptor.
    pub ret: u32,
    /// Interned argument descriptors (excluding `this`).
    pub args: Vec<u32>,
    pub access_flags: u32,
    pub static_method: bool,
    /// Dex file (index into `Vm::dexes`) this method's bytecode/ids came from.
    pub dex_idx: u32,
    /// Present when this method is implemented natively.
    pub native_key: Option<(u32, u32, u32)>,
    /// Declared `native` in the dex (no code item, no JNI bridge).
    ///
    /// JNI is unsupported; invoking such a method raises a resolution error
    /// unless the host registered a shim for it first.
    pub native_decl: bool,
    pub code: Option<Arc<CodeItem>>,
}

impl Method {
    pub fn is_native(&self) -> bool {
        self.native_key.is_some()
    }
}

/// Lazily materialized static field value (e.g. `System.out`).
pub type ShimLazy = fn(&mut crate::vm::Vm) -> JValue;

#[cfg(feature = "android")]
fn typeface(vm: &mut crate::vm::Vm, style: i32) -> JValue {
    let class = vm
        .ensure_class_by_desc("Landroid/graphics/Typeface;")
        .expect("registered Typeface");
    let id = vm.alloc_with_payload(class, None);
    vm.instance_field_set(id, "style", JValue::Int(style));
    JValue::Obj(id)
}

#[cfg(feature = "android")]
fn graphics_enum(vm: &mut crate::vm::Vm, class: &str, name: &str, ordinal: i32) -> JValue {
    let class = vm
        .ensure_class_by_desc(class)
        .expect("registered graphics enum");
    JValue::Obj(vm.alloc_with_payload(
        class,
        Some(super::object::Native::Enum {
            name: name.into(),
            ordinal,
        }),
    ))
}

#[derive(Debug, Clone, Copy)]
pub enum ShimValue {
    EnumOrdinal(i32),
    Const(JValue),
    Lazy(ShimLazy),
}

#[derive(Debug, Clone, Copy)]
pub struct ShimStaticDef {
    pub name: &'static str,
    pub ty: &'static str,
    pub value: ShimValue,
}

#[derive(Debug, Clone, Copy)]
pub struct ShimDef {
    pub desc: &'static str,
    pub super_desc: Option<&'static str>,
    pub interfaces: &'static [&'static str],
    pub flags: u32,
    pub statics: &'static [ShimStaticDef],
    /// Instance fields `(name, descriptor)` declared on the shim, so
    /// extension code can `iget`/`iput` them (e.g. Kotlin's
    /// `Ref$ObjectRef.element`). Offsets continue after the superclass's.
    pub instance_fields: &'static [(&'static str, &'static str)],
}

macro_rules! shim {
    // A plain class derives from Object. Keep nonstandard interface parents
    // explicit rather than inferring them from the access flags.
    (interface $desc:literal $(extends [$($base:literal),+])?) => {
        shim!($desc, None, &[$($($base),+)?], ACC_INTERFACE | ACC_ABSTRACT)
    };
    // Static fields default to the declaring type for singletons and enums.
    (class $desc:literal $(extends $super:literal)? $(implements [$($iface:literal),+])?
        $(flags ($flags:expr))? $(statics {
            $($name:literal $(: $ty:literal)? => $kind:ident($($value:expr)?);)+
        })? $(fields { $($field:ident : $kind_ty:tt;)+ })?
    ) => {
        shim!($desc, Some(shim!(@parent $($super)?)), &[$($($iface),+)?], shim!(@flags $($flags)?), [
            $($(sdef!($name, shim!(@field_type $desc $($ty)?),
                shim!(@static $name $desc $($ty)? => $kind($($value)?)))),+)?
        ], fields = [$($((stringify!($field), shim!(@descriptor $kind_ty))),+)?])
    };
    // Opaque singleton allocation follows the declared field type, not a second class string.
    (@static $name:literal $desc:literal $($ty:literal)? => Opaque()) => {
        ShimValue::Lazy(|vm| native::opaque_inst(vm, shim!(@field_type $desc $($ty)?)))
    };
    (@static $name:literal $desc:literal => LazyOrdinal($ordinal:expr)) => {
        ShimValue::Lazy(|vm| native::lazy_enum_value(vm, $desc, $name, $ordinal))
    };
    (@static $name:literal $desc:literal $($ty:literal)? => $kind:ident($value:expr)) => { ShimValue::$kind($value) };
    (@descriptor boolean) => { "Z" };
    (@descriptor byte) => { "B" };
    (@descriptor char) => { "C" };
    (@descriptor short) => { "S" };
    (@descriptor int) => { "I" };
    (@descriptor long) => { "J" };
    (@descriptor float) => { "F" };
    (@descriptor double) => { "D" };
    (@descriptor $ty:literal) => { $ty };
    (@field_type $desc:literal) => { $desc };
    (@field_type $desc:literal $ty:literal) => { $ty };
    (@parent) => { "Ljava/lang/Object;" };
    (@parent $super:literal) => { $super };
    (@flags) => { 0 };
    (@flags $flags:expr) => { $flags };
    ($desc:expr, $super_desc:expr, $interfaces:expr, $flags:expr) => {
        shim!($desc, $super_desc, $interfaces, $flags, [])
    };
    ($desc:expr, $super_desc:expr, $interfaces:expr, $flags:expr, [$($s:expr),* $(,)?]) => {
        shim!($desc, $super_desc, $interfaces, $flags, [$($s),*], fields = [])
    };
    ($desc:expr, $super_desc:expr, $interfaces:expr, $flags:expr, [$($s:expr),* $(,)?], fields = [$(($fname:expr, $fty:expr)),* $(,)?]) => {
        ShimDef {
            desc: $desc,
            super_desc: $super_desc,
            interfaces: $interfaces,
            flags: $flags,
            statics: &[$($s),*],
            instance_fields: &[$(($fname, $fty)),*],
        }
    };
}

#[cfg(feature = "kotlin")]
macro_rules! kotlin_function {
    ($arity:literal) => {
        shim!(
            concat!("Lkotlin/jvm/functions/Function", stringify!($arity), ";"),
            None,
            &[],
            ACC_INTERFACE | ACC_ABSTRACT
        )
    };
}

macro_rules! sdef {
    ($name:expr, $ty:expr, $value:expr) => {
        ShimStaticDef {
            name: $name,
            ty: $ty,
            value: $value,
        }
    };
}

#[cfg(feature = "serialization")]
macro_rules! primitive_serializer {
    ($kind:ident) => {{
        const DESC: &str = concat!(
            "Lkotlinx/serialization/internal/",
            stringify!($kind),
            "Serializer;"
        );
        shim!(
            DESC,
            Some("Ljava/lang/Object;"),
            &["Lkotlinx/serialization/KSerializer;"],
            0,
            [sdef!(
                "INSTANCE",
                DESC,
                ShimValue::Lazy(|vm| {
                    native::lazy_primitive_serializer(
                        vm,
                        DESC,
                        super::object::PrimitiveSerializerKind::$kind,
                    )
                })
            )]
        )
    }};
}

macro_rules! charset_constants {
    ($desc:literal) => {
        shim!(
            $desc,
            Some("Ljava/lang/Object;"),
            &[],
            0,
            [
                sdef!(
                    "UTF_8",
                    "Ljava/nio/charset/Charset;",
                    ShimValue::Lazy(native::lazy_charset_utf8)
                ),
                sdef!(
                    "ISO_8859_1",
                    "Ljava/nio/charset/Charset;",
                    ShimValue::Lazy(native::lazy_charset_iso)
                ),
                sdef!(
                    "US_ASCII",
                    "Ljava/nio/charset/Charset;",
                    ShimValue::Lazy(native::lazy_charset_ascii)
                ),
            ]
        )
    };
}

// Keep registration order across feature boundaries. Each block gates all
// its classes together; all() marks the unconditional core.
macro_rules! shim_classes {
    ($($gate:meta => { $($class:expr,)+ })+) => {
        &[$($(#[cfg($gate)] $class,)+)+]
    };
}

/// Host-provided classes not present in extension dex files.
pub static SHIM_CLASSES: &[ShimDef] = shim_classes! {
    all() => {
        shim!(interface "Ljava/lang/Runnable;"),
        shim!(class "Landroidx/webkit/WebViewFeature;"),
        shim!(class "Landroidx/webkit/WebViewCompat;"),
        shim!(interface "Landroidx/webkit/ScriptHandler;"),
        shim!(class "Lkotlin/sequences/SequenceBuilderIterator;" implements ["Ljava/util/Iterator;"]),
        shim!(class "Lkotlin/sequences/SequenceScope;" flags (ACC_ABSTRACT)),
        shim!(class "Ljava/util/concurrent/ConcurrentHashMap$KeySetView;" extends "Ljava/util/AbstractSet;" implements ["Ljava/util/Set;"]),
        shim!(class "Ljava/lang/ref/Reference;" flags (ACC_ABSTRACT)),
        shim!(class "Ljava/lang/ref/WeakReference;" extends "Ljava/lang/ref/Reference;"),
        shim!(class "Landroid/util/DisplayMetrics;" fields {
            widthPixels: int;
            heightPixels: int;
            density: float;
            densityDpi: int;
            scaledDensity: float;
            xdpi: float;
            ydpi: float;
        }),
        shim!(class "Ljava/time/Month;" extends "Ljava/lang/Enum;" flags (ACC_PUBLIC | ACC_FINAL | ACC_ENUM) statics {
            "JANUARY" => EnumOrdinal(0);
            "FEBRUARY" => EnumOrdinal(1);
            "MARCH" => EnumOrdinal(2);
            "APRIL" => EnumOrdinal(3);
            "MAY" => EnumOrdinal(4);
            "JUNE" => EnumOrdinal(5);
            "JULY" => EnumOrdinal(6);
            "AUGUST" => EnumOrdinal(7);
            "SEPTEMBER" => EnumOrdinal(8);
            "OCTOBER" => EnumOrdinal(9);
            "NOVEMBER" => EnumOrdinal(10);
            "DECEMBER" => EnumOrdinal(11);
        }),
        shim!(class "Ljava/time/DayOfWeek;" extends "Ljava/lang/Enum;" flags (ACC_PUBLIC | ACC_FINAL | ACC_ENUM) statics {
            "MONDAY" => EnumOrdinal(0);
            "TUESDAY" => EnumOrdinal(1);
            "WEDNESDAY" => EnumOrdinal(2);
            "THURSDAY" => EnumOrdinal(3);
            "FRIDAY" => EnumOrdinal(4);
            "SATURDAY" => EnumOrdinal(5);
            "SUNDAY" => EnumOrdinal(6);
        }),
        shim!(class "Ljava/time/LocalTime;" implements ["Ljava/time/temporal/TemporalAccessor;"] flags (ACC_PUBLIC | ACC_FINAL)),
        shim!(class "Ljava/time/LocalDate;" statics {
            "MIN" => Lazy(native::lazy_localdate_min);
            "MAX" => Lazy(native::lazy_localdate_max);
        }),
        shim!(class "Ljava/time/ZoneOffset;" extends "Ljava/time/ZoneId;" statics {
            "UTC" => Lazy(native::lazy_zone_offset_utc);
        }),
        shim!(class "Ljava/util/concurrent/TimeUnit;" extends "Ljava/lang/Enum;" flags (ACC_PUBLIC | ACC_FINAL | ACC_ENUM) statics {
            "NANOSECONDS" => Lazy(native::lazy_timeunit_nanoseconds);
            "MICROSECONDS" => Lazy(native::lazy_timeunit_microseconds);
            "MILLISECONDS" => Lazy(native::lazy_timeunit_milliseconds);
            "SECONDS" => Lazy(native::lazy_timeunit_seconds);
            "MINUTES" => Lazy(native::lazy_timeunit_minutes);
            "HOURS" => Lazy(native::lazy_timeunit_hours);
            "DAYS" => Lazy(native::lazy_timeunit_days);
        }),
        shim!("Ljava/lang/Object;", None, &[], 0),
        shim!(class "Ljava/net/URLConnection;" flags (ACC_ABSTRACT)),
        shim!(class "Ljava/net/HttpURLConnection;" extends "Ljava/net/URLConnection;" flags (ACC_ABSTRACT)),
        shim!(class "Ljavax/net/ssl/HttpsURLConnection;" extends "Ljava/net/HttpURLConnection;" flags (ACC_ABSTRACT)),
        shim!(class "Ljava/io/InputStreamReader;" extends "Ljava/io/Reader;"),
        shim!(interface "Ljava/lang/annotation/Annotation;"),
        shim!(interface "Ljava/beans/Transient;" extends ["Ljava/lang/annotation/Annotation;"]),
        shim!(interface "Ljava/beans/ConstructorProperties;" extends ["Ljava/lang/annotation/Annotation;"]),
        shim!(interface "Ljava/io/Serializable;"),
        shim!(interface "Ljava/lang/Cloneable;"),
        shim!(interface "Ljava/lang/Comparable;"),
        shim!(interface "Ljava/lang/CharSequence;"),
        shim!(interface "Ljava/lang/Iterable;"),
        shim!(class "Ljava/lang/AutoCloseable;" flags (ACC_INTERFACE | ACC_ABSTRACT)),
        shim!(class "Ljava/lang/reflect/Member;" flags (ACC_INTERFACE | ACC_ABSTRACT)),
        shim!(class "Ljava/lang/reflect/InvocationHandler;" flags (ACC_INTERFACE | ACC_ABSTRACT)),
        shim!(class "Ljavax/net/ssl/KeyManager;" flags (ACC_INTERFACE | ACC_ABSTRACT)),
        shim!(class "Ljava/lang/reflect/AccessibleObject;" flags (ACC_PUBLIC | ACC_ABSTRACT) fields { override: boolean; }),
        shim!(class "Ljava/lang/reflect/Constructor;" extends "Ljava/lang/reflect/AccessibleObject;" implements ["Ljava/lang/reflect/Member;"] flags (ACC_PUBLIC)),
        shim!(class "Ljava/lang/ReflectiveOperationException;" extends "Ljava/lang/Exception;" flags (ACC_PUBLIC)),
        shim!(class "Ljava/lang/NoSuchMethodException;" extends "Ljava/lang/ReflectiveOperationException;" flags (ACC_PUBLIC)),
        shim!(class "Ljava/lang/NoSuchFieldException;" extends "Ljava/lang/ReflectiveOperationException;" flags (ACC_PUBLIC)),
        shim!(class "Lkotlin/reflect/full/NoSuchPropertyException;" extends "Ljava/lang/Exception;" flags (ACC_PUBLIC)),
        shim!(class "Ljava/lang/reflect/InvocationTargetException;" extends "Ljava/lang/ReflectiveOperationException;" flags (ACC_PUBLIC)),
        shim!(class "Ljava/lang/InstantiationException;" extends "Ljava/lang/ReflectiveOperationException;" flags (ACC_PUBLIC)),
        shim!(class "Ljava/lang/IllegalAccessException;" extends "Ljava/lang/ReflectiveOperationException;" flags (ACC_PUBLIC)),
        shim!(class "Ljava/io/ObjectStreamClass;" implements ["Ljava/io/Serializable;"] flags (ACC_PUBLIC)),
        shim!(class "Ljava/io/ObjectInputStream;" extends "Ljava/io/InputStream;" flags (ACC_PUBLIC)),
        shim!(class "Ljava/lang/reflect/Field;" extends "Ljava/lang/reflect/AccessibleObject;" implements ["Ljava/lang/reflect/Member;"] flags (ACC_PUBLIC)),
    }
    feature = "kotlin" => {
        // org.jsoup host shims (parsed via dom_query)

        // Kotlin stdlib host shims (default-arg synthetic methods)
        shim!(class "Lkotlin/text/StringsKt;"),
        shim!(class "Lkotlin/text/RegexOption;" extends "Ljava/lang/Enum;" flags (ACC_PUBLIC | ACC_FINAL | ACC_ENUM) statics {
            "UNIX_LINES" => Lazy(native::lazy_regex_option_unix_lines);
            "COMMENTS" => Lazy(native::lazy_regex_option_comments);
            "IGNORE_CASE" => Lazy(native::lazy_regex_option_ignore_case);
            "MULTILINE" => Lazy(native::lazy_regex_option_multiline);
            "DOT_MATCHES_ALL" => Lazy(native::lazy_regex_option_dot_matches_all);
            "LITERAL" => Lazy(native::lazy_regex_option_literal);
        }),
        charset_constants!("Lkotlin/text/Charsets;"),
    }
    feature = "jsoup" => {
        shim!("Lcom/fleeksoft/ksoup/Ksoup;", Some("Ljava/lang/Object;"), &[], 0, [
            sdef!("INSTANCE", "Lcom/fleeksoft/ksoup/Ksoup;", ShimValue::Lazy(|vm| {
                let class = vm.ensure_class_by_desc("Lcom/fleeksoft/ksoup/Ksoup;").expect("registered Ksoup");
                JValue::Obj(vm.alloc_with_payload(class, None))
            }))
        ]),
        shim!(class "Lcom/fleeksoft/ksoup/nodes/Document;"),
        shim!(class "Lcom/fleeksoft/ksoup/select/Elements;"),
        shim!(class "Lorg/jsoup/Jsoup;"),
        shim!(class "Lorg/jsoup/nodes/Document$OutputSettings;"),
        shim!(class "Lorg/jsoup/nodes/Document;" extends "Lorg/jsoup/nodes/Element;"),
        shim!(class "Lorg/jsoup/nodes/Element;"),
        shim!(class "Lorg/jsoup/select/Nodes;" extends "Ljava/util/ArrayList;"),
        shim!(class "Lorg/jsoup/select/Elements;" extends "Lorg/jsoup/select/Nodes;"),
    }
    feature = "okhttp" => {
        // okhttp host shims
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
                JValue::Obj(vm.alloc_with_payload(class, Some(super::object::Native::Enum { name: "HTTP_1_0".into(), ordinal: 0 })))
            })),
            sdef!("HTTP_1_1", "Lokhttp3/Protocol;", ShimValue::Lazy(|vm| {
                let class = vm.ensure_class_by_desc("Lokhttp3/Protocol;").expect("registered Protocol");
                JValue::Obj(vm.alloc_with_payload(class, Some(super::object::Native::Enum { name: "HTTP_1_1".into(), ordinal: 1 })))
            })),
            sdef!("SPDY_3", "Lokhttp3/Protocol;", ShimValue::Lazy(|vm| {
                let class = vm.ensure_class_by_desc("Lokhttp3/Protocol;").expect("registered Protocol");
                JValue::Obj(vm.alloc_with_payload(class, Some(super::object::Native::Enum { name: "SPDY_3".into(), ordinal: 2 })))
            })),
            sdef!("HTTP_2", "Lokhttp3/Protocol;", ShimValue::Lazy(|vm| {
                let class = vm.ensure_class_by_desc("Lokhttp3/Protocol;").expect("registered Protocol");
                JValue::Obj(vm.alloc_with_payload(class, Some(super::object::Native::Enum { name: "HTTP_2".into(), ordinal: 3 })))
            })),
            sdef!("H2_PRIOR_KNOWLEDGE", "Lokhttp3/Protocol;", ShimValue::Lazy(|vm| {
                let class = vm.ensure_class_by_desc("Lokhttp3/Protocol;").expect("registered Protocol");
                JValue::Obj(vm.alloc_with_payload(class, Some(super::object::Native::Enum { name: "H2_PRIOR_KNOWLEDGE".into(), ordinal: 4 })))
            })),
            sdef!("QUIC", "Lokhttp3/Protocol;", ShimValue::Lazy(|vm| {
                let class = vm.ensure_class_by_desc("Lokhttp3/Protocol;").expect("registered Protocol");
                JValue::Obj(vm.alloc_with_payload(class, Some(super::object::Native::Enum { name: "QUIC".into(), ordinal: 5 })))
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
        shim!(class "Lokhttp3/Response;" implements ["Ljava/io/Closeable;"]),
        shim!(class "Lokhttp3/ResponseBody;" implements ["Ljava/io/Closeable;"] statics {
            "Companion": "Lokhttp3/ResponseBody$Companion;" => Opaque();
        }),
    }
    feature = "android" => {
        // android framework shims
        shim!(interface "Landroidx/media3/common/DataReader;"),
        shim!(interface "Landroid/content/Context;"),
        shim!(class "Landroid/content/ContextWrapper;" extends "Landroid/content/Context;" fields {
            mBase: "Landroid/content/Context;";
            theme: "Landroid/content/res/Resources$Theme;";
        }),
        shim!(class "Landroid/app/Activity;" extends "Landroid/content/ContextWrapper;"),
        shim!(interface "Landroidx/lifecycle/Observer;"),
    }
    all() => {
        shim!(class "Landroidx/lifecycle/LiveData;" flags (ACC_ABSTRACT)),
        shim!(class "Landroidx/lifecycle/MutableLiveData;" extends "Landroidx/lifecycle/LiveData;"),
        shim!(interface "Landroidx/lifecycle/LifecycleOwner;"),
    }
    feature = "android" => {
        shim!(class "Landroidx/lifecycle/LifecycleCoroutineScope;" implements ["Lkotlinx/coroutines/CoroutineScope;"] flags (ACC_ABSTRACT)),
        shim!(class "Landroidx/lifecycle/ViewModel;" fields { cleared: boolean; }),
        shim!(class "Landroidx/lifecycle/ViewModelStore;" fields { entries: "Ljava/util/HashMap;"; }),
        shim!(interface "Landroidx/lifecycle/ViewModelStoreOwner;"),
        shim!(interface "Landroidx/lifecycle/ViewModelProvider$Factory;"),
        shim!(class "Landroidx/lifecycle/ViewModelProvider;" fields {
            models: "Landroidx/lifecycle/ViewModelStore;";
            factory: "Landroidx/lifecycle/ViewModelProvider$Factory;";
        }),
        shim!(class "Landroid/app/ActivityThread;" flags (ACC_FINAL)),
        shim!(class "Landroid/content/ClipboardManager;" fields { primary: "Landroid/content/ClipData;"; }),
        shim!(class "Landroid/content/ClipData;" fields {
            label: "Ljava/lang/CharSequence;";
            item: "Landroid/content/ClipData$Item;";
        }),
        shim!(class "Landroid/content/ClipData$Item;" fields { text: "Ljava/lang/CharSequence;"; }),
        shim!(class "Landroid/app/Application;" extends "Landroid/content/ContextWrapper;" fields { clipboard: "Landroid/content/ClipboardManager;"; }),
        shim!(class "Landroid/app/Instrumentation;"),
        shim!(class "Landroid/os/Process;"),
        shim!(class "Landroid/content/pm/FeatureInfo;" fields {
            name: "Ljava/lang/String;";
            version: int;
            flags: int;
        }),
        shim!(class "Landroid/content/pm/PackageManager;"),
        shim!(class "Landroid/util/AndroidException;" extends "Ljava/lang/Exception;"),
        shim!(class "Landroid/content/pm/PackageManager$NameNotFoundException;" extends "Landroid/util/AndroidException;"),
        shim!(class "Landroid/content/res/Resources$NotFoundException;" extends "Ljava/lang/RuntimeException;"),
        shim!(class "Landroid/content/pm/ApplicationInfo;" fields {
            packageName: "Ljava/lang/String;";
            dataDir: "Ljava/lang/String;";
            className: "Ljava/lang/String;";
            uid: int;
        }),
        shim!(class "Landroid/content/pm/PackageInfo;" fields {
            packageName: "Ljava/lang/String;";
            applicationInfo: "Landroid/content/pm/ApplicationInfo;";
            versionCode: int;
            versionName: "Ljava/lang/String;";
            signatures: "[Landroid/content/pm/Signature;";
        }),
        shim!(interface "Landroid/app/Application$ActivityLifecycleCallbacks;"),
        shim!(interface "Lcom/jaredrummler/android/colorpicker/ColorPickerDialogListener;"),
        shim!(class "Landroid/content/ActivityNotFoundException;" extends "Ljava/lang/RuntimeException;"),
        shim!(class "Landroid/content/Intent;" fields { component: "Landroid/content/ComponentName;"; }),
        shim!(interface "Landroid/content/SharedPreferences;"),
        shim!(interface "Landroid/content/SharedPreferences$OnSharedPreferenceChangeListener;"),
        shim!(class "Landroid/content/ContentResolver;"),
        shim!("Landroid/provider/Settings$Secure;", Some("Ljava/lang/Object;"), &[], 0, [
            sdef!("ANDROID_ID", "Ljava/lang/String;", ShimValue::Lazy(|vm| vm.alloc_string("android_id"))),
        ]),
        shim!("Landroid/os/Environment;", Some("Ljava/lang/Object;"), &[], 0, [
            sdef!("MEDIA_MOUNTED", "Ljava/lang/String;", ShimValue::Lazy(|vm| vm.alloc_string("mounted"))),
        ]),
        shim!(class "Landroid/net/Uri;"),
        shim!(class "Landroid/net/Network;"),
        shim!(class "Landroid/net/NetworkCapabilities;"),
        shim!(class "Landroid/net/NetworkRequest$Builder;" fields { requestedCapabilities: long; }),
        shim!(class "Landroid/net/NetworkRequest;" fields { requestedCapabilities: long; }),
        shim!(class "Landroid/net/ConnectivityManager$NetworkCallback;"),
        shim!(class "Landroid/net/ConnectivityManager;"),
        shim!("Landroid/os/Build;", Some("Ljava/lang/Object;"), &[], 0, [
            // This guest has no access to the host's hardware identity.
            sdef!("SERIAL", "Ljava/lang/String;", ShimValue::Lazy(|vm| vm.alloc_string("unknown"))),
            sdef!("SUPPORTED_32_BIT_ABIS", "[Ljava/lang/String;", ShimValue::Lazy(|vm| {
                native::alloc_arr(vm, "Ljava/lang/String;", 0, || super::object::ArrayData::Obj(Vec::new()))
                    .unwrap_or(JValue::Null)
            })),
            sdef!("BRAND", "Ljava/lang/String;", ShimValue::Lazy(|vm| vm.alloc_string(vm.guest_identity.brand))),
            sdef!("CPU_ABI", "Ljava/lang/String;", ShimValue::Lazy(|vm| vm.alloc_string(if cfg!(target_arch = "aarch64") { "arm64-v8a" } else { "x86_64" }))),
            sdef!("SUPPORTED_64_BIT_ABIS", "[Ljava/lang/String;", ShimValue::Lazy(|vm| {
                let abi = vm.alloc_string(if cfg!(target_arch = "aarch64") { "arm64-v8a" } else { "x86_64" });
                native::alloc_arr(vm, "Ljava/lang/String;", 1, || super::object::ArrayData::Obj(vec![abi]))
                    .unwrap_or(JValue::Null)
            })),
            sdef!("DEVICE", "Ljava/lang/String;", ShimValue::Lazy(|vm| vm.alloc_string("headless"))),
            sdef!("FINGERPRINT", "Ljava/lang/String;", ShimValue::Lazy(|vm| vm.alloc_string(vm.guest_identity.fingerprint))),
            sdef!("HARDWARE", "Ljava/lang/String;", ShimValue::Lazy(|vm| vm.alloc_string(std::env::consts::ARCH))),
            sdef!("MANUFACTURER", "Ljava/lang/String;", ShimValue::Lazy(|vm| vm.alloc_string(vm.guest_identity.brand))),
            sdef!("MODEL", "Ljava/lang/String;", ShimValue::Lazy(|vm| vm.alloc_string(vm.guest_identity.model))),
            sdef!("PRODUCT", "Ljava/lang/String;", ShimValue::Lazy(|vm| vm.alloc_string("runtime"))),
            sdef!("SUPPORTED_ABIS", "[Ljava/lang/String;", ShimValue::Lazy(|vm| {
                // The runtime executes DEX and cannot load Android NDK libraries.
                native::alloc_arr(vm, "Ljava/lang/String;", 0, || super::object::ArrayData::Obj(Vec::new()))
                    .unwrap_or(JValue::Null)
            })),
        ]),
        shim!(class "Landroid/os/Bundle;"),
        shim!(
            "Landroid/os/Build$VERSION;",
            Some("Ljava/lang/Object;"),
            &[],
            0,
            [
                sdef!("SDK_INT", "I", ShimValue::Const(JValue::Int(24))),
                sdef!("RELEASE", "Ljava/lang/String;", ShimValue::Lazy(|vm| vm.alloc_string("7.0"))),
                sdef!("SECURITY_PATCH", "Ljava/lang/String;", ShimValue::Lazy(|vm| vm.alloc_string(""))),
            ]
        ),
        shim!(class "Landroid/os/SystemClock;"),
        shim!(class "Landroid/util/Log;"),
        shim!(class "Landroid/util/AtomicFile;"),
        shim!(class "Landroid/webkit/CookieManager;"),
        shim!(class "Landroidx/preference/PreferenceManager;"),
        shim!(class "Landroidx/preference/Preference;"),
        shim!(class "Landroidx/preference/PreferenceScreen;" extends "Landroidx/preference/Preference;"),
        shim!(class "Landroidx/preference/SwitchPreferenceCompat;" extends "Landroidx/preference/Preference;"),
    }
    all() => {
        shim!(class "Ljava/lang/String;" implements ["Ljava/io/Serializable;", "Ljava/lang/Comparable;", "Ljava/lang/CharSequence;"] statics {
            "CASE_INSENSITIVE_ORDER": "Ljava/util/Comparator;" => Lazy(native::lazy_string_case_insensitive_order);
        }),
        shim!(class "Ljava/lang/String$CaseInsensitiveComparator;" implements ["Ljava/util/Comparator;", "Ljava/io/Serializable;"]),
        shim!(class "Ljava/lang/StringBuilder;" implements ["Ljava/io/Serializable;", "Ljava/lang/CharSequence;", "Ljava/lang/Appendable;"]),
        shim!(class "Ljava/lang/Class;" implements ["Ljava/io/Serializable;", "Ljava/lang/reflect/GenericDeclaration;", "Ljava/lang/reflect/Type;", "Ljava/lang/reflect/AnnotatedElement;"]),
        shim!(class "Ljava/lang/Throwable;" implements ["Ljava/io/Serializable;"]),
        shim!(class "Ljava/lang/Exception;" extends "Ljava/lang/Throwable;"),
        shim!(class "Ljava/lang/RuntimeException;" extends "Ljava/lang/Exception;"),
        shim!(class "Ljava/lang/Error;" extends "Ljava/lang/Throwable;"),
        shim!(class "Ljava/lang/LinkageError;" extends "Ljava/lang/Error;"),
        shim!(class "Ljava/lang/UnsatisfiedLinkError;" extends "Ljava/lang/LinkageError;"),
        shim!(class "Ljava/lang/IncompatibleClassChangeError;" extends "Ljava/lang/LinkageError;"),
        shim!(class "Lkotlin/NotImplementedError;" extends "Ljava/lang/Error;"),
        shim!(class "Ljava/lang/AssertionError;" extends "Ljava/lang/Error;"),
        shim!(class "Ljava/lang/StackOverflowError;" extends "Ljava/lang/Error;"),
        shim!(class "Ljava/lang/OutOfMemoryError;" extends "Ljava/lang/Error;"),
        shim!(class "Ljava/lang/NullPointerException;" extends "Ljava/lang/RuntimeException;"),
        shim!(class "Ljava/util/concurrent/CancellationException;" extends "Ljava/lang/IllegalStateException;"),
        shim!(class "Lkotlinx/coroutines/TimeoutCancellationException;" extends "Ljava/util/concurrent/CancellationException;"),
        shim!(class "Ljava/lang/ArithmeticException;" extends "Ljava/lang/RuntimeException;"),
        shim!(class "Ljava/lang/IllegalArgumentException;" extends "Ljava/lang/RuntimeException;"),
        shim!(class "Ljava/time/DateTimeException;" extends "Ljava/lang/RuntimeException;"),
        shim!(class "Ljava/lang/IllegalStateException;" extends "Ljava/lang/RuntimeException;"),
        shim!(class "Ljava/lang/NumberFormatException;" extends "Ljava/lang/IllegalArgumentException;"),
        shim!(class "Ljava/lang/UnsupportedOperationException;" extends "Ljava/lang/RuntimeException;"),
        shim!(class "Ljava/lang/IndexOutOfBoundsException;" extends "Ljava/lang/RuntimeException;"),
        shim!(class "Ljava/lang/ArrayIndexOutOfBoundsException;" extends "Ljava/lang/IndexOutOfBoundsException;"),
        shim!(class "Ljava/lang/StringIndexOutOfBoundsException;" extends "Ljava/lang/IndexOutOfBoundsException;"),
        shim!(class "Ljava/lang/ClassCastException;" extends "Ljava/lang/RuntimeException;"),
        shim!(class "Ljava/lang/ArrayStoreException;" extends "Ljava/lang/RuntimeException;"),
        shim!(class "Ljava/lang/NegativeArraySizeException;" extends "Ljava/lang/RuntimeException;"),
        shim!(class "Ljava/util/ConcurrentModificationException;" extends "Ljava/lang/RuntimeException;"),
        shim!(class "Ljava/util/NoSuchElementException;" extends "Ljava/lang/RuntimeException;"),
        shim!(class "Ljava/lang/NoSuchMethodError;" extends "Ljava/lang/IncompatibleClassChangeError;"),
        shim!(class "Ljava/lang/NoSuchFieldError;" extends "Ljava/lang/IncompatibleClassChangeError;" flags (ACC_PUBLIC)),
        shim!(class "Ljava/lang/NoClassDefFoundError;" extends "Ljava/lang/LinkageError;"),
        shim!(class "Ljava/lang/ClassNotFoundException;" extends "Ljava/lang/ReflectiveOperationException;"),
        shim!(class "Ljava/io/CharConversionException;" extends "Ljava/io/IOException;"),
        shim!(class "Ljava/io/IOException;" extends "Ljava/lang/Exception;"),
        shim!(class "Ljava/net/MalformedURLException;" extends "Ljava/io/IOException;"),
        shim!(class "Ljava/io/InterruptedIOException;" extends "Ljava/io/IOException;"),
        shim!(class "Ljava/nio/charset/CharacterCodingException;" extends "Ljava/io/IOException;"),
        shim!(class "Ljava/net/SocketTimeoutException;" extends "Ljava/io/InterruptedIOException;"),
        shim!(class "Ljava/net/SocketException;" extends "Ljava/io/IOException;"),
        shim!(class "Ljava/net/ConnectException;" extends "Ljava/net/SocketException;"),
        shim!(class "Ljavax/net/ssl/SSLException;" extends "Ljava/io/IOException;"),
        shim!(class "Ljava/net/URISyntaxException;" extends "Ljava/lang/Exception;" flags (ACC_PUBLIC)),
        shim!(class "Ljavax/net/ssl/SSLHandshakeException;" extends "Ljavax/net/ssl/SSLException;" flags (ACC_PUBLIC)),
        shim!(class "Ljava/lang/InterruptedException;" extends "Ljava/lang/Exception;"),
        shim!(class "Ljava/io/InputStream;" implements ["Ljava/io/Closeable;"]),
        shim!(class "Ljava/io/ByteArrayInputStream;" extends "Ljava/io/InputStream;"),
        shim!(class "Ljava/io/OutputStream;" implements ["Ljava/io/Closeable;", "Ljava/io/Flushable;"] flags (ACC_ABSTRACT)),
        shim!(class "Ljava/io/BufferedOutputStream;" extends "Ljava/io/OutputStream;"),
        shim!(class "Ljava/io/ByteArrayOutputStream;" extends "Ljava/io/OutputStream;"),
        shim!(class "Ljava/lang/SecurityException;" extends "Ljava/lang/RuntimeException;"),
        shim!(class "Ljava/lang/Enum;" implements ["Ljava/lang/Comparable;", "Ljava/io/Serializable;"]),
        shim!(class "Ljava/lang/System;" statics {
            "out": "Ljava/io/PrintStream;" => Lazy(native::lazy_print_stream);
            "err": "Ljava/io/PrintStream;" => Lazy(native::lazy_print_stream);
        }),
        shim!(class "Ljava/io/PrintStream;" implements ["Ljava/lang/Appendable;", "Ljava/io/Closeable;"]),
        shim!(class "Ljava/lang/Math;"),
        shim!(class "Ljava/lang/Integer;" extends "Ljava/lang/Number;" implements ["Ljava/lang/Comparable;"] statics {
            "TYPE": "Ljava/lang/Class;" => Lazy(native::lazy_int_type);
            "MIN_VALUE": "I" => Const(JValue::Int(i32::MIN));
            "MAX_VALUE": "I" => Const(JValue::Int(i32::MAX));
        }),
        shim!(class "Ljava/lang/Long;" extends "Ljava/lang/Number;" implements ["Ljava/lang/Comparable;"] statics {
            "TYPE": "Ljava/lang/Class;" => Lazy(native::lazy_long_type);
            "MIN_VALUE": "J" => Const(JValue::Long(i64::MIN));
            "MAX_VALUE": "J" => Const(JValue::Long(i64::MAX));
        }),
        shim!(class "Ljava/lang/Short;" extends "Ljava/lang/Number;" implements ["Ljava/lang/Comparable;"] statics {
            "TYPE": "Ljava/lang/Class;" => Lazy(native::lazy_short_type);
            "MIN_VALUE": "S" => Const(JValue::Int(i16::MIN as i32));
            "MAX_VALUE": "S" => Const(JValue::Int(i16::MAX as i32));
        }),
        shim!(class "Ljava/lang/Byte;" extends "Ljava/lang/Number;" implements ["Ljava/lang/Comparable;"] statics {
            "TYPE": "Ljava/lang/Class;" => Lazy(native::lazy_byte_type);
            "MIN_VALUE": "B" => Const(JValue::Int(i8::MIN as i32));
            "MAX_VALUE": "B" => Const(JValue::Int(i8::MAX as i32));
        }),
        ShimDef {
            statics: super::unicode_scripts::SCRIPTS,
            ..shim!(super::unicode_scripts::CLASS, Some("Ljava/lang/Enum;"), &[], ACC_PUBLIC | ACC_FINAL | ACC_ENUM)
        },
        shim!(class "Ljava/lang/Character;" implements ["Ljava/lang/Comparable;"] statics {
            "TYPE": "Ljava/lang/Class;" => Lazy(native::lazy_char_type);
            "MIN_VALUE": "C" => Const(JValue::Int(0));
            "MAX_VALUE": "C" => Const(JValue::Int(0xFFFF));
        }),
        shim!(class "Ljava/lang/Void;" statics {
            "TYPE": "Ljava/lang/Class;" => Lazy(native::lazy_void_type);
        }),
        shim!(class "Ljava/lang/Boolean;" implements ["Ljava/lang/Comparable;"] statics {
            "TYPE": "Ljava/lang/Class;" => Lazy(native::lazy_bool_type);
            "TRUE" => Lazy(native::lazy_bool_true);
            "FALSE" => Lazy(native::lazy_bool_false);
        }),
        shim!(class "Ljava/lang/Float;" extends "Ljava/lang/Number;" implements ["Ljava/lang/Comparable;"] statics {
            "TYPE": "Ljava/lang/Class;" => Lazy(native::lazy_float_type);
            "MIN_VALUE": "F" => Const(JValue::Float(f32::MIN_POSITIVE));
            "MAX_VALUE": "F" => Const(JValue::Float(f32::MAX));
            "POSITIVE_INFINITY": "F" => Const(JValue::Float(f32::INFINITY));
            "NEGATIVE_INFINITY": "F" => Const(JValue::Float(f32::NEG_INFINITY));
            "NaN": "F" => Const(JValue::Float(f32::NAN));
        }),
        shim!(class "Ljava/lang/Double;" extends "Ljava/lang/Number;" implements ["Ljava/lang/Comparable;"] statics {
            "TYPE": "Ljava/lang/Class;" => Lazy(native::lazy_double_type);
            "MIN_VALUE": "D" => Const(JValue::Double(f64::MIN_POSITIVE));
            "MAX_VALUE": "D" => Const(JValue::Double(f64::MAX));
            "POSITIVE_INFINITY": "D" => Const(JValue::Double(f64::INFINITY));
            "NEGATIVE_INFINITY": "D" => Const(JValue::Double(f64::NEG_INFINITY));
            "NaN": "D" => Const(JValue::Double(f64::NAN));
        }),
        shim!(class "Ljava/lang/Number;" implements ["Ljava/io/Serializable;"]),
        shim!(class "Ljava/lang/StackTraceElement;" implements ["Ljava/io/Serializable;"]),
        shim!(interface "Ljava/io/FileFilter;"),
        shim!(interface "Ljava/time/temporal/TemporalAccessor;"),
        shim!(class "Ljava/time/Instant;" implements ["Ljava/time/temporal/TemporalAccessor;"]),
        shim!(class "Ljava/lang/ThreadGroup;" fields { name: "Ljava/lang/String;"; }),
        shim!(class "Ljava/lang/Thread;"),
        shim!(class "Ljava/lang/Thread$State;" extends "Ljava/lang/Enum;"),
        shim!("Ljava/time/format/FormatStyle;", Some("Ljava/lang/Enum;"), &[], 0, [
            sdef!("SHORT", "Ljava/time/format/FormatStyle;", ShimValue::Lazy(|vm| {
                native::alloc(vm, "Ljava/time/format/FormatStyle;", crate::vm::object::Native::Enum {
                    name: "SHORT".into(), ordinal: 3,
                }).unwrap_or(JValue::Null)
            }))
        ]),
        shim!(class "Ljava/security/AccessController;"),
        shim!(interface "Ljava/security/PrivilegedAction;"),
        shim!(class "Ljava/security/MessageDigest;"),
        shim!(class "Ljava/security/SecureRandom;" extends "Ljava/util/Random;"),
        shim!(class "Ljava/security/SecureRandomSpi;" implements ["Ljava/io/Serializable;"] flags (ACC_ABSTRACT)),
        shim!(interface "Ljava/util/concurrent/ConcurrentMap;" extends ["Ljava/util/Map;"]),
        shim!(interface "Ljava/util/concurrent/ConcurrentNavigableMap;" extends ["Ljava/util/concurrent/ConcurrentMap;", "Ljava/util/NavigableMap;"]),
        shim!(class "Ljava/util/IdentityHashMap;" extends "Ljava/util/AbstractMap;" implements ["Ljava/util/Map;", "Ljava/io/Serializable;", "Ljava/lang/Cloneable;"]),
        shim!(class "Ljava/util/concurrent/ConcurrentHashMap;" extends "Ljava/util/AbstractMap;" implements ["Ljava/util/concurrent/ConcurrentMap;", "Ljava/io/Serializable;"]),
        shim!(interface "Ljava/security/Key;"),
        shim!(interface "Ljava/security/spec/AlgorithmParameterSpec;"),
        shim!(class "Ljavax/crypto/Cipher;"),
        shim!(interface "Ljavax/crypto/SecretKey;" extends ["Ljava/security/Key;"]),
        shim!(class "Ljavax/crypto/spec/SecretKeySpec;" implements ["Ljavax/crypto/SecretKey;", "Ljava/security/spec/AlgorithmParameterSpec;"]),
        shim!(class "Ljavax/crypto/spec/IvParameterSpec;" implements ["Ljava/security/spec/AlgorithmParameterSpec;"]),
        shim!(class "Ljavax/crypto/spec/GCMParameterSpec;" implements ["Ljava/security/spec/AlgorithmParameterSpec;"]),
        shim!(class "Ljava/util/Collection;" extends "Ljava/lang/Iterable;" flags (ACC_INTERFACE | ACC_ABSTRACT)),
        shim!(class "Ljava/util/List;" extends "Ljava/util/Collection;" flags (ACC_INTERFACE | ACC_ABSTRACT)),
        shim!(class "Ljava/util/Set;" extends "Ljava/util/Collection;" flags (ACC_INTERFACE | ACC_ABSTRACT)),
        shim!(class "Ljava/util/Collections$SetFromMap;" implements ["Ljava/util/Set;"]),
        shim!(class "Ljava/util/SortedSet;" extends "Ljava/util/Set;" flags (ACC_INTERFACE | ACC_ABSTRACT)),
        shim!(class "Ljava/util/NavigableSet;" extends "Ljava/util/SortedSet;" flags (ACC_INTERFACE | ACC_ABSTRACT)),
        shim!(class "Ljava/util/Map;" flags (ACC_INTERFACE | ACC_ABSTRACT)),
        shim!(class "Ljava/util/SortedMap;" extends "Ljava/util/Map;" flags (ACC_INTERFACE | ACC_ABSTRACT)),
        shim!(class "Ljava/util/NavigableMap;" extends "Ljava/util/SortedMap;" flags (ACC_INTERFACE | ACC_ABSTRACT)),
        shim!(class "Ljava/util/Map$Entry;" flags (ACC_INTERFACE | ACC_ABSTRACT)),
        shim!(class "Ljava/util/TimerTask;" implements ["Ljava/lang/Runnable;"] flags (ACC_ABSTRACT)),
        shim!(class "Ljava/util/Enumeration;" flags (ACC_INTERFACE | ACC_ABSTRACT)),
        shim!(class "Ljava/util/Iterator;" flags (ACC_INTERFACE | ACC_ABSTRACT)),
        shim!(class "Ljava/util/ListIterator;" extends "Ljava/util/Iterator;" flags (ACC_INTERFACE | ACC_ABSTRACT)),
        shim!(class "Ljava/util/Comparator;" flags (ACC_INTERFACE | ACC_ABSTRACT)),
        shim!(class "Ljava/util/RandomAccess;" flags (ACC_INTERFACE | ACC_ABSTRACT)),
        shim!(class "Ljava/util/AbstractSequentialList;" extends "Ljava/util/AbstractList;" flags (ACC_ABSTRACT)),
        shim!(class "Ljava/util/LinkedList;" extends "Ljava/util/AbstractSequentialList;" implements ["Ljava/util/List;", "Ljava/util/Deque;", "Ljava/lang/Cloneable;", "Ljava/io/Serializable;"]),
        shim!(class "Ljava/util/ArrayList;" extends "Ljava/util/AbstractList;" implements ["Ljava/util/List;", "Ljava/util/RandomAccess;", "Ljava/lang/Cloneable;", "Ljava/io/Serializable;"]),
        shim!(class "Ljava/util/AbstractList;" extends "Ljava/util/AbstractCollection;" implements ["Ljava/util/List;"]),
        shim!(class "Ljava/util/AbstractCollection;" extends "Ljava/util/Collection;"),
        shim!(class "Ljava/util/AbstractMap;" implements ["Ljava/util/Map;"] flags (ACC_ABSTRACT)),
        shim!(class "Ljava/util/EnumMap;" extends "Ljava/util/AbstractMap;" implements ["Ljava/io/Serializable;", "Ljava/lang/Cloneable;"] fields { keyType: "Ljava/lang/Class;"; }),
        shim!(class "Ljava/util/WeakHashMap;" extends "Ljava/util/AbstractMap;"),
        shim!(class "Ljava/util/Dictionary;" flags (ACC_ABSTRACT)),
        shim!(class "Ljava/util/Hashtable;" extends "Ljava/util/Dictionary;" implements ["Ljava/util/Map;", "Ljava/lang/Cloneable;", "Ljava/io/Serializable;"]),
        shim!(class "Ljava/util/Properties;" extends "Ljava/util/Hashtable;"),
        shim!(interface "Ljava/util/function/Function;"),
        shim!(interface "Ljava/util/function/BiFunction;"),
        shim!(interface "Ljava/util/function/Supplier;"),
        shim!(interface "Ljava/util/function/Consumer;"),
        shim!(interface "Ljava/util/function/BiConsumer;"),
        shim!(interface "Ljava/util/function/Predicate;"),
        shim!(interface "Ljava/util/stream/Stream;"),
        shim!(interface "Ljava/util/stream/IntStream;"),
        shim!(interface "Ljava/util/function/ToDoubleFunction;"),
        shim!(interface "Ljava/util/function/UnaryOperator;" extends ["Ljava/util/function/Function;"]),
        shim!(class "Ljava/util/AbstractSet;" extends "Ljava/util/AbstractCollection;" implements ["Ljava/util/Set;"]),
        shim!(class "Ljava/util/HashMap;" extends "Ljava/util/AbstractMap;" implements ["Ljava/util/Map;", "Ljava/lang/Cloneable;", "Ljava/io/Serializable;"]),
        shim!(class "Ljava/util/LinkedHashMap;" extends "Ljava/util/HashMap;" implements ["Ljava/util/Map;"]),
        shim!(class "Ljava/util/HashSet;" extends "Ljava/util/AbstractSet;" implements ["Ljava/util/Set;", "Ljava/lang/Cloneable;", "Ljava/io/Serializable;"]),
        shim!(class "Ljava/util/TreeSet;" extends "Ljava/util/AbstractSet;" implements ["Ljava/util/NavigableSet;", "Ljava/util/SortedSet;", "Ljava/util/Set;", "Ljava/lang/Cloneable;", "Ljava/io/Serializable;"]),
        shim!(class "Ljava/util/RegularEnumSet;" extends "Ljava/util/EnumSet;" fields { elementType: "Ljava/lang/Class;"; }),
        shim!(class "Ljava/util/EnumSet;" extends "Ljava/util/AbstractSet;" implements ["Ljava/io/Serializable;", "Ljava/lang/Cloneable;"] flags (ACC_ABSTRACT)),
        shim!(class "Ljava/util/LinkedHashSet;" extends "Ljava/util/HashSet;" implements ["Ljava/util/Set;", "Ljava/lang/Cloneable;", "Ljava/io/Serializable;"]),
        shim!(class "Ljava/util/Collections;"),
        shim!(class "Ljava/util/Arrays;"),
        shim!(class "Ljava/util/Objects;"),
        shim!(class "Ljava/util/Locale;" implements ["Ljava/io/Serializable;", "Ljava/lang/Cloneable;"] statics {
            "ROOT" => Lazy(native::lazy_opaque_locale);
            "ENGLISH" => Lazy(native::lazy_opaque_locale);
            "FRENCH" => Lazy(native::lazy_locale_french);
            "US" => Lazy(native::lazy_locale_us);
            "UK" => Lazy(native::lazy_locale_uk);
            "CANADA" => Lazy(native::lazy_locale_canada);
            "JAPAN" => Lazy(native::lazy_locale_japan);
            "KOREA" => Lazy(native::lazy_locale_korea);
            "CHINA" => Lazy(native::lazy_locale_china);
            "FRANCE" => Lazy(native::lazy_locale_france);
            "GERMANY" => Lazy(native::lazy_locale_germany);
            "ITALIAN" => Lazy(native::lazy_locale_italian);
            "ITALY" => Lazy(native::lazy_locale_italy);
        }),
        shim!(class "Ljava/util/TimeZone;" implements ["Ljava/io/Serializable;", "Ljava/lang/Cloneable;"]),
        shim!(class "Ljava/util/ArrayDeque;" extends "Ljava/util/AbstractCollection;" implements ["Ljava/util/Deque;", "Ljava/lang/Cloneable;", "Ljava/io/Serializable;"]),
        shim!(class "Ljava/util/Deque;" extends "Ljava/util/Queue;" flags (ACC_INTERFACE | ACC_ABSTRACT)),
        shim!(class "Ljava/util/Queue;" extends "Ljava/util/Collection;" flags (ACC_INTERFACE | ACC_ABSTRACT)),
        shim!(class "Ljava/util/concurrent/BlockingQueue;" extends "Ljava/util/Queue;" flags (ACC_INTERFACE | ACC_ABSTRACT)),
        shim!("Ljava/util/Optional;", Some("Ljava/lang/Object;"), &[], 0,
            [sdef!("EMPTY", "Ljava/util/Optional;", ShimValue::Const(JValue::Null))],
            fields = [("value", "Ljava/lang/Object;")]),
        shim!(class "Ljava/util/concurrent/ConcurrentLinkedQueue;" extends "Ljava/util/AbstractCollection;" implements ["Ljava/util/Queue;", "Ljava/io/Serializable;"]),
        shim!(class "Ljava/util/concurrent/LinkedBlockingQueue;" extends "Ljava/util/AbstractCollection;" implements ["Ljava/util/concurrent/BlockingQueue;", "Ljava/io/Serializable;"]),
        shim!(class "Ljava/util/concurrent/ThreadFactory;" flags (ACC_INTERFACE | ACC_ABSTRACT)),
        shim!(class "Ljava/util/concurrent/Callable;" flags (ACC_INTERFACE | ACC_ABSTRACT)),
        shim!(class "Ljava/util/concurrent/Executor;" flags (ACC_INTERFACE | ACC_ABSTRACT)),
        shim!(class "Ljava/util/concurrent/Executors;"),
        shim!(class "Ljava/util/concurrent/ExecutorService;" implements ["Ljava/util/concurrent/Executor;"] flags (ACC_INTERFACE | ACC_ABSTRACT)),
        shim!(class "Ljava/util/concurrent/AbstractExecutorService;" implements ["Ljava/util/concurrent/ExecutorService;"] flags (ACC_ABSTRACT)),
        shim!(class "Ljava/util/concurrent/ThreadPoolExecutor;" extends "Ljava/util/concurrent/AbstractExecutorService;"),
        shim!(class "Ljava/util/concurrent/RejectedExecutionHandler;" flags (ACC_INTERFACE | ACC_ABSTRACT)),
        shim!(class "Ljava/util/concurrent/ThreadPoolExecutor$AbortPolicy;" implements ["Ljava/util/concurrent/RejectedExecutionHandler;"]),
        shim!(class "Ljava/util/concurrent/RejectedExecutionException;" extends "Ljava/lang/RuntimeException;"),
        shim!(class "Ldexvm/internal/ExecutorWorker;" implements ["Ljava/lang/Runnable;"]),
        shim!(class "Ldexvm/internal/ExecutorFuture;" implements ["Ljava/lang/Runnable;", "Ljava/util/concurrent/Future;"]),
        shim!(class "Ljava/util/concurrent/ExecutionException;" extends "Ljava/lang/Exception;"),
        shim!(class "Ljava/util/PriorityQueue;" extends "Ljava/util/AbstractCollection;" implements ["Ljava/util/Queue;", "Ljava/io/Serializable;"]),
        shim!(class "Ljava/text/DateFormat;"),
        shim!(class "Ljava/text/SimpleDateFormat;" extends "Ljava/text/DateFormat;"),
        shim!(class "Ljava/text/ParsePosition;"),
        shim!(interface "Ljava/util/concurrent/locks/Lock;"),
        shim!(class "Ljava/util/concurrent/locks/ReentrantLock;" implements ["Ljava/util/concurrent/locks/Lock;", "Ljava/io/Serializable;"]),
        shim!(interface "Ljava/util/concurrent/locks/Condition;"),
        shim!(class "Ljava/nio/charset/Charset;" implements ["Ljava/io/Serializable;", "Ljava/lang/Comparable;"]),
        charset_constants!("Ljava/nio/charset/StandardCharsets;"),
        shim!(class "Ljava/util/regex/Pattern;" implements ["Ljava/io/Serializable;"]),
        shim!(class "Ljava/util/regex/Matcher;"),
        shim!(class "Ljava/util/Random;" implements ["Ljava/io/Serializable;"]),
        shim!(class "Ljava/util/Date;" implements ["Ljava/io/Serializable;", "Ljava/lang/Cloneable;", "Ljava/lang/Comparable;"]),
        shim!(class "Ljava/lang/reflect/GenericDeclaration;" flags (ACC_INTERFACE | ACC_ABSTRACT)),
        shim!(class "Ljava/lang/reflect/Type;" flags (ACC_INTERFACE | ACC_ABSTRACT)),
        shim!(class "Ljava/lang/reflect/ParameterizedType;" implements ["Ljava/lang/reflect/Type;"] flags (ACC_INTERFACE | ACC_ABSTRACT)),
        shim!(class "Ljava/lang/reflect/TypeVariable;" implements ["Ljava/lang/reflect/Type;", "Ljava/lang/reflect/AnnotatedElement;"] flags (ACC_INTERFACE | ACC_ABSTRACT)),
        shim!(class "Ljava/lang/reflect/GenericArrayType;" implements ["Ljava/lang/reflect/Type;"] flags (ACC_INTERFACE | ACC_ABSTRACT)),
        shim!(class "Ljava/lang/reflect/WildcardType;" implements ["Ljava/lang/reflect/Type;"] flags (ACC_INTERFACE | ACC_ABSTRACT)),
        shim!(class "Llibcore/reflect/TypeVariableImpl;" implements ["Ljava/lang/reflect/TypeVariable;"]),
        shim!(class "Llibcore/reflect/GenericArrayTypeImpl;" implements ["Ljava/lang/reflect/GenericArrayType;"]),
        shim!(class "Llibcore/reflect/ParameterizedTypeImpl;" implements ["Ljava/lang/reflect/ParameterizedType;"]),
        shim!(class "Llibcore/reflect/WildcardTypeImpl;" implements ["Ljava/lang/reflect/WildcardType;"]),
        shim!(class "Ljava/lang/reflect/AnnotatedElement;" flags (ACC_INTERFACE | ACC_ABSTRACT)),
        shim!(class "Ljava/lang/Appendable;" flags (ACC_INTERFACE | ACC_ABSTRACT)),
        shim!(class "Ljava/io/Closeable;" implements ["Ljava/lang/AutoCloseable;"] flags (ACC_INTERFACE | ACC_ABSTRACT)),
        shim!(class "Ljava/io/Flushable;" flags (ACC_INTERFACE | ACC_ABSTRACT)),
        // kotlin stdlib host shims
        shim!(interface "Lkotlin/Lazy;" extends ["Ljava/io/Serializable;"]),
        shim!(class "Lkotlin/SynchronizedLazyImpl;" implements ["Lkotlin/Lazy;", "Ljava/io/Serializable;"]),
        shim!(interface "Lkotlin/jvm/functions/Function0;"),
        shim!(interface "Lkotlin/jvm/functions/Function1;"),
        shim!(class "Lkotlin/LazyKt;"),
        shim!(class "Lkotlin/LazyThreadSafetyMode;" extends "Ljava/lang/Enum;" flags (ACC_PUBLIC | ACC_FINAL | ACC_ENUM) statics {
            "SYNCHRONIZED" => Lazy(native::lazy_lazy_mode_synchronized);
            "PUBLICATION" => Lazy(native::lazy_lazy_mode_publication);
            "NONE" => Lazy(native::lazy_lazy_mode_none);
        }),
        shim!(interface "Lkotlin/time/TimeSource;"),
        shim!(interface "Lkotlin/time/TimeSource$WithComparableMarks;" extends ["Lkotlin/time/TimeSource;"]),
        shim!(interface "Lkotlin/time/TimeMark;"),
        shim!(interface "Lkotlin/time/ComparableTimeMark;" extends ["Lkotlin/time/TimeMark;", "Ljava/lang/Comparable;"]),
        shim!(class "Lkotlin/time/TimeSource$Monotonic;" implements ["Lkotlin/time/TimeSource$WithComparableMarks;"] statics {
            "INSTANCE" => Lazy(native::lazy_monotonic_source);
        }),
        shim!(class "Lkotlin/time/TimeSource$Monotonic$ValueTimeMark;" implements ["Lkotlin/time/ComparableTimeMark;"]),
        shim!(class "Lkotlin/time/Duration;" statics {
            "Companion": "Lkotlin/time/Duration$Companion;" => Opaque();
        }),
        shim!(class "Lkotlin/time/Duration$Companion;"),
        shim!(class "Lkotlin/time/DurationUnit;" extends "Ljava/lang/Enum;" flags (ACC_PUBLIC | ACC_FINAL | ACC_ENUM) statics {
            "NANOSECONDS" => LazyOrdinal(0);
            "MICROSECONDS" => LazyOrdinal(1);
            "MILLISECONDS" => LazyOrdinal(2);
            "SECONDS" => LazyOrdinal(3);
            "MINUTES" => LazyOrdinal(4);
            "HOURS" => LazyOrdinal(5);
            "DAYS" => LazyOrdinal(6);
        }),
        shim!(class "Lkotlin/time/DurationKt;"),
        shim!(class "Lkotlin/text/Regex;" implements ["Ljava/io/Serializable;"] statics {
            "Companion": "Lkotlin/text/Regex$Companion;" => Lazy(native::lazy_regex_companion);
        }),
        shim!(class "Lkotlin/collections/CollectionsKt;"),
        shim!(class "Lkotlin/collections/IntIterator;" implements ["Ljava/util/Iterator;"]),
        shim!(class "Lkotlin/ranges/IntRange;" extends "Lkotlin/ranges/IntProgression;"),
        shim!(class "Lkotlin/comparisons/ComparisonsKt;"),
        shim!(class "Lkotlin/comparisons/ComparisonsKt$SelectorComparator;" implements ["Ljava/util/Comparator;"]),
        shim!(class "Lkotlin/jvm/internal/Intrinsics;"),
        shim!(class "Lkotlin/jvm/internal/Intrinsics$Kotlin;"),
        shim!(class "Lkotlin/Unit;" statics {
            "INSTANCE" => Lazy(native::lazy_unit_instance);
        }),
        shim!(class "Lkotlinx/coroutines/GlobalScope;" implements ["Lkotlinx/coroutines/CoroutineScope;"] statics {
            "INSTANCE" => Opaque();
        }),
        shim!(interface "Lkotlinx/coroutines/CoroutineScope;"),
        shim!(class "Lkotlinx/coroutines/channels/ChannelKt;"),
        shim!(interface "Lkotlinx/coroutines/channels/SendChannel;"),
        shim!(interface "Lkotlinx/coroutines/channels/ReceiveChannel;"),
        shim!(class "Lkotlinx/coroutines/flow/SharedFlowKt;"),
        shim!(class "Lkotlinx/coroutines/flow/SharedFlowImpl;" implements ["Lkotlinx/coroutines/flow/MutableSharedFlow;"] flags (ACC_FINAL)),
        shim!(class "Lkotlinx/coroutines/flow/StateFlowKt;"),
        shim!(class "Lkotlinx/coroutines/flow/FlowKt;"),
        shim!(interface "Lkotlinx/coroutines/flow/Flow;"),
        shim!(interface "Lkotlinx/coroutines/flow/FlowCollector;"),
        shim!(interface "Lkotlinx/coroutines/flow/SharedFlow;" extends ["Lkotlinx/coroutines/flow/Flow;"]),
        shim!(interface "Lkotlinx/coroutines/flow/StateFlow;" extends ["Lkotlinx/coroutines/flow/SharedFlow;"]),
        shim!(interface "Lkotlinx/coroutines/flow/MutableSharedFlow;" extends ["Lkotlinx/coroutines/flow/SharedFlow;", "Lkotlinx/coroutines/flow/FlowCollector;"]),
        shim!(interface "Lkotlinx/coroutines/flow/MutableStateFlow;" extends ["Lkotlinx/coroutines/flow/StateFlow;", "Lkotlinx/coroutines/flow/MutableSharedFlow;"]),
        shim!(class "Lkotlinx/coroutines/flow/StateFlowImpl;" implements ["Lkotlinx/coroutines/flow/MutableStateFlow;"] flags (ACC_FINAL)),
        shim!(class "Lkotlinx/coroutines/flow/ReadonlyStateFlow;" implements ["Lkotlinx/coroutines/flow/StateFlow;"] flags (ACC_FINAL)),
        shim!("Lkotlinx/coroutines/channels/BufferOverflow;", Some("Ljava/lang/Enum;"), &[], ACC_FINAL, [
            sdef!("SUSPEND", "Lkotlinx/coroutines/channels/BufferOverflow;", ShimValue::Lazy(|vm| {
                let Ok(class) = vm.ensure_class_by_desc("Lkotlinx/coroutines/channels/BufferOverflow;") else {return JValue::Null};
                JValue::Obj(vm.alloc_with_payload(class, Some(super::object::Native::Enum { name: "SUSPEND".into(), ordinal: 0 })))
            })),
            sdef!("DROP_OLDEST", "Lkotlinx/coroutines/channels/BufferOverflow;", ShimValue::Lazy(|vm| {
                let Ok(class) = vm.ensure_class_by_desc("Lkotlinx/coroutines/channels/BufferOverflow;") else {return JValue::Null};
                JValue::Obj(vm.alloc_with_payload(class, Some(super::object::Native::Enum { name: "DROP_OLDEST".into(), ordinal: 1 })))
            })),
            sdef!("DROP_LATEST", "Lkotlinx/coroutines/channels/BufferOverflow;", ShimValue::Lazy(|vm| {
                let Ok(class) = vm.ensure_class_by_desc("Lkotlinx/coroutines/channels/BufferOverflow;") else {return JValue::Null};
                JValue::Obj(vm.alloc_with_payload(class, Some(super::object::Native::Enum { name: "DROP_LATEST".into(), ordinal: 2 })))
            }))
        ]),
        shim!(interface "Lkotlinx/coroutines/channels/Channel;" extends ["Lkotlinx/coroutines/channels/SendChannel;", "Lkotlinx/coroutines/channels/ReceiveChannel;"]),
        shim!(interface "Lkotlinx/coroutines/channels/ChannelIterator;"),
        shim!(class "Lkotlinx/coroutines/channels/ChannelResult$Failed;"),
        shim!(class "Lkotlinx/coroutines/channels/ClosedSendChannelException;" extends "Ljava/lang/IllegalStateException;"),
        shim!(interface "Lkotlin/coroutines/CoroutineContext;"),
        shim!(interface "Lkotlin/coroutines/CoroutineContext$Key;"),
        shim!(interface "Lkotlin/coroutines/CoroutineContext$Element;" extends ["Lkotlin/coroutines/CoroutineContext;"]),
        shim!(class "Lkotlin/coroutines/AbstractCoroutineContextElement;" implements ["Lkotlin/coroutines/CoroutineContext$Element;"] flags (ACC_ABSTRACT)),
        shim!(class "Lkotlinx/coroutines/CoroutineDispatcher;" implements ["Lkotlin/coroutines/CoroutineContext;"] flags (ACC_ABSTRACT)),
        shim!(interface "Lkotlinx/coroutines/selects/SelectClause1;"),
        shim!(interface "Lkotlinx/coroutines/DisposableHandle;"),
        shim!(interface "Lkotlinx/coroutines/selects/SelectBuilder;"),
        shim!(class "Lkotlinx/coroutines/selects/SelectImplementation;" implements ["Lkotlinx/coroutines/selects/SelectBuilder;"]),
        shim!(
            "Lkotlinx/coroutines/Job;",
            None,
            &["Lkotlin/coroutines/CoroutineContext;"],
            ACC_INTERFACE | ACC_ABSTRACT,
            [sdef!(
                "Key",
                "Lkotlinx/coroutines/Job$Key;",
                ShimValue::Lazy(native::kotlinx::coroutines::lazy_job_key)
            )]
        ),
        shim!(class "Lkotlinx/coroutines/Job$Key;" implements ["Lkotlin/coroutines/CoroutineContext$Key;"] flags (ACC_FINAL)),
        shim!(interface "Lkotlin/jvm/internal/FunctionBase;"),
        shim!(interface "Lkotlinx/coroutines/CancellableContinuation;" extends ["Lkotlin/coroutines/Continuation;"]),
        shim!(interface "Lkotlin/reflect/KClassifier;"),
        shim!(class "Lkotlin/jvm/internal/ClassReference;" implements ["Lkotlin/reflect/KClass;", "Lkotlin/reflect/KClassifier;"]),
        shim!(class "Lkotlin/coroutines/jvm/internal/SuspendLambda;" extends "Lkotlin/coroutines/jvm/internal/ContinuationImpl;" implements ["Lkotlin/jvm/internal/FunctionBase;"]),
        shim!(class "Lkotlin/coroutines/jvm/internal/ContinuationImpl;" extends "Lkotlin/coroutines/jvm/internal/BaseContinuationImpl;"),
        shim!(class "Lkotlin/coroutines/jvm/internal/BaseContinuationImpl;" implements ["Lkotlin/coroutines/Continuation;"]),
        shim!(class "Lkotlin/coroutines/jvm/internal/RestrictedContinuationImpl;" extends "Lkotlin/coroutines/jvm/internal/BaseContinuationImpl;"),
        shim!(class "Lkotlin/coroutines/SafeContinuation;" implements ["Lkotlin/coroutines/Continuation;"]),
        shim!(interface "Lkotlin/coroutines/Continuation;"),
        shim!(class "Lkotlin/coroutines/intrinsics/IntrinsicsKt;"),
        shim!(class "Lkotlin/ResultKt;"),
        shim!(interface "Lkotlin/jvm/functions/Function2;"),
        shim!(class "Lokhttp3/CacheControl$Builder;"),
        shim!(class "Lkotlin/coroutines/CoroutineDispatcher;"),
        shim!(class "Lkotlin/Pair;" implements ["Ljava/io/Serializable;"]),
        shim!(class "Lkotlin/Result$Failure;"),
        shim!(class "Lkotlin/Result;" statics {
            "Companion": "Lkotlin/Result$Companion;" => Opaque();
        }),
        shim!(class "Lkotlin/Result$Companion;"),
        shim!(interface "Lkotlin/text/MatchResult;"),
        shim!(class "Lkotlin/text/MatcherMatchResult;" implements ["Lkotlin/text/MatchResult;"]),
        shim!(class "Lkotlin/TuplesKt;"),
        shim!(class "Lkotlin/ranges/RangesKt;"),
        shim!(class "Lkotlin/jvm/internal/DefaultConstructorMarker;"),
        shim!(class "Lkotlin/jvm/internal/StringCompanionObject;" statics {
            "INSTANCE" => Opaque();
        }),
    }
    feature = "serialization" => {
        // kotlinx.serialization JSON pipeline
        shim!(class "Lkotlinx/serialization/json/Json;" implements ["Ljava/io/Serializable;"] statics {
            "Default": "Lkotlinx/serialization/json/Json$Default;" => Lazy(native::lazy_json_default);
        }),
        shim!(class "Lkotlinx/serialization/json/JsonElement;" implements ["Ljava/io/Serializable;"] flags (ACC_ABSTRACT) statics {
            "Companion": "Lkotlinx/serialization/json/JsonElement$Companion;" => Lazy(native::lazy_json_element_companion);
        }),
        shim!(class "Lkotlinx/serialization/json/JsonElement$Companion;"),
        shim!(class "Lkotlinx/serialization/json/JsonObject;" extends "Lkotlinx/serialization/json/JsonElement;" statics {
            "Companion": "Lkotlinx/serialization/json/JsonObject$Companion;" => Lazy(native::lazy_json_object_companion);
        }),
        shim!(class "Lkotlinx/serialization/json/JsonObject$Companion;"),
        shim!(class "Lkotlinx/serialization/json/JsonArray;" extends "Lkotlinx/serialization/json/JsonElement;"),
        shim!(class "Lkotlinx/serialization/json/JsonPrimitive;" extends "Lkotlinx/serialization/json/JsonElement;" flags (ACC_ABSTRACT)),
        shim!(class "Lkotlinx/serialization/json/JsonNull;" extends "Lkotlinx/serialization/json/JsonPrimitive;"),
        shim!(class "Lkotlinx/serialization/json/JsonLiteral;" extends "Lkotlinx/serialization/json/JsonPrimitive;"),
        shim!(interface "Lkotlinx/serialization/SerializationStrategy;"),
        shim!(interface "Lkotlinx/serialization/DeserializationStrategy;"),
        shim!(interface "Lkotlinx/serialization/KSerializer;" extends ["Lkotlinx/serialization/SerializationStrategy;", "Lkotlinx/serialization/DeserializationStrategy;"]),
        shim!(interface "Lkotlinx/serialization/encoding/Decoder;"),
        shim!(interface "Lkotlinx/serialization/encoding/CompositeDecoder;" extends ["Lkotlinx/serialization/encoding/Decoder;"]),
        shim!(interface "Lkotlinx/serialization/encoding/Encoder;"),
        shim!(interface "Lkotlinx/serialization/encoding/CompositeEncoder;" extends ["Lkotlinx/serialization/encoding/Encoder;"]),
        shim!(interface "Lkotlinx/serialization/json/JsonDecoder;" extends ["Lkotlinx/serialization/encoding/Decoder;"]),
        shim!(interface "Lkotlinx/serialization/descriptors/SerialDescriptor;"),
        shim!(interface "Lkotlinx/serialization/internal/GeneratedSerializer;" extends ["Lkotlinx/serialization/KSerializer;"]),
        shim!(class "Lkotlinx/serialization/internal/PluginGeneratedSerialDescriptor;" implements ["Lkotlinx/serialization/descriptors/SerialDescriptor;"]),
        shim!(class "Lkotlinx/serialization/internal/ArrayListSerializer;" implements ["Lkotlinx/serialization/KSerializer;"]),
        shim!(class "Lkotlinx/serialization/json/okio/OkioStreamsKt;"),
        shim!(class "Lkotlinx/serialization/builtins/BuiltinSerializersKt;"),
        shim!(class "Lkotlinx/serialization/internal/PluginExceptionsKt;"),
        shim!(class "Lkotlinx/serialization/internal/SerializationConstructorMarker;" flags (ACC_FINAL)),
        primitive_serializer!(Boolean),
        shim!(class "Lkotlinx/serialization/json/JsonElementSerializer;" implements ["Lkotlinx/serialization/KSerializer;"] statics {
            "INSTANCE" => Lazy(native::lazy_json_element_serializer);
        }),
        primitive_serializer!(String),
        primitive_serializer!(Int),
        primitive_serializer!(Long),
        primitive_serializer!(Float),
        primitive_serializer!(Double),
    }
    feature = "kotlin" => {
        shim!(class "Lcom/squareup/zstd/okio/OkioZstd;"),
    }
    feature = "serialization" => {
        shim!(class "Lkotlinx/serialization/json/internal/StreamingJsonDecoder;" implements ["Lkotlinx/serialization/json/JsonDecoder;", "Lkotlinx/serialization/encoding/CompositeDecoder;"]),
        shim!(class "Lkotlinx/serialization/json/internal/StreamingJsonEncoder;" implements ["Lkotlinx/serialization/encoding/Encoder;", "Lkotlinx/serialization/encoding/CompositeEncoder;"]),
        shim!(class "Lkotlinx/serialization/UnknownFieldException;" extends "Ljava/lang/IllegalArgumentException;"),
    }
    all() => {
        // injekt DI
        shim!(class "Luy/kohesive/injekt/InjektKt;"),
        shim!(interface "Luy/kohesive/injekt/api/InjektScope;" extends ["Luy/kohesive/injekt/api/InjektFactory;"]),
        shim!(interface "Luy/kohesive/injekt/api/InjektFactory;"),
        shim!(interface "Luy/kohesive/injekt/api/InjektRegister;"),
        shim!(class "Luy/kohesive/injekt/api/FullTypeReference;"),
    }
    feature = "kotlin" => {
        // audit gap shim classes (kotlin)
        shim!(class "Lkotlin/ExceptionsKt;"),
        shim!(class "Lkotlin/NotImplementedError;" extends "Ljava/lang/RuntimeException;"),
        shim!(class "Lkotlin/Triple;"),
        shim!(class "Lkotlin/UByteArray;"),
        shim!(class "Lkotlin/UIntArray;"),
        shim!(class "Lkotlin/ULong;"),
        shim!(class "Lkotlin/UnsignedKt;"),
        shim!(class "Lkotlin/collections/ArrayDeque;" implements ["Ljava/util/List;"]),
        shim!(class "Lkotlin/collections/CharIterator;"),
        shim!(interface "Lkotlin/collections/Grouping;"),
        shim!(class "Lkotlin/collections/GroupingKt;"),
        shim!(class "Lkotlin/collections/IndexedValue;"),
        shim!(class "Lkotlin/concurrent/ThreadsKt;"),
        shim!(class "Lkotlin/coroutines/jvm/internal/DebugProbesKt;"),
        shim!(class "Lkotlin/coroutines/jvm/internal/RestrictedSuspendLambda;" extends "Lkotlin/coroutines/jvm/internal/RestrictedContinuationImpl;" implements ["Lkotlin/jvm/internal/FunctionBase;"]),
        shim!(class "Lkotlin/internal/ProgressionUtilKt;"),
        shim!(class "Lkotlin/io/ByteStreamsKt;"),
        shim!(class "Lkotlin/io/TextStreamsKt;"),
        shim!(class "Lkotlin/jdk7/AutoCloseableKt;"),
        shim!(interface "Lkotlin/jvm/functions/Function3;"),
        shim!(interface "Lkotlin/jvm/functions/Function4;"),
        kotlin_function!(5),
        kotlin_function!(6),
        kotlin_function!(7),
        kotlin_function!(8),
        kotlin_function!(9),
        kotlin_function!(10),
        kotlin_function!(11),
        kotlin_function!(12),
        kotlin_function!(13),
        kotlin_function!(14),
        kotlin_function!(15),
        kotlin_function!(16),
        kotlin_function!(17),
        kotlin_function!(18),
        kotlin_function!(19),
        kotlin_function!(20),
        kotlin_function!(21),
        kotlin_function!(22),
        shim!(class "Lkotlin/jvm/internal/CollectionToArray;"),
        shim!(class "Lkotlin/jvm/internal/FunctionReferenceImpl;"),
        shim!(class "Lkotlin/jvm/internal/MutablePropertyReference1Impl;"),
        shim!(class "Lkotlin/jvm/internal/PropertyReference0Impl;"),
        shim!(class "Lkotlin/jvm/internal/PropertyReference1Impl;"),
        shim!(class "Lkotlin/jvm/internal/Ref$BooleanRef;" fields { element: boolean; }),
        shim!(class "Lkotlin/jvm/internal/Ref$ByteRef;" fields { element: byte; }),
        shim!(class "Lkotlin/jvm/internal/Ref$CharRef;" fields { element: char; }),
        shim!(class "Lkotlin/jvm/internal/Ref$DoubleRef;" fields { element: double; }),
        shim!(class "Lkotlin/jvm/internal/Ref$FloatRef;" fields { element: float; }),
        shim!(class "Lkotlin/jvm/internal/Ref$IntRef;" fields { element: int; }),
        shim!(class "Lkotlin/jvm/internal/Ref$LongRef;" fields { element: long; }),
        shim!(class "Lkotlin/jvm/internal/Ref$ObjectRef;" fields { element: "Ljava/lang/Object;"; }),
        shim!(class "Lkotlin/jvm/internal/Ref$ShortRef;" fields { element: short; }),
        shim!(class "Lkotlin/jvm/internal/Reflection;"),
        shim!(class "Lkotlin/jvm/internal/SpreadBuilder;"),
        shim!(class "Lkotlin/math/MathKt;"),
        shim!(class "Lkotlin/random/Random;" statics {
            "Default": "Lkotlin/random/Random$Default;" => Opaque();
        }),
        shim!(class "Lkotlin/random/Random$Default;" extends "Lkotlin/random/Random;"),
        shim!(class "Lkotlin/random/RandomKt;"),
        shim!(class "Lkotlin/random/URandomKt;"),
        shim!(class "Lkotlin/ranges/CharRange;" implements ["Ljava/lang/Iterable;"]),
        shim!(class "Lkotlin/ranges/IntProgression;" implements ["Ljava/lang/Iterable;"]),
        shim!(interface "Lkotlin/ranges/ClosedFloatingPointRange;" extends ["Lkotlin/ranges/ClosedRange;"]),
        shim!(class "Lkotlin/ranges/ClosedDoubleRange;" implements ["Lkotlin/ranges/ClosedFloatingPointRange;"]),
        shim!(interface "Lkotlin/ranges/ClosedRange;"),
        shim!(class "Lkotlin/ranges/LongRange;"),
        shim!(interface "Lkotlin/reflect/KClass;"),
        shim!(interface "Lkotlin/reflect/KProperty;"),
        shim!(interface "Lkotlin/reflect/KType;"),
        shim!(class "Lkotlin/reflect/KTypeProjection$Companion;"),
        shim!(interface "Lkotlin/sequences/Sequence;"),
        shim!(class "Lkotlin/sequences/SequenceScope;"),
        shim!(class "Lkotlin/sequences/SequencesKt;"),
        shim!(class "Lkotlin/text/HexExtensionsKt;"),
        shim!(class "Lkotlin/text/HexFormat;" statics {
            "Companion": "Lkotlin/text/HexFormat$Companion;" => Lazy(native::lazy_hex_format_companion);
        }),
        shim!(class "Lkotlin/text/HexFormat$BytesHexFormat;"),
        shim!(class "Lkotlin/text/HexFormat$Builder;"),
        shim!(class "Lkotlin/text/HexFormat$BytesHexFormat$Builder;"),
        shim!(class "Lkotlin/text/HexFormat$Companion;"),
        shim!(class "Lkotlin/text/MatchGroup;"),
        shim!(interface "Lkotlin/text/MatchGroupCollection;" extends ["Ljava/util/Collection;"]),
        shim!(class "Lkotlin/text/MatcherMatchResult$groups$1;" implements ["Lkotlin/text/MatchGroupCollection;"]),
        shim!(class "Lkotlin/text/MatchResult$Destructured;"),
        shim!(class "Lkotlin/text/Regex$Companion;"),
        shim!(class "Lkotlin/text/UStringsKt;"),
        shim!(class "Lkotlin/time/Clock$System;" statics {
            "INSTANCE" => Opaque();
        }),
        shim!(class "Lkotlin/time/Instant$Companion;"),
        shim!(class "Lkotlin/time/Instant;" statics {
            "Companion": "Lkotlin/time/Instant$Companion;" => Opaque();
        }),
        shim!(class "Lkotlin/time/jdk8/InstantConversionsJDK8Kt;"),
    }
    feature = "android" => {
        // audit gap shim classes (android)
        shim!(class "Landroid/graphics/drawable/ClipDrawable;" extends "Landroid/graphics/drawable/Drawable;" fields {
            drawable: "Landroid/graphics/drawable/Drawable;";
            gravity: int;
            orientation: int;
        }),
        shim!(class "Landroid/text/style/StyleSpan;" fields { style: int; }),
        shim!(interface "Landroid/view/View$OnFocusChangeListener;"),
        shim!(class "Landroid/graphics/drawable/Drawable;" fields { level: int; }),
        shim!(class "Landroid/graphics/drawable/GradientDrawable;" extends "Landroid/graphics/drawable/Drawable;"),
        shim!("Landroid/graphics/drawable/GradientDrawable$Orientation;", Some("Ljava/lang/Enum;"), &[], 0, [
            sdef!("TOP_BOTTOM", "Landroid/graphics/drawable/GradientDrawable$Orientation;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/drawable/GradientDrawable$Orientation;", "TOP_BOTTOM", 0))),
            sdef!("TR_BL", "Landroid/graphics/drawable/GradientDrawable$Orientation;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/drawable/GradientDrawable$Orientation;", "TR_BL", 1))),
            sdef!("RIGHT_LEFT", "Landroid/graphics/drawable/GradientDrawable$Orientation;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/drawable/GradientDrawable$Orientation;", "RIGHT_LEFT", 2))),
            sdef!("BR_TL", "Landroid/graphics/drawable/GradientDrawable$Orientation;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/drawable/GradientDrawable$Orientation;", "BR_TL", 3))),
            sdef!("BOTTOM_TOP", "Landroid/graphics/drawable/GradientDrawable$Orientation;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/drawable/GradientDrawable$Orientation;", "BOTTOM_TOP", 4))),
            sdef!("BL_TR", "Landroid/graphics/drawable/GradientDrawable$Orientation;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/drawable/GradientDrawable$Orientation;", "BL_TR", 5))),
            sdef!("LEFT_RIGHT", "Landroid/graphics/drawable/GradientDrawable$Orientation;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/drawable/GradientDrawable$Orientation;", "LEFT_RIGHT", 6))),
            sdef!("TL_BR", "Landroid/graphics/drawable/GradientDrawable$Orientation;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/drawable/GradientDrawable$Orientation;", "TL_BR", 7)))
        ]),
        shim!(class "Landroid/graphics/drawable/LayerDrawable;" extends "Landroid/graphics/drawable/Drawable;" fields {
            layers: "[Landroid/graphics/drawable/Drawable;";
            ids: "[I";
        }),
        shim!(class "Landroid/graphics/drawable/ColorDrawable;" extends "Landroid/graphics/drawable/Drawable;"),
        shim!(class "Landroid/app/UiModeManager;"),
        shim!(class "Landroid/app/ActivityManager;"),
        shim!(class "Landroid/app/ActivityManager$MemoryInfo;" fields {
            totalMem: long;
            availMem: long;
            threshold: long;
            lowMemory: boolean;
        }),
        shim!(class "Landroid/content/ComponentName;" fields {
            packageName: "Ljava/lang/String;";
            className: "Ljava/lang/String;";
        }),
        shim!(class "Landroid/content/res/Resources$Theme;" flags (ACC_FINAL) fields {
            resources: "Landroid/content/res/Resources;";
            styleId: int;
            force: boolean;
        }),
        shim!(class "Landroid/content/res/Resources;"),
        shim!(class "Landroid/graphics/Bitmap;"),
        shim!(
            "Landroid/graphics/Bitmap$CompressFormat;",
            Some("Ljava/lang/Enum;"),
            &[],
            0,
            [
                sdef!("JPEG", "I", ShimValue::Const(JValue::Int(0))),
                sdef!("PNG", "I", ShimValue::Const(JValue::Int(1))),
                sdef!("WEBP", "I", ShimValue::Const(JValue::Int(2))),
                sdef!("WEBP_LOSSY", "I", ShimValue::Const(JValue::Int(3))),
                sdef!("WEBP_LOSSLESS", "I", ShimValue::Const(JValue::Int(4))),
                sdef!("JPEG", "Landroid/graphics/Bitmap$CompressFormat;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/Bitmap$CompressFormat;", "JPEG", 0))),
                sdef!("PNG", "Landroid/graphics/Bitmap$CompressFormat;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/Bitmap$CompressFormat;", "PNG", 1))),
                sdef!("WEBP", "Landroid/graphics/Bitmap$CompressFormat;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/Bitmap$CompressFormat;", "WEBP", 2))),
                sdef!("WEBP_LOSSY", "Landroid/graphics/Bitmap$CompressFormat;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/Bitmap$CompressFormat;", "WEBP_LOSSY", 3))),
                sdef!("WEBP_LOSSLESS", "Landroid/graphics/Bitmap$CompressFormat;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/Bitmap$CompressFormat;", "WEBP_LOSSLESS", 4))),
            ]
        ),
        shim!(
            "Landroid/graphics/Bitmap$Config;",
            Some("Ljava/lang/Enum;"),
            &[],
            0,
            [
                sdef!("ARGB_8888", "I", ShimValue::Const(JValue::Int(0))),
                sdef!("ALPHA_8", "I", ShimValue::Const(JValue::Int(1))),
                sdef!("RGB_565", "I", ShimValue::Const(JValue::Int(2))),
                sdef!("ARGB_4444", "I", ShimValue::Const(JValue::Int(3))),
                sdef!("HARDWARE", "I", ShimValue::Const(JValue::Int(4))),
                sdef!("ARGB_8888", "Landroid/graphics/Bitmap$Config;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/Bitmap$Config;", "ARGB_8888", 0))),
                sdef!("ALPHA_8", "Landroid/graphics/Bitmap$Config;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/Bitmap$Config;", "ALPHA_8", 1))),
                sdef!("RGB_565", "Landroid/graphics/Bitmap$Config;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/Bitmap$Config;", "RGB_565", 2))),
                sdef!("ARGB_4444", "Landroid/graphics/Bitmap$Config;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/Bitmap$Config;", "ARGB_4444", 3))),
                sdef!("HARDWARE", "Landroid/graphics/Bitmap$Config;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/Bitmap$Config;", "HARDWARE", 4))),
            ]
        ),
        shim!(class "Landroid/graphics/BitmapFactory;"),
        shim!(class "Landroid/graphics/BitmapFactory$Options;" fields {
            inJustDecodeBounds: boolean;
            inSampleSize: int;
            outWidth: int;
            outHeight: int;
        }),
        shim!(class "Landroid/graphics/Canvas;"),
        shim!(class "Landroid/graphics/ImageDecoder;"),
        shim!(class "Landroid/graphics/Paint;" fields {
            shader: "Landroid/graphics/Shader;";
            flags: int;
            cap: int;
            join: int;
            align: int;
            spacing: float;
            typeface: "Landroid/graphics/Typeface;";
        }),
        shim!(class "Landroid/graphics/Paint$FontMetrics;" fields {
            top: float;
            ascent: float;
            descent: float;
            bottom: float;
            leading: float;
        }),
        shim!(class "Landroid/graphics/RectF;" fields {
            left: float;
            top: float;
            right: float;
            bottom: float;
        }),
        shim!(class "Landroid/graphics/Path;" fields { pathData: "Ljava/lang/String;"; }),
        shim!(class "Landroid/graphics/Matrix;" fields {
            sx: float;
            sy: float;
            dx: float;
            dy: float;
        }),
        shim!(class "Landroid/graphics/Shader;" fields {
            sx: float;
            sy: float;
            dx: float;
            dy: float;
        }),
        shim!(class "Landroid/graphics/LinearGradient;" extends "Landroid/graphics/Shader;"),
        shim!(class "Landroid/graphics/RadialGradient;" extends "Landroid/graphics/Shader;"),
        shim!(class "Landroid/graphics/BitmapShader;" extends "Landroid/graphics/Shader;"),
        shim!(
            "Landroid/graphics/Paint$Style;",
            Some("Ljava/lang/Enum;"),
            &[],
            0,
            [
                sdef!("FILL", "Landroid/graphics/Paint$Style;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/Paint$Style;", "FILL", 0))),
                sdef!("STROKE", "Landroid/graphics/Paint$Style;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/Paint$Style;", "STROKE", 1))),
                sdef!("FILL_AND_STROKE", "Landroid/graphics/Paint$Style;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/Paint$Style;", "FILL_AND_STROKE", 2))),
            ]
        ),
        shim!("Landroid/graphics/Paint$Align;", Some("Ljava/lang/Enum;"), &[], 0, [
            sdef!("LEFT", "Landroid/graphics/Paint$Align;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/Paint$Align;", "LEFT", 0))),
            sdef!("CENTER", "Landroid/graphics/Paint$Align;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/Paint$Align;", "CENTER", 1))),
            sdef!("RIGHT", "Landroid/graphics/Paint$Align;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/Paint$Align;", "RIGHT", 2))),
        ]),
        shim!("Landroid/graphics/Shader$TileMode;", Some("Ljava/lang/Enum;"), &[], 0, [
            sdef!("CLAMP", "Landroid/graphics/Shader$TileMode;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/Shader$TileMode;", "CLAMP", 0))),
            sdef!("REPEAT", "Landroid/graphics/Shader$TileMode;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/Shader$TileMode;", "REPEAT", 1))),
            sdef!("MIRROR", "Landroid/graphics/Shader$TileMode;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/Shader$TileMode;", "MIRROR", 2))),
            sdef!("DECAL", "Landroid/graphics/Shader$TileMode;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/Shader$TileMode;", "DECAL", 3))),
        ]),
        shim!("Landroid/graphics/Paint$Cap;", Some("Ljava/lang/Enum;"), &[], 0, [
            sdef!("BUTT", "Landroid/graphics/Paint$Cap;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/Paint$Cap;", "BUTT", 0))),
            sdef!("ROUND", "Landroid/graphics/Paint$Cap;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/Paint$Cap;", "ROUND", 1))),
            sdef!("SQUARE", "Landroid/graphics/Paint$Cap;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/Paint$Cap;", "SQUARE", 2))),
        ]),
        shim!("Landroid/graphics/Paint$Join;", Some("Ljava/lang/Enum;"), &[], 0, [
            sdef!("MITER", "Landroid/graphics/Paint$Join;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/Paint$Join;", "MITER", 0))),
            sdef!("ROUND", "Landroid/graphics/Paint$Join;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/Paint$Join;", "ROUND", 1))),
            sdef!("BEVEL", "Landroid/graphics/Paint$Join;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/Paint$Join;", "BEVEL", 2))),
        ]),
        shim!(class "Landroid/graphics/Rect;"),
        shim!(
            "Landroid/graphics/Typeface;", Some("Ljava/lang/Object;"), &[], 0, [
                sdef!("DEFAULT", "Landroid/graphics/Typeface;", ShimValue::Lazy(|vm| typeface(vm, 0))),
                sdef!("MONOSPACE", "Landroid/graphics/Typeface;", ShimValue::Lazy(|vm| typeface(vm, 0))),
                sdef!("SANS_SERIF", "Landroid/graphics/Typeface;", ShimValue::Lazy(|vm| typeface(vm, 0))),
                sdef!("SERIF", "Landroid/graphics/Typeface;", ShimValue::Lazy(|vm| typeface(vm, 0))),
                sdef!("DEFAULT_BOLD", "Landroid/graphics/Typeface;", ShimValue::Lazy(|vm| typeface(vm, 1)))
            ], fields = [("style", "I"), ("assetName", "Ljava/lang/String;"), ("family", "Ljava/lang/String;")]
        ),
        shim!(class "Landroid/graphics/pdf/PdfRenderer;"),
        shim!(class "Landroid/graphics/pdf/PdfRenderer$Page;"),
        shim!(class "Landroid/icu/text/BreakIterator;"),
        shim!(class "Landroid/icu/text/Collator;"),
        shim!(class "Landroid/icu/text/Normalizer2;"),
        shim!(class "Landroid/icu/text/RuleBasedCollator;" extends "Landroid/icu/text/Collator;"),
        shim!(class "Landroid/icu/text/SearchIterator;"),
        shim!(class "Landroid/icu/text/StringSearch;" extends "Landroid/icu/text/SearchIterator;"),
        shim!(class "Landroid/net/Uri$Builder;"),
        shim!(class "Landroid/os/Handler;"),
        shim!(class "Landroid/os/Looper;"),
        shim!(class "Landroid/os/ParcelFileDescriptor;"),
        shim!(class "Landroid/text/Html;"),
        shim!(interface "Landroid/text/Editable;" extends ["Landroid/text/Spannable;", "Ljava/lang/Appendable;"]),
        shim!(class "Landroid/text/Layout;"),
        shim!(class "Landroid/text/SpannableStringBuilder;" implements ["Landroid/text/Editable;"] fields { editor: "Landroid/widget/EditText;"; }),
        shim!(class "Landroid/text/style/ForegroundColorSpan;"),
        shim!(interface "Landroid/text/Spanned;" extends ["Ljava/lang/CharSequence;"]),
        shim!(interface "Landroid/text/Spannable;" extends ["Landroid/text/Spanned;"]),
        shim!(class "Landroid/text/SpannableString;" implements ["Landroid/text/Spannable;"]),
        shim!(class "Landroid/text/StaticLayout;" extends "Landroid/text/Layout;"),
        shim!(class "Landroid/text/StaticLayout$Builder;"),
        shim!(class "Landroid/text/TextPaint;" extends "Landroid/graphics/Paint;"),
        shim!(class "Landroid/text/style/RelativeSizeSpan;" fields { sizeChange: float; }),
        shim!(interface "Landroid/text/method/MovementMethod;"),
        shim!(class "Landroid/text/method/LinkMovementMethod;" implements ["Landroid/text/method/MovementMethod;"]),
        shim!(class "Landroid/text/util/Linkify;"),
        shim!(class "Landroid/util/Base64InputStream;"),
        shim!("Landroid/util/JsonToken;", Some("Ljava/lang/Enum;"), &[], ACC_FINAL | ACC_ENUM, [
            sdef!("BEGIN_ARRAY", "Landroid/util/JsonToken;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/util/JsonToken;", "BEGIN_ARRAY", 0))),
            sdef!("END_ARRAY", "Landroid/util/JsonToken;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/util/JsonToken;", "END_ARRAY", 1))),
            sdef!("BEGIN_OBJECT", "Landroid/util/JsonToken;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/util/JsonToken;", "BEGIN_OBJECT", 2))),
            sdef!("END_OBJECT", "Landroid/util/JsonToken;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/util/JsonToken;", "END_OBJECT", 3))),
            sdef!("NAME", "Landroid/util/JsonToken;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/util/JsonToken;", "NAME", 4))),
            sdef!("STRING", "Landroid/util/JsonToken;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/util/JsonToken;", "STRING", 5))),
            sdef!("NUMBER", "Landroid/util/JsonToken;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/util/JsonToken;", "NUMBER", 6))),
            sdef!("BOOLEAN", "Landroid/util/JsonToken;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/util/JsonToken;", "BOOLEAN", 7))),
            sdef!("NULL", "Landroid/util/JsonToken;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/util/JsonToken;", "NULL", 8))),
            sdef!("END_DOCUMENT", "Landroid/util/JsonToken;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/util/JsonToken;", "END_DOCUMENT", 9)))
        ]),
        shim!(class "Landroid/text/method/TransformationMethod;" flags (ACC_PUBLIC | ACC_INTERFACE | ACC_ABSTRACT)),
        shim!(class "Landroid/util/JsonReader;" implements ["Ljava/io/Closeable;"]),
        shim!(class "Landroid/util/LruCache;"),
        shim!(class "Landroid/view/View$MeasureSpec;"),
        shim!(class "Landroid/view/View;" fields {
            focusListener: "Landroid/view/View$OnFocusChangeListener;";
            scaleX: float;
            scaleY: float;
            hasScaleX: boolean;
            hasScaleY: boolean;
        }),
        shim!(interface "Landroid/animation/TimeInterpolator;"),
        shim!(interface "Landroid/view/animation/Interpolator;" extends ["Landroid/animation/TimeInterpolator;"]),
        shim!(class "Landroid/view/animation/DecelerateInterpolator;" implements ["Landroid/view/animation/Interpolator;"] fields { factor: float; }),
        shim!(interface "Landroid/animation/ValueAnimator$AnimatorUpdateListener;"),
        shim!(class "Landroid/animation/StateListAnimator;"),
        shim!(class "Landroid/animation/Animator;" flags (ACC_ABSTRACT)),
        shim!(class "Landroid/animation/ValueAnimator;" extends "Landroid/animation/Animator;" fields {
            values: "[F";
            startDelay: long;
            listeners: "Ljava/util/ArrayList;";
            running: boolean;
            duration: long;
            fraction: float;
            current: float;
            interpolator: "Landroid/animation/TimeInterpolator;";
        }),
        shim!(class "Landroid/view/ViewPropertyAnimator;" flags (ACC_PUBLIC) fields {
            owner: "Landroid/view/View;";
            alpha: float;
            duration: long;
            endAction: "Ljava/lang/Runnable;";
            hasAlpha: boolean;
            scaleX: float;
            scaleY: float;
            hasScaleX: boolean;
            hasScaleY: boolean;
            interpolator: "Landroid/animation/TimeInterpolator;";
        }),
        shim!(class "Landroid/view/MotionEvent;" flags (ACC_PUBLIC | ACC_FINAL) fields {
            action: int;
            x: float;
            y: float;
        }),
        shim!(class "Landroid/view/MotionEvent$PointerCoords;" flags (ACC_PUBLIC | ACC_FINAL) fields {
            x: float;
            y: float;
            pressure: float;
            size: float;
            toolType: int;
        }),
        shim!(class "Landroid/view/MotionEvent$PointerProperties;" flags (ACC_PUBLIC | ACC_FINAL) fields {
            id: int;
            toolType: int;
        }),
        shim!("Landroid/view/ViewParent;", None, &[], 1536),
        shim!(class "Landroid/view/ViewGroup;" extends "Landroid/view/View;" implements ["Landroid/view/ViewParent;"]),
        shim!(class "Landroid/view/ViewGroup$LayoutParams;" fields {
            width: int;
            height: int;
        }),
        shim!(class "Landroid/webkit/ConsoleMessage$MessageLevel;"),
        shim!(class "Landroid/webkit/ConsoleMessage;"),
        shim!(class "Landroid/webkit/RenderProcessGoneDetail;"),
        shim!(class "Landroid/webkit/SslErrorHandler;"),
        shim!(class "Landroid/webkit/URLUtil;"),
        shim!(interface "Landroid/webkit/ValueCallback;"),
        shim!(class "Landroid/webkit/WebChromeClient;"),
        shim!(interface "Landroid/webkit/WebResourceRequest;"),
        shim!(class "Landroid/webkit/WebResourceResponse;"),
        shim!(class "Landroid/webkit/WebSettings;"),
        shim!(class "Landroid/webkit/WebView;" extends "Landroid/view/ViewGroup;"),
        shim!(class "Landroid/webkit/WebViewClient;"),
        shim!(class "Landroid/webkit/ServiceWorkerClient;" flags (ACC_PUBLIC)),
        shim!(class "Landroid/webkit/ServiceWorkerController;" flags (ACC_PUBLIC)),
        shim!(class "Landroid/webkit/ServiceWorkerWebSettings;" flags (ACC_PUBLIC)),
        shim!(class "Landroid/widget/EditText;" extends "Landroid/widget/TextView;"),
        shim!(class "Landroid/widget/TextView;" extends "Landroid/view/View;" fields {
            ellipsize: "Landroid/text/TextUtils$TruncateAt;";
            letterSpacing: float;
            movementMethod: "Landroid/text/method/MovementMethod;";
            autoLinkMask: int;
        }),
        shim!(interface "Landroid/widget/Adapter;"),
        shim!(interface "Landroid/widget/SpinnerAdapter;" extends ["Landroid/widget/Adapter;"]),
        shim!(interface "Landroid/widget/ListAdapter;" extends ["Landroid/widget/Adapter;"]),
        shim!(class "Landroid/widget/BaseAdapter;" implements ["Landroid/widget/SpinnerAdapter;", "Landroid/widget/ListAdapter;"] flags (ACC_ABSTRACT)),
        shim!(class "Landroid/widget/ArrayAdapter;" extends "Landroid/widget/BaseAdapter;"),
        shim!(class "Landroid/widget/AdapterView;" extends "Landroid/view/ViewGroup;" flags (ACC_ABSTRACT)),
        shim!(interface "Landroid/widget/AdapterView$OnItemSelectedListener;"),
        shim!(class "Landroid/widget/AbsSpinner;" extends "Landroid/widget/AdapterView;" flags (ACC_ABSTRACT)),
        shim!(class "Landroid/widget/Spinner;" extends "Landroid/widget/AbsSpinner;"),
        shim!(class "Landroid/widget/Toast;"),
        shim!(class "Landroid/graphics/Point;" fields {
            x: int;
            y: int;
        }),
        shim!(class "Landroid/view/WindowManager;"),
        shim!(class "Landroid/view/Display;"),
        shim!(class "Landroid/view/WindowInsets$Type;"),
        shim!(class "Landroid/view/WindowInsetsController;" fields {
            hiddenTypes: int;
            behavior: int;
        }),
        shim!(class "Landroid/view/WindowManager$LayoutParams;" extends "Landroid/view/ViewGroup$LayoutParams;" fields {
            x: int;
            y: int;
            flags: int;
            gravity: int;
            dimAmount: float;
            windowAnimations: int;
            softInputMode: int;
        }),
        shim!(class "Landroid/view/Window;" flags (ACC_ABSTRACT) fields { elevation: float; }),
    }
    all() => {
        shim!(class "Landroid/widget/FrameLayout;" extends "Landroid/view/ViewGroup;"),
    }
    feature = "android" => {
        shim!(class "Landroid/widget/RelativeLayout;" extends "Landroid/view/ViewGroup;"),
        shim!(class "Landroid/widget/RelativeLayout$LayoutParams;" extends "Landroid/view/ViewGroup$MarginLayoutParams;"),
        shim!(class "Landroidx/core/widget/NestedScrollView;" extends "Landroid/widget/FrameLayout;"),
        shim!(class "Landroidx/fragment/app/FragmentContainerView;" extends "Landroid/widget/FrameLayout;"),
        shim!(class "Landroid/content/res/Configuration;" fields {
            uiMode: int;
            orientation: int;
            screenLayout: int;
            locale: "Ljava/util/Locale;";
        }),
        shim!(class "Landroid/icu/text/SimpleDateFormat;"),
        shim!(class "Landroid/widget/ScrollView;" extends "Landroid/widget/FrameLayout;"),
        shim!(class "Landroid/widget/HorizontalScrollView;" extends "Landroid/widget/FrameLayout;"),
        shim!(class "Landroid/widget/ImageButton;" extends "Landroid/widget/ImageView;"),
        shim!(class "Landroid/widget/RadioButton;" extends "Landroid/widget/CompoundButton;"),
        shim!(class "Landroid/widget/RadioGroup;" extends "Landroid/widget/LinearLayout;"),
        shim!(class "Landroid/widget/RadioGroup$OnCheckedChangeListener;"),
        shim!(class "Landroid/util/TypedValue;"),
        shim!(class "Landroid/content/DialogInterface$OnMultiChoiceClickListener;"),
        shim!(class "Landroid/widget/ImageView;" extends "Landroid/view/View;"),
        shim!("Landroid/text/TextUtils$TruncateAt;", Some("Ljava/lang/Enum;"), &[], 0, [
            sdef!("START", "Landroid/text/TextUtils$TruncateAt;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/text/TextUtils$TruncateAt;", "START", 0))),
            sdef!("MIDDLE", "Landroid/text/TextUtils$TruncateAt;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/text/TextUtils$TruncateAt;", "MIDDLE", 1))),
            sdef!("END", "Landroid/text/TextUtils$TruncateAt;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/text/TextUtils$TruncateAt;", "END", 2))),
            sdef!("MARQUEE", "Landroid/text/TextUtils$TruncateAt;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/text/TextUtils$TruncateAt;", "MARQUEE", 3))),
            sdef!("END_SMALL", "Landroid/text/TextUtils$TruncateAt;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/text/TextUtils$TruncateAt;", "END_SMALL", 4)))
        ]),
        shim!("Landroid/widget/ImageView$ScaleType;", Some("Ljava/lang/Enum;"), &[], 0,
            [sdef!("FIT_CENTER", "Landroid/widget/ImageView$ScaleType;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/widget/ImageView$ScaleType;", "FIT_CENTER", 3))),
             sdef!("CENTER", "Landroid/widget/ImageView$ScaleType;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/widget/ImageView$ScaleType;", "CENTER", 5))),
             sdef!("CENTER_INSIDE", "Landroid/widget/ImageView$ScaleType;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/widget/ImageView$ScaleType;", "CENTER_INSIDE", 7))),
             sdef!("CENTER_CROP", "Landroid/widget/ImageView$ScaleType;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/widget/ImageView$ScaleType;", "CENTER_CROP", 6)))]),
        shim!(class "Landroidx/recyclerview/widget/RecyclerView$ViewHolder;" flags (ACC_ABSTRACT) fields { itemView: "Landroid/view/View;"; }),
        shim!(class "Landroid/view/ViewOutlineProvider;" flags (ACC_ABSTRACT)),
        shim!(class "Landroid/view/ViewGroup$MarginLayoutParams;" extends "Landroid/view/ViewGroup$LayoutParams;" fields {
            leftMargin: int;
            topMargin: int;
            rightMargin: int;
            bottomMargin: int;
        }),
        shim!(class "Landroid/widget/FrameLayout$LayoutParams;" extends "Landroid/view/ViewGroup$MarginLayoutParams;" fields { gravity: int; }),
        shim!(class "Landroid/widget/LinearLayout;" extends "Landroid/view/ViewGroup;"),
        shim!(class "Landroid/widget/Button;" extends "Landroid/widget/TextView;"),
        shim!(class "Landroid/widget/LinearLayout$LayoutParams;" extends "Landroid/view/ViewGroup$MarginLayoutParams;" fields {
            gravity: int;
            weight: float;
        }),
        shim!("Landroid/content/DialogInterface;", None, &[], 1536),
        shim!(
            "Landroid/content/DialogInterface$OnCancelListener;",
            None,
            &[],
            1536
        ),
        shim!(
            "Landroid/content/DialogInterface$OnDismissListener;",
            None,
            &[],
            1536
        ),
        shim!("Landroid/view/View$OnClickListener;", None, &[], 1536),
        shim!("Landroid/view/View$OnTouchListener;", None, &[], 1536),
        shim!("Landroid/view/View$OnAttachStateChangeListener;", None, &[], 1536),
        shim!("Landroid/view/View$OnKeyListener;", None, &[], 1536),
        shim!("Landroid/content/DialogInterface$OnShowListener;", None, &[], 1536),
        shim!(class "Landroid/app/Dialog;" implements ["Landroid/content/DialogInterface;"]),
        shim!(class "Landroid/app/AlertDialog;" extends "Landroid/app/Dialog;"),
        shim!(class "Landroid/app/AlertDialog$Builder;"),
        shim!(class "Landroidx/appcompat/app/AlertDialog$Builder;"),
        shim!(class "Landroidx/appcompat/app/AlertDialog;" extends "Landroid/app/Dialog;"),
        shim!("Landroid/content/DialogInterface$OnKeyListener;", None, &[], 1536),
        shim!("Landroid/view/ViewTreeObserver$OnGlobalLayoutListener;", None, &[], 1536),
        shim!(class "Landroid/view/ViewTreeObserver;"),
        shim!("Landroid/util/AttributeSet;", None, &[], 1536),
        shim!(class "Landroid/widget/ProgressBar;" extends "Landroid/view/View;" fields {
            maximum: int;
            maxSet: boolean;
            progress: int;
            progressDrawable: "Landroid/graphics/drawable/Drawable;";
        }),
        // Preserve AndroidX activity identity for safe casts in headless settings callbacks.
        shim!(class "Landroidx/fragment/app/FragmentActivity;" extends "Landroid/app/Activity;"),
        shim!(class "Landroidx/appcompat/app/AppCompatActivity;" extends "Landroidx/fragment/app/FragmentActivity;"),
        // audit gap shim classes (androidx)
        shim!(class "Landroidx/preference/CheckBoxPreference;" extends "Landroidx/preference/Preference;"),
        shim!(class "Landroidx/preference/EditTextPreference;" extends "Landroidx/preference/Preference;"),
        shim!(class "Landroidx/preference/ListPreference;" extends "Landroidx/preference/Preference;"),
        shim!(class "Landroidx/preference/MultiSelectListPreference;" extends "Landroidx/preference/Preference;"),
        shim!(interface "Landroidx/preference/Preference$OnPreferenceChangeListener;"),
    }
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
        shim!(class "Lokhttp3/Credentials;"),
        shim!(class "Lokhttp3/WebSocket;" flags (ACC_PUBLIC | ACC_INTERFACE | ACC_ABSTRACT)),
        shim!(class "Lokhttp3/WebSocketListener;" flags (ACC_PUBLIC | ACC_ABSTRACT)),
        shim!(class "Ldexvm/internal/HostWebSocket;" implements ["Lokhttp3/WebSocket;", "Ljava/lang/Runnable;"] flags (ACC_FINAL)),
        shim!(class "Lokhttp3/Dispatcher;"),
        shim!(interface "Lokhttp3/Dns;"),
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
    feature = "jsoup" => {
        // audit gap shim classes (jsoup)
        shim!(class "Lorg/jsoup/helper/Validate;"),
        shim!(class "Lorg/jsoup/nodes/Attribute;"),
        shim!(class "Lorg/jsoup/nodes/Attributes;" implements ["Ljava/lang/Iterable;"]),
        shim!(class "Lorg/jsoup/nodes/Entities;"),
        shim!(class "Lorg/jsoup/nodes/Node;"),
        shim!(class "Lorg/jsoup/nodes/TextNode;" extends "Lorg/jsoup/nodes/Node;"),
        shim!(class "Lorg/jsoup/parser/Parser;"),
        shim!(class "Lorg/jsoup/parser/Tag;"),
        shim!(class "Lorg/jsoup/safety/Safelist;"),
        shim!(class "Lorg/jsoup/select/Collector;"),
        shim!(class "Lorg/jsoup/select/Evaluator$Class;"),
        shim!(class "Lorg/jsoup/select/Evaluator$Id;"),
        shim!(class "Lorg/jsoup/select/Evaluator$Tag;"),
        shim!(class "Lorg/jsoup/select/QueryParser;"),
    }
    feature = "rx" => {
        shim!(class "Lrx/Single;"),
    }
    feature = "serialization" => {
        shim!(interface "Lkotlinx/serialization/BinaryFormat;"),
        shim!(class "Lkotlinx/serialization/ContextualSerializer;" implements ["Lkotlinx/serialization/KSerializer;"]),
        shim!(class "Lkotlinx/serialization/PolymorphicSerializer;" implements ["Lkotlinx/serialization/KSerializer;"]),
        shim!(class "Lkotlinx/serialization/internal/EnumSerializer;" implements ["Lkotlinx/serialization/KSerializer;"]),
        shim!(class "Lkotlinx/serialization/SealedClassSerializer;" implements ["Lkotlinx/serialization/KSerializer;"]),
        shim!(class "Lkotlinx/serialization/SerializationException;" extends "Ljava/lang/IllegalArgumentException;"),
        shim!(class "Lkotlinx/serialization/json/internal/JsonException;" extends "Lkotlinx/serialization/SerializationException;"),
        shim!(class "Lkotlinx/serialization/json/internal/JsonDecodingException;" extends "Lkotlinx/serialization/json/internal/JsonException;"),
        shim!(class "Lkotlinx/serialization/descriptors/SerialDescriptorsKt;"),
        shim!(class "Lkotlinx/serialization/internal/EnumsKt;"),
        shim!(class "Lkotlinx/serialization/internal/InlineClassDescriptor;"),
        shim!(class "Lkotlinx/serialization/internal/LinkedHashMapSerializer;" implements ["Lkotlinx/serialization/KSerializer;"]),
        shim!(class "Lkotlinx/serialization/internal/LinkedHashSetSerializer;" implements ["Lkotlinx/serialization/KSerializer;"]),
        shim!(class "Lkotlinx/serialization/internal/ObjectSerializer;" implements ["Lkotlinx/serialization/KSerializer;"]),
        shim!(class "Lkotlinx/serialization/internal/PairSerializer;" implements ["Lkotlinx/serialization/KSerializer;"]),
        shim!(class "Lkotlinx/serialization/internal/ReferenceArraySerializer;"),
        shim!(class "Lkotlinx/serialization/json/Json$Default;" extends "Lkotlinx/serialization/json/Json;"),
        shim!(class "Lkotlinx/serialization/json/JsonArray$Companion;"),
        shim!(class "Lkotlinx/serialization/json/JsonArrayBuilder;"),
        shim!(class "Lkotlinx/serialization/json/JsonBuilder;"),
        shim!(interface "Lkotlinx/serialization/json/JsonClassDiscriminator;"),
        shim!(class "Lkotlinx/serialization/json/JsonKt;"),
        shim!(interface "Lkotlinx/serialization/json/JsonNames;"),
        shim!(class "Lkotlinx/serialization/json/JsonObject$Companion;"),
        shim!(class "Lkotlinx/serialization/json/JsonTransformingSerializer;"),
        shim!(class "Lkotlinx/serialization/json/JvmStreamsKt;"),
        shim!(class "Lkotlinx/serialization/modules/PolymorphicModuleBuilder;"),
        shim!(class "Lkotlinx/serialization/modules/SerializersModuleBuilder;"),
        shim!(class "Lkotlinx/serialization/modules/SerializersModule;"),
        shim!(class "Lkotlinx/serialization/modules/SerializersModuleKt;"),
        shim!(interface "Lkotlinx/serialization/protobuf/ProtoNumber;"),
        shim!(class "Lkotlinx/serialization/protobuf/ProtoBuf;" implements ["Lkotlinx/serialization/BinaryFormat;"]),
        shim!(class "Lkotlinx/serialization/protobuf/ProtoBuf$Companion;" implements ["Lkotlinx/serialization/BinaryFormat;"]),
        // Composite decoder for the protobuf wire format. Methods are provided
        // by `native::proto::PROTO_TABLE`; declaring the Decoder/CompositeDecoder
        // interfaces lets interface-dispatch reach them.
        shim!(class "Lkotlinx/serialization/protobuf/ProtoDecoder;" implements ["Lkotlinx/serialization/encoding/Decoder;", "Lkotlinx/serialization/encoding/CompositeDecoder;"]),
    }
    feature = "kotlin" => {
        shim!(class "Lkotlinx/coroutines/CancellableContinuationImpl;" implements ["Lkotlinx/coroutines/CancellableContinuation;"]),
        shim!(interface "Lkotlinx/coroutines/Deferred;" extends ["Lkotlinx/coroutines/Job;"]),
        shim!(interface "Lkotlinx/coroutines/CompletableDeferred;" extends ["Lkotlinx/coroutines/Deferred;"]),
        shim!(class "Lkotlinx/coroutines/CompletableDeferredKt;"),
        shim!(interface "Lkotlinx/coroutines/CompletableJob;" extends ["Lkotlinx/coroutines/Job;"]),
        shim!(class "Lkotlinx/coroutines/YieldKt;"),
        shim!(class "Lkotlinx/coroutines/DelayKt;"),
        shim!(class "Lkotlinx/coroutines/MainCoroutineDispatcher;" extends "Lkotlinx/coroutines/CoroutineDispatcher;"),
        shim!(class "Lkotlinx/coroutines/SupervisorKt;"),
        shim!(class "Lkotlinx/coroutines/TimeoutKt;"),
        shim!(interface "Lkotlinx/coroutines/sync/Mutex;"),
        shim!(class "Lkotlinx/coroutines/sync/MutexKt;"),
        shim!(class "Lkotlinx/coroutines/sync/Mutex$DefaultImpls;"),
    }
    all() => {
        // audit gap shim classes (java)
        shim!(class "Ljava/net/BindException;" extends "Ljava/net/SocketException;"),
        shim!(class "Ljava/net/ServerSocket;" implements ["Ljava/io/Closeable;"]),
        shim!(class "Ljava/net/Socket;" implements ["Ljava/io/Closeable;"]),
        shim!(class "Ljava/io/BufferedInputStream;" extends "Ljava/io/InputStream;"),
        shim!(class "Ljava/net/CookieHandler;" flags (ACC_ABSTRACT)),
        shim!(class "Ljava/net/CookieManager;" extends "Ljava/net/CookieHandler;"),
        shim!(interface "Ljava/net/CookieStore;"),
        shim!(class "Ljava/net/HttpCookie;"),
        shim!("Ljava/net/CookiePolicy;", None, &[], ACC_INTERFACE | ACC_ABSTRACT, [
            sdef!("ACCEPT_ALL", "Ljava/net/CookiePolicy;", ShimValue::Lazy(crate::vm::native::accept_all_cookies)),
            sdef!("ACCEPT_NONE", "Ljava/net/CookiePolicy;", ShimValue::Lazy(crate::vm::native::accept_no_cookies)),
            sdef!("ACCEPT_ORIGINAL_SERVER", "Ljava/net/CookiePolicy;", ShimValue::Lazy(crate::vm::native::accept_original_cookies)),
        ]),
        shim!(class "Ljava/net/InetAddress;"),
        shim!(class "Ljava/net/Inet4Address;" extends "Ljava/net/InetAddress;"),
        shim!(class "Ljava/net/Inet6Address;" extends "Ljava/net/InetAddress;"),
        shim!(class "Ljava/net/InterfaceAddress;"),
        shim!(class "Ljava/net/NetworkInterface;"),
        shim!(class "Ljava/net/SocketAddress;" implements ["Ljava/io/Serializable;"] flags (ACC_ABSTRACT)),
        shim!(class "Ljava/net/InetSocketAddress;" extends "Ljava/net/SocketAddress;" fields {
            hostname: "Ljava/lang/String;";
            port: int;
        }),
        shim!(class "Ljava/net/Proxy$Type;" extends "Ljava/lang/Enum;" flags (ACC_PUBLIC | ACC_FINAL | ACC_ENUM) statics {
            "DIRECT" => EnumOrdinal(0);
            "HTTP" => EnumOrdinal(1);
            "SOCKS" => EnumOrdinal(2);
        }),
        shim!("Ljava/net/Proxy;", Some("Ljava/lang/Object;"), &[], 0, [
            sdef!("NO_PROXY", "Ljava/net/Proxy;", ShimValue::Lazy(native::proxy::direct)),
        ], fields = [("type", "Ljava/net/Proxy$Type;"), ("address", "Ljava/net/SocketAddress;")]),
        shim!(class "Ljava/net/ProxySelector;" flags (ACC_ABSTRACT) statics {
            "theProxySelector" => Const(JValue::Null);
        }),
        shim!(class "Ljava/net/URL;"),
        shim!(class "Ljava/net/URLDecoder;"),
        shim!(class "Ljava/net/URLEncoder;"),
        shim!(class "Ljava/net/UnknownHostException;" extends "Ljava/io/IOException;"),
        shim!(class "Ljava/util/concurrent/CopyOnWriteArrayList;" implements ["Ljava/util/List;", "Ljava/util/RandomAccess;", "Ljava/lang/Cloneable;", "Ljava/io/Serializable;"]),
        shim!(class "Ljava/util/concurrent/CopyOnWriteArraySet;" extends "Ljava/util/AbstractSet;" implements ["Ljava/io/Serializable;"]),
        shim!(interface "Ljava/util/concurrent/Future;"),
        shim!(interface "Ljava/util/concurrent/CompletionStage;"),
        shim!(class "Ljava/util/concurrent/CompletableFuture;" implements ["Ljava/util/concurrent/Future;", "Ljava/util/concurrent/CompletionStage;"]),
        shim!(class "Ljava/util/concurrent/TimeoutException;" extends "Ljava/lang/Exception;"),
        shim!(class "Ljava/util/concurrent/CountDownLatch;"),
        shim!(class "Ljava/util/concurrent/Semaphore;"),
        shim!(class "Ljava/time/LocalDateTime;"),
        shim!(class "Ljava/time/OffsetDateTime;"),
        shim!(class "Ljava/time/ZonedDateTime;"),
        shim!(interface "Ljava/time/chrono/ChronoLocalDateTime;"),
        shim!(class "Ljava/time/temporal/ChronoUnit;" statics {
            "MILLIS" => Lazy(native::lazy_chrono_unit_millis);
            "SECONDS" => Lazy(native::lazy_chrono_unit_seconds);
            "MINUTES" => Lazy(native::lazy_chrono_unit_minutes);
            "HOURS" => Lazy(native::lazy_chrono_unit_hours);
            "DAYS" => Lazy(native::lazy_chrono_unit_days);
            "WEEKS" => Lazy(native::lazy_chrono_unit_weeks);
            "MONTHS" => Lazy(native::lazy_chrono_unit_months);
            "YEARS" => Lazy(native::lazy_chrono_unit_years);
        }),
        shim!(interface "Ljava/time/temporal/TemporalUnit;"),
        shim!(interface "Ljava/time/temporal/TemporalField;"),
        shim!(class "Ljava/time/format/DateTimeFormatterBuilder;"),
        shim!(class "Ljava/io/FilterInputStream;" extends "Ljava/io/InputStream;"),
        shim!(class "Ljava/util/zip/InflaterInputStream;" extends "Ljava/io/FilterInputStream;"),
        shim!(class "Ljava/io/FilterOutputStream;" extends "Ljava/io/OutputStream;"),
        shim!(class "Ljava/util/zip/DeflaterOutputStream;" extends "Ljava/io/FilterOutputStream;"),
        shim!(class "Ljava/util/zip/GZIPOutputStream;" extends "Ljava/util/zip/DeflaterOutputStream;"),
        shim!(class "Ljava/util/zip/GZIPInputStream;" extends "Ljava/util/zip/InflaterInputStream;"),
        shim!(class "Ljava/util/zip/Inflater;"),
        shim!(class "Ljava/util/zip/ZipEntry;"),
        shim!(class "Ljava/util/zip/ZipInputStream;" extends "Ljava/util/zip/InflaterInputStream;"),
        shim!(class "Ljava/io/Reader;" implements ["Ljava/io/Closeable;"] flags (ACC_ABSTRACT) fields { lock: "Ljava/lang/Object;"; }),
        shim!(class "Ljava/io/StringReader;" extends "Ljava/io/Reader;"),
        shim!(class "Ljava/io/BufferedReader;" extends "Ljava/io/Reader;"),
    }
    feature = "android" => {
        shim!(class "Lkotlin/io/FileTreeWalk;" implements ["Lkotlin/sequences/Sequence;"]),
        shim!(class "Lkotlin/io/FileTreeWalk$FileTreeWalkIterator;" implements ["Ljava/util/Iterator;"]),
        shim!(class "Ljava/io/Writer;" implements ["Ljava/lang/Appendable;", "Ljava/io/Closeable;", "Ljava/io/Flushable;"] flags (ACC_ABSTRACT) fields { lock: "Ljava/lang/Object;"; }),
    }
    all() => {
        shim!(class "Ljava/io/StringWriter;" extends "Ljava/io/Writer;"),
    }
    feature = "android" => {
        shim!(class "Ljava/io/PrintWriter;" extends "Ljava/io/Writer;"),
    }
    feature = "java" => {
        shim!(class "Ljava/io/OutputStreamWriter;" extends "Ljava/io/Writer;"),
    }
    feature = "android" => {
        shim!(class "Ljava/io/FileWriter;" extends "Ljava/io/OutputStreamWriter;"),
        shim!(class "Ljava/io/BufferedWriter;" extends "Ljava/io/Writer;"),
    }
    all() => {
        shim!(class "Ljava/io/EOFException;" extends "Ljava/io/IOException;"),
        shim!(class "Ljava/io/FileNotFoundException;" extends "Ljava/io/IOException;"),
        shim!(class "Ljava/io/FileInputStream;" extends "Ljava/io/InputStream;"),
        shim!(class "Ljava/io/FileDescriptor;"),
        shim!(class "Ljava/util/zip/ZipFile;" implements ["Ljava/io/Closeable;"]),
        shim!(class "Ljava/io/FileOutputStream;" extends "Ljava/io/OutputStream;"),
        shim!(class "Ljava/nio/Buffer;"),
        shim!(class "Ljava/nio/ByteBuffer;" extends "Ljava/nio/Buffer;"),
        shim!(class "Ljava/nio/CharBuffer;" extends "Ljava/nio/Buffer;"),
        shim!(class "Ljava/nio/BufferOverflowException;" extends "Ljava/lang/RuntimeException;"),
        shim!(class "Ljava/nio/BufferUnderflowException;" extends "Ljava/lang/RuntimeException;"),
        shim!(class "Ljava/nio/ByteOrder;" statics {
            "BIG_ENDIAN" => Lazy(native::lazy_big_endian);
            "LITTLE_ENDIAN" => Lazy(native::lazy_little_endian);
        }),
        shim!(class "Ljava/nio/charset/CharsetDecoder;"),
        shim!(class "Ljava/nio/charset/CharsetEncoder;"),
        shim!(class "Ljava/util/Base64$Decoder;"),
        shim!(class "Ljava/util/Base64$Encoder;"),
        shim!(class "Ljava/util/Base64;"),
        shim!(class "Lkotlin/io/encoding/Base64;" statics {
            "Default": "Lkotlin/io/encoding/Base64$Default;" => Lazy(native::lazy_base64_default);
        }),
        shim!(class "Lkotlin/io/encoding/Base64$Default;" extends "Lkotlin/io/encoding/Base64;" flags (ACC_FINAL)),
        shim!(class "Ljava/util/GregorianCalendar;" extends "Ljava/util/Calendar;"),
        shim!(class "Ljava/util/TreeMap;" extends "Ljava/util/AbstractMap;" implements ["Ljava/util/NavigableMap;", "Ljava/lang/Cloneable;", "Ljava/io/Serializable;"] fields { comparator: "Ljava/util/Comparator;"; }),
        shim!(class "Ljava/util/UUID;"),
        shim!(class "Ljava/util/Currency;" implements ["Ljava/io/Serializable;"]),
        shim!(class "Ljava/math/BigDecimal;"),
        shim!(class "Ljava/math/BigInteger;" statics {
            "ZERO" => Lazy(native::lazy_biginteger::<0>);
            "ONE" => Lazy(native::lazy_biginteger::<1>);
            "TWO" => Lazy(native::lazy_biginteger::<2>);
            "TEN" => Lazy(native::lazy_biginteger::<10>);
        }),
        shim!(class "Ljava/lang/ref/ReferenceQueue;"),
        shim!(class "Ljava/lang/ref/SoftReference;" extends "Ljava/lang/ref/Reference;"),
        shim!(class "Ljava/security/DigestException;" extends "Ljava/lang/Exception;"),
        shim!(class "Ljava/security/InvalidParameterException;" extends "Ljava/lang/IllegalArgumentException;"),
        shim!(class "Ljava/security/KeyFactory;"),
        shim!(class "Ljava/security/KeyPair;" flags (ACC_FINAL) fields {
            privateKey: "Ljava/security/PrivateKey;";
            publicKey: "Ljava/security/PublicKey;";
        }),
        shim!(interface "Ljava/security/PrivateKey;" extends ["Ljava/security/Key;"]),
        shim!(interface "Ljava/security/PublicKey;" extends ["Ljava/security/Key;"]),
        shim!(interface "Ljava/security/interfaces/ECPublicKey;" extends ["Ljava/security/PublicKey;"]),
        shim!(class "Lorg/dexvm/security/P256PrivateKey;" implements ["Ljava/security/interfaces/ECPrivateKey;"] flags (ACC_FINAL)),
        shim!(class "Lorg/dexvm/security/P256PublicKey;" implements ["Ljava/security/interfaces/ECPublicKey;"] flags (ACC_FINAL)),
        shim!(class "Ljava/security/Signature;"),
        shim!(class "Ljava/security/spec/ECGenParameterSpec;" implements ["Ljava/security/spec/AlgorithmParameterSpec;"] fields { name: "Ljava/lang/String;"; }),
        shim!(class "Ljava/security/Security;" flags (ACC_FINAL)),
        shim!(class "Ljava/security/Provider;" flags (ACC_ABSTRACT)),
        shim!(interface "Ljava/security/interfaces/ECPrivateKey;" extends ["Ljava/security/PrivateKey;"]),
        shim!(interface "Ljava/security/spec/ECField;"),
        shim!(class "Ljava/security/spec/ECPoint;" fields {
            x: "Ljava/math/BigInteger;";
            y: "Ljava/math/BigInteger;";
        }),
        shim!(class "Ljava/security/spec/ECFieldFp;" implements ["Ljava/security/spec/ECField;"] fields { p: "Ljava/math/BigInteger;"; }),
        shim!(class "Ljava/security/spec/EllipticCurve;" fields {
            field: "Ljava/security/spec/ECField;";
            a: "Ljava/math/BigInteger;";
            b: "Ljava/math/BigInteger;";
        }),
        shim!(class "Ljava/security/spec/ECParameterSpec;" implements ["Ljava/security/spec/AlgorithmParameterSpec;"] fields {
            curve: "Ljava/security/spec/EllipticCurve;";
            generator: "Ljava/security/spec/ECPoint;";
            order: "Ljava/math/BigInteger;";
            cofactor: int;
        }),
        shim!(class "Ljava/security/spec/ECPrivateKeySpec;" implements ["Ljava/security/spec/KeySpec;"] fields {
            value: "Ljava/math/BigInteger;";
            params: "Ljava/security/spec/ECParameterSpec;";
        }),
        shim!(class "Ljava/security/spec/ECPublicKeySpec;" implements ["Ljava/security/spec/KeySpec;"] fields {
            value: "Ljava/security/spec/ECPoint;";
            params: "Ljava/security/spec/ECParameterSpec;";
        }),
        shim!(interface "Ljava/security/spec/KeySpec;"),
        shim!(class "Ljava/security/GeneralSecurityException;" extends "Ljava/lang/Exception;"),
        shim!(class "Ljava/security/NoSuchAlgorithmException;" extends "Ljava/security/GeneralSecurityException;"),
        shim!(class "Ljava/security/NoSuchProviderException;" extends "Ljava/security/GeneralSecurityException;"),
        shim!(class "Ljava/security/InvalidAlgorithmParameterException;" extends "Ljava/security/GeneralSecurityException;"),
        shim!(class "Ljava/security/InvalidKeyException;" extends "Ljava/security/GeneralSecurityException;"),
        shim!(class "Ljava/security/cert/CertificateFactory;"),
        shim!(class "Ljava/security/cert/Certificate;" flags (ACC_ABSTRACT)),
        shim!(class "Ljava/security/cert/X509Certificate;" extends "Ljava/security/cert/Certificate;" fields { encoded: "[B"; }),
        shim!(class "Ljava/security/cert/CertificateException;" extends "Ljava/security/GeneralSecurityException;"),
        shim!(class "Ljava/security/KeyStoreException;" extends "Ljava/security/GeneralSecurityException;"),
        shim!(class "Ljava/security/KeyStore;" flags (ACC_PUBLIC)),
        shim!(class "Ljava/security/KeyStore$LoadStoreParameter;" flags (ACC_INTERFACE | ACC_ABSTRACT)),
        shim!(class "Landroid/security/keystore/KeyGenParameterSpec$Builder;" flags (ACC_PUBLIC | ACC_FINAL) fields {
            alias: "Ljava/lang/String;";
            purposes: int;
            algorithm: "Ljava/security/spec/AlgorithmParameterSpec;";
            digests: "[Ljava/lang/String;";
            challenge: "[B";
            includeDeviceProperties: boolean;
            strongBox: boolean;
        }),
        shim!(class "Landroid/security/keystore/KeyGenParameterSpec;" flags (ACC_PUBLIC | ACC_FINAL) fields {
            alias: "Ljava/lang/String;";
            purposes: int;
        }),
        shim!(class "Ljava/lang/SecurityManager;" flags (ACC_PUBLIC)),
        shim!(class "Ljava/security/AccessControlContext;" flags (ACC_PUBLIC | ACC_FINAL)),
        shim!(class "Ljava/security/Permission;" flags (ACC_PUBLIC | ACC_ABSTRACT)),
        shim!(class "Ljava/util/concurrent/locks/StampedLock;" flags (ACC_PUBLIC)),
        shim!(class "Ljava/beans/PropertyChangeListener;" flags (ACC_INTERFACE | ACC_ABSTRACT)),
        shim!(class "Ljava/beans/PropertyChangeEvent;" extends "Ljava/util/EventObject;" flags (ACC_PUBLIC)),
        shim!(class "Ljava/util/EventObject;" flags (ACC_PUBLIC)),
        shim!(class "Lorg/chromium/support_lib_glue/SupportLibReflectionUtil;" flags (ACC_PUBLIC | ACC_FINAL)),
        shim!(class "Ljava/security/SignatureException;" extends "Ljava/security/GeneralSecurityException;"),
        shim!(class "Ljava/security/spec/InvalidKeySpecException;" extends "Ljava/security/GeneralSecurityException;"),
        shim!(class "Ljava/security/KeyPairGenerator;"),
        shim!(class "Ljava/security/MessageDigestSpi;"),
        shim!(class "Ljava/security/spec/PKCS8EncodedKeySpec;" extends "Ljava/security/spec/EncodedKeySpec;" implements ["Ljava/security/spec/KeySpec;"] fields { encodedKey: "[B"; }),
        shim!(class "Ljava/security/spec/RSAKeyGenParameterSpec;"),
        shim!(class "Ljava/security/spec/EncodedKeySpec;" implements ["Ljava/security/spec/KeySpec;"] flags (ACC_ABSTRACT)),
        shim!(class "Ljava/security/spec/X509EncodedKeySpec;" extends "Ljava/security/spec/EncodedKeySpec;" fields { encodedKey: "[B"; }),
        shim!(class "Lorg/dexvm/security/RsaPublicKey;" implements ["Ljava/security/PublicKey;"] flags (ACC_FINAL)),
        shim!(class "Ljava/lang/Runtime;"),
        shim!(class "Ljava/lang/StringBuffer;" implements ["Ljava/io/Serializable;", "Ljava/lang/CharSequence;", "Ljava/lang/Appendable;"]),
        shim!(class "Ljava/lang/ThreadLocal;"),
        shim!(class "Ljava/lang/reflect/Array;"),
        shim!(class "Ljava/lang/reflect/Method;" extends "Ljava/lang/reflect/AccessibleObject;" implements ["Ljava/lang/reflect/Member;"]),
        shim!(class "Ljava/util/concurrent/atomic/AtomicReference;"),
        shim!(class "Ljava/util/concurrent/atomic/AtomicReferenceArray;"),
        shim!(class "Ljava/text/DecimalFormat;"),
        shim!(class "Ljava/text/DecimalFormatSymbols;"),
        shim!(class "Ljava/text/Format;"),
        shim!(class "Ljava/text/Normalizer;"),
        shim!(class "Ljava/text/Normalizer$Form;" statics {
            "NFC" => Lazy(native::lazy_form_nfc);
            "NFD" => Lazy(native::lazy_form_nfd);
            "NFKC" => Lazy(native::lazy_form_nfkc);
            "NFKD" => Lazy(native::lazy_form_nfkd);
        }),
        shim!(class "Ljava/text/StringCharacterIterator;"),
        shim!(class "Ljavax/crypto/CipherInputStream;"),
        shim!(class "Ljavax/crypto/Mac;"),
        shim!(class "Ljavax/crypto/SecretKeyFactory;"),
        shim!(class "Ljavax/crypto/ShortBufferException;" extends "Ljava/lang/Exception;"),
        shim!(class "Ljavax/crypto/spec/OAEPParameterSpec;"),
        shim!(class "Ljavax/crypto/spec/PBEKeySpec;" implements ["Ljava/security/spec/KeySpec;"]),
        // audit gap shim classes (plain)
        shim!(class "Lorg/json/JSONTokener;"),
        shim!(class "Lorg/json/JSONArray;"),
        shim!(class "Lorg/json/JSONObject;" statics {
            "NULL": "Ljava/lang/Object;" => Lazy(native::lazy_json_null);
        }),
        shim!(class "Lorg/json/JSONObject$Null;"),
        shim!(class "Lorg/json/JSONException;" extends "Ljava/lang/Exception;"),
        shim!(class "Lapp/cash/quickjs/QuickJs;"),
        shim!(class "Ljavax/net/ssl/HostnameVerifier;" flags (ACC_PUBLIC | ACC_INTERFACE | ACC_ABSTRACT)),
        shim!(class "Ljavax/net/ssl/TrustManager;" flags (ACC_PUBLIC | ACC_INTERFACE | ACC_ABSTRACT)),
        shim!(class "Ljavax/net/ssl/X509TrustManager;" implements ["Ljavax/net/ssl/TrustManager;"] flags (ACC_PUBLIC | ACC_INTERFACE | ACC_ABSTRACT)),
        shim!(class "Ljavax/net/ssl/SSLContext;"),
        shim!(class "Ljavax/net/ssl/SSLSocketFactory;"),
    }
    feature = "rx" => {
        shim!(class "Lrx/Subscription;"),
    }
};

#[derive(Debug, Clone, Default)]
pub struct Class {
    pub id: u32,
    /// Interned full descriptor (e.g. `Lcom/foo/Bar;` or `[I`).
    pub descriptor: u32,
    pub superclass: Option<u32>,
    pub interfaces: Vec<u32>,
    pub access_flags: u32,
    pub is_interface: bool,
    pub is_abstract: bool,
    /// Instance fields in declaration order (walk order == offset).
    pub instance_fields: Vec<(u32, u32, u32)>, // (name, ty_desc, access)
    /// (name, ty_desc) -> object offset for the fields declared here.
    pub field_offsets: HashMap<(u32, u32), u32>,
    /// (name, ty_desc) -> (owning class id, offset in that class's `statics`).
    pub static_fields: HashMap<(u32, u32), (u32, u32)>,
    /// Own static field values (offset == index).
    pub statics: Vec<JValue>,
    /// Lazy static materializers for shim classes.
    pub statics_lazy: Vec<Option<ShimLazy>>,
    /// 0 = uninitialized, 1 = initializing, 2 = initialized.
    pub clinit_state: u8,
    /// Cached `java.lang.Class` instance for this class (identity-stable).
    pub class_obj: Option<u32>,
    pub methods: Vec<Method>,
    /// (name, sig) -> slot into `methods`.
    pub dispatch: HashMap<(u32, u32), u32>,
}

impl Class {
    /// Find the `<clinit>` static initializer slot (if any). `clinit_name`
    /// must be the VM-interned id of `"<clinit>"`.
    pub fn clinit_slot(&self, clinit_name: u32) -> Option<u32> {
        self.methods
            .iter()
            .find(|m| m.static_method && m.name == clinit_name)
            .map(|m| m.slot)
    }
}
