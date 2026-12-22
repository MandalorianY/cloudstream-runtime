//! Unconditional base shims for core Java and Android types.

use super::*;

pub(super) const STANDARD: &[ShimDef] = shim_classes! {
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
            statics: crate::vm::unicode_scripts::SCRIPTS,
            ..shim!(crate::vm::unicode_scripts::CLASS, Some("Ljava/lang/Enum;"), &[], ACC_PUBLIC | ACC_FINAL | ACC_ENUM)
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
            "ENGLISH" => Lazy(native::lazy_locale_english);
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
        shim!(class "Ljava/util/concurrent/SynchronousQueue;" extends "Ljava/util/AbstractCollection;" implements ["Ljava/util/concurrent/BlockingQueue;", "Ljava/io/Serializable;"]),
        shim!(class "Ljava/util/concurrent/PriorityBlockingQueue;" extends "Ljava/util/AbstractCollection;" implements ["Ljava/util/concurrent/BlockingQueue;", "Ljava/io/Serializable;"]),
        shim!(class "Ljava/util/concurrent/CompletionService;" flags (ACC_INTERFACE | ACC_ABSTRACT)),
        shim!(class "Ljava/util/concurrent/ExecutorCompletionService;" implements ["Ljava/util/concurrent/CompletionService;"]),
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
        shim!(class "Ljava/util/concurrent/ThreadLocalRandom;" extends "Ljava/util/Random;" statics {
            "INSTANCE" => Opaque();
        }),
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
                JValue::Obj(vm.alloc_with_payload(class, Some(crate::vm::object::Native::Enum { name: "SUSPEND".into(), ordinal: 0 })))
            })),
            sdef!("DROP_OLDEST", "Lkotlinx/coroutines/channels/BufferOverflow;", ShimValue::Lazy(|vm| {
                let Ok(class) = vm.ensure_class_by_desc("Lkotlinx/coroutines/channels/BufferOverflow;") else {return JValue::Null};
                JValue::Obj(vm.alloc_with_payload(class, Some(crate::vm::object::Native::Enum { name: "DROP_OLDEST".into(), ordinal: 1 })))
            })),
            sdef!("DROP_LATEST", "Lkotlinx/coroutines/channels/BufferOverflow;", ShimValue::Lazy(|vm| {
                let Ok(class) = vm.ensure_class_by_desc("Lkotlinx/coroutines/channels/BufferOverflow;") else {return JValue::Null};
                JValue::Obj(vm.alloc_with_payload(class, Some(crate::vm::object::Native::Enum { name: "DROP_LATEST".into(), ordinal: 2 })))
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
};
