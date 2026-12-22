//! Unconditional VM classes and Java compatibility types.

use super::*;

pub(super) const CORE: &[ShimDef] = shim_classes! {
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
        shim!(class "Ljava/lang/reflect/Proxy;" implements ["Ljava/io/Serializable;"] flags (ACC_PUBLIC) fields {
            h: "Ljava/lang/reflect/InvocationHandler;";
        }),
        shim!(class "Ljava/lang/reflect/UndeclaredThrowableException;" extends "Ljava/lang/RuntimeException;" flags (ACC_PUBLIC)),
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
};

pub(super) const INJEKT: &[ShimDef] = shim_classes! {
    all() => {
        // injekt DI
        shim!(class "Luy/kohesive/injekt/InjektKt;"),
        shim!(interface "Luy/kohesive/injekt/api/InjektScope;" extends ["Luy/kohesive/injekt/api/InjektFactory;"]),
        shim!(interface "Luy/kohesive/injekt/api/InjektFactory;"),
        shim!(interface "Luy/kohesive/injekt/api/InjektRegister;"),
        shim!(class "Luy/kohesive/injekt/api/FullTypeReference;"),
    }
};

pub(super) const FRAME_LAYOUT: &[ShimDef] = shim_classes! {
    all() => {
        shim!(class "Landroid/widget/FrameLayout;" extends "Landroid/view/ViewGroup;"),
    }
};

pub(super) const JAVA_COMPAT: &[ShimDef] = shim_classes! {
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
        shim!(class "Ljava/net/DatagramPacket;" fields {
            data: "[B"; offset: int; length: int; port: int; address: "Ljava/net/InetAddress;";
        }),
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
        shim!(interface "Ljava/util/zip/Checksum;"),
        shim!(class "Ljava/util/zip/CRC32;" implements ["Ljava/util/zip/Checksum;"] fields { crc: int; }),
        shim!(class "Ljava/util/zip/Inflater;"),
        shim!(class "Ljava/util/zip/ZipEntry;"),
        shim!(class "Ljava/util/zip/ZipInputStream;" extends "Ljava/util/zip/InflaterInputStream;"),
        shim!(class "Ljava/io/Reader;" implements ["Ljava/io/Closeable;"] flags (ACC_ABSTRACT) fields { lock: "Ljava/lang/Object;"; }),
        shim!(class "Ljava/io/StringReader;" extends "Ljava/io/Reader;"),
        shim!(class "Ljava/io/BufferedReader;" extends "Ljava/io/Reader;"),
    }
};

pub(super) const OUTPUT_STREAM_WRITER: &[ShimDef] = shim_classes! {
    feature = "java" => {
        shim!(class "Ljava/io/OutputStreamWriter;" extends "Ljava/io/Writer;"),
    }
};
