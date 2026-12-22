//! Guest allocation, payloads and object dispatch.

use super::*;

/// Immutable access to an object's native payload.
pub(crate) fn payload(vm: &Vm, v: JValue) -> Option<&Native> {
    match v {
        JValue::Obj(id) => vm.arena.get(id).and_then(|o| o.native.as_ref()),
        _ => None,
    }
}

/// Mutable access to an object's native payload.
///
/// Objects created by `new-instance` start with `native: None`; the first
/// mutable access lazily installs a class-derived default payload so `<init>`
/// natives (and later reads) work on fresh objects.
pub(crate) fn payload_mut(vm: &mut Vm, v: JValue) -> Option<&mut Native> {
    let id = match v {
        JValue::Obj(id) => id,
        _ => return None,
    };
    let has_native = vm.arena.get(id).is_some_and(|o| o.native.is_some());
    if !has_native {
        if let Some(make) = default_native_for(vm, id) {
            vm.arena.get_mut(id)?.native = Some(make);
        }
    }
    vm.arena.get_mut(id)?.native.as_mut()
}

/// Simultaneous mutable payloads for two objects (mirrors `payload_mut`
/// including its lazy default-payload install).
pub(crate) fn payload_mut_two(
    vm: &mut Vm,
    a: JValue,
    b: JValue,
) -> (Option<&mut Native>, Option<&mut Native>) {
    let mut ensure = |v: JValue| {
        let JValue::Obj(id) = v else { return };
        if !vm.arena.get(id).is_some_and(|o| o.native.is_some()) {
            if let Some(make) = default_native_for(vm, id) {
                if let Some(o) = vm.arena.get_mut(id) {
                    o.native = Some(make);
                }
            }
        }
    };
    ensure(a);
    ensure(b);
    let objs = &mut vm.arena.objects;
    let (ai, bi) = match (a, b) {
        (JValue::Obj(x), JValue::Obj(y)) => (Some(x as usize), Some(y as usize)),
        (JValue::Obj(x), _) => (Some(x as usize), None),
        (_, JValue::Obj(y)) => (None, Some(y as usize)),
        _ => (None, None),
    };
    match (ai, bi) {
        (Some(x), Some(y)) if x == y => {
            let o = &mut objs[x];
            (o.native.as_mut(), None)
        }
        (Some(x), Some(y)) => {
            let (lo, hi) = if x < y { (x, y) } else { (y, x) };
            let (l, r) = objs.pair_mut(lo, hi);
            let first = &mut l.native;
            let second = &mut r.native;
            if x < y {
                (first.as_mut(), second.as_mut())
            } else {
                (second.as_mut(), first.as_mut())
            }
        }
        (Some(x), None) => (objs[x].native.as_mut(), None),
        (None, Some(y)) => (None, objs[y].native.as_mut()),
        (None, None) => (None, None),
    }
}

