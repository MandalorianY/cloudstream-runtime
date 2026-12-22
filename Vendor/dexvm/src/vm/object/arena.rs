use super::*;

/// Host-selected allocation bounds. These charge guest data, not total process RSS.
#[derive(Clone, Copy, Debug)]
pub struct HeapLimits {
    pub bytes: usize,
    pub objects: usize,
}

impl Default for HeapLimits {
    fn default() -> Self {
        Self {
            bytes: 128 * 1024 * 1024,
            objects: 200_000,
        }
    }
}

/// Fixed-size chunks keep stable integer handles without copying a live heap
/// into a second, larger allocation as a long catalog grows.
#[derive(Debug, Default)]
pub struct ObjectSlots {
    chunks: Vec<Vec<JObject>>,
    len: usize,
}

impl ObjectSlots {
    const CHUNK: usize = (16 * 1024) / std::mem::size_of::<JObject>();
    pub fn len(&self) -> usize {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
    fn push(&mut self, object: JObject) {
        if self.len % Self::CHUNK == 0 {
            self.chunks.push(Vec::with_capacity(Self::CHUNK));
        }
        self.chunks[self.len / Self::CHUNK].push(object);
        self.len += 1;
    }
    pub fn get(&self, index: usize) -> Option<&JObject> {
        self.chunks
            .get(index / Self::CHUNK)?
            .get(index % Self::CHUNK)
    }
    pub fn get_mut(&mut self, index: usize) -> Option<&mut JObject> {
        self.chunks
            .get_mut(index / Self::CHUNK)?
            .get_mut(index % Self::CHUNK)
    }
    pub fn iter(&self) -> impl Iterator<Item = &JObject> {
        self.chunks.iter().flatten()
    }
    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut JObject> {
        self.chunks.iter_mut().flatten()
    }
    pub(in crate::vm) fn pair_mut(&mut self, lo: usize, hi: usize) -> (&mut JObject, &mut JObject) {
        debug_assert!(lo < hi);
        let (a, b) = (lo / Self::CHUNK, hi / Self::CHUNK);
        if a == b {
            let (left, right) = self.chunks[a].split_at_mut(hi % Self::CHUNK);
            (&mut left[lo % Self::CHUNK], &mut right[0])
        } else {
            let (left, right) = self.chunks.split_at_mut(b);
            (
                &mut left[a][lo % Self::CHUNK],
                &mut right[0][hi % Self::CHUNK],
            )
        }
    }
}
impl std::ops::Index<usize> for ObjectSlots {
    type Output = JObject;
    fn index(&self, index: usize) -> &JObject {
        self.get(index).expect("object slot")
    }
}
impl std::ops::IndexMut<usize> for ObjectSlots {
    fn index_mut(&mut self, index: usize) -> &mut JObject {
        self.get_mut(index).expect("object slot")
    }
}

/// Simple growing arena with mark-sweep reclamation between top-level calls.
/// Object ids are stable `u32` handles; the garbage collector never moves
/// objects, so handles never dangle — dead objects are handed to a free list
/// and reused by later allocations.
#[derive(Debug, Default)]
pub struct Arena {
    pub objects: ObjectSlots,
    free: Vec<u32>,
    allocated: Vec<SlotAllocation>,
    pub(in crate::vm) generation: usize,
    pub(in crate::vm) native_roots: Vec<u32>,
    pub(in crate::vm) root_allocations: bool,
    pub enforce_limits: bool,
    pub limits: HeapLimits,
    charged_bytes: usize,
    #[cfg(feature = "quickjs")]
    native_heap: Option<std::rc::Rc<NativeHeapBudget>>,
}

/// Native engines can allocate during guest callbacks, while the arena is borrowed.
/// Keep a shared live-byte ledger that their allocators can consult without reentering it.
#[cfg(feature = "quickjs")]
#[derive(Debug, Default)]
pub(crate) struct NativeHeapBudget {
    live: std::cell::Cell<usize>,
    allowance: std::cell::Cell<usize>,
}

#[cfg(feature = "quickjs")]
impl NativeHeapBudget {
    pub(crate) fn permits_growth(&self, bytes: usize) -> bool {
        bytes <= self.allowance.get().saturating_sub(self.live.get())
    }

