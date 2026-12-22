//! Resolved classes, methods, and the shim-class registry.
//!
//! Shim classes supply the host-provided JVM surface (`java.lang.*`,
//! A shim class has no bytecode: every method resolves to a native function.

mod assignability;
mod encoded_values;
mod fields;
mod host_classes;
mod loading;
mod lookup;
mod method_resolution;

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
pub(crate) const PRIVATE_IMAGES: &str = "content://dexvm.private/images";

#[cfg(feature = "android")]
fn graphics_enum(vm: &mut crate::vm::Vm, class: &str, name: &str, ordinal: i32) -> JValue {
    let class = vm
        .ensure_class_by_desc(class)
        .expect("registered graphics enum");
    JValue::Obj(vm.alloc_with_payload(
        class,
        Some(crate::vm::object::Native::Enum {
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
                        crate::vm::object::PrimitiveSerializerKind::$kind,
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
                    "UTF_16",
                    "Ljava/nio/charset/Charset;",
                    ShimValue::Lazy(|vm| native::lazy_charset(vm, "UTF-16"))
                ),
                sdef!(
                    "UTF_16LE",
                    "Ljava/nio/charset/Charset;",
                    ShimValue::Lazy(|vm| native::lazy_charset(vm, "UTF-16LE"))
                ),
                sdef!(
                    "UTF_16BE",
                    "Ljava/nio/charset/Charset;",
                    ShimValue::Lazy(|vm| native::lazy_charset(vm, "UTF-16BE"))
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

mod android;
mod android_ui;
mod extensions;
mod foundation;
mod jvm;
mod kotlin;
mod libraries;
mod network;
mod serialization;

// The catalog is flattened at compile time in the original registration order.
const CATALOGS: &[&[ShimDef]] = &[
    jvm::CORE,
    kotlin::TEXT,
    libraries::JSOUP,
    network::HTTP,
    android::PLATFORM,
    libraries::LIFECYCLE,
    android::FRAMEWORK,
    foundation::STANDARD,
    serialization::CORE,
    kotlin::ZSTD_OKIO,
    serialization::STREAMING,
    jvm::INJEKT,
    kotlin::STDLIB,
    android_ui::WIDGETS,
    jvm::FRAME_LAYOUT,
    android::LAYOUT_MEDIA_AND_WEB,
    network::HTTP_BUILDERS,
    libraries::JSOUP_COMPAT,
    libraries::RX_CORE,
    serialization::FORMATS,
    kotlin::COROUTINES,
    jvm::JAVA_COMPAT,
    android::FILE_WALK_AND_WRITER,
    libraries::STRING_WRITER,
    android::PRINT_WRITER,
    jvm::OUTPUT_STREAM_WRITER,
    android::TEXT_WRITERS,
    extensions::COMPAT,
    libraries::RX_COMPAT,
];

const fn shim_count() -> usize {
    let mut group = 0;
    let mut count = 0;
    while group < CATALOGS.len() {
        count += CATALOGS[group].len();
        group += 1;
    }
    count
}

const fn flatten_shims() -> [ShimDef; shim_count()] {
    let mut shims = [CATALOGS[0][0]; shim_count()];
    let (mut group, mut offset) = (0, 0);
    while group < CATALOGS.len() {
        let catalog = CATALOGS[group];
        let mut i = 0;
        while i < catalog.len() {
            shims[offset] = catalog[i];
            i += 1;
            offset += 1;
        }
        group += 1;
    }
    shims
}

/// Host-provided classes not present in extension dex files.
pub static SHIM_CLASSES: &[ShimDef] = &flatten_shims();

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
