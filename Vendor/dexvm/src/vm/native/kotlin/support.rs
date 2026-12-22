//! Kotlin runtime support classes outside text/collections APIs.
pub(super) fn object_noop(_vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(JValue::Null)
}
use crate::vm::native::*;

fn not_implemented_init(vm: &mut Vm, args: &[JValue]) -> R {
    let default = args.len() == 1 || args.get(2).is_some_and(|mask| mask.as_int() & 1 != 0);
    let message = if default {
        vm.alloc_string("An operation is not implemented.")
    } else {
        args[1]
    };
    if message.is_null_ref() {
        return Err(npe(vm));
    }
    tinit_str(vm, &[args[0], message])
}

fn next_long_bits(vm: &mut Vm, _: &[JValue]) -> R {
    let mut bytes = [0; 8];
    getrandom::fill(&mut bytes).map_err(|_| iae(vm, "random source unavailable"))?;
    Ok(JValue::Long(i64::from_ne_bytes(bytes)))
}

fn kotlin_random_long(vm: &mut Vm, args: &[JValue]) -> R {
    let (low, high) = match args {
        [_, JValue::Long(low), JValue::Long(high)] => (*low, *high),
        [_, JValue::Long(high)] => (0, *high),
        _ => return Err(iae(vm, "invalid long range")),
    };
    if high <= low {
        return Err(iae(vm, "empty random range"));
    }
    let width = high.wrapping_sub(low) as u64;
    let cutoff = width.wrapping_neg() % width;
    loop {
        let mut bytes = [0; 8];
        getrandom::fill(&mut bytes).map_err(|_| iae(vm, "random source unavailable"))?;
        let bits = u64::from_ne_bytes(bytes);
        if bits >= cutoff {
            return Ok(JValue::Long(low.wrapping_add((bits % width) as i64)));
        }
    }
}

fn kotlin_random_unbounded(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(JValue::Int(super::random::word(vm, args[0])? as i32))
}

pub(super) fn kotlin_random_default_next_int(vm: &mut Vm, args: &[JValue]) -> R {
    let first = if args.len() >= 2 && matches!(args[0], JValue::Obj(_)) {
        1
    } else {
        0
    };
    let (from, until) = if args.len() >= first + 2 {
        (args[first].as_int(), args[first + 1].as_int())
    } else if args.len() > first {
        (0, args[first].as_int())
    } else {
        (0, 1)
    };
    if until <= from {
        return Err(guest_exception(
            vm,
            "Ljava/lang/IllegalArgumentException;",
            "empty random range",
        ));
    }
    super::random::bounded(vm, args[0], from, until)
}
pub(super) fn kotlin_random_next_double(_vm: &mut Vm, _args: &[JValue]) -> R {
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    Ok(JValue::Double(f64::from(seed % 1_000_000) / 1_000_000.0))
}
fn random_double_between(vm: &mut Vm, args: &[JValue]) -> R {
    let lower = double_of(vm, args[1]);
    let upper = double_of(vm, args[2]);
    if lower.partial_cmp(&upper) != Some(std::cmp::Ordering::Less) {
        return Err(iae(vm, "empty random range"));
    }
    let JValue::Double(unit) = kotlin_random_next_double(vm, args)? else {
        unreachable!()
    };
    let width = upper - lower;
    let value = if width.is_infinite() && lower.is_finite() && upper.is_finite() {
        (1.0 - unit) * lower + unit * upper
    } else {
        lower + unit * width
    };
    Ok(JValue::Double(if value >= upper {
        upper.next_down()
    } else {
        value
    }))
}