    pub(crate) fn resize(&self, previous: usize, current: usize) {
        self.live.set(
            self.live
                .get()
                .saturating_sub(previous)
                .saturating_add(current),
        );
    }
}

#[derive(Debug, Default)]
struct SlotAllocation {
    generation: usize,
    bytes: usize,
}

impl Arena {
    const OBJECT_BYTES: usize = 256;

    #[cfg(feature = "quickjs")]
    pub(crate) fn can_reserve_native_object(&self, bytes: usize) -> bool {
        !self.enforce_limits
            || (self.live_count() < self.limits.objects
                && bytes.saturating_add(Self::OBJECT_BYTES) <= self.remaining_charged_bytes())
    }

    pub(in crate::vm) fn release_trailing_chunks(&mut self, reclaimed: usize) {
        if reclaimed < ObjectSlots::CHUNK {
            return;
        }
        let live_end = self
            .allocated
            .iter()
            .rposition(|slot| slot.generation != 0)
            .map_or(0, |index| index + 1);
        // Keep one spare chunk for the next burst, without moving live handles.
        let chunks = live_end.div_ceil(ObjectSlots::CHUNK) + 1;
        if chunks < self.objects.chunks.len() {
            let len = chunks * ObjectSlots::CHUNK;
            self.objects.chunks.truncate(chunks);
            self.objects.len = len;
            self.allocated.truncate(len);
            self.free.retain(|&id| (id as usize) < len);
        }
    }

    #[cfg(any(feature = "android", feature = "quickjs"))]
    pub(crate) fn remaining_charged_bytes(&self) -> usize {
        self.limits.bytes.saturating_sub(self.total_charged_bytes())
    }

    fn total_charged_bytes(&self) -> usize {
        #[cfg(feature = "quickjs")]
        if let Some(budget) = &self.native_heap {
            return self.charged_bytes.saturating_add(budget.live.get());
        }
        self.charged_bytes
    }

    #[cfg(feature = "quickjs")]
    pub(crate) fn native_heap_budget(&mut self) -> std::rc::Rc<NativeHeapBudget> {
        let budget = self
            .native_heap
            .get_or_insert_with(Default::default)
            .clone();
        self.update_native_allowance();
        budget
    }

    fn update_native_allowance(&self) {
        #[cfg(feature = "quickjs")]
        if let Some(budget) = &self.native_heap {
            let allowance = if self.enforce_limits {
                self.limits.bytes.saturating_sub(self.charged_bytes)
            } else {
                usize::MAX
            };
            budget.allowance.set(allowance);
        }
    }

