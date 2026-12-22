//! Abstract JVM contracts on host-backed interfaces. Concrete dispatch must
//! still find a native implementation or executable guest bytecode.
pub(super) fn declarations(owner: &str) -> &'static [(&'static str, &'static str)] {
    match owner {
        "Landroid/animation/TimeInterpolator;" => &[("getInterpolation", "(F)F")],
        "Landroid/animation/ValueAnimator$AnimatorUpdateListener;" => &[("onAnimationUpdate", "(Landroid/animation/ValueAnimator;)V")],
        "Landroidx/lifecycle/ViewModelStoreOwner;" => &[("getViewModelStore", "()Landroidx/lifecycle/ViewModelStore;")],
        "Landroidx/lifecycle/ViewModelProvider$Factory;" => &[("create", "(Ljava/lang/Class;)Landroidx/lifecycle/ViewModel;")],
        "Landroid/text/Editable;" => &[
            ("clear", "()V"),
            ("replace", "(IILjava/lang/CharSequence;)Landroid/text/Editable;"),
            ("length", "()I"),
        ],
        "Landroid/content/DialogInterface;" => &[("dismiss", "()V")],
        "Landroid/view/View$OnClickListener;" => &[("onClick", "(Landroid/view/View;)V")],
        "Landroid/content/DialogInterface$OnClickListener;" => &[("onClick", "(Landroid/content/DialogInterface;I)V")],
        "Landroid/view/View$OnFocusChangeListener;" => &[("onFocusChange", "(Landroid/view/View;Z)V")],
        "Ljava/lang/Appendable;" => &[
            ("append", "(Ljava/lang/CharSequence;)Ljava/lang/Appendable;"),
            ("append", "(C)Ljava/lang/Appendable;"),
        ],
        "Ljava/lang/AutoCloseable;" => &[
            ("close", "()V"),
        ],
        "Ljava/lang/CharSequence;" => &[
            ("charAt", "(I)C"),
            ("length", "()I"),
            ("subSequence", "(II)Ljava/lang/CharSequence;"),
            ("toString", "()Ljava/lang/String;"),
        ],
        "Ljava/lang/Iterable;" => &[
            ("iterator", "()Ljava/util/Iterator;"),
        ],
        "Ljava/lang/reflect/InvocationHandler;" => &[
            ("invoke", "(Ljava/lang/Object;Ljava/lang/reflect/Method;[Ljava/lang/Object;)Ljava/lang/Object;"),
        ],
        "Ljava/lang/reflect/ParameterizedType;" => &[
            ("getRawType", "()Ljava/lang/reflect/Type;"),
            ("getActualTypeArguments", "()[Ljava/lang/reflect/Type;"),
            ("getOwnerType", "()Ljava/lang/reflect/Type;"),
        ],
        "Ljava/lang/reflect/GenericArrayType;" => &[
            ("getGenericComponentType", "()Ljava/lang/reflect/Type;"),
        ],
        "Ljava/lang/reflect/TypeVariable;" => &[
            ("getName", "()Ljava/lang/String;"),
            ("getBounds", "()[Ljava/lang/reflect/Type;"),
        ],
        "Ljava/lang/reflect/WildcardType;" => &[
            ("getUpperBounds", "()[Ljava/lang/reflect/Type;"),
            ("getLowerBounds", "()[Ljava/lang/reflect/Type;"),
        ],
        "Ljava/lang/reflect/Member;" => &[
            ("getName", "()Ljava/lang/String;"),
            ("getModifiers", "()I"),
            ("getDeclaringClass", "()Ljava/lang/Class;"),
            ("isSynthetic", "()Z"),
        ],
        "Ljava/util/Collection;" => &[
            ("removeIf", "(Ljava/util/function/Predicate;)Z"),
            ("contains", "(Ljava/lang/Object;)Z"),
            ("addAll", "(Ljava/util/Collection;)Z"),
            ("clear", "()V"),
            ("add", "(Ljava/lang/Object;)Z"),
            ("isEmpty", "()Z"),
            ("iterator", "()Ljava/util/Iterator;"),
            ("size", "()I"),
            ("toArray", "([Ljava/lang/Object;)[Ljava/lang/Object;"),
        ],
        "Ljava/util/List;" => &[
            ("removeIf", "(Ljava/util/function/Predicate;)Z"),
            ("remove", "(Ljava/lang/Object;)Z"),
            ("add", "(ILjava/lang/Object;)V"),
            ("addAll", "(ILjava/util/Collection;)Z"),
            ("addAll", "(Ljava/util/Collection;)Z"),
            ("clear", "()V"),
            ("add", "(Ljava/lang/Object;)Z"),
            ("contains", "(Ljava/lang/Object;)Z"),
            ("get", "(I)Ljava/lang/Object;"),
            ("indexOf", "(Ljava/lang/Object;)I"),
            ("isEmpty", "()Z"),
            ("iterator", "()Ljava/util/Iterator;"),
            ("listIterator", "(I)Ljava/util/ListIterator;"),
            ("remove", "(I)Ljava/lang/Object;"),
            ("set", "(ILjava/lang/Object;)Ljava/lang/Object;"),
            ("size", "()I"),
            ("subList", "(II)Ljava/util/List;"),
        ],
        "Ljava/util/ListIterator;" => &[
            ("nextIndex", "()I"),
        ],
        "Ljava/util/Map;" => &[
            ("computeIfAbsent", "(Ljava/lang/Object;Ljava/util/function/Function;)Ljava/lang/Object;"),
            ("clear", "()V"),
            ("putIfAbsent", "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;"),
            ("merge", "(Ljava/lang/Object;Ljava/lang/Object;Ljava/util/function/BiFunction;)Ljava/lang/Object;"),
            ("putAll", "(Ljava/util/Map;)V"),
            ("remove", "(Ljava/lang/Object;)Ljava/lang/Object;"),
            ("values", "()Ljava/util/Collection;"),
            ("containsKey", "(Ljava/lang/Object;)Z"),
            ("entrySet", "()Ljava/util/Set;"),
            ("get", "(Ljava/lang/Object;)Ljava/lang/Object;"),
            ("isEmpty", "()Z"),
            ("keySet", "()Ljava/util/Set;"),
            ("put", "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;"),
            ("size", "()I"),
        ],
        "Ljava/util/Set;" => &[
            ("removeIf", "(Ljava/util/function/Predicate;)Z"),
            ("remove", "(Ljava/lang/Object;)Z"),
            ("containsAll", "(Ljava/util/Collection;)Z"),
            ("add", "(Ljava/lang/Object;)Z"),
            ("contains", "(Ljava/lang/Object;)Z"),
            ("iterator", "()Ljava/util/Iterator;"),
        ],
        "Ljava/lang/Comparable;" => &[("compareTo", "(Ljava/lang/Object;)I")],
        "Ljava/util/Comparator;" => &[("compare", "(Ljava/lang/Object;Ljava/lang/Object;)I")],
        "Ljava/lang/Runnable;" => &[("run", "()V")],
        "Ljava/util/concurrent/Future;" => &[
            ("get", "()Ljava/lang/Object;"),
            ("get", "(JLjava/util/concurrent/TimeUnit;)Ljava/lang/Object;"),
        ],
        "Lkotlinx/coroutines/flow/MutableSharedFlow;" => &[("tryEmit", "(Ljava/lang/Object;)Z")],
        "Ljava/util/concurrent/Executor;" => &[("execute", "(Ljava/lang/Runnable;)V")],
        "Ljava/util/concurrent/ExecutorService;" => &[
            ("submit", "(Ljava/util/concurrent/Callable;)Ljava/util/concurrent/Future;"),
            ("shutdown", "()V"),
            ("execute", "(Ljava/lang/Runnable;)V"),
        ],
        "Ljava/util/concurrent/ConcurrentMap;" => &[
            ("putIfAbsent", "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;"),
        ],
        "Ljava/util/function/Consumer;" => &[
            ("accept", "(Ljava/lang/Object;)V"),
        ],
        "Lkotlin/coroutines/Continuation;" => &[
            ("getContext", "()Lkotlin/coroutines/CoroutineContext;"),
        ],
        "Lkotlin/jvm/functions/Function0;" => &[
            ("invoke", "()Ljava/lang/Object;"),
        ],
        "Lkotlin/jvm/functions/Function1;" => &[
            ("invoke", "(Ljava/lang/Object;)Ljava/lang/Object;"),
        ],
        "Lkotlin/jvm/functions/Function2;" => &[
            ("invoke", "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;"),
        ],
        "Ljava/util/function/Function;" | "Ljava/util/function/UnaryOperator;" => &[
            ("apply", "(Ljava/lang/Object;)Ljava/lang/Object;"),
        ],
        "Ljava/util/function/Predicate;" => &[("test", "(Ljava/lang/Object;)Z")],
        "Lkotlin/jvm/functions/Function3;" => &[
            ("invoke", "(Ljava/lang/Object;Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;"),
        ],
        "Lkotlin/jvm/functions/Function4;" => &[
            ("invoke", "(Ljava/lang/Object;Ljava/lang/Object;Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;"),
        ],
        "Lkotlin/jvm/functions/Function5;" => &[
            ("invoke", "(Ljava/lang/Object;Ljava/lang/Object;Ljava/lang/Object;Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;"),
        ],
        "Lkotlin/jvm/functions/Function6;" => &[
            ("invoke", "(Ljava/lang/Object;Ljava/lang/Object;Ljava/lang/Object;Ljava/lang/Object;Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;"),
        ],
        "Lkotlin/text/MatchGroupCollection;" => &[
            ("get", "(I)Lkotlin/text/MatchGroup;"),
        ],
        "Lkotlin/text/MatchResult;" => &[
            ("getDestructured", "()Lkotlin/text/MatchResult$Destructured;"),
        ],
        "Lkotlin/time/TimeMark;" => &[
            ("elapsedNow-UwyO8pc", "()J"),
        ],
        "Lkotlinx/serialization/encoding/CompositeDecoder;" => &[
            ("decodeBooleanElement", "(Lkotlinx/serialization/descriptors/SerialDescriptor;I)Z"),
            ("decodeElementIndex", "(Lkotlinx/serialization/descriptors/SerialDescriptor;)I"),
            ("decodeIntElement", "(Lkotlinx/serialization/descriptors/SerialDescriptor;I)I"),
            ("decodeLongElement", "(Lkotlinx/serialization/descriptors/SerialDescriptor;I)J"),
            ("decodeNullableSerializableElement", "(Lkotlinx/serialization/descriptors/SerialDescriptor;ILkotlinx/serialization/DeserializationStrategy;Ljava/lang/Object;)Ljava/lang/Object;"),
            ("decodeSequentially", "()Z"),
            ("decodeSerializableElement", "(Lkotlinx/serialization/descriptors/SerialDescriptor;ILkotlinx/serialization/DeserializationStrategy;Ljava/lang/Object;)Ljava/lang/Object;"),
            ("decodeStringElement", "(Lkotlinx/serialization/descriptors/SerialDescriptor;I)Ljava/lang/String;"),
            ("endStructure", "(Lkotlinx/serialization/descriptors/SerialDescriptor;)V"),
        ],
        "Lkotlinx/serialization/encoding/CompositeEncoder;" => &[
            ("encodeBooleanElement", "(Lkotlinx/serialization/descriptors/SerialDescriptor;IZ)V"),
            ("encodeIntElement", "(Lkotlinx/serialization/descriptors/SerialDescriptor;II)V"),
            ("encodeLongElement", "(Lkotlinx/serialization/descriptors/SerialDescriptor;IJ)V"),
            ("encodeNullableSerializableElement", "(Lkotlinx/serialization/descriptors/SerialDescriptor;ILkotlinx/serialization/SerializationStrategy;Ljava/lang/Object;)V"),
            ("encodeSerializableElement", "(Lkotlinx/serialization/descriptors/SerialDescriptor;ILkotlinx/serialization/SerializationStrategy;Ljava/lang/Object;)V"),
            ("encodeStringElement", "(Lkotlinx/serialization/descriptors/SerialDescriptor;ILjava/lang/String;)V"),
            ("endStructure", "(Lkotlinx/serialization/descriptors/SerialDescriptor;)V"),
            ("shouldEncodeElementDefault", "(Lkotlinx/serialization/descriptors/SerialDescriptor;I)Z"),
        ],
        "Lkotlinx/serialization/encoding/Decoder;" => &[
            ("beginStructure", "(Lkotlinx/serialization/descriptors/SerialDescriptor;)Lkotlinx/serialization/encoding/CompositeDecoder;"),
        ],
        "Lkotlinx/serialization/encoding/Encoder;" => &[
            ("beginStructure", "(Lkotlinx/serialization/descriptors/SerialDescriptor;)Lkotlinx/serialization/encoding/CompositeEncoder;"),
        ],
        "Lkotlinx/serialization/internal/GeneratedSerializer;" => &[
            ("typeParametersSerializers", "()[Lkotlinx/serialization/KSerializer;"),
        ],
        _ => &[],
    }
}