fn kotlin_class_reference(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::ClassObj(cop));
    let cop = cop.clone();
    alloc(
        vm,
        "Lkotlin/jvm/internal/ClassReference;",
        Native::ClassObj(cop),
    )
}
fn kotlin_annotation_class(vm: &mut Vm, args: &[JValue]) -> R {
    if args[0].is_null_ref() {
        return Err(npe(vm));
    }
    let class = vm
        .invoke_virtual_args(args[0], "annotationType", "()Ljava/lang/Class;", Vec::new())
        .map_err(nat_fatal)?;
    kotlin_class_reference(vm, &[class])
}
fn kotlin_java_class(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::ClassObj(ClassOrPrim::Class(cid))) => {
            let cid = *cid;
            vm.class_obj(cid).map_err(nat_fatal)
        }
        Some(Native::ClassObj(ClassOrPrim::Primitive(code))) => Ok(prim_class_obj(vm, *code)),
        _ => Err(npe(vm)),
    }
}
fn kotlin_class_qualified_name(vm: &mut Vm, args: &[JValue]) -> R {
    use crate::vm::native::java::{class_cop, class_nesting};

    let descriptor = match class_cop(vm, args[0]) {
        Some(ClassOrPrim::Class(class)) => vm.str_of(vm.classes[*class as usize].descriptor),
        Some(ClassOrPrim::Primitive(code)) => {
            let name = kotlin_primitive_name(*code).unwrap_or("void");
            return Ok(new_str(vm, name));
        }
        None => return Err(npe(vm)),
    };
    let nesting = class_nesting(vm, args[0])?.map(|(_, nesting)| nesting);
    if nesting
        .as_ref()
        .is_some_and(|nesting| nesting.enclosing_method.is_some() || nesting.has_name == Some(false))
    {
        return Ok(JValue::Null);
    }
    let name = if let Some(component) = descriptor.strip_prefix('[') {
        match component.as_bytes() {
            [code] => kotlin_primitive_name(*code)
                .map_or_else(|| "kotlin.Array".into(), |name| format!("{name}Array")),
            _ => "kotlin.Array".into(),
        }
    } else if let Some(name) = kotlin_class_alias(descriptor) {
        name.into()
    } else if let Some(arity) = descriptor
        .strip_prefix("Lkotlin/jvm/functions/Function")
        .and_then(|name| name.strip_suffix(';'))
        .and_then(|number| number.parse::<u8>().ok())
        .filter(|&arity| arity <= 22)
    {
        format!("kotlin.Function{arity}")
    } else {
        let name = descriptor
            .strip_prefix('L')
            .and_then(|name| name.strip_suffix(';'))
            .unwrap_or(descriptor)
            .replace('/', ".");
        if nesting.is_some_and(|nesting| nesting.enclosing_class.is_some()) {
            name.replace('$', ".")
        } else {
            name
        }
    };
    Ok(new_str(vm, &name))
}

fn kotlin_primitive_name(code: u8) -> Option<&'static str> {
    Some(match code {
        b'Z' => "kotlin.Boolean",
        b'B' => "kotlin.Byte",
        b'C' => "kotlin.Char",
        b'D' => "kotlin.Double",
        b'F' => "kotlin.Float",
        b'I' => "kotlin.Int",
        b'J' => "kotlin.Long",
        b'S' => "kotlin.Short",
        _ => return None,
    })
}

fn kotlin_class_alias(descriptor: &str) -> Option<&'static str> {
    Some(match descriptor {
        "Ljava/lang/Boolean;" => kotlin_primitive_name(b'Z')?,
        "Ljava/lang/Byte;" => kotlin_primitive_name(b'B')?,
        "Ljava/lang/Character;" => kotlin_primitive_name(b'C')?,
        "Ljava/lang/Double;" => kotlin_primitive_name(b'D')?,
        "Ljava/lang/Float;" => kotlin_primitive_name(b'F')?,
        "Ljava/lang/Integer;" => kotlin_primitive_name(b'I')?,
        "Ljava/lang/Long;" => kotlin_primitive_name(b'J')?,
        "Ljava/lang/Short;" => kotlin_primitive_name(b'S')?,
        "Ljava/lang/Object;" => "kotlin.Any",
        "Ljava/lang/String;" => "kotlin.String",
        "Ljava/lang/CharSequence;" => "kotlin.CharSequence",
        "Ljava/lang/Number;" => "kotlin.Number",
        "Ljava/lang/Throwable;" => "kotlin.Throwable",
        "Ljava/lang/Cloneable;" => "kotlin.Cloneable",
        "Ljava/lang/Comparable;" => "kotlin.Comparable",
        "Ljava/lang/Enum;" => "kotlin.Enum",
        "Ljava/lang/annotation/Annotation;" => "kotlin.Annotation",
        "Ljava/lang/Iterable;" => "kotlin.collections.Iterable",
        "Ljava/util/Iterator;" => "kotlin.collections.Iterator",
        "Ljava/util/ListIterator;" => "kotlin.collections.ListIterator",
        "Ljava/util/Collection;" => "kotlin.collections.Collection",
        "Ljava/util/List;" => "kotlin.collections.List",
        "Ljava/util/Set;" => "kotlin.collections.Set",
        "Ljava/util/Map;" => "kotlin.collections.Map",
        "Ljava/util/Map$Entry;" => "kotlin.collections.Map.Entry",
        _ => return None,
    })
}

