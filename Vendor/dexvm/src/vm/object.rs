//! Heap objects: the object arena, native-backed objects, and arrays.

use crate::vm::value::JValue;

mod allocation;
mod arena;
mod arrays;
mod garbage_collection;
mod native_payload;
mod roots;
mod state;

#[cfg(feature = "jsoup")]
pub use super::jsoup_document::JsoupDocRef;
pub use arena::*;
pub use arrays::ArrayData;
pub(crate) use arrays::ArrayElement;
pub use native_payload::Native;
#[cfg(feature = "java")]
pub(crate) use state::CertificateEntry;
pub use state::*;

/// A heap object. `class` is a class id; `fields` holds interpreted fields by
/// resolved offset; `native` carries the Rust-side payload for shim classes.
#[derive(Clone)]
pub struct JObject {
    pub class: u32,
    pub fields: Vec<JValue>,
    pub native: Option<Native>,
}

impl std::fmt::Debug for JObject {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("JObject")
            .field("class", &self.class)
            .field("fields", &self.fields)
            .field("native", &self.native.as_ref().map(std::mem::discriminant))
            .finish()
    }
}

impl JObject {
    /// Appends every object id referenced from this object (fields plus any
    /// JValue held inside a native payload) to `out`. Used by the mark phase
    /// of [`super::Vm::gc`].
    pub(crate) fn collect_refs(&self, out: &mut Vec<u32>) {
        roots::push_all(&self.fields, out);
        if let Some(n) = &self.native {
            n.collect_refs(out);
        }
    }
}
