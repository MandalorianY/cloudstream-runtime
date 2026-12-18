//! Guest array and byte-buffer ownership, accounting and copies.

use super::*;

/// Both callers validate their own ranges before borrowing the two arrays.
/// Kotlin clamps copies; System.arraycopy rejects out-of-range arguments.
pub(super) fn copy_array_region(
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

/// Borrow only the unread suffix without consuming the caller's cursor.
#[cfg(any(feature = "okhttp", feature = "proto"))]
pub(super) fn unread_bytes(vm: &Vm, source: JValue) -> Option<&[u8]> {
    match payload(vm, source)? {
        Native::OkioBuf { bytes, pos } | Native::ByteArrayInputStream { bytes, pos } => {
            bytes.get(*pos..)
        }
        _ => None,
    }
}

/// An owned view of a shared host buffer. Keep the underlying allocation alive
/// across guest allocations; readers advance independently of the snapshot.
pub(super) struct ByteWindow {
    bytes: std::rc::Rc<Vec<u8>>,
    pub(super) range: std::ops::Range<usize>,
}

impl ByteWindow {
    #[cfg(any(feature = "okhttp", feature = "serialization"))]
    pub(super) fn remaining(bytes: &std::rc::Rc<Vec<u8>>, start: usize) -> Self {
        Self {
            bytes: bytes.clone(),
            range: start..bytes.len(),
        }
    }

    pub(super) fn read_byte(bytes: &[u8], pos: &mut usize) -> Option<u8> {
        let byte = *bytes.get(*pos)?;
        *pos += 1;
        Some(byte)
    }

    pub(super) fn take(bytes: &std::rc::Rc<Vec<u8>>, pos: &mut usize, count: usize) -> Self {
        let start = *pos;
        *pos = start.saturating_add(count).min(bytes.len());
        Self {
            bytes: bytes.clone(),
            range: start..*pos,
        }
    }

    pub(super) fn slice(&self) -> &[u8] {
        &self.bytes[self.range.clone()]
    }

    pub(super) fn guest_array(self, vm: &mut Vm) -> R {
        alloc_arr(vm, "B", self.range.len(), || {
            ArrayData::Byte(self.slice().iter().map(|&b| b as i8).collect())
        })
    }
}

pub(super) fn byte_input(vm: &mut Vm, bytes: std::rc::Rc<Vec<u8>>) -> R {
    alloc(
        vm,
        "Ljava/io/ByteArrayInputStream;",
        Native::ByteArrayInputStream { bytes, pos: 0 },
    )
}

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
        Some(Native::GzipOutputStream {
            bytes,
            finished,
            closed,
            ..
        }) => {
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