    /// Keep a native payload's current allocation on the slot that owns it.
    pub(crate) fn update_payload_size(&mut self, id: u32) {
        let Some(object) = self.get(id) else { return };
        let bytes = Self::object_bytes(object.fields.capacity(), object.native.as_ref());
        let slot = &mut self.allocated[id as usize];
        self.charged_bytes = self
            .charged_bytes
            .saturating_sub(slot.bytes)
            .saturating_add(bytes);
        slot.bytes = bytes;
        self.update_native_allowance();
        let charged = self.total_charged_bytes();
        if self.enforce_limits && charged > self.limits.bytes {
            std::panic::panic_any(HeapLimit);
        }
    }
    fn object_bytes(field_capacity: usize, native: Option<&Native>) -> usize {
        let payload = match native {
            Some(Native::Array(array)) => array.storage_bytes(),
            Some(Native::StyledText { text, spans }) => {
                text.capacity() + spans.capacity() * std::mem::size_of::<(JValue, i32, i32, i32)>()
            }
            Some(Native::Str(value) | Native::StringBuilder(value) | Native::Reader(value)) => {
                value.capacity()
            }
            Some(Native::List(values) | Native::Set(values)) => {
                values.capacity() * std::mem::size_of::<JValue>()
            }
            Some(Native::Map(values) | Native::WeakMap(values)) => {
                values.capacity() * std::mem::size_of::<(JValue, JValue)>()
            }
            Some(Native::SharedFlow(buffer)) => buffer.bytes(),
            Some(Native::CoroutineChannel { values, .. }) => {
                values.capacity() * std::mem::size_of::<JValue>()
            }
            Some(Native::RespBody(body)) => body.capacity(),
            Some(Native::InterruptedStream { bytes, .. }) => bytes.capacity(),
            Some(
                Native::ZipFile(bytes)
                | Native::OkioBuf { bytes, .. }
                | Native::ByteArrayInputStream { bytes, .. },
            ) => bytes.capacity(),
            Some(
                Native::ByteArrayOutputStream(bytes)
                | Native::LimitedOutputStream { bytes, .. }
                | Native::GzipOutputStream { bytes, .. }
                | Native::ByteBuffer { data: bytes, .. },
            ) => bytes.capacity(),
            Some(Native::OkioSink { bytes, .. }) => bytes.capacity(),
            Some(Native::MultipartBuilder {
                boundary,
                media_type,
                bytes,
            }) => boundary.capacity() + media_type.capacity() + bytes.capacity(),
            Some(Native::TextWriter { pending, .. }) => {
                pending.capacity() * std::mem::size_of::<u16>()
            }
            Some(
                Native::BigInt(value)
                | Native::BigDecimal {
                    unscaled: value, ..
                },
            ) => (value.bits() as usize).div_ceil(8),
            Some(Native::EcPrivate(_)) => std::mem::size_of::<p256::SecretKey>(),
            Some(Native::RsaPublic(data)) => data.capacity(),
            Some(Native::EcPublic(_)) => std::mem::size_of::<p256::PublicKey>(),
            Some(Native::EcSignature(_)) => {
                std::mem::size_of::<(sha2::Sha256, Option<EcSignatureKey>)>()
                    + std::mem::size_of::<p256::PublicKey>()
                        .max(std::mem::size_of::<p256::SecretKey>())
            }
            #[cfg(feature = "java")]
            Some(Native::ClientManager(Some(identity))) => identity.size(),
            #[cfg(feature = "java")]
            Some(Native::RsaPrivate(key)) => key.capacity(),
            #[cfg(feature = "java")]
            Some(Native::CertificateKeyStore(Some(entries))) => {
                entries.capacity() * std::mem::size_of::<CertificateEntry>()
                    + entries
                        .iter()
                        .map(|(alias, der, key)| alias.capacity() + der.len() + key.as_ref().map_or(0, |k| k.size()))
                        .sum::<usize>()
            }
            #[cfg(feature = "java")]
            Some(Native::TrustManagerFactory(Some(TrustStoreIntent::CertificateFingerprints(
                ids,
            )))) => ids.capacity() * std::mem::size_of::<[u8; 32]>(),
            Some(Native::FileTreeIterator { pending, next, .. }) => {
                pending.capacity() * std::mem::size_of::<(std::path::PathBuf, usize)>()
                    + pending
                        .iter()
                        .map(|(path, _)| path.capacity())
                        .sum::<usize>()
                    + next.as_ref().map_or(0, String::capacity)
            }
            Some(Native::GraphicsShader(shader)) => {
                std::mem::size_of::<GraphicsShader>()
                    + match shader.as_ref() {
                        GraphicsShader::Gradient { stops, .. } => stops.capacity() * 8,
                        GraphicsShader::Image { .. } => 0,
                    }
            }
            Some(Native::GraphicsPath(commands)) => {
                commands.capacity() * std::mem::size_of::<[f32; 7]>()
            }
            Some(Native::Canvas { stack, .. }) => {
                stack.capacity() * std::mem::size_of::<([f32; 6], Option<u32>)>()
            }
            Some(Native::Bitmap { pixels, .. }) => pixels.capacity() * 4,
            #[cfg(feature = "quickjs")]
            Some(Native::QuickJs(engine)) => {
                engine.heap_limit
                    + engine
                        .scripts
                        .borrow()
                        .values()
                        .map(|(source, name)| source.capacity() + name.capacity() + 8)
                        .sum::<usize>()
            }
            _ => 0,
        };
        Self::OBJECT_BYTES + field_capacity * std::mem::size_of::<JValue>() + payload
    }

    pub fn alloc(&mut self, class: u32, fields: Vec<JValue>, native: Option<Native>) -> u32 {
        let bytes = Self::object_bytes(fields.capacity(), native.as_ref());
        self.charged_bytes = self.charged_bytes.saturating_add(bytes);
        self.update_native_allowance();
        let charged = self.total_charged_bytes();
        // This API is infallible upstream. The production C boundary catches this
        // deliberate unwind and discards the entire VM, including pending writes.
        if self.enforce_limits
            && (charged > self.limits.bytes || self.live_count() >= self.limits.objects)
        {
            std::panic::panic_any(HeapLimit);
        }
        self.generation += 1;
        let allocation = SlotAllocation {
            generation: self.generation,
            bytes,
        };
        if let Some(f) = self.free.pop() {
            self.allocated[f as usize] = allocation;
            self.objects[f as usize] = JObject {
                class,
                fields,
                native,
            };
            if self.root_allocations {
                self.native_roots.push(f);
            }
            return f;
        }
        let id = self.objects.len() as u32;
        if self.root_allocations {
            self.native_roots.push(id);
        }
        self.allocated.push(allocation);
        self.objects.push(JObject {
            class,
            fields,
            native,
        });
        id
    }