#[cfg(all(test, feature = "kotlin", feature = "serialization"))]
mod tests {
    use crate::vm::{MethodRef, Vm};

    #[test]
    fn host_receivers_have_executable_interface_targets() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let mut missing = Vec::new();
        for (contract, receiver) in [
            (
                "kotlinx/coroutines/flow/MutableSharedFlow",
                "kotlinx/coroutines/flow/SharedFlowImpl",
            ),
            (
                "kotlinx/coroutines/flow/MutableSharedFlow",
                "kotlinx/coroutines/flow/StateFlowImpl",
            ),
            ("java/lang/Comparable", "java/lang/String"),
            ("java/lang/Comparable", "java/lang/Integer"),
            ("java/lang/Comparable", "java/lang/Long"),
            (
                "java/util/Comparator",
                "java/lang/String$CaseInsensitiveComparator",
            ),
            ("java/lang/Runnable", "dexvm/internal/ExecutorWorker"),
            (
                "java/util/concurrent/Future",
                "dexvm/internal/ExecutorFuture",
            ),
            ("java/lang/CharSequence", "java/lang/String"),
            ("java/lang/Appendable", "java/lang/StringBuilder"),
            ("java/lang/Iterable", "java/util/ArrayList"),
            ("java/util/Collection", "java/util/ArrayList"),
            ("java/util/List", "java/util/ArrayList"),
            ("java/util/List", "java/util/LinkedList"),
            (
                "java/util/concurrent/ExecutorService",
                "java/util/concurrent/ThreadPoolExecutor",
            ),
            (
                "java/lang/reflect/TypeVariable",
                "libcore/reflect/TypeVariableImpl",
            ),
            (
                "java/lang/reflect/ParameterizedType",
                "libcore/reflect/ParameterizedTypeImpl",
            ),
            (
                "java/lang/reflect/GenericArrayType",
                "libcore/reflect/GenericArrayTypeImpl",
            ),
            (
                "java/lang/reflect/WildcardType",
                "libcore/reflect/WildcardTypeImpl",
            ),
            ("java/util/Map", "java/util/HashMap"),
            ("java/util/Set", "java/util/HashSet"),
            ("java/util/Set", "java/util/LinkedHashSet"),
            (
                "java/util/concurrent/ConcurrentMap",
                "java/util/concurrent/ConcurrentHashMap",
            ),
            ("java/util/ListIterator", "java/util/ListIterator"),
            ("kotlin/text/MatchResult", "kotlin/text/MatcherMatchResult"),
            (
                "kotlin/text/MatchGroupCollection",
                "kotlin/text/MatcherMatchResult$groups$1",
            ),
            (
                "kotlin/time/TimeMark",
                "kotlin/time/TimeSource$Monotonic$ValueTimeMark",
            ),
            (
                "kotlinx/serialization/encoding/Decoder",
                "kotlinx/serialization/json/internal/StreamingJsonDecoder",
            ),
            (
                "kotlinx/serialization/encoding/CompositeDecoder",
                "kotlinx/serialization/json/internal/StreamingJsonDecoder",
            ),
            (
                "kotlinx/serialization/encoding/Encoder",
                "kotlinx/serialization/json/internal/StreamingJsonEncoder",
            ),
            (
                "kotlinx/serialization/encoding/CompositeEncoder",
                "kotlinx/serialization/json/internal/StreamingJsonEncoder",
            ),
        ] {
            let contract = format!("L{contract};");
            let id = vm.ensure_class_by_desc(&format!("L{receiver};")).unwrap();
            let methods = super::declarations(&contract);
            assert!(!methods.is_empty());
            for &(name, sig) in methods {
                let key = MethodRef {
                    name: vm.intern(name),
                    sig: vm.intern(sig),
                    ret: 0,
                    args: vec![],
                    class_desc: vm.intern(&contract),
                };
                if !vm
                    .inspect_method_linkage(id, &key)
                    .is_some_and(|m| m.is_native() || m.code.is_some())
                {
                    missing.push(format!("{receiver}.{name}{sig}"));
                }
            }
        }
        assert!(missing.is_empty(), "{missing:?}");
    }
}

