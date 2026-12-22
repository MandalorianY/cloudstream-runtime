//! Registration and indexed lookup of native method tables.

use super::*;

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
    out.push(android::values::TABLE);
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
    out.push(android::notifications::TABLE);
    #[cfg(feature = "android")]
    out.push(android::animation::TABLE);
    #[cfg(feature = "android")]
    out.push(android::view_animation::TABLE);
    #[cfg(feature = "android")]
    out.push(android::callbacks::TABLE);
    #[cfg(feature = "android")]
    out.push(android::widget_state::TABLE);
    #[cfg(feature = "android")]
    out.push(android::environment::TABLE);
    #[cfg(feature = "android")]
    out.push(android::video_codecs::TABLE);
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