    pub fn get(&self, id: u32) -> Option<&JObject> {
        self.objects
            .get(id as usize)
            .filter(|_| self.is_allocated(id))
    }

    pub fn get_mut(&mut self, id: u32) -> Option<&mut JObject> {
        if self.is_allocated(id) {
            self.objects.get_mut(id as usize)
        } else {
            None
        }
    }

    /// Returns a slot to the free list for reuse by a later [`Arena::alloc`].
    pub(crate) fn is_allocated(&self, id: u32) -> bool {
        self.allocated
            .get(id as usize)
            .is_some_and(|slot| slot.generation != 0)
    }

    pub(in crate::vm) fn slot_generation(&self, id: u32) -> usize {
        self.allocated[id as usize].generation
    }
    pub(in crate::vm) fn allocated_before(
        &self,
        generation: usize,
    ) -> impl Iterator<Item = u32> + '_ {
        self.allocated
            .iter()
            .enumerate()
            .filter_map(move |(id, slot)| {
                (slot.generation != 0 && slot.generation <= generation).then_some(id as u32)
            })
    }
    pub(crate) fn reclaim(&mut self, id: u32) -> bool {
        let Some(live) = self.allocated.get_mut(id as usize) else {
            return false;
        };
        if live.generation == 0 {
            return false;
        }
        // Credit both the original allocation and the payload's subsequent growth.
        self.charged_bytes = self.charged_bytes.saturating_sub(live.bytes);
        *live = SlotAllocation::default();
        // Drop guest data at collection time, rather than retaining it until reuse.
        self.objects[id as usize].fields = Vec::new();
        self.objects[id as usize].native = None;
        self.update_native_allowance();
        self.free.push(id);
        true
    }

    pub fn live_count(&self) -> usize {
        self.objects.len() - self.free.len()
    }
}

#[test]
#[cfg(target_pointer_width = "64")]
fn large_native_payloads_do_not_expand_every_guest_slot() {
    assert!(std::mem::size_of::<JObject>() <= 136);
}

#[test]
fn recycled_slots_release_only_their_own_budget() {
    let mut arena = Arena {
        enforce_limits: true,
        limits: HeapLimits {
            bytes: 640,
            objects: 4,
        },
        ..Arena::default()
    };
    let retained = arena.alloc(1, vec![], None);
    arena.get_mut(retained).unwrap().native = Some(Native::Str(String::with_capacity(64)));
    arena.update_payload_size(retained);
    for _ in 0..16 {
        let temporary = arena.alloc(1, vec![], Some(Native::StringBuilder(String::new())));
        arena.get_mut(temporary).unwrap().native =
            Some(Native::StringBuilder(String::with_capacity(64)));
        arena.update_payload_size(temporary);
        assert!(arena.reclaim(temporary));
        assert!(!arena.reclaim(temporary));
    }
    assert!(arena.get(retained).is_some());
    assert_eq!(arena.charged_bytes, 320);
    arena.get_mut(retained).unwrap().native = None;
    arena.update_payload_size(retained);
    assert_eq!(arena.charged_bytes, 256);
}

#[test]
fn releasing_empty_chunks_preserves_the_remaining_guest_handles() {
    let mut arena = Arena::default();
    let live = arena.alloc(1, vec![], None);
    for _ in 1..ObjectSlots::CHUNK * 4 {
        arena.alloc(2, vec![], None);
    }
    for id in 1..arena.objects.len() as u32 {
        assert!(arena.reclaim(id));
    }
    arena.release_trailing_chunks(ObjectSlots::CHUNK * 4 - 1);

    assert_eq!(arena.objects.len(), ObjectSlots::CHUNK * 2);
    assert_eq!(arena.live_count(), 1);
    assert_eq!(arena.get(live).unwrap().class, 1);
    let next = arena.alloc(3, vec![], None);
    assert_eq!(arena.get(next).unwrap().class, 3);
    assert_eq!(arena.live_count(), 2);
}

#[derive(Debug)]
pub struct HeapLimit;
