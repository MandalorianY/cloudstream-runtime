//! Native method implementations for the shim (host-provided) classes.
//!
//! Each class is registered by its own table (see `java/`, `kotlin.rs`,
//! `injekt.rs`, and the feature-gated `okhttp.rs`, `jsoup.rs`,
//! `android.rs`); `native_tables()` flattens them for
//! `register` and for shim class method dispatch, and `register` installs
//! the functions into `Vm::natives` keyed by (interned class, name, sig).

pub(crate) use std::cmp::Ordering;
pub(crate) use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};
pub(crate) use std::time::{SystemTime, UNIX_EPOCH};

pub(crate) use fancy_regex::Regex;

pub(crate) use crate::dex::insn::InvokeKind;
pub(crate) use crate::vm::error::JvmError;
pub(crate) use crate::vm::object::{
    ArrayData, ClassOrPrim, HexFormatState, IterKind, MatcherState, Native,
};
#[cfg(feature = "serialization")]
pub(crate) use crate::vm::object::{JsonVal, PrimitiveSerializerKind};
#[cfg(feature = "android")]
pub(crate) use crate::vm::object::{PreferenceEdit, PreferenceValue};
pub(crate) use crate::vm::value::JValue;
pub use crate::vm::{NatErr, NativeEntry, NativeFn, Target, Vm};

pub(crate) type R = Result<JValue, NatErr>;

#[cfg(test)]
use test_support::with_vm;

fn return_void(_: &mut Vm, _: &[JValue]) -> R {
    Ok(JValue::Null)
}

fn return_first(_: &mut Vm, args: &[JValue]) -> R {
    Ok(args[0])
}

fn return_int<const VALUE: i32>(_: &mut Vm, _: &[JValue]) -> R {
    Ok(JValue::Int(VALUE))
}

// table plumbing
// ---------------------------------------------------------------------------
// Only use for bridges whose borrowed guest handles obey Vm::with_native_roots.
macro_rules! rooted_native {
    ($f:path) => {
        |vm, args| vm.with_native_roots(args, $f)
    };
}
// Bind a borrowed payload or raise the guest NullPointerException. A
// statement macro keeps the borrow in the caller, including mutable patterns;
// it never clones a collection or evaluates the receiver twice.
macro_rules! require_payload {
    // Scope the pattern bindings to the projection (e.g. copy a field before
    // re-borrowing the VM for allocation or a guest callback).
    ($vm:ident, $receiver:expr => $pattern:pat => $value:expr) => {{
        require_payload!($vm, $receiver => $pattern);
        $value
    }};
    (mut $vm:ident, $receiver:expr => $pattern:pat) => {
        let Some($pattern) = payload_mut($vm, $receiver) else {
            return Err(npe($vm));
        };
    };
    ($vm:ident, $receiver:expr => $pattern:pat) => {
        let Some($pattern) = payload($vm, $receiver) else {
            return Err(npe($vm));
        };
    };
}

/// Bind a pure, read-only payload projection without a standalone adapter.
/// The projection must produce a guest value; allocating getters stay explicit.
macro_rules! getter {
    ($variant:ident $fields:tt => $value:expr) => {
        |vm, args| {
            require_payload!(vm, args[0] => Native::$variant $fields);
            Ok($value)
        }
    };
}

/// Enum constants are materialized per VM, never cached as global guest handles.
macro_rules! lazy_enum {
    ($class:literal, $message:literal, $($factory:ident => $name:literal = $ordinal:literal;)+) => {
        $(pub(crate) fn $factory(vm: &mut Vm) -> JValue {
            alloc(vm, $class, Native::Enum { name: $name.into(), ordinal: $ordinal })
                .expect($message)
        })+
    };
}

// Validate the receiver before evaluating the constructor expression: it
// may borrow the VM or raise its own guest exception.
macro_rules! initialize_receiver {
    ($vm:ident, $args:ident, $value:expr) => {{
        let id = receiver_id($vm, $args)?;
        $vm.arena.objects[id as usize].native = Some($value);
        Ok(JValue::Null)
    }};
}

fn receiver_id(vm: &mut Vm, args: &[JValue]) -> Result<u32, NatErr> {
    match args.first() {
        Some(JValue::Obj(id)) => Ok(*id),
        _ => Err(npe(vm)),
    }
}

// Pure handlers borrow their inputs. Finish reading before allocating a
// guest result; callbacks and mutable receivers still use explicit handlers.
trait NativeReturn {
    fn into_guest(self, vm: &mut Vm) -> R;
}

impl<T: Operand> NativeReturn for T {
    fn into_guest(self, _: &mut Vm) -> R {
        Ok(self.register())
    }
}

impl NativeReturn for String {
    fn into_guest(self, vm: &mut Vm) -> R {
        Ok(vm.alloc_owned_string(self))
    }
}

struct Boxed<T>(T);

impl<T: GuestPrimitive> NativeReturn for Boxed<T> {
    fn into_guest(self, vm: &mut Vm) -> R {
        box_value(vm, self.0)
    }
}

impl<T: GuestPrimitive> NativeReturn for Option<Boxed<T>> {
    fn into_guest(self, vm: &mut Vm) -> R {
        self.map_or(Ok(JValue::Null), |value| value.into_guest(vm))
    }
}

// Slot zero is the receiver on instance bindings. Read just the declared
// prefix: some overloads deliberately ignore trailing parameters. Keep strict
// String, CharSequence and Boolean conversions distinct from numeric casts.
macro_rules! typed {
    (@read $vm:ident, $v:ident, str) => {
        match peek_str($vm, $v) { Some(s) => s, None => return Err(npe($vm)) }
    };
    (@read $vm:ident, $v:ident, seq) => {
        match peek_charseq($vm, $v) { Some(s) => s, None => return Err(npe($vm)) }
    };
    (@read $vm:ident, $v:ident, raw_int) => { $v.as_int() };
    (@read $vm:ident, $v:ident, bool) => { $crate::vm::native::bool_of($vm, $v) };
    (@read $vm:ident, $v:ident, $ty:ident) => { <$ty as Operand>::read($vm, $v) };
    (|$($arg:ident: $ty:ident),+| $body:expr) => {
        |vm: &mut Vm, args: &[JValue]| {
            let mut slots = args.iter().copied();
            $(
                let Some(slot) = slots.next() else {
                    return Err(iae(vm, "missing native argument"));
                };
                let $arg = typed!(@read vm, slot, $ty);
            )+
            let result = $body;
            NativeReturn::into_guest(result, vm)
        }
    };
}