/// `thread(start, isDaemon, contextClassLoader, name, priority, block)`:
/// this VM has no real concurrency, so a "started" thread just runs its
/// block synchronously (and any exception it throws is swallowed, matching
/// a real thread's uncaught-exception-terminates-just-that-thread behavior).
pub(super) fn threads_kt_thread_default(vm: &mut Vm, args: &[JValue]) -> R {
    // Kotlin's mask marks omitted parameters. A zero in the start slot
    // with bit 0 set means start=true, not a deferred (or inline) invocation.
    let mask = args[6].as_int();
    let start = mask & 1 != 0 || args[0].as_int() != 0;
    let daemon = mask & 2 == 0 && args[1].as_int() != 0;
    let name = if mask & 8 == 0 && !args[3].is_null_ref() {
        jstr(vm, args[3])?
    } else {
        "Thread-0".into()
    };
    let priority = if mask & 16 != 0 || args[4].as_int() <= 0 {
        5
    } else {
        args[4].as_int()
    };
    if priority > 10 {
        return Err(iae(vm, "invalid thread priority"));
    }
    if args[5].is_null_ref() {
        return Err(npe(vm));
    }
    let thread = alloc(
        vm,
        "Ljava/lang/Thread;",
        Native::Thread {
            name,
            priority,
            daemon,
            alive: false,
            interrupted: false,
            started: false,
            pending: false,
            kotlin_block: true,
            group: JValue::Null,
            runnable: args[5],
        },
    )?;
    if start {
        vm.invoke_virtual_args(thread, "start", "()V", vec![])
            .map_err(nat_fatal)?;
    }
    Ok(thread)
}
pub(super) fn coroutines_suspended(vm: &mut Vm, _args: &[JValue]) -> R {
    if let Some(value) = vm.coroutine_suspended {
        return Ok(value);
    }
    let value = opaque_inst(vm, "Ljava/lang/Object;");
    vm.coroutine_suspended = Some(value);
    Ok(value)
}

pub(super) fn comparisons_compare_values(vm: &mut Vm, args: &[JValue]) -> R {
    let order = match (args[0].is_null_ref(), args[1].is_null_ref()) {
        (true, true) => Ordering::Equal,
        (true, false) => Ordering::Less,
        (false, true) => Ordering::Greater,
        (false, false) => java_cmp(vm, args[0], args[1])?,
    };
    Ok(JValue::Int(order as i32))
}

const NATURAL: &str = "Lkotlin/comparisons/NaturalOrderComparator;";
const NULLS_LAST: &str = "Lkotlin/comparisons/NullsLastComparator;";
const CHAINED: &str = "Lkotlin/comparisons/ChainedComparator;";

fn natural_compare(vm: &mut Vm, args: &[JValue]) -> R {
    if args[1].is_null_ref() || args[2].is_null_ref() {
        return Err(npe(vm));
    }
    inv_virt(
        vm,
        args[1],
        "compareTo",
        "(Ljava/lang/Object;)I",
        &[args[2]],
    )
}

