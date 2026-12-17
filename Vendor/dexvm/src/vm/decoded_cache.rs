//! Keep hot instruction streams between calls. Executing frames own their
//! stream independently, including while an interpreter task is suspended.
use crate::dex::{insn::Decoded, read::DexError, CodeItem};
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

#[derive(Default)]
pub(super) struct DecodedCache {
    entries: HashMap<(u32, u32), Arc<Decoded>>,
    insertion_order: VecDeque<((u32, u32), usize)>,
    bytes: usize,
}

impl DecodedCache {
    pub(super) fn trim(&mut self, maximum: usize) {
        while self.bytes > maximum {
            let (key, size) = self
                .insertion_order
                .pop_front()
                .expect("cache accounts for every entry");
            self.entries.remove(&key);
            self.bytes -= size;
        }
    }
    pub(super) fn get(
        &mut self,
        class: u32,
        slot: u32,
        code: &CodeItem,
    ) -> Result<Arc<Decoded>, DexError> {
        const CACHE_BYTES: usize = 768 * 1024;
        let key = (class, slot);
        if let Some(stream) = self.entries.get(&key) {
            return Ok(stream.clone());
        }
        let stream = code.decoded()?;
        // Payload instructions can own variable-length switch tables or arrays;
        // the original code units provide an upper bound on their encoded data.
        let cost = std::mem::size_of_val(&*stream.insns)
            + std::mem::size_of_val(&*stream.units)
            + std::mem::size_of_val(&*stream.sizes)
            + code.instruction_count() * std::mem::size_of::<u16>();
        if cost <= CACHE_BYTES {
            self.trim(CACHE_BYTES - cost);
            self.bytes += cost;
            self.insertion_order.push_back((key, cost));
            self.entries.insert(key, stream.clone());
        }
        Ok(stream)
    }
}