/// Default payload for a freshly allocated object of a shim class.
pub(crate) fn default_native_for(vm: &mut Vm, id: u32) -> Option<Native> {
    let class_id = {
        let o = vm.arena.get(id)?;
        o.class
    };
    // Enum and Throwable defaults apply to dex subclasses as well, found by
    // walking the superclass chain (shim superclasses are already linked).
    let mut c = Some(class_id);
    while let Some(cc) = c {
        let cl = &vm.classes[cc as usize];
        match vm.str_of(cl.descriptor) {
            "Ljava/lang/Enum;" => {
                return Some(Native::Enum {
                    name: String::new(),
                    ordinal: 0,
                });
            }
            "Ljava/lang/Throwable;" => {
                return Some(Native::Throwable {
                    trace: vm.guest_trace(),
                    message: None,
                    cause: JValue::Null,
                });
            }
            _ => {}
        }
        let cdesc = vm.str_of(cl.descriptor);
        if let Some(n) = default_payload_desc(cdesc, &vm.empty_pattern) {
            return Some(n);
        }
        c = cl.superclass;
    }
    fn default_payload_desc(
        desc: &str,
        empty_pattern: &std::cell::OnceCell<std::rc::Rc<Regex>>,
    ) -> Option<Native> {
        match desc {
            "Landroid/text/SpannableString;" | "Landroid/text/SpannableStringBuilder;" => {
                Some(Native::StyledText {
                    text: String::new(),
                    spans: Vec::new(),
                })
            }
            "Landroid/text/style/ForegroundColorSpan;" => Some(Native::ForegroundColor(0)),
            "Ljava/lang/String;" => Some(Native::Str(String::new())),
            "Ljava/lang/StringBuilder;" | "Ljava/lang/StringBuffer;" => {
                Some(Native::StringBuilder(String::new()))
            }
            "Ljava/lang/Integer;" => Some(Native::IntBox(0)),
            "Ljava/lang/Long;" => Some(Native::LongBox(0)),
            "Ljava/lang/Short;" => Some(Native::ShortBox(0)),
            "Ljava/lang/Byte;" => Some(Native::ByteBox(0)),
            "Ljava/lang/Character;" => Some(Native::CharBox(0)),
            "Ljava/lang/Boolean;" => Some(Native::BoolBox(false)),
            "Ljava/lang/Float;" => Some(Native::FloatBox(0.0)),
            "Ljava/lang/Double;" => Some(Native::DoubleBox(0.0)),
            "Ljava/util/ArrayList;"
            | "Ljava/util/LinkedList;"
            | "Ljava/util/concurrent/CopyOnWriteArrayList;" => Some(Native::List(Vec::new())),
            "Lkotlinx/serialization/internal/PluginGeneratedSerialDescriptor;" => {
                Some(Native::SerialDescriptor {
                    name: String::new(),
                    elements: Vec::new(),
                    element_annotations: Vec::new(),
                })
            }
            "Lkotlinx/serialization/internal/ArrayListSerializer;" => {
                Some(Native::ArrayListSerializer {
                    child: JValue::Null,
                })
            }
            "Lkotlinx/serialization/json/internal/StreamingJsonEncoder;" => {
                Some(Native::JsonEncoder {
                    value: None,
                    elements: Vec::new(),
                })
            }
            "Ljava/util/ArrayDeque;" => Some(Native::ArrayDeque(Vec::new())),
            "Ljava/util/concurrent/ConcurrentLinkedQueue;"
            | "Ljava/util/concurrent/ArrayBlockingQueue;"
            | "Ljava/util/concurrent/SynchronousQueue;"
            | "Ljava/util/concurrent/LinkedBlockingQueue;" => Some(Native::BlockingQueue {
                items: Default::default(),
                capacity: usize::MAX,
            }),
            "Ljava/util/concurrent/PriorityBlockingQueue;" | "Ljava/util/PriorityQueue;" => {
                Some(Native::PriorityQueue {
                    comparator: JValue::Null,
                    items: Vec::new(),
                })
            }
            "Ljava/util/concurrent/atomic/AtomicReference;" => Some(Native::Lazy(JValue::Null)),
            "Lkotlin/ranges/IntRange;" => Some(Native::IntRange(0, 0)),
            "Lkotlin/ranges/IntProgression;" => Some(Native::IntProgression(0, 0, 1)),
            "Lkotlin/ranges/CharRange;" => Some(Native::CharRange(0, 0)),
            "Lkotlin/ranges/LongRange;" => Some(Native::LongRange(0, 0)),
            "Lkotlin/text/HexFormat;" | "Lkotlin/text/HexFormat$Builder;" => {
                Some(Native::HexFormat(HexFormatState {
                    uppercase: false,
                    byte_prefix: String::new(),
                    byte_separator: String::new(),
                }))
            }
            "Lokhttp3/FormBody$Builder;" => Some(Native::FormBody(Vec::new())),
            "Lokhttp3/CacheControl$Builder;" => Some(Native::CacheControlBuilder {
                max_age: 0,
                no_cache: false,
                no_store: false,
                max_stale: 0,
            }),
            "Lokhttp3/Request$Builder;" => Some(Native::RequestBuilder {
                url: String::new(),
                method: String::new(),
                headers: Vec::new(),
                body: None,
            }),
            "Landroid/os/Bundle;"
            | "Landroid/content/ContentValues;"
            | "Landroid/util/SparseArray;" => Some(Native::Map(Vec::new())),
            "Ljava/util/EnumMap;"
            | "Ljava/util/HashMap;"
            | "Ljava/util/LinkedHashMap;"
            | "Ljava/util/IdentityHashMap;" => Some(Native::Map(Vec::new())),
            "Ljava/util/WeakHashMap;" => Some(Native::WeakMap(Vec::new())),
            "Ljava/util/concurrent/ConcurrentHashMap;" => Some(Native::Map(Vec::new())),
            "Ljava/util/HashSet;"
            | "Ljava/util/TreeSet;"
            | "Ljava/util/LinkedHashSet;"
            | "Ljava/util/concurrent/CopyOnWriteArraySet;" => Some(Native::Set(Vec::new())),
            "Ljava/util/zip/Inflater;" => Some(Native::Inflater {
                input: Vec::new(),
                nowrap: false,
                output: None,
                out_pos: 0,
            }),
            "Ljava/util/regex/Pattern;" => Some(Native::Pattern {
                re: empty_pattern
                    .get_or_init(|| Regex::new("").expect("empty regex").into())
                    .clone(),
                source: String::new(),
            }),
            "Lkotlin/text/Regex;" => Some(Native::Pattern {
                re: empty_pattern
                    .get_or_init(|| Regex::new("").expect("empty regex").into())
                    .clone(),
                source: String::new(),
            }),
            "Ljava/util/regex/Matcher;" => Some(Native::Matcher(MatcherState {
                pattern: empty_pattern
                    .get_or_init(|| Regex::new("").expect("empty regex").into())
                    .clone(),
                text: String::new().into(),
                pos: 0,
                last: None,
                groups: Vec::new(),
            })),
            "Ljava/util/Random;" => Some(Native::Random(0)),
            "Ljava/util/Date;" => Some(Native::Date(0)),
            "Ljava/util/Calendar;" | "Ljava/util/GregorianCalendar;" => Some(Native::Calendar {
                millis: 0,
                lenient: true,
                first_day: 1,
                min_days: 1,
                pending: None,
            }),
            "Landroid/icu/text/SimpleDateFormat;"
            | "Ljava/text/SimpleDateFormat;"
            | "Ljava/time/format/DateTimeFormatterBuilder;" => Some(Native::DateFormatter {
                pattern: String::new(),
                zone: String::new(),
            }),
            "Ljava/text/ParsePosition;" => Some(Native::ParsePosition(0)),
            "Ljava/util/Locale;" => Some(Native::Opaque),
            "Ljava/io/PrintStream;" => Some(Native::PrintStream),
            "Ljava/io/File;" => Some(Native::File {
                path: String::new(),
            }),
            "Landroid/content/Intent;" => Some(Native::Intent {
                flags: 0,
                action: None,
                data: None,
                extras: Vec::new(),
            }),
            "Landroid/app/Activity;" => Some(Native::Activity {
                intent: JValue::Null,
                window: JValue::Null,
                content_view: JValue::Null,
                focused_view: JValue::Null,
                requested_orientation: -1,
                fragment_manager: JValue::Null,
                finished: false,
            }),
            "Ljava/lang/Thread;" => Some(Native::Thread {
                name: "Thread-0".into(),
                priority: 5,
                daemon: false,
                alive: false,
                interrupted: false,
                started: false,
                pending: false,
                kotlin_block: false,
                group: JValue::Null,
                runnable: JValue::Null,
            }),
            "Ljava/util/Map$Entry;" => Some(Native::MapEntry { map: 0, idx: 0 }),
            "Ljava/util/concurrent/locks/ReentrantLock;" => {
                Some(Native::ReentrantLock { locked: false })
            }
            "Ljava/util/concurrent/atomic/AtomicBoolean;" => Some(Native::AtomicBool(false)),
            "Ljava/util/concurrent/atomic/AtomicInteger;" => Some(Native::AtomicInt(0)),
            "Ljava/util/concurrent/atomic/AtomicLong;" => Some(Native::AtomicLong(0)),
            "Ljava/util/concurrent/CountDownLatch;" => Some(Native::CountDownLatch(0)),
            "Ljava/util/concurrent/Semaphore;" => Some(Native::Semaphore(0)),
            "Ljava/time/LocalDate;" => Some(Native::LocalDay(0)),
            "Ljava/time/ZonedDateTime;" | "Ljava/time/Instant;" => Some(Native::EpochMillis(0)),
            "Ljava/time/ZoneId;" => Some(Native::Opaque),
            "Ljava/time/format/DateTimeFormatter;" => Some(Native::DateFormatter {
                pattern: String::new(),
                zone: String::new(),
            }),
            _ => None,
        }
    }

    None
}