fn comparator_chain(vm: &mut Vm, args: &[JValue]) -> R {
    if args.iter().any(JValue::is_null_ref) {
        return Err(npe(vm));
    }
    if args.len() == 1 {
        alloc(vm, NULLS_LAST, Native::ComparatorSelectors(args[0]))
    } else {
        alloc(vm, CHAINED, Native::Pair(args[0], args[1]))
    }
}

fn nulls_last_compare(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::ComparatorSelectors(comparator));
    match (args[1].is_null_ref(), args[2].is_null_ref()) {
        (true, true) => Ok(JValue::Int(0)),
        (false, true) => Ok(JValue::Int(-1)),
        (true, false) => Ok(JValue::Int(1)),
        _ => guest_compare(vm, *comparator, args[1], args[2]),
    }
}

fn chained_compare(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Pair(first, second));
    let second = *second;
    let order = guest_compare(vm, *first, args[1], args[2])?;
    if order.is_zero() {
        guest_compare(vm, second, args[1], args[2])
    } else {
        Ok(order)
    }
}

fn ordered_extreme<const MAX: bool>(vm: &mut Vm, args: &[JValue]) -> R {
    let order = guest_compare(vm, args[2], args[0], args[1])?.as_int();
    let choose_second = if MAX { order < 0 } else { order > 0 };
    Ok(args[usize::from(choose_second)])
}

const SELECTOR_COMPARATOR: &str = "Lkotlin/comparisons/ComparisonsKt$SelectorComparator;";

fn compare_by_selectors(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Array(ArrayData::Obj(selectors)));
    if selectors.is_empty() {
        return Err(iae(vm, "compareBy requires at least one selector"));
    }
    alloc(
        vm,
        SELECTOR_COMPARATOR,
        Native::ComparatorSelectors(args[0]),
    )
}

fn selector_compare(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::ComparatorSelectors(selectors));
    let selectors = *selectors;
    require_payload!(vm, selectors => Native::Array(ArrayData::Obj(items)));
    for index in 0..items.len() {
        require_payload!(vm, selectors => Native::Array(ArrayData::Obj(items)));
        let selector = items[index];
        let signature = "(Ljava/lang/Object;)Ljava/lang/Object;";
        let left = inv_virt(vm, selector, "invoke", signature, &[args[1]])?;
        vm.retain_native_values(&[left]);
        let right = inv_virt(vm, selector, "invoke", signature, &[args[2]])?;
        let result = comparisons_compare_values(vm, &[left, right])?;
        if result.as_int() != 0 {
            return Ok(result);
        }
    }
    Ok(JValue::Int(0))
}

pub(super) fn comparisons_max_of(vm: &mut Vm, args: &[JValue]) -> R {
    let a = args[0];
    let b = args[1];
    match java_cmp(vm, a, b)? {
        Ordering::Less => Ok(b),
        _ => Ok(a),
    }
}

pub(super) fn comparisons_max_of3(vm: &mut Vm, args: &[JValue]) -> R {
    let mut best = args[0];
    for v in [args[1], args[2]] {
        if java_cmp(vm, v, best)? == Ordering::Greater {
            best = v;
        }
    }
    Ok(best)
}

pub(crate) fn opaque_inst(vm: &mut Vm, desc: &str) -> JValue {
    let Ok(class) = vm.ensure_class_by_desc(desc) else {
        return JValue::Null;
    };
    JValue::Obj(vm.arena.alloc(class, Vec::new(), Some(Native::Opaque)))
}

