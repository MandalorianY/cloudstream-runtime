use super::*;

pub(super) struct Job {
    pub(super) stack: Option<Task>,
    pub(super) make_stack: Option<Box<dyn FnOnce() -> Task>>,
    pub(super) deferred: Option<u32>,
    pub(super) is_completion_handler: bool,
    pub(super) is_java_thread: bool,
    pub(super) protected: usize,
    pub(super) captures: Vec<u32>,
    pub(super) saved_roots: Vec<u32>,
    pub(super) waiting_on: Option<u32>,
    pub(super) joining_scope: Option<u32>,
    pub(super) owner: Option<u32>,
    pub(super) ancestors: Vec<u32>,
    pub(super) stopping: bool,
}
impl Job {
    pub(super) fn started(&self) -> bool {
        self.stack.is_some()
    }
    pub(super) fn resume(
        &mut self,
        resume: Resume,
    ) -> CoroutineResult<Suspended, (Box<Vm>, ResultValue)> {
        let stack = self
            .stack
            .get_or_insert_with(|| self.make_stack.take().expect("each task starts once")());
        let mut input = resume;
        loop {
            let stopping = input.stopping;
            match stack.resume(input) {
                CoroutineResult::Yield(s) if matches!(s.event, Event::Quantum) => {
                    if !stopping {
                        yield_quantum(&s.vm);
                    }
                    input = Resume {
                        vm: s.vm,
                        response: None,
                        stopping,
                    };
                }
                other => return other,
            }
        }
    }
    pub(super) fn cancel_if_descendant(&mut self, id: u32) {
        self.stopping |= self.deferred == Some(id) || self.ancestors.contains(&id);
    }
}
pub(super) fn job(
    deferred: Option<u32>,
    context: Option<JValue>,
    deadline: Option<Instant>,
    body: impl FnOnce(&mut Vm) -> ResultValue + 'static,
) -> Job {
    let make_stack = move || {
        Coroutine::new(move |pause, resume: Resume| {
            let mut vm = resume.vm;
            vm.fiber = Some(FiberHandle(NonNull::from(pause)));
            vm.execution.coroutine_context = context;
            vm.execution.coroutine_deadline = deadline;
            let result = body(&mut vm);
            vm.gc_stack.permit = None;
            vm.fiber = None;
            vm.execution.coroutine_context = None;
            vm.execution.coroutine_deadline = None;
            (vm, result)
        })
    };
    Job {
        stack: None,
        make_stack: Some(Box::new(make_stack)),
        deferred,
        is_completion_handler: false,
        is_java_thread: false,
        protected: 0,
        captures: vec![],
        saved_roots: vec![],
        waiting_on: None,
        joining_scope: None,
        owner: None,
        ancestors: vec![],
        stopping: false,
    }
}

pub(super) struct Jobs {
    pub(super) ready: VecDeque<(Job, Option<Reply>)>,
    pub(super) waiting: Vec<Job>,
    pub(super) cold: VecDeque<Job>,
    pub(super) entries: VecDeque<Job>,
    pub(super) sleeping: Vec<(Instant, Job)>,
    pub(super) pending_requests: VecDeque<(Job, Operation)>,
    pub(super) in_flight: std::collections::HashMap<usize, Job>,
}
impl Jobs {
    pub(super) fn children(&self, owner: u32) -> Vec<u32> {
        self.iter()
            .filter(|child| child.owner == Some(owner))
            .filter_map(|child| child.deferred)
            .collect()
    }

    pub(super) fn wake_joined_scopes(&mut self) {
        let mut index = 0;
        while index < self.waiting.len() {
            if self.waiting[index]
                .joining_scope
                .is_some_and(|scope| !self.iter().any(|child| child.owner == Some(scope)))
            {
                let mut task = self.waiting.swap_remove(index);
                task.joining_scope = None;
                self.ready.push_back((task, None));
            } else {
                index += 1;
            }
        }
    }

    pub(super) fn fail_scope(
        &mut self,
        vm: &mut Vm,
        owner: u32,
        error: JValue,
    ) -> Result<(), JvmError> {
        let Some(scope) = vm.arena.get(owner) else {
            return Ok(());
        };
        if vm.class_desc_str(scope.class) != "kotlinx.coroutines.CompletableJob"
            || !matches!(&scope.native, Some(Native::Deferred { error, completed: false, .. }) if error.is_null_ref())
        {
            return Ok(());
        }
        let Some(error_class) = vm.object_class(error) else {
            return Ok(());
        };
        let cancellation =
            vm.ensure_class_by_desc("Ljava/util/concurrent/CancellationException;")?;
        if vm.is_assignable(error_class, cancellation)? {
            return Ok(());
        }
        if let Some(Native::Deferred { error: failure, .. }) =
            &mut vm.arena.objects[owner as usize].native
        {
            *failure = error;
        }
        for child in self.children(owner) {
            let cause = cancellation_cause(vm);
            self.cancel(vm, child, cause);
        }
        Ok(())
    }

    pub(super) fn cancel(&mut self, vm: &mut Vm, id: u32, cause: JValue) {
        for job in self
            .ready
            .iter_mut()
            .map(|(job, _)| job)
            .chain(&mut self.cold)
            .chain(&mut self.entries)
            .chain(&mut self.waiting)
            .chain(self.sleeping.iter_mut().map(|(_, job)| job))
            .chain(self.pending_requests.iter_mut().map(|(job, _)| job))
            .chain(self.in_flight.values_mut())
        {
            job.cancel_if_descendant(id);
        }
        self.finish_job(vm, id, JValue::Null, cause, true);
        let mut i = 0;
        while i < self.sleeping.len() {
            let sleeper = &self.sleeping[i].1;
            if sleeper.deferred == Some(id) || sleeper.ancestors.contains(&id) {
                let (_, child) = self.sleeping.swap_remove(i);
                self.ready.push_back((child, None));
            } else {
                i += 1;
            }
        }
    }