#[cfg(test)]
mod test_support;

macro_rules! ne {
    ($class:expr, $name:expr, $sig:expr, $instance:expr, $f:expr) => {
        NativeEntry {
            class: $class,
            name: $name,
            sig: $sig,
            instance: $instance,
            f: $f,
        }
    };
}

// ---------------------------------------------------------------------------
// table plumbing
// ---------------------------------------------------------------------------

// Compile families and overloaded methods into the existing flat registry.
// No runtime builders, allocation or lookup indirection. Keep declaration order:
// some class tables deliberately override earlier signatures.
const fn binding_count(groups: &[&[NativeEntry]]) -> usize {
    let (mut count, mut i) = (0, 0);
    while i < groups.len() {
        count += groups[i].len();
        i += 1;
    }
    count
}

const fn compile_bindings<const N: usize>(groups: &[&[NativeEntry]]) -> [NativeEntry; N] {
    let mut entries = [groups[0][0]; N];
    let (mut i, mut offset) = (0, 0);
    while i < groups.len() {
        let mut j = 0;
        while j < groups[i].len() {
            entries[offset] = groups[i][j];
            offset += 1;
            j += 1;
        }
        i += 1;
    }
    entries
}

// Each [descriptor] starts a run of methods. The same compiler handles
// single methods, overloads, properties and reusable families in source order.
macro_rules! binding_table {
    (@instance instance) => { true };
    (@instance static) => { false };
    (@part $class:expr, property $setter:literal ($getter:literal, $ty:literal, $field:ident $([$index:literal])? $(, |$owner:ident| $after:block)?) => $state:expr) => {
        &[
            ne!($class, $setter, concat!("(", $ty, ")V"), true, |vm, args| {
                let state = $state(vm, args[0])?;
                state.$field $([$index])?.write_register(args[1]);
                $(let $owner = state; $after)?
                Ok(JValue::Null)
            }),
            ne!($class, $getter, concat!("()", $ty), true, |vm, args| {
                Ok($state(vm, args[0])?.$field $([$index])?.read_register())
            }),
        ]
    };
    (@part $class:expr, family $family:ident ($($args:tt)*)) => {
        $family!($class, $($args)*)
    };
    (@part $class:expr, family $family:ident ($($args:tt)*) => $factory:expr) => {
        $family!($class, $factory, $($args)*)
    };
    (@part $class:expr, $kind:ident $name:literal [$($sig:literal),+ $(,)?] => $handler:expr) => {
        &[$(ne!($class, $name, $sig, binding_table!(@instance $kind), $handler)),+]
    };
    (@part $class:expr, $kind:ident $name:literal $sig:tt => $handler:expr) => {
        &[ne!($class, $name, $sig, binding_table!(@instance $kind), $handler)]
    };
    ($([$class:expr]
        $($(#[$attr:meta])* $kind:ident $name:tt $sig:tt $(=> $handler:expr)?;)+
    )+) => {{
        const PARTS: &[&[NativeEntry]] = &[$($(
            $(#[$attr])*
            binding_table!(@part $class, $kind $name $sig $(=> $handler)?),
        )+)+];
        const LEN: usize = $crate::vm::native::binding_count(PARTS);
        const ENTRIES: [NativeEntry; LEN] = $crate::vm::native::compile_bindings(PARTS);
        &ENTRIES
    }};
}

/// The four standard `<init>` overloads shared by every throwable shim class.
/// Generated as a whole-array macro expansion because array literals cannot
/// spread a single macro invocation across multiple elements.
macro_rules! throwable_ctors_table {
    ($($class:expr),* $(,)?) => {
        &[
            $(
                ne!($class, "<init>", "()V", true, tinit0),
                ne!($class, "<init>", "(Ljava/lang/String;)V", true, tinit_str),
                ne!(
                    $class,
                    "<init>",
                    "(Ljava/lang/String;Ljava/lang/Throwable;)V",
                    true,
                    tinit_str_cause
                ),
                ne!($class, "<init>", "(Ljava/lang/Throwable;)V", true, tinit_cause),
            )*
        ]
    };
}

/// The four standard `<init>` overloads shared by every throwable shim class.
pub const THROWABLE_CTORS: &[NativeEntry] = throwable_ctors_table![
    "Ljava/lang/Throwable;",
    "Ljava/lang/Exception;",
    "Ljava/lang/RuntimeException;",
    "Ljava/lang/Error;",
    "Ljava/lang/LinkageError;",
    "Ljava/lang/UnsatisfiedLinkError;",
    "Ljava/lang/IncompatibleClassChangeError;",
    "Ljava/lang/AssertionError;",
    "Ljava/lang/StackOverflowError;",
    "Ljava/lang/OutOfMemoryError;",
    "Ljava/lang/NullPointerException;",
    "Ljava/lang/ArithmeticException;",
    "Ljava/lang/IllegalArgumentException;",
    "Ljava/lang/IllegalStateException;",
    "Ljava/util/concurrent/CancellationException;",
    "Ljava/lang/NumberFormatException;",
    "Ljava/lang/UnsupportedOperationException;",
    "Ljava/lang/IndexOutOfBoundsException;",
    "Ljava/lang/ArrayIndexOutOfBoundsException;",
    "Ljava/lang/StringIndexOutOfBoundsException;",
    "Ljava/lang/ClassCastException;",
    "Ljava/lang/NegativeArraySizeException;",
    "Ljava/util/NoSuchElementException;",
    "Ljava/lang/NoSuchMethodError;",
    "Ljava/lang/NoClassDefFoundError;",
    "Ljava/lang/ClassNotFoundException;",
    "Ljava/lang/IllegalAccessException;",
    "Ljava/io/IOException;",
    "Ljava/io/CharConversionException;",
    "Ljava/util/ConcurrentModificationException;",
    "Ljava/util/concurrent/TimeoutException;",
    "Ljava/net/MalformedURLException;",
    "Ljava/lang/InterruptedException;",
    "Ljava/lang/SecurityException;",
    "Lorg/json/JSONException;",
];

#[cfg(feature = "android")]
pub(crate) mod android;
#[cfg(feature = "android")]
mod androidx;
pub mod http;
mod injekt;
mod java;
pub(crate) use java::{lazy_biginteger, run_started_thread};
mod http_cookie;
mod json;
pub(crate) use json::lazy_json_null;
#[cfg(feature = "jsoup")]
pub(crate) mod jsoup;
pub(crate) mod kotlin;
pub(super) mod kotlinx;
#[cfg(feature = "okhttp")]
pub(crate) mod okhttp;
#[cfg(feature = "okhttp")]
mod okio;
#[cfg(any(feature = "android", feature = "okhttp"))]
pub(crate) mod private_files;
#[cfg(feature = "proto")]
pub(crate) mod proto;
#[cfg(feature = "quickjs")]
mod quickjs;
#[cfg(feature = "quickjs")]
pub(crate) mod rhino;
#[cfg(feature = "rx")]
mod rx;
#[cfg(feature = "serialization")]
pub(crate) mod serialization;

#[cfg(feature = "okhttp")]
pub(crate) use self::okhttp::*;
#[cfg(feature = "okhttp")]
pub(crate) use self::okio::*;
#[cfg(feature = "serialization")]
pub(crate) use self::serialization::*;
pub(crate) use self::{java::*, kotlin::*};

// ---------------------------------------------------------------------------
// HTTP bridge helpers (okhttp request objects -> plain data)
// ---------------------------------------------------------------------------

#[cfg(feature = "okhttp")]
pub(crate) fn request_body_bytes(vm: &Vm, body: &Option<JValue>) -> Option<Vec<u8>> {
    let Some(JValue::Obj(id)) = body.as_ref() else {
        return None;
    };
    let o = vm.arena.get(*id)?;
    match o.native.as_ref()? {
        Native::FormBody(fields) => Some(
            fields
                .iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect::<Vec<_>>()
                .join("&")
                .into_bytes(),
        ),
        Native::Str(s) => Some(s.as_bytes().to_vec()),
        Native::RespBody(body) => body.bytes().map(|bytes| bytes.to_vec()),
        Native::RequestBody { data, .. } => Some(data.clone()),
        _ => None,
    }
}

#[cfg(feature = "okhttp")]
pub(crate) type RequestParts = (String, String, Vec<(String, String)>, Option<JValue>);

#[cfg(feature = "okhttp")]
pub(crate) fn request_parts(vm: &mut Vm, v: JValue) -> Result<RequestParts, NatErr> {
    let v = match payload(vm, v) {
        Some(Native::Call { request, .. }) => *request,
        _ => v,
    };
    let Some(Native::Request {
        url,
        method,
        headers,
        body,
    }) = payload(vm, v)
    else {
        return Err(npe(vm));
    };
    Ok((url.clone(), method.clone(), headers.clone(), *body))
}

// ---------------------------------------------------------------------------
pub fn register(vm: &mut Vm) {
    for e in native_tables().into_iter().flatten() {
        let key = (vm.intern(e.class), vm.intern(e.name), vm.intern(e.sig));
        vm.natives.insert(key, e.f);
    }
}

/// Built-in definitions are immutable and can be indexed once for every guest.
pub(crate) fn entries_for_class(descriptor: &str) -> &'static [&'static NativeEntry] {
    type ClassIndex = std::collections::HashMap<&'static str, Vec<&'static NativeEntry>>;
    static BY_CLASS: std::sync::OnceLock<ClassIndex> = std::sync::OnceLock::new();
    BY_CLASS
        .get_or_init(|| {
            let mut classes = ClassIndex::new();
            for entry in native_tables().into_iter().flatten() {
                classes.entry(entry.class).or_default().push(entry);
            }
            classes
        })
        .get(descriptor)
        .map_or(&[], Vec::as_slice)
}

/// Every native table in the crate, flattened into per-class tables, for
/// `register` and for shim class method dispatch in `Vm::load_shim_class`.
pub(crate) fn native_tables() -> Vec<&'static [NativeEntry]> {
    let mut out: Vec<&'static [NativeEntry]> = Vec::new();
    java::java_tables(&mut out);
    out.push(kotlin::KOTLIN_TABLE);
    out.push(kotlin::ENCODING_TABLE);
    out.push(kotlin::COLLECTIONS_TABLE);
    out.push(kotlin::SEQUENCES_TABLE);
    out.push(kotlin::RANGES_TABLE);
    out.push(kotlin::TUPLES_TABLE);
    out.push(kotlin::UNSIGNED_TABLE);
    out.push(kotlin::TIME_TABLE);
    out.push(kotlin::MONOTONIC_TABLE);
    out.push(kotlin::INTRINSICS_TABLE);
    out.push(kotlin::JVM_TABLE);
    out.push(kotlin::IO_TABLE);
    out.push(kotlin::LAZY_TABLE);
    out.push(kotlin::RESULT_TABLE);
    out.push(kotlin::SUPPORT_TABLE);
    out.push(json::JSON_TABLE);
    #[cfg(feature = "quickjs")]
    out.push(quickjs::QUICKJS_TABLE);
    out.push(kotlinx::coroutines::TABLE);
    out.push(kotlinx::channels::TABLE);
    out.push(kotlinx::state_flow::TABLE);
    out.push(kotlinx::shared_flow::TABLE);
    out.push(injekt::INJEKT_TABLE);
    #[cfg(feature = "okhttp")]
    out.push(okhttp::OKHTTP_TABLE);
    #[cfg(feature = "okhttp")]
    out.push(okhttp::MULTIPART_TABLE);
    #[cfg(feature = "okhttp")]
    out.push(okio::OKIO_TABLE);
    #[cfg(feature = "jsoup")]
    out.push(jsoup::JSOUP_TABLE);
    #[cfg(feature = "android")]
    out.push(android::ANDROID_TABLE);
    #[cfg(feature = "android")]
    out.push(android::bundle::TABLE);
    #[cfg(feature = "android")]
    out.push(android::styled_text::FIXED_TABLE);
    #[cfg(feature = "android")]
    out.push(android::styled_text::BUILDER_TABLE);
    #[cfg(feature = "android")]
    out.push(android::view_models::TABLE);
    #[cfg(feature = "android")]
    out.push(android::styled_text::TABLE);
    #[cfg(feature = "android")]
    out.push(android::clipboard::TABLE);
    #[cfg(feature = "android")]
    out.push(android::animation::TABLE);
    #[cfg(feature = "android")]
    out.push(android::widget_state::TABLE);
    #[cfg(feature = "android")]
    out.push(android::environment::TABLE);
    #[cfg(feature = "android")]
    out.push(android::ui::TABLE);
    #[cfg(feature = "android")]
    out.push(android::graphics::GRAPHICS_TABLE);
    #[cfg(feature = "android")]
    out.push(android::graphics::raster::TABLE);
    #[cfg(all(feature = "android", vm_graphics))]
    out.push(android::graphics::raster::apple::TABLE);
    #[cfg(feature = "android")]
    out.push(androidx::preference::TABLE);
    #[cfg(feature = "android")]
    out.push(androidx::WEBKIT_TABLE);
    #[cfg(feature = "android")]
    out.push(androidx::MEDIA3_TABLE);
    #[cfg(feature = "serialization")]
    out.push(serialization::SERIALIZATION_TABLE);
    #[cfg(feature = "proto")]
    out.push(proto::PROTO_TABLE);
    #[cfg(feature = "rx")]
    out.push(rx::RX_TABLE);
    out.push(THROWABLE_CTORS);
    out
}

// ---------------------------------------------------------------------------
// small helpers
// ---------------------------------------------------------------------------
pub(crate) fn nat_fatal(e: JvmError) -> NatErr {
    match e {
        JvmError::Uncaught(t) => NatErr::Throw(t),
        e => NatErr::Fatal(e),
    }
}

/// Enforces a sandbox capability for a Java-facing native. Public host
/// natives use `Vm::check_permission` and receive a VM resolution error;
/// guest Java APIs must observe the JVM-compatible SecurityException.
pub(crate) fn check_native_permission(
    vm: &mut Vm,
    permission: &crate::permission::Permission,
) -> Result<(), NatErr> {
    if vm.has_permission(permission) {
        Ok(())
    } else {
        Err(NatErr::Throw(vm.throwable_of(
            "Ljava/lang/SecurityException;",
            format!("permission denied: {permission:?}"),
        )))
    }
}

#[track_caller]
pub(crate) fn npe(vm: &mut Vm) -> NatErr {
    if std::env::var("DEXVM_NATIVE_ERRORS").is_ok() {
        eprintln!(
            "Native null/type error at {}; recent methods: {:?}",
            std::panic::Location::caller(),
            vm.recent_methods()
        );
    }
    if std::env::var("DEXVM_TRACE").is_ok() {
        eprintln!("NPE@native");
    }
    NatErr::Throw(vm.err_npe())
}
pub(crate) fn iae(vm: &mut Vm, m: impl Into<String>) -> NatErr {
    NatErr::Throw(vm.err_iae(m))
}
pub(crate) fn uoe(vm: &mut Vm, m: impl Into<String>) -> NatErr {
    NatErr::Throw(vm.err_uoe(m))
}
pub(crate) fn nfe(vm: &mut Vm, m: impl Into<String>) -> NatErr {
    NatErr::Throw(vm.err_nfe(m))
}
#[cfg(any(feature = "android", feature = "okhttp"))]
pub(crate) fn fnf(vm: &mut Vm, m: impl Into<String>) -> NatErr {
    NatErr::Throw(vm.err_fnf(m))
}
pub(crate) fn ioe(vm: &mut Vm, m: impl Into<String>) -> NatErr {
    NatErr::Throw(vm.err_ioe(m))
}
pub(crate) fn aioobe(vm: &mut Vm, idx: i32, len: i32) -> NatErr {
    NatErr::Throw(vm.err_aioobe(idx, len))
}
pub(crate) fn ioobe(vm: &mut Vm, idx: i32) -> NatErr {
    NatErr::Throw(vm.err_ioobe(idx))
}
pub(crate) fn sioobe(vm: &mut Vm, m: impl Into<String>) -> NatErr {
    NatErr::Throw(vm.err_sioobe(m))
}
pub(crate) fn cce(vm: &mut Vm, m: impl Into<String>) -> NatErr {
    NatErr::Throw(vm.err_cce(m))
}
fn guest_exception(vm: &mut Vm, class: &str, message: impl Into<String>) -> NatErr {
    NatErr::Throw(vm.throwable_of(class, message))
}

pub(crate) fn no_such_elem(vm: &mut Vm) -> NatErr {
    guest_exception(vm, "Ljava/util/NoSuchElementException;", "No value present")
}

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

/// Both callers validate their own ranges before borrowing the two arrays.
/// Kotlin clamps copies; System.arraycopy rejects out-of-range arguments.
fn copy_array_region(
    vm: &mut Vm,
    source: JValue,
    start: usize,
    destination: JValue,
    offset: usize,
    len: usize,
) -> Result<(), NatErr> {
    if len == 0 {
        return Ok(());
    }
    let (Some(Native::Array(src)), dst) = payload_mut_two(vm, source, destination) else {
        return Err(npe(vm));
    };
    // A self-copy has only one mutable borrow. copy_within handles overlap
    // in both directions without allocating a temporary guest-sized buffer.
    macro_rules! copy_matching {
        ($($kind:ident),+) => {
            match (src, dst) {
                $((ArrayData::$kind(a), None) if source == destination => {
                    a.copy_within(start..start + len, offset);
                    return Ok(());
                }
                (ArrayData::$kind(a), Some(Native::Array(ArrayData::$kind(b)))) => {
                    b[offset..offset + len].copy_from_slice(&a[start..start + len]);
                    return Ok(());
                })+
                (a, Some(Native::Array(b))) => (a, b),
                _ => return Err(npe(vm)),
            }
        };
    }
    let (src, dst) = copy_matching!(Byte, Char, Short, Int, Long, Float, Double, Bool, Obj);
    // Keep the bridge's cross-type conversions and partial-copy semantics.
    for i in 0..len {
        let value = match (&*dst, src.get(start + i)) {
            (ArrayData::Obj(_), v) => v,
            (ArrayData::Long(_), JValue::Int(v)) => JValue::Long(i64::from(v)),
            (ArrayData::Int(_), JValue::Long(v)) => JValue::Int(v as i32),
            (ArrayData::Float(_), JValue::Long(v)) => JValue::Float(v as f32),
            (_, v @ JValue::Int(_))
            | (ArrayData::Long(_), v @ JValue::Long(_))
            | (ArrayData::Float(_), v @ JValue::Float(_))
            | (
                ArrayData::Double(_),
                v @ (JValue::Float(_) | JValue::Double(_) | JValue::Long(_)),
            ) => v,
            _ => return Err(iae(vm, "arraycopy: type mismatch")),
        };
        dst.set(offset + i, value);
    }
    Ok(())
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
            | "Ljava/util/concurrent/LinkedBlockingQueue;" => Some(Native::BlockingQueue {
                items: Default::default(),
                capacity: usize::MAX,
            }),
            "Ljava/util/PriorityQueue;" => Some(Native::PriorityQueue {
                comparator: JValue::Null,
                items: Vec::new(),
            }),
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
            "Landroid/os/Bundle;" => Some(Native::Map(Vec::new())),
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

/// Check the guest array budget before converting the owned host buffer.
pub(crate) fn byte_array(vm: &mut Vm, bytes: Vec<u8>) -> R {
    alloc_arr(vm, "B", bytes.len(), move || {
        ArrayData::Byte(bytes.into_iter().map(|byte| byte as i8).collect())
    })
}

/// Owned bytes of a `[B`-array JValue payload.
pub(crate) fn bytes_of(vm: &Vm, v: JValue) -> Option<Vec<u8>> {
    match payload(vm, v) {
        Some(Native::Array(ArrayData::Byte(bs))) => Some(bs.iter().map(|&b| b as u8).collect()),
        _ => None,
    }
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

fn peek_charseq(vm: &Vm, v: JValue) -> Option<&str> {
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

/// Borrow only the unread suffix without consuming the caller's cursor.
#[cfg(any(feature = "okhttp", feature = "proto"))]
fn unread_bytes(vm: &Vm, source: JValue) -> Option<&[u8]> {
    match payload(vm, source)? {
        Native::OkioBuf { bytes, pos } | Native::ByteArrayInputStream { bytes, pos } => {
            bytes.get(*pos..)
        }
        _ => None,
    }
}

/// An owned view of a shared host buffer. Keep the underlying allocation alive
/// across guest allocations; readers advance independently of the snapshot.
struct ByteWindow {
    bytes: std::rc::Rc<Vec<u8>>,
    range: std::ops::Range<usize>,
}

impl ByteWindow {
    #[cfg(any(feature = "okhttp", feature = "serialization"))]
    fn remaining(bytes: &std::rc::Rc<Vec<u8>>, start: usize) -> Self {
        Self {
            bytes: bytes.clone(),
            range: start..bytes.len(),
        }
    }

    fn read_byte(bytes: &[u8], pos: &mut usize) -> Option<u8> {
        let byte = *bytes.get(*pos)?;
        *pos += 1;
        Some(byte)
    }

    fn take(bytes: &std::rc::Rc<Vec<u8>>, pos: &mut usize, count: usize) -> Self {
        let start = *pos;
        *pos = start.saturating_add(count).min(bytes.len());
        Self {
            bytes: bytes.clone(),
            range: start..*pos,
        }
    }

    fn slice(&self) -> &[u8] {
        &self.bytes[self.range.clone()]
    }

    fn guest_array(self, vm: &mut Vm) -> R {
        alloc_arr(vm, "B", self.range.len(), || {
            ArrayData::Byte(self.slice().iter().map(|&b| b as i8).collect())
        })
    }
}

fn byte_input(vm: &mut Vm, bytes: std::rc::Rc<Vec<u8>>) -> R {
    alloc(
        vm,
        "Ljava/io/ByteArrayInputStream;",
        Native::ByteArrayInputStream { bytes, pos: 0 },
    )
}

fn opaque_object(vm: &mut Vm, class: &str) -> R {
    alloc(vm, class, Native::Opaque)
}

fn object_array(vm: &mut Vm, element: &str, items: Vec<JValue>) -> R {
    alloc_arr(vm, element, items.len(), || ArrayData::Obj(items))
}

/// Keep the wrapper descriptor and payload paired for every typed conversion.
/// Dynamic class lookups still use alloc directly.
pub(crate) trait GuestPrimitive: Sized {
    const DESC: &'static str;
    const CLASS: &'static str;
    fn payload(self) -> Native;
}

// Strict reflection and Bundle reads must not use the arithmetic coercions.
macro_rules! primitives {
    ($($ty:ty, $desc:literal, $class:literal, $variant:ident, $reg:ident;)+) => {
        $(impl GuestPrimitive for $ty {
            const CLASS: &'static str = concat!("Ljava/lang/", $class, ";");
            const DESC: &'static str = $desc;
            fn payload(self) -> Native { Native::$variant(self) }
        })+

        fn unbox_exact(vm: &Vm, desc: &str, value: JValue) -> Option<JValue> {
            match (desc, payload(vm, value)?) {
                $( (<$ty as GuestPrimitive>::DESC, Native::$variant(inner)) => Some(JValue::$reg((*inner).into())),)+
                _ => None,
            }
        }
    };
}

primitives! {
    bool, "Z", "Boolean", BoolBox, Int;
    i8, "B", "Byte", ByteBox, Int;
    i16, "S", "Short", ShortBox, Int;
    u16, "C", "Character", CharBox, Int;
    i32, "I", "Integer", IntBox, Int;
    i64, "J", "Long", LongBox, Long;
    f32, "F", "Float", FloatBox, Float;
    f64, "D", "Double", DoubleBox, Double;
}

pub(crate) fn box_value<T: GuestPrimitive>(vm: &mut Vm, value: T) -> R {
    alloc(vm, T::CLASS, value.payload())
}

// Use the VM's tolerant unboxing rules, not raw register casts.
trait Operand: GuestPrimitive + Copy + PartialOrd {
    fn read(vm: &Vm, value: JValue) -> Self;
    fn register(self) -> JValue;
}

macro_rules! operand {
    ($ty:ty, $read:ident, $variant:ident) => {
        impl Operand for $ty {
            fn read(vm: &Vm, value: JValue) -> Self {
                $read(vm, value)
            }

            fn register(self) -> JValue {
                JValue::$variant(self)
            }
        }
    };
}

impl Operand for bool {
    fn read(vm: &Vm, value: JValue) -> Self {
        int_of(vm, value) != 0
    }
    fn register(self) -> JValue {
        JValue::Int(i32::from(self))
    }
}

operand!(i32, int_of, Int);
operand!(i64, long_of, Long);
operand!(f32, float_of, Float);
operand!(f64, double_of, Double);

pub(crate) const MAX_GUEST_BYTE_BUFFER: usize = 8 * 1024 * 1024;

/// Grow native byte buffers through one checked path with a known allocation size.
pub(crate) fn append_bytes_bounded(vm: &mut Vm, target: JValue, chunk: &[u8]) -> R {
    vm.execution.check().map_err(nat_fatal)?;
    if let Some(Native::LimitedOutputStream { bytes, limit }) = payload(vm, target) {
        if bytes.len().saturating_add(chunk.len()) > *limit {
            return Err(ioe(vm, "guest response exceeds output limit"));
        }
    }
    let (length, capacity, shared) = match payload(vm, target) {
        Some(Native::OkioBuf { bytes, .. }) => (
            bytes.len(),
            bytes.capacity(),
            std::rc::Rc::strong_count(bytes) > 1,
        ),
        Some(
            Native::ByteArrayOutputStream(bytes)
            | Native::LimitedOutputStream { bytes, .. }
            | Native::MultipartBuilder { bytes, .. },
        ) => (bytes.len(), bytes.capacity(), false),
        Some(Native::GzipOutputStream { bytes, finished, closed, .. }) => {
            if *finished || *closed {
                return Err(ioe(vm, "gzip stream is finished or closed"));
            }
            (bytes.len(), bytes.capacity(), false)
        }
        Some(Native::OkioSink { bytes, closed, .. }) => {
            if *closed {
                return Err(ioe(vm, "closed"));
            }
            (bytes.len(), bytes.capacity(), false)
        }
        _ => return Err(npe(vm)),
    };
    let Some(required) = length
        .checked_add(chunk.len())
        .filter(|&size| size <= MAX_GUEST_BYTE_BUFFER)
    else {
        return Err(nat_fatal(JvmError::Fatal(
            "guest byte buffer allocation limit exceeded".into(),
        )));
    };
    if chunk.is_empty() {
        return Ok(JValue::Null);
    }
    let capacity = if shared {
        // Copy straight into the final buffer instead of cloning and then growing it.
        vm.execution
            .check_exact_allocation(required)
            .map_err(nat_fatal)?;
        required
    } else if required > capacity {
        let preferred = capacity
            .saturating_mul(2)
            .max(required)
            .min(MAX_GUEST_BYTE_BUFFER);
        if preferred != required && vm.execution.permits_exact_allocation(preferred) {
            preferred
        } else {
            vm.execution
                .check_exact_allocation(required)
                .map_err(nat_fatal)?;
            required
        }
    } else {
        capacity
    };
    let bytes = match payload_mut(vm, target) {
        Some(Native::OkioBuf { bytes, .. }) => {
            if shared {
                let mut copy = Vec::with_capacity(capacity);
                copy.extend_from_slice(bytes);
                *bytes = std::rc::Rc::new(copy);
            }
            std::rc::Rc::make_mut(bytes)
        }
        Some(Native::OkioSink { bytes, .. })
        | Some(Native::LimitedOutputStream { bytes, .. })
        | Some(Native::MultipartBuilder { bytes, .. })
        | Some(Native::GzipOutputStream { bytes, .. })
        | Some(Native::ByteArrayOutputStream(bytes)) => bytes,
        _ => return Err(npe(vm)),
    };
    bytes.reserve_exact(capacity - length);
    bytes.extend_from_slice(chunk);
    vm.arena.update_payload_size(target.as_obj());
    Ok(JValue::Null)
}

/// Allocate a Java array with the given element descriptor. The array class
/// is looked up through the dex type table (callers' signatures reference
/// these descriptors); if absent it falls back to Object[].
pub(crate) fn alloc_arr(
    vm: &mut Vm,
    elem_desc: &str,
    len: usize,
    fill: impl FnOnce() -> ArrayData,
) -> Result<JValue, NatErr> {
    vm.execution.check().map_err(nat_fatal)?;
    vm.check_array_allocation(elem_desc, len)
        .map_err(nat_fatal)?;
    let full = format!("[{elem_desc}");
    let (class, data) = match vm.ensure_class_by_desc(&full) {
        Ok(c) => (c, fill()),
        Err(_) => (
            vm.ensure_class_by_desc("[Ljava/lang/Object;")
                .map_err(nat_fatal)?,
            fill_fallback(elem_desc, len),
        ),
    };
    Ok(JValue::Obj(vm.arena.alloc(
        class,
        Vec::new(),
        Some(Native::Array(data)),
    )))
}

pub(crate) fn fill_fallback(elem_desc: &str, len: usize) -> ArrayData {
    if matches!(elem_desc, "B" | "C" | "S" | "I" | "J" | "F" | "D" | "Z") {
        ArrayData::new(elem_desc, len)
    } else {
        ArrayData::Obj(vec![JValue::Null; len])
    }
}

pub(crate) fn alloc_empty_arr(vm: &mut Vm, elem_desc: &str) -> Result<JValue, NatErr> {
    let e = elem_desc.to_string();
    alloc_arr(vm, elem_desc, 0, move || ArrayData::new(&e, 0))
}

// unboxing with tolerant conversions
pub(crate) fn int_of(vm: &Vm, v: JValue) -> i32 {
    match v {
        JValue::Int(i) => i,
        JValue::Long(l) => l as i32,
        JValue::Float(f) => f as i32,
        JValue::Double(d) => d as i32,
        JValue::Null => 0,
        JValue::Obj(_) => match payload(vm, v) {
            Some(Native::IntBox(i)) => *i,
            Some(Native::LongBox(l)) => *l as i32,
            Some(Native::ShortBox(s)) => i32::from(*s),
            Some(Native::ByteBox(b)) => i32::from(*b),
            Some(Native::CharBox(c)) => i32::from(*c),
            Some(Native::FloatBox(f)) => *f as i32,
            Some(Native::DoubleBox(d)) => *d as i32,
            Some(Native::BoolBox(b)) => i32::from(*b),
            _ => 0,
        },
    }
}

pub(crate) fn long_of(vm: &Vm, v: JValue) -> i64 {
    match v {
        JValue::Long(l) => l,
        JValue::Int(i) => i64::from(i),
        JValue::Float(f) => f as i64,
        JValue::Double(d) => d as i64,
        JValue::Null => 0,
        JValue::Obj(_) => match payload(vm, v) {
            Some(Native::LongBox(l)) => *l,
            Some(Native::IntBox(i)) => i64::from(*i),
            Some(Native::ShortBox(s)) => i64::from(*s),
            Some(Native::ByteBox(b)) => i64::from(*b),
            Some(Native::CharBox(c)) => i64::from(*c),
            Some(Native::FloatBox(f)) => *f as i64,
            Some(Native::DoubleBox(d)) => *d as i64,
            _ => 0,
        },
    }
}

pub(crate) fn float_of(vm: &Vm, v: JValue) -> f32 {
    match v {
        JValue::Float(f) => f,
        JValue::Int(i) => i as f32,
        JValue::Long(l) => l as f32,
        JValue::Double(d) => d as f32,
        JValue::Null => 0.0,
        JValue::Obj(_) => match payload(vm, v) {
            Some(Native::FloatBox(f)) => *f,
            Some(Native::IntBox(i)) => *i as f32,
            Some(Native::LongBox(l)) => *l as f32,
            Some(Native::DoubleBox(d)) => *d as f32,
            _ => 0.0,
        },
    }
}

pub(crate) fn double_of(vm: &Vm, v: JValue) -> f64 {
    match v {
        JValue::Double(d) => d,
        JValue::Float(f) => f64::from(f),
        JValue::Int(i) => f64::from(i),
        JValue::Long(l) => l as f64,
        JValue::Null => 0.0,
        JValue::Obj(_) => match payload(vm, v) {
            Some(Native::DoubleBox(d)) => *d,
            Some(Native::FloatBox(f)) => f64::from(*f),
            Some(Native::IntBox(i)) => f64::from(*i),
            Some(Native::LongBox(l)) => *l as f64,
            _ => 0.0,
        },
    }
}

pub(crate) fn bool_of(vm: &Vm, v: JValue) -> bool {
    match v {
        JValue::Int(i) => i != 0,
        JValue::Long(l) => l != 0,
        JValue::Null => false,
        JValue::Obj(_) => match payload(vm, v) {
            Some(Native::BoolBox(b)) => *b,
            _ => false,
        },
        _ => false,
    }
}

/// Java-style string rendering (Float.toString / Double.toString rules).
fn format_float<T: std::fmt::Display + Into<f64> + Copy>(value: T) -> String {
    let number = value.into();
    if number.is_infinite() {
        return if number.is_sign_positive() {
            "Infinity"
        } else {
            "-Infinity"
        }
        .to_owned();
    }
    // Render at the original precision, not the widened f64 precision.
    let mut text = value.to_string();
    if !number.is_nan() && !text.contains(['.', 'e', 'E']) {
        text.push_str(".0");
    }
    text
}

pub(crate) fn fmt_f32(value: f32) -> String {
    format_float(value)
}

pub(crate) fn fmt_f64(value: f64) -> String {
    format_float(value)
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

fn invoke_one(vm: &mut Vm, function: JValue, value: JValue) -> R {
    inv_virt(
        vm,
        function,
        "invoke",
        "(Ljava/lang/Object;)Ljava/lang/Object;",
        &[value],
    )
}

fn invoke_two(vm: &mut Vm, function: JValue, a: JValue, b: JValue) -> R {
    inv_virt(
        vm,
        function,
        "invoke",
        "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
        &[a, b],
    )
}

fn guest_compare(vm: &mut Vm, comparator: JValue, a: JValue, b: JValue) -> R {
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

// utf16-based string helpers (Java indexes strings by code units)
pub(crate) fn u16(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}
pub(crate) fn u16str(v: &[u16]) -> String {
    String::from_utf16_lossy(v)
}
pub(crate) fn u16len(s: &str) -> usize {
    if s.is_ascii() {
        s.len()
    } else {
        s.encode_utf16().count()
    }
}
// Java exposes the magnitude of the first difference, not just its sign.
pub(crate) fn utf16_cmp(a: &str, b: &str) -> i32 {
    let mut left = a.encode_utf16();
    let mut right = b.encode_utf16();
    loop {
        match (left.next(), right.next()) {
            (None, None) => return 0,
            (None, Some(_)) => return -1 - right.count() as i32,
            (Some(_), None) => return 1 + left.count() as i32,
            (Some(x), Some(y)) if x != y => return i32::from(x) - i32::from(y),
            _ => continue,
        }
    }
}
pub(crate) fn u16_index_of(hay: &str, needle: &str, from: usize) -> Option<usize> {
    let h = u16(hay);
    let n = u16(needle);
    if n.is_empty() {
        return Some(from.min(h.len()));
    }
    let mut i = from;
    while i + n.len() <= h.len() {
        if h[i..i + n.len()] == n[..] {
            return Some(i);
        }
        i += 1;
    }
    None
}
pub(crate) fn u16_last_index_of(hay: &str, needle: &str, from: i64) -> Option<usize> {
    let h = u16(hay);
    let n = u16(needle);
    if from < 0 {
        return None;
    }
    if n.is_empty() {
        return Some((from as usize).min(h.len()));
    }
    let mut i = (from as usize).min(h.len().saturating_sub(n.len()));
    loop {
        if h[i..i + n.len()] == n[..] {
            return Some(i);
        }
        if i == 0 {
            break;
        }
        i -= 1;
    }
    None
}
pub(crate) fn char_at(s: &str, i: usize) -> Option<u16> {
    let bytes = s.as_bytes();
    let byte = *bytes.get(i)?;
    if bytes[..=i].is_ascii() {
        Some(u16::from(byte))
    } else {
        s.encode_utf16().nth(i)
    }
}

/// java.util.regex.Pattern.split semantics for the given limit.
pub(crate) fn split_java(re: &Regex, text: &str, limit: i32) -> Vec<String> {
    let matches: Vec<(usize, usize)> = re
        .find_iter(text)
        .flatten()
        .map(|m| (m.start(), m.end()))
        .collect();
    let mut parts = Vec::new();
    let mut pos = 0usize;
    let mut count = 0usize;
    let max = if limit <= 0 {
        usize::MAX
    } else {
        limit as usize
    };
    for (s, e) in &matches {
        if *s < pos {
            continue;
        }
        if count + 1 >= max {
            break;
        }
        parts.push(text[pos..*s].to_string());
        pos = *e;
        count += 1;
    }
    parts.push(text[pos..].to_string());
    if limit == 0 {
        while parts.last().is_some_and(|p| p.is_empty()) {
            parts.pop();
        }
    }
    parts
}

const DIGITS: &[char] = &[
    '0', '1', '2', '3', '4', '5', '6', '7', '8', '9', 'a', 'b', 'c', 'd', 'e', 'f', 'g', 'h', 'i',
    'j', 'k', 'l', 'm', 'n', 'o', 'p', 'q', 'r', 's', 't', 'u', 'v', 'w', 'x', 'y', 'z',
];

pub(crate) fn int_to_string(v: i32, radix: u32) -> String {
    let radix = radix.clamp(2, 36);
    if v == 0 {
        return "0".to_string();
    }
    let neg = v < 0;
    let mut u = v.wrapping_abs() as u32;
    let mut buf = Vec::new();
    while u > 0 {
        buf.push(DIGITS[(u % radix) as usize]);
        u /= radix;
    }
    if neg {
        buf.push('-');
    }
    buf.iter().rev().collect()
}

pub(crate) fn long_to_string_help(v: i64, radix: u32) -> String {
    let radix = radix.clamp(2, 36);
    if v == 0 {
        return "0".to_string();
    }
    let neg = v < 0;
    let mut u = v.wrapping_abs() as u64;
    let mut buf = Vec::new();
    while u > 0 {
        buf.push(DIGITS[(u % u64::from(radix)) as usize]);
        u /= u64::from(radix);
    }
    if neg {
        buf.push('-');
    }
    buf.iter().rev().collect()
}

pub(crate) fn parse_int_radix(vm: &mut Vm, s: &str, radix: u32) -> Result<i32, NatErr> {
    if !(2..=36).contains(&radix) {
        return Err(nfe(vm, format!("radix {radix} out of range")));
    }
    i32::from_str_radix(s, radix).map_err(|_| nfe(vm, format!("For input string: \"{s}\"")))
}

pub(crate) fn parse_long_radix(vm: &mut Vm, s: &str, radix: u32) -> Result<i64, NatErr> {
    if !(2..=36).contains(&radix) {
        return Err(nfe(vm, format!("radix {radix} out of range")));
    }
    i64::from_str_radix(s, radix).map_err(|_| nfe(vm, format!("For input string: \"{s}\"")))
}

pub(crate) fn parse_float(vm: &mut Vm, raw: &str) -> Result<f32, NatErr> {
    let s: String = raw.chars().filter(|&c| c != '_').collect();
    let s = s.trim().to_ascii_lowercase();
    let s = if let Some(stripped) = s.strip_suffix('f') {
        stripped.to_string()
    } else {
        s
    };
    if s == "infinity" || s == "+infinity" {
        return Ok(f32::INFINITY);
    }
    if s == "-infinity" {
        return Ok(f32::NEG_INFINITY);
    }
    if s == "nan" {
        return Ok(f32::NAN);
    }
    s.parse::<f32>()
        .map_err(|_| nfe(vm, format!("For input string: \"{raw}\"")))
}

pub(crate) fn parse_double(vm: &mut Vm, raw: &str) -> Result<f64, NatErr> {
    let s: String = raw.chars().filter(|&c| c != '_').collect();
    let s = s.trim().to_ascii_lowercase();
    if s == "infinity" || s == "+infinity" {
        return Ok(f64::INFINITY);
    }
    if s == "-infinity" {
        return Ok(f64::NEG_INFINITY);
    }
    if s == "nan" {
        return Ok(f64::NAN);
    }
    s.parse::<f64>()
        .map_err(|_| nfe(vm, format!("For input string: \"{raw}\"")))
}

pub(crate) fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

static RNG: AtomicU64 = AtomicU64::new(0x9E3779B97F4A7C15);
pub(crate) fn next_random_u64() -> u64 {
    let mut cur = RNG.load(AtomicOrdering::Relaxed);
    loop {
        let next = cur
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        if RNG
            .compare_exchange_weak(cur, next, AtomicOrdering::Relaxed, AtomicOrdering::Relaxed)
            .is_ok()
        {
            return next;
        }
        cur = RNG.load(AtomicOrdering::Relaxed);
    }
}

pub(crate) fn floor_div_i(a: i32, b: i32) -> i32 {
    let q = a / b;
    let r = a % b;
    if r != 0 && ((r < 0) != (b < 0)) {
        q - 1
    } else {
        q
    }
}
pub(crate) fn floor_div_l(a: i64, b: i64) -> i64 {
    let q = a / b;
    let r = a % b;
    if r != 0 && ((r < 0) != (b < 0)) {
        q - 1
    } else {
        q
    }
}
pub(crate) fn floor_mod_i(a: i32, b: i32) -> i32 {
    a - floor_div_i(a, b) * b
}
pub(crate) fn floor_mod_l(a: i64, b: i64) -> i64 {
    a - floor_div_l(a, b) * b
}

pub(crate) fn comma_group(mut s: String) -> String {
    let neg = s.starts_with('-');
    if neg {
        s = s[1..].to_string();
    }
    let b = s.as_bytes();
    let rem = b.len() % 3;
    let mut out = String::with_capacity(b.len() + b.len() / 3);
    for (idx, &c) in b.iter().enumerate() {
        if idx > 0 && (idx - rem).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c as char);
    }
    if neg {
        out.insert(0, '-');
    }
    out
}