fn boxing_box_float(vm: &mut Vm, args: &[JValue]) -> R {
    let JValue::Float(value) = args[0] else {
        return Err(iae(vm, "expected float"));
    };
    box_value::<f32>(vm, value)
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Lkotlin/NotImplementedError;"]
        instance "<init>" "()V" => not_implemented_init;
        instance "<init>" "(Ljava/lang/String;)V" => not_implemented_init;
        instance "<init>" "(Ljava/lang/String;ILkotlin/jvm/internal/DefaultConstructorMarker;)V" => not_implemented_init;
    ["Lkotlin/NoWhenBranchMatchedException;"] instance "<init>" "()V" => object_noop;
    ["Lkotlin/enums/EnumEntriesKt;"]
        static "enumEntries" "([Ljava/lang/Enum;)Lkotlin/enums/EnumEntries;" => |vm, args| {
            let entries = coll_elems(vm, args[0])?;
            list_alloc(vm, entries)
        };
    ["Lkotlin/coroutines/jvm/internal/Boxing;"]
        static "boxBoolean" "(Z)Ljava/lang/Boolean;" => typed!(|x: i32| Boxed(x != 0));
        static "boxByte" "(B)Ljava/lang/Byte;" => typed!(|x: i32| Boxed(x as i8));
        static "boxShort" "(S)Ljava/lang/Short;" => typed!(|x: i32| Boxed(x as i16));
        static "boxInt" "(I)Ljava/lang/Integer;" => typed!(|x: i32| Boxed(x));
        static "boxFloat" "(F)Ljava/lang/Float;" => boxing_box_float;
        static "boxLong" "(J)Ljava/lang/Long;" => typed!(|x: i64| Boxed(x));
        static "boxChar" "(C)Ljava/lang/Character;" => |vm, args| box_value::<u16>(vm, args[0].as_int() as u16);
        static "boxDouble" "(D)Ljava/lang/Double;" => typed!(|x: f64| Boxed(x));
    ["Lkotlin/random/Random$Default;"]
        instance "nextDouble" "(DD)D" => random_double_between;
        instance "nextDouble" "()D" => kotlin_random_next_double;
    ["Lkotlin/random/RandomKt;"] static "Random" ["(I)Lkotlin/random/Random;", "(J)Lkotlin/random/Random;"] => super::random::seeded;
    ["Lkotlin/random/Random;"] instance "nextFloat" "()F" => super::random::float;
    ["Lkotlin/jvm/JvmClassMappingKt;"]
        static "getKotlinClass" "(Ljava/lang/Class;)Lkotlin/reflect/KClass;" => kotlin_class_reference;
        static "getAnnotationClass" "(Ljava/lang/annotation/Annotation;)Lkotlin/reflect/KClass;" => rooted_native!(kotlin_annotation_class);
        static "getJavaClass" "(Lkotlin/reflect/KClass;)Ljava/lang/Class;" => kotlin_java_class;
    ["Lkotlin/jvm/internal/ClassReference;"]
        instance "getQualifiedName" "()Ljava/lang/String;" => kotlin_class_qualified_name;
        instance "getJClass" "()Ljava/lang/Class;" => kotlin_java_class;
    ["Lkotlin/jvm/internal/Reflection;"]
        static "getOrCreateKotlinClass" "(Ljava/lang/Class;)Lkotlin/reflect/KClass;" => kotlin_class_reference;
        static "typeOf" "(Ljava/lang/Class;)Lkotlin/reflect/KType;" => super::reflection::type_of::<false>;
        static "typeOf" "(Ljava/lang/Class;Lkotlin/reflect/KTypeProjection;)Lkotlin/reflect/KType;" => super::reflection::type_of::<false>;
        static "nullableTypeOf" "(Ljava/lang/Class;Lkotlin/reflect/KTypeProjection;Lkotlin/reflect/KTypeProjection;)Lkotlin/reflect/KType;" => super::reflection::type_of::<true>;
        static "typeOf" "(Ljava/lang/Class;Lkotlin/reflect/KTypeProjection;Lkotlin/reflect/KTypeProjection;)Lkotlin/reflect/KType;" => super::reflection::type_of::<false>;
        static "typeOf" "(Ljava/lang/Class;[Lkotlin/reflect/KTypeProjection;)Lkotlin/reflect/KType;" => super::reflection::type_of::<false>;
        static "nullableTypeOf" "(Ljava/lang/Class;)Lkotlin/reflect/KType;" => super::reflection::type_of::<true>;
        static "nullableTypeOf" "(Ljava/lang/Class;Lkotlin/reflect/KTypeProjection;)Lkotlin/reflect/KType;" => super::reflection::type_of::<true>;
        static "mutableCollectionType" "(Lkotlin/reflect/KType;)Lkotlin/reflect/KType;" => super::reflection::mutable_collection;
    ["Lkotlin/reflect/KTypeProjection$Companion;"]
        instance "invariant" "(Lkotlin/reflect/KType;)Lkotlin/reflect/KTypeProjection;" => super::reflection::invariant;
    ["Lkotlin/ExceptionsKt;"]
        static "stackTraceToString" "(Ljava/lang/Throwable;)Ljava/lang/String;" => |vm, args| {
            let s = to_string_of(vm, args[0])?;
            Ok(new_str(vm, &s))
        };
        static "addSuppressed" "(Ljava/lang/Throwable;Ljava/lang/Throwable;)V" => return_void;
    ["Lkotlin/concurrent/ThreadsKt;"]
        static "thread$default" "(ZZLjava/lang/ClassLoader;Ljava/lang/String;ILkotlin/jvm/functions/Function0;ILjava/lang/Object;)Ljava/lang/Thread;" => threads_kt_thread_default;
    ["Lkotlin/math/MathKt;"]
        static "roundToInt" "(D)I" => |vm, args| Ok(JValue::Int(double_of(vm, args[0]).round() as i32));
        static "roundToInt" "(F)I" => |vm, args| Ok(JValue::Int(float_of(vm, args[0]).round() as i32));
        static "roundToLong" "(D)J" => |vm, args| Ok(JValue::Long(double_of(vm, args[0]).round() as i64));
    ["Lkotlin/comparisons/ComparisonsKt;"]
        static "naturalOrder" "()Ljava/util/Comparator;" => |vm,_| opaque_object(vm,NATURAL);
        static "nullsLast" "(Ljava/util/Comparator;)Ljava/util/Comparator;" => comparator_chain;
        static "then" "(Ljava/util/Comparator;Ljava/util/Comparator;)Ljava/util/Comparator;" => comparator_chain;
        static "minOf" "(Ljava/lang/Object;Ljava/lang/Object;Ljava/util/Comparator;)Ljava/lang/Object;" => rooted_native!(ordered_extreme::<false>);
        static "maxOf" "(Ljava/lang/Object;Ljava/lang/Object;Ljava/util/Comparator;)Ljava/lang/Object;" => rooted_native!(ordered_extreme::<true>);
        static "maxOf" "(I[I)I" => |vm,a| {
            let Some(Native::Array(ArrayData::Int(items))) = payload(vm,a[1]) else { return Err(npe(vm)) };
            Ok(JValue::Int(items.iter().fold(a[0].as_int(), |m,v| m.max(*v))))
        };
        static "maxOf" "(Ljava/lang/Comparable;Ljava/lang/Comparable;)Ljava/lang/Comparable;" => comparisons_max_of;
        static "maxOf" "(Ljava/lang/Comparable;Ljava/lang/Comparable;Ljava/lang/Comparable;)Ljava/lang/Comparable;" => comparisons_max_of3;
        static "compareValues" "(Ljava/lang/Comparable;Ljava/lang/Comparable;)I" => rooted_native!(comparisons_compare_values);
        static "compareBy" "([Lkotlin/jvm/functions/Function1;)Ljava/util/Comparator;" => compare_by_selectors;
    [NATURAL] instance "compare" "(Ljava/lang/Object;Ljava/lang/Object;)I" => rooted_native!(natural_compare);
    [CHAINED] instance "compare" "(Ljava/lang/Object;Ljava/lang/Object;)I" => rooted_native!(chained_compare);
    [NULLS_LAST] instance "compare" "(Ljava/lang/Object;Ljava/lang/Object;)I" => rooted_native!(nulls_last_compare);
    [SELECTOR_COMPARATOR] instance "compare" "(Ljava/lang/Object;Ljava/lang/Object;)I" => rooted_native!(selector_compare);
    ["Lkotlin/random/Random;"] instance "nextLong" "()J" => next_long_bits;
    ["Lkotlin/random/Random$Default;"] instance "nextLong" "()J" => next_long_bits;
    ["Lkotlin/random/Random;"] instance "nextLong" ["(JJ)J", "(J)J"] => kotlin_random_long;
    ["Lkotlin/random/Random$Default;"] instance "nextLong" ["(JJ)J", "(J)J"] => kotlin_random_long;
    ["Lkotlin/random/Random;"] instance "nextInt" "()I" => kotlin_random_unbounded;
    ["Lkotlin/random/Random$Default;"] instance "nextInt" "()I" => kotlin_random_unbounded;
    ["Lkotlin/random/Random;"] instance "nextInt" ["(I)I", "(II)I"] => kotlin_random_default_next_int;
    ["Lkotlin/random/Random$Default;"] instance "nextInt" ["(I)I", "(II)I"] => kotlin_random_default_next_int;
    ["Lkotlin/jvm/internal/DefaultConstructorMarker;"] instance "<init>" "()V" => object_noop;
    ["Lkotlin/jvm/internal/Lambda;"] instance "<init>" "(I)V" => object_noop;
    ["Lkotlin/jvm/internal/FunctionReferenceImpl;"]
        instance "<init>" "(ILjava/lang/Object;Ljava/lang/Class;Ljava/lang/String;Ljava/lang/String;I)V" => object_noop;
        instance "<init>" "(ILjava/lang/Class;Ljava/lang/String;Ljava/lang/String;I)V" => object_noop;
    ["Lkotlin/coroutines/intrinsics/IntrinsicsKt;"] static "getCOROUTINE_SUSPENDED" "()Ljava/lang/Object;" => coroutines_suspended;
};