pub(crate) fn obj_class(vm: &Vm, id: u32) -> u32 {
    vm.arena.objects[id as usize].class
}

/// Owned copy of a java.lang.String payload.
#[track_caller]
pub(crate) fn jstr(vm: &mut Vm, v: JValue) -> Result<String, NatErr> {
    peek_str(vm, v).map(str::to_owned).ok_or_else(|| npe(vm))
}

/// Borrowed java.lang.String payload (no error helpers or allocs afterwards).
pub(crate) fn peek_str(vm: &Vm, v: JValue) -> Option<&str> {
    let n = payload(vm, v)?;
    match n {
        Native::Str(s) => Some(s),
        _ => None,
    }
}

pub(super) fn peek_charseq(vm: &Vm, v: JValue) -> Option<&str> {
    match payload(vm, v)? {
        Native::StyledText { text, .. } | Native::Str(text) | Native::StringBuilder(text) => {
            Some(text)
        }
        _ => None,
    }
}

pub(crate) fn charseq_of(vm: &mut Vm, v: JValue) -> Result<String, NatErr> {
    peek_charseq(vm, v)
        .map(str::to_owned)
        .ok_or_else(|| npe(vm))
}

pub(crate) fn new_str(vm: &mut Vm, s: &str) -> JValue {
    vm.alloc_string(s)
}

