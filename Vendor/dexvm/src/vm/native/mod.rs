//! Native method implementations for the shim (host-provided) classes.
//!
//! Each class is registered by its own table (see `java/`, `kotlin.rs`,
//! `injekt.rs`, and the feature-gated `okhttp/`, `jsoup/`,
//! `android/`); `native_tables()` flattens them for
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

impl Vm {
    /// Diagnostic hint only. Check the effective dispatch, including host
    /// overrides. Never gate linkage or invocation on function addresses.
    pub fn is_noop_native(&mut self, key: (u32, u32, u32)) -> bool {
        self.native_function(key)
            .is_some_and(|handler| std::ptr::fn_addr_eq(handler, return_void as NativeFn))
    }
}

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

mod registry;
pub(super) use registry::entries_for_class;
#[cfg(test)]
pub(super) use registry::native_tables;
pub use registry::register;
mod guest_errors;
pub(super) use guest_errors::*;
mod guest_objects;
pub(super) use guest_objects::*;
mod guest_buffers;
pub(super) use guest_buffers::*;
mod guest_numbers;
pub(super) use guest_numbers::*;
mod guest_text;
pub(super) use guest_text::*;