#[cfg(test)]
mod class_reference_tests {
    use super::*;

    #[test]
    fn qualified_name_uses_kotlin_aliases_and_keeps_guest_names() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        for (descriptor, expected) in [
            ("Ljava/lang/String;", "kotlin.String"),
            ("[I", "kotlin.IntArray"),
            ("[Ljava/lang/String;", "kotlin.Array"),
            ("Ljava/util/HashSet;", "java.util.HashSet"),
        ] {
            let class = vm.ensure_class_by_desc(descriptor).unwrap();
            let java_class = vm.class_obj(class).unwrap();
            let reference = kotlin_class_reference(&mut vm, &[java_class]).unwrap();
            let name = kotlin_class_qualified_name(&mut vm, &[reference]).unwrap();
            assert_eq!(jstr(&mut vm, name).unwrap(), expected);
        }
    }
}

#[test]
fn kotlin_thread_default_mask_starts_once_and_deferred_start_keeps_block() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    const BLOCK: &str = "Ltest/KotlinThreadBlock;";
    vm.define_host_class(BLOCK).unwrap();
    vm.register_native(ne!(
        BLOCK,
        "invoke",
        "()Ljava/lang/Object;",
        true,
        |vm, a| {
            if let Some(Native::List(values)) = payload_mut(vm, a[0]) {
                values.push(JValue::Int(1));
            }
            Ok(JValue::Null)
        }
    ))
    .unwrap();
    let block = alloc(&mut vm, BLOCK, Native::List(vec![])).unwrap();
    let mut args = [
        JValue::Int(0),
        JValue::Int(0),
        JValue::Null,
        JValue::Null,
        JValue::Int(0),
        block,
        JValue::Int(31),
        JValue::Null,
    ];
    threads_kt_thread_default(&mut vm, &args).unwrap();
    args[6] = JValue::Int(30);
    let thread = threads_kt_thread_default(&mut vm, &args).unwrap();
    assert!(matches!(payload(&vm, block), Some(Native::List(values)) if values.len()==1));
    vm.invoke_virtual_args(thread, "start", "()V", vec![])
        .unwrap();
    assert!(matches!(payload(&vm, block), Some(Native::List(values)) if values.len()==2));
}
