use crate::vm::*;

impl Vm {
    // ---- garbage collection ----

    /// Mark-sweep heap reclamation. Called between top-level calls (see
    /// [`Context::call`](crate::Context::call)); the frame stack must be empty.
    ///
    /// Roots: DEX string constants, class static fields, monitor keys, and
    /// `extra` (the context's `last_instance`). Objects reachable from those
    /// are kept; everything else is returned to the arena free list and its
    /// slots get reused by later allocations. Handles never move, and any
    /// JValue the host keeps *outside* the roots is a documented use-after-
    /// reuse hazard: do not retain values across top-level calls.
    ///
    /// Returns the number of objects reclaimed.
    pub fn gc(&mut self, extra: &[u32]) -> usize {
        debug_assert!(self.frames.is_empty(), "gc while executing");
        self.collect_since(0, extra)
    }

    /// Callers outside the current interpreter entry can hold opaque handles in native
    /// locals. Preserve every older slot and its outgoing edges until that entry returns.
    pub(in crate::vm) fn collect_since(
        &mut self,
        protected_generation: usize,
        extra: &[u32],
    ) -> usize {
        let n = self.arena.objects.len();
        if n == 0 {
            return 0;
        }
        let mut marks = vec![false; n];
        let mut stack: Vec<u32> = Vec::new();
        let seed = |id: u32, marks: &mut Vec<bool>, stack: &mut Vec<u32>| {
            if self.arena.is_allocated(id) && !marks[id as usize] {
                marks[id as usize] = true;
                stack.push(id);
            }
        };
        for id in self
            .arena
            .allocated_before(protected_generation.max(self.parked_generation))
        {
            seed(id, &mut marks, &mut stack);
        }
        for &s in self.string_objs.values() {
            seed(s, &mut marks, &mut stack);
        }
        for &class in self.primitive_class_objects.values() {
            seed(class, &mut marks, &mut stack);
        }
        for c in &self.classes {
            // class_obj is a cached strong VM reference, just like a static.
            // Reclaiming it leaves a stale handle that may be reused by a list
            // or another object at the next top-level provider invocation.
            if let Some(o) = c.class_obj {
                seed(o, &mut marks, &mut stack);
            }
            for v in &c.statics {
                if let JValue::Obj(o) = v {
                    seed(*o, &mut marks, &mut stack);
                }
            }
        }
        for &m in self.monitors.keys() {
            seed(m, &mut marks, &mut stack);
        }
        for alarm in &self.alarms {
            seed(alarm.timer.as_obj(), &mut marks, &mut stack);
            seed(alarm.task.as_obj(), &mut marks, &mut stack);
        }
        for call in &self.deferred {
            if let JValue::Obj(id) = call.receiver {
                seed(id, &mut marks, &mut stack);
            }
            if let JValue::Obj(id) = call.runnable {
                seed(id, &mut marks, &mut stack);
            }
        }
        for &id in &self.browser_views {
            seed(id, &mut marks, &mut stack);
        }
        for value in [
            self.browser_activity,
            self.application_context,
            self.system_properties,
            self.execution.coroutine_context,
        ]
        .into_iter()
        .flatten()
        {
            if let JValue::Obj(id) = value {
                seed(id, &mut marks, &mut stack);
            }
        }
        if let Some(JValue::Obj(id)) = self.coroutine_suspended {
            seed(id, &mut marks, &mut stack);
        }
        let mut caller_roots = Vec::new();
        self.gc_stack.append_roots(&mut caller_roots);
        for thread in &self.java_threads {
            thread.append_roots(&mut caller_roots);
        }
        for &e in extra
            .iter()
            .chain(&caller_roots)
            .chain(&self.arena.native_roots)
        {
            seed(e, &mut marks, &mut stack);
        }
        for (index, &word) in self.job_roots.iter().enumerate() {
            let mut pending = word;
            while pending != 0 {
                let id = (index * u64::BITS as usize + pending.trailing_zeros() as usize) as u32;
                seed(id, &mut marks, &mut stack);
                pending &= pending - 1;
            }
        }
        for &id in self.registration_daemons.iter().flatten() {
            seed(id, &mut marks, &mut stack);
        }
        for &id in self.guest_listeners.iter().flat_map(HashMap::values) {
            seed(id, &mut marks, &mut stack);
        }
        let mut refs: Vec<u32> = Vec::new();
        while let Some(id) = stack.pop() {
            refs.clear();
            {
                let obj = &self.arena.objects[id as usize];
                obj.collect_refs(&mut refs);
            }
            for r in &refs {
                seed(*r, &mut marks, &mut stack);
            }
        }
        // Clear weak handles before slots are reclaimed and reused. Weak references never seed the mark graph.
        let collected = |value| match value {
            JValue::Obj(id) => !marks.get(id as usize).copied().unwrap_or(false),
            _ => false,
        };
        let mut pending = Vec::new();
        for (index, object) in self.arena.objects.iter_mut().enumerate() {
            match object.native.as_mut() {
                Some(Native::WeakReference {
                    referent,
                    queue,
                    enqueued,
                }) if referent.is_some_and(collected) => {
                    *referent = None;
                    if marks.get(index) == Some(&true) {
                        if let Some(JValue::Obj(id)) = queue.take() {
                            *enqueued = true;
                            pending.push((id, JValue::Obj(index as u32)));
                        }
                    }
                }
                Some(Native::WeakMap(entries)) => entries.retain(|(key, _)| !collected(*key)),
                _ => {}
            }
        }
        for (queue, reference) in pending {
            if let Some(Native::ReferenceQueue(entries)) =
                self.arena.get_mut(queue).and_then(|o| o.native.as_mut())
            {
                entries.push_back(reference);
            }
        }
        #[cfg(feature = "android")]
        self.preference_listeners.retain(|_, listeners| {
            listeners.retain(|&listener| !collected(listener));
            !listeners.is_empty()
        });
        let mut freed = 0;
        // Reuse earlier vacant handles first so trailing chunks can be freed.
        for (id, &marked) in marks.iter().enumerate().rev() {
            if !marked && self.arena.reclaim(id as u32) {
                freed += 1;
            }
        }
        self.runtime_strings.retain(|_, ids| {
            ids.retain(|id| marks[*id as usize]);
            !ids.is_empty()
        });
        self.monitors.retain(|id, _| marks[*id as usize]);
        self.arena.release_trailing_chunks(freed);
        freed
    }
}