#[cfg(all(test, feature = "java", feature = "kotlin"))]
mod invocation_tests {
    use crate::vm::{object::Native, value::JValue, Vm};

    #[test]
    fn list_hash_and_iterator_cursor_follow_mutations() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let text = vm.alloc_string("a");
        let list = vm
            .alloc_native(
                "Ljava/util/ArrayList;",
                Native::List(vec![text, JValue::Null]),
            )
            .unwrap();
        let hash = vm
            .invoke_virtual_args(list, "hashCode", "()I", vec![])
            .unwrap();
        assert_eq!(hash, JValue::Int((31 + 97) * 31));
        let iter = vm
            .invoke_virtual_args(
                list,
                "listIterator",
                "(I)Ljava/util/ListIterator;",
                vec![JValue::Int(1)],
            )
            .unwrap();
        for (method, index) in [("previous", 0), ("next", 1)] {
            assert_eq!(
                vm.invoke_virtual_args(iter, method, "()Ljava/lang/Object;", vec![])
                    .unwrap(),
                text
            );
            assert_eq!(
                vm.invoke_virtual_args(iter, "nextIndex", "()I", vec![])
                    .unwrap(),
                JValue::Int(index)
            );
        }
    }

    #[test]
    fn abstract_contract_is_not_an_executable_fallback() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let list = vm.alloc_native("Ljava/util/List;", Native::Opaque).unwrap();
        assert!(vm.invoke_virtual_args(list, "size", "()I", vec![]).is_err());
        assert!(vm
            .invoke_virtual_args(list, "doesNotExist", "()I", vec![])
            .is_err());
    }

    #[test]
    fn reflection_state_and_builder_indices_are_per_receiver() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let field = vm
            .alloc_native("Ljava/lang/reflect/Field;", Native::Opaque)
            .unwrap();
        for flag in [1, 0] {
            vm.invoke_virtual_args(field, "setAccessible", "(Z)V", vec![JValue::Int(flag)])
                .unwrap();
            assert_eq!(
                vm.invoke_virtual_args(field, "isAccessible", "()Z", vec![])
                    .unwrap(),
                JValue::Int(flag)
            );
        }
        let builder = vm
            .alloc_native(
                "Ljava/lang/StringBuilder;",
                Native::StringBuilder("😀aba".to_owned()),
            )
            .unwrap();
        let needle = vm.alloc_string("a");
        let index = vm
            .invoke_virtual_args(
                builder,
                "lastIndexOf",
                "(Ljava/lang/String;I)I",
                vec![needle, JValue::Int(3)],
            )
            .unwrap();
        assert_eq!(index, JValue::Int(2));
    }

    #[test]
    fn boxed_numbers_use_kotlin_numeric_equality() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        for (number, other, expected) in [(-0.0, 0.0, 1), (f64::NAN, f64::NAN, 0)] {
            let value = vm
                .alloc_native("Ljava/lang/Double;", Native::DoubleBox(number))
                .unwrap();
            let eq = vm
                .invoke_static(
                    "Lkotlin/jvm/internal/Intrinsics;",
                    "areEqual",
                    "(Ljava/lang/Double;D)Z",
                    vec![value, JValue::Double(other)],
                )
                .unwrap();
            assert_eq!(eq, JValue::Int(expected));
        }
    }
}