pub(crate) fn alloc(vm: &mut Vm, desc: &str, native: Native) -> Result<JValue, NatErr> {
    let class = vm.ensure_class_by_desc(desc).map_err(nat_fatal)?;
    Ok(JValue::Obj(vm.alloc_with_payload(class, Some(native))))
}

pub(super) fn opaque_object(vm: &mut Vm, class: &str) -> R {
    alloc(vm, class, Native::Opaque)
}

pub(super) fn object_array(vm: &mut Vm, element: &str, items: Vec<JValue>) -> R {
    alloc_arr(vm, element, items.len(), || ArrayData::Obj(items))
}

/// Virtual call helper for natives (extra args appended after the receiver).
pub(crate) fn inv_virt(
    vm: &mut Vm,
    recv: JValue,
    name: &str,
    sig: &str,
    extra: &[JValue],
) -> Result<JValue, NatErr> {
    vm.invoke_instance_slice(InvokeKind::Virtual, recv, name, sig, extra)
        .map_err(nat_fatal)
}

pub(super) fn invoke_one(vm: &mut Vm, function: JValue, value: JValue) -> R {
    inv_virt(
        vm,
        function,
        "invoke",
        "(Ljava/lang/Object;)Ljava/lang/Object;",
        &[value],
    )
}

pub(super) fn invoke_two(vm: &mut Vm, function: JValue, a: JValue, b: JValue) -> R {
    inv_virt(
        vm,
        function,
        "invoke",
        "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
        &[a, b],
    )
}

pub(super) fn guest_compare(vm: &mut Vm, comparator: JValue, a: JValue, b: JValue) -> R {
    inv_virt(
        vm,
        comparator,
        "compare",
        "(Ljava/lang/Object;Ljava/lang/Object;)I",
        &[a, b],
    )
}

/// `String.valueOf(x)`-ish conversion, including null and boxed values.
pub(crate) fn to_string_of(vm: &mut Vm, v: JValue) -> Result<String, NatErr> {
    match v {
        JValue::Null => Ok("null".to_string()),
        JValue::Int(i) => Ok(i.to_string()),
        JValue::Long(l) => Ok(l.to_string()),
        JValue::Float(f) => Ok(fmt_f32(f)),
        JValue::Double(d) => Ok(fmt_f64(d)),
        JValue::Obj(_) => {
            if let Some(s) = peek_str(vm, v) {
                return Ok(s.to_string());
            }
            match inv_virt(vm, v, "toString", "()Ljava/lang/String;", &[]) {
                Ok(JValue::Obj(id)) => match payload(vm, JValue::Obj(id)) {
                    Some(Native::Str(s)) => Ok(s.clone()),
                    _ => Ok("<object>".to_string()),
                },
                _ => Ok("<error>".to_string()),
            }
        }
    }
}

/// java.util.Objects.equals semantics.
pub(crate) fn java_equals(vm: &mut Vm, a: JValue, b: JValue) -> Result<bool, NatErr> {
    // DEX const-zero in an object array denotes null, not a boxed integer.
    if a.is_null_ref() || b.is_null_ref() {
        return Ok(a.is_null_ref() && b.is_null_ref());
    }
    let r = match (a, b) {
        (JValue::Null, JValue::Null) => true,
        (JValue::Null, _) | (_, JValue::Null) => false,
        (JValue::Int(x), JValue::Int(y)) => x == y,
        (JValue::Long(x), JValue::Long(y)) => x == y,
        (JValue::Float(x), JValue::Float(y)) => x.to_bits() == y.to_bits(),
        (JValue::Double(x), JValue::Double(y)) => x.to_bits() == y.to_bits(),
        (a, b) => match inv_virt(vm, a, "equals", "(Ljava/lang/Object;)Z", &[b]) {
            Ok(JValue::Int(i)) => i != 0,
            _ => false,
        },
    };
    Ok(r)
}

/// Boxed-equivalent hash (identity hash falls back to the arena id).
pub(crate) fn java_hash(vm: &mut Vm, v: JValue) -> i32 {
    match v {
        JValue::Null => 0,
        JValue::Int(i) => i,
        JValue::Long(l) => (l ^ (l >> 32)) as i32,
        JValue::Float(f) => f.to_bits() as i32,
        JValue::Double(d) => {
            let b = d.to_bits();
            (b ^ (b >> 32)) as i32
        }
        JValue::Obj(_) => match inv_virt(vm, v, "hashCode", "()I", &[]) {
            Ok(JValue::Int(i)) => i,
            _ => 0,
        },
    }
}

pub(crate) fn java_cmp(vm: &mut Vm, a: JValue, b: JValue) -> Result<Ordering, NatErr> {
    match inv_virt(vm, a, "compareTo", "(Ljava/lang/Object;)I", &[b]) {
        Ok(JValue::Int(i)) => Ok(i.cmp(&0)),
        _ => Err(npe(vm)),
    }
}