    pub(super) fn finish_job(
        &mut self,
        vm: &mut Vm,
        id: u32,
        value: JValue,
        cause: JValue,
        cancelling: bool,
    ) {
        if let Some(handles) = publish_job_completion(vm, JValue::Obj(id), value, cause) {
            if !handles.is_empty() {
                let captures = handles
                    .iter()
                    .chain([&cause])
                    .filter_map(|value| match value {
                        JValue::Obj(id) => Some(*id),
                        _ => None,
                    })
                    .collect();
                // This is guest code. Run it on a VM stack so native calls can wake waiters.
                let mut callback = job(None, None, None, move |vm| {
                    invoke_job_completion(vm, &handles, cause).map_err(|error| match error {
                        NatErr::Throw(id) => JvmError::Uncaught(id),
                        NatErr::Fatal(error) => error,
                    })
                });
                callback.is_completion_handler = true;
                callback.captures = captures;
                self.ready.push_front((callback, None));
            }
        }
        self.wake_waiters(Some(id), cancelling);
    }

    pub(super) fn count(&self) -> usize {
        self.queued_count() + self.running_count()
    }
    pub(super) fn queued_count(&self) -> usize {
        self.cold.len() + self.entries.len()
    }
    pub(super) fn running_count(&self) -> usize {
        self.ready.len()
            + self.waiting.len()
            + self.sleeping.len()
            + self.pending_requests.len()
            + self.in_flight.len()
    }
    pub(super) fn take_awaited_job(&mut self) -> Option<Job> {
        if self.cold.is_empty() || self.waiting.is_empty() {
            return None;
        }
        let awaited: HashSet<_> = self
            .waiting
            .iter()
            .filter_map(|task| task.waiting_on)
            .collect();
        let index = self
            .cold
            .iter()
            .position(|task| task.deferred.is_some_and(|id| awaited.contains(&id)))?;
        self.cold.remove(index)
    }
    pub(super) fn iter(&self) -> impl Iterator<Item = &Job> {
        self.ready
            .iter()
            .map(|(j, _)| j)
            .chain(&self.cold)
            .chain(&self.entries)
            .chain(&self.waiting)
            .chain(self.sleeping.iter().map(|(_, j)| j))
            .chain(self.pending_requests.iter().map(|(j, _)| j))
            .chain(self.in_flight.values())
    }

    pub(super) fn publish_roots(
        &self,
        vm: &mut Vm,
        host_floor: usize,
        running: Option<&Job>,
        result: Option<JValue>,
    ) {
        vm.parked_generation = self
            .iter()
            .map(|job| job.protected)
            .max()
            .unwrap_or(0)
            .max(host_floor);
        let word_bits = u64::BITS as usize;
        vm.job_roots
            .resize(vm.arena.objects.len().div_ceil(word_bits), 0);
        vm.job_roots.fill(0);
        let mut mark = |id: u32| {
            let slot = id as usize;
            if let Some(word) = vm.job_roots.get_mut(slot / word_bits) {
                *word |= 1 << (slot % word_bits);
            }
        };
        for job in self.iter().chain(running) {
            job.saved_roots
                .iter()
                .chain(&job.captures)
                .chain(&job.ancestors)
                .copied()
                .chain(job.waiting_on)
                .chain(job.joining_scope)
                .chain(job.deferred)
                .chain(job.owner)
                .for_each(&mut mark);
        }
        if let Some(JValue::Obj(id)) = result {
            mark(id);
        }
    }

    pub(super) fn drain(&mut self) -> Vec<Job> {
        self.ready
            .drain(..)
            .map(|(job, _)| job)
            .chain(self.cold.drain(..))
            .chain(self.entries.drain(..))
            .chain(self.waiting.drain(..))
            .chain(self.sleeping.drain(..).map(|(_, job)| job))
            .chain(self.pending_requests.drain(..).map(|(job, _)| job))
            .chain(self.in_flight.drain().map(|(_, job)| job))
            .collect()
    }
    pub(super) fn wake_waiters(&mut self, completed: Option<u32>, cancelling: bool) {
        let mut i = 0;
        while i < self.waiting.len() {
            let key = self.waiting[i].waiting_on;
            let cancelled = cancelling
                && completed.is_some_and(|id| {
                    self.waiting[i].deferred == Some(id) || self.waiting[i].ancestors.contains(&id)
                });
            if cancelled
                || (self.waiting[i].joining_scope.is_none() && (key.is_none() || key == completed))
            {
                let mut task = self.waiting.swap_remove(i);
                task.waiting_on = None;
                task.joining_scope = None;
                self.ready.push_back((task, None));
            } else {
                i += 1;
            }
        }
        if completed.is_some() {
            let mut index = 0;
            while index < self.sleeping.len() {
                if self.sleeping[index].1.waiting_on == completed {
                    let (_, mut task) = self.sleeping.swap_remove(index);
                    task.waiting_on = None;
                    self.ready.push_back((task, None));
                } else {
                    index += 1;
                }
            }
        }
    }
}
