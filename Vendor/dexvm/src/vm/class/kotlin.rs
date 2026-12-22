//! Kotlin standard-library, reflection and function interfaces.

use super::*;

pub(super) const TEXT: &[ShimDef] = shim_classes! {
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
};

pub(super) const ZSTD_OKIO: &[ShimDef] = shim_classes! {
    feature = "kotlin" => {
        shim!(class "Lcom/squareup/zstd/okio/OkioZstd;"),
    }
};

pub(super) const STDLIB: &[ShimDef] = shim_classes! {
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
        shim!(class "Lkotlin/ranges/ClosedFloatRange;" implements ["Lkotlin/ranges/ClosedFloatingPointRange;"]),
        shim!(class "Lkotlin/comparisons/NaturalOrderComparator;" implements ["Ljava/util/Comparator;"]),
        shim!(class "Lkotlin/comparisons/NullsLastComparator;" implements ["Ljava/util/Comparator;"]),
        shim!(class "Lkotlin/comparisons/ChainedComparator;" implements ["Ljava/util/Comparator;"]),
        shim!(class "Lkotlin/reflect/KTypeProjection;" statics {
            "Companion": "Lkotlin/reflect/KTypeProjection$Companion;" => Opaque();
        }),
        shim!(class "Lkotlin/ranges/ClosedDoubleRange;" implements ["Lkotlin/ranges/ClosedFloatingPointRange;"]),
        shim!(interface "Lkotlin/ranges/ClosedRange;"),
        shim!(class "Lkotlin/ranges/LongRange;"),
        shim!(interface "Lkotlin/reflect/KClass;"),
        shim!(interface "Lkotlin/reflect/KProperty;"),
        shim!(class "Lkotlin/jvm/internal/MutableCollectionType;" implements ["Lkotlin/reflect/KType;"]),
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
};

pub(super) const COROUTINES: &[ShimDef] = shim_classes! {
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
};
