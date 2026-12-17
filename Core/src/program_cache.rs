use super::PreparedProgram;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, Weak};

type Slot = Arc<Mutex<(Weak<PreparedProgram>, usize)>>;
#[derive(Default)]
struct Recent {
    queue: VecDeque<(Arc<PreparedProgram>, usize)>,
    bytes: usize,
}

/// One cache per host. Only preparation of the same package shares a lock.
#[derive(Default)]
pub struct ProgramCache {
    slots: Mutex<HashMap<String, Slot>>,
    recent: Mutex<Recent>,
}
impl ProgramCache {
    pub fn prepare<E>(
        &self,
        key: String,
        retain: bool,
        load: impl FnOnce() -> Result<(PreparedProgram, usize), E>,
    ) -> Result<Arc<PreparedProgram>, E> {
        let slot = {
            let mut slots = self
                .slots
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if !slots.contains_key(&key) && slots.len() >= 64 {
                slots.retain(|_, slot| {
                    Arc::strong_count(slot) > 1
                        || slot
                            .try_lock()
                            .is_ok_and(|program| program.0.strong_count() > 0)
                });
            }
            slots.entry(key).or_default().clone()
        };
        let mut entry = slot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let program = if let Some(program) = entry.0.upgrade() {
            program
        } else {
            let (program, cost) = load()?;
            let program = Arc::new(program);
            *entry = (Arc::downgrade(&program), cost);
            program
        };
        let cost = entry.1;
        drop(entry);
        const LIMIT: usize = 8 * 1024 * 1024;
        if retain && (1..=LIMIT).contains(&cost) {
            let mut recent = self
                .recent
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if recent
                .queue
                .back()
                .is_some_and(|(p, _)| Arc::ptr_eq(p, &program))
            {
                return Ok(program);
            }
            if let Some(index) = recent
                .queue
                .iter()
                .position(|(p, _)| Arc::ptr_eq(p, &program))
            {
                recent.queue.remove(index);
            } else {
                while recent.bytes + cost > LIMIT {
                    let Some((_, size)) = recent.queue.pop_front() else {
                        break;
                    };
                    recent.bytes -= size;
                }
                recent.bytes += cost;
            }
            recent.queue.push_back((program.clone(), cost));
        }
        Ok(program)
    }
}
