//! Multicast hot flow. Each collector owns an independent cursor into one
//! bounded ring. Retain the replay window even when nobody is listening.
use crate::vm::native::*;
use crate::vm::scheduler;
use std::collections::VecDeque;

const IMPL: &str = "Lkotlinx/coroutines/flow/SharedFlowImpl;";
const FACTORY: &str = "Lkotlinx/coroutines/flow/SharedFlowKt;";

#[derive(Clone)]
pub struct Buffer {
    pub(crate) values: VecDeque<JValue>,
    cursors: Vec<Option<usize>>,
    replay: usize,
    capacity: usize,
    overflow: i32,
}
impl Buffer {
    pub(crate) fn bytes(&self) -> usize {
        std::mem::size_of::<Self>()
            + self.values.capacity() * std::mem::size_of::<JValue>()
            + self.cursors.capacity() * std::mem::size_of::<Option<usize>>()
    }

    fn subscribe(&mut self) -> usize {
        let start = self.values.len().saturating_sub(self.replay);
        if let Some(i) = self.cursors.iter().position(Option::is_none) {
            self.cursors[i] = Some(start);
            i
        } else {
            self.cursors.push(Some(start));
            self.cursors.len() - 1
        }
    }

    fn trim(&mut self) {
        let replay_start = self.values.len().saturating_sub(self.replay);
        let discard = self
            .cursors
            .iter()
            .flatten()
            .copied()
            .fold(replay_start, usize::min);
        self.values.drain(..discard);
        for pos in self.cursors.iter_mut().flatten() {
            *pos -= discard;
        }
    }

    fn poll(&mut self, i: usize) -> Option<JValue> {
        let cursor = self.cursors[i].as_mut()?;
        let value = self.values.get(*cursor).copied()?;
        *cursor += 1;
        self.trim();
        Some(value)
    }

    fn offer(&mut self, value: JValue) -> bool {
        let slowest = self.cursors.iter().flatten().min().copied();
        if slowest.is_none() && self.replay == 0 {
            return true;
        }
        if slowest.is_some_and(|i| self.values.len() - i >= self.capacity) {
            match self.overflow {
                1 => {
                    for pos in self.cursors.iter_mut().flatten() {
                        *pos = (*pos).max(1);
                    }
                }
                2 => return true,
                _ => return false,
            }
        }
        if self.values.len() == self.capacity {
            self.values.pop_front();
            for pos in self.cursors.iter_mut().flatten() {
                *pos = pos.saturating_sub(1);
            }
        }
        self.values.push_back(value);
        self.trim();
        true
    }
}

fn create(vm: &mut Vm, a: &[JValue]) -> R {
    let mask = a.get(3).map_or(0, |v| v.as_int());
    let replay = if mask & 1 != 0 { 0 } else { a[0].as_int() };
    let extra = if mask & 2 != 0 { 0 } else { a[1].as_int() };
    let overflow = if mask & 4 != 0 {
        0
    } else {
        match payload(vm, a[2]) {
            Some(Native::Enum { name, .. }) if name == "SUSPEND" => 0,
            Some(Native::Enum { name, .. }) if name == "DROP_OLDEST" => 1,
            Some(Native::Enum { name, .. }) if name == "DROP_LATEST" => 2,
            _ => return Err(iae(vm, "invalid buffer overflow policy")),
        }
    };
    let capacity = replay.saturating_add(extra);
    if replay < 0 || extra < 0 || (capacity == 0 && overflow != 0) {
        return Err(iae(vm, "invalid shared flow capacity"));
    }
    alloc(
        vm,
        IMPL,
        Native::SharedFlow(Box::new(Buffer {
            values: VecDeque::new(),
            cursors: vec![],
            replay: replay as usize,
            capacity: capacity as usize,
            overflow,
        })),
    )
}

fn buffer(vm: &mut Vm, obj: JValue) -> Result<&mut Buffer, NatErr> {
    if !matches!(payload(vm, obj), Some(Native::SharedFlow(_))) {
        return Err(npe(vm));
    }
    let Some(Native::SharedFlow(b)) = payload_mut(vm, obj) else {
        unreachable!()
    };
    Ok(b)
}

fn try_emit(vm: &mut Vm, a: &[JValue]) -> R {
    let b = buffer(vm, a[0])?;
    if b.values.len() == b.values.capacity() && b.values.len() < b.capacity {
        let bytes = b.values.len().max(2) * 2 * std::mem::size_of::<JValue>();
        vm.execution.check_allocation(bytes).map_err(nat_fatal)?;
    }
    let accepted = buffer(vm, a[0])?.offer(a[1]);
    if accepted {
        vm.arena.update_payload_size(a[0].as_obj());
        scheduler::notify_for(vm, a[0].as_obj())?;
    }
    Ok(JValue::Int(accepted.into()))
}

fn replay_cache(vm: &mut Vm, a: &[JValue]) -> R {
    let b = buffer(vm, a[0])?;
    let items = b
        .values
        .iter()
        .skip(b.values.len().saturating_sub(b.replay))
        .copied()
        .collect();
    list_alloc(vm, items)
}

fn collect(vm: &mut Vm, a: &[JValue]) -> R {
    if !scheduler::active(vm) {
        return Err(uoe(
            vm,
            "SharedFlow collection requires a scheduled coroutine",
        ));
    }
    let id = buffer(vm, a[0])?.subscribe();
    vm.arena.update_payload_size(a[0].as_obj());
    let result =
        (|| loop {
            vm.check_coroutine_deadlines()?;
            if let Some(item) = buffer(vm, a[0])?.poll(id) {
                let response =
                    vm.with_native_roots(&[a[1], item, a[2]], |vm, args| {
                        inv_virt(vm,args[0],"emit",
                "(Ljava/lang/Object;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;",&args[1..])
                    })?;
                if vm.coroutine_suspended == Some(response) {
                    return Ok(response);
                }
            } else {
                scheduler::wait_on(vm, a[0].as_obj())?;
            }
        })();
    let b = buffer(vm, a[0])?;
    b.cursors[id] = None;
    b.trim();
    result
}

pub(crate) const TABLE:&[NativeEntry]=&[
 ne!(FACTORY,"MutableSharedFlow$default","(IILkotlinx/coroutines/channels/BufferOverflow;ILjava/lang/Object;)Lkotlinx/coroutines/flow/MutableSharedFlow;",false,create),
 ne!(FACTORY,"MutableSharedFlow","(IILkotlinx/coroutines/channels/BufferOverflow;)Lkotlinx/coroutines/flow/MutableSharedFlow;",false,create),
 ne!(IMPL,"tryEmit","(Ljava/lang/Object;)Z",true,rooted_native!(try_emit)),
 ne!(IMPL,"getReplayCache","()Ljava/util/List;",true,replay_cache),
 ne!(IMPL,"collect","(Lkotlinx/coroutines/flow/FlowCollector;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;",true,rooted_native!(collect)),
];

#[test]
fn shared_flow_tracks_slow_subscribers_and_replays_duplicates() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let flow = create(
        &mut vm,
        &[JValue::Int(1), JValue::Int(1), JValue::Null, JValue::Int(4)],
    )
    .unwrap();
    let b = buffer(&mut vm, flow).unwrap();
    let a = b.subscribe();
    let c = b.subscribe();
    assert!(b.offer(JValue::Int(1)));
    assert!(b.offer(JValue::Int(1)));
    assert_eq!(b.poll(a), Some(JValue::Int(1)));
    assert!(!b.offer(JValue::Int(2)));
    assert_eq!(b.poll(c), Some(JValue::Int(1)));
    assert!(b.offer(JValue::Int(2)));
    let d = b.subscribe();
    assert_eq!(b.poll(d), Some(JValue::Int(2)));
    assert_eq!(b.poll(a), Some(JValue::Int(1)));
    assert_eq!(b.poll(c), Some(JValue::Int(1)));
    assert_eq!(b.poll(c), Some(JValue::Int(2)));
    b.overflow = 1;
    assert!(b.offer(JValue::Int(3)));
    assert!(b.offer(JValue::Int(4)));
    assert_eq!(b.poll(a), Some(JValue::Int(3)));
}

#[test]
fn shared_flow_dispatches_to_parked_collectors_and_releases_cancelled_cursors() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let class = "Lfixture/HotCollector;";
    vm.register_native(NativeEntry {
        class,
        name: "emit",
        sig: "(Ljava/lang/Object;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;",
        instance: true,
        f: |vm, a| {
            require_payload!(mut vm, a[0] => Native::List(values));
            values.push(a[1]);
            if values.len() == 2 {
                return Err(guest_exception(
                    vm,
                    "Ljava/util/concurrent/CancellationException;",
                    "end",
                ));
            }
            Ok(lazy_unit_instance(vm))
        },
    })
    .unwrap();
    let collector = alloc(&mut vm, class, Native::List(vec![])).unwrap();
    let flow=vm.invoke_static(FACTORY,"MutableSharedFlow$default",
        "(IILkotlinx/coroutines/channels/BufferOverflow;ILjava/lang/Object;)Lkotlinx/coroutines/flow/MutableSharedFlow;",
        vec![JValue::Int(0),JValue::Int(2),JValue::Null,JValue::Int(5),JValue::Null]).unwrap();
    let item = vm.alloc_owned_string("same".into());
    let observe = scheduler::EntryPoint {
        roots: vec![collector.as_obj(), flow.as_obj(), item.as_obj()],
        body: Box::new(move |vm| {
            let result=vm.invoke_virtual_args(flow,"collect",
                "(Lkotlinx/coroutines/flow/FlowCollector;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;",
                vec![collector,JValue::Null]);
            assert!(matches!(result, Err(JvmError::Uncaught(_))));
            assert!(matches!(payload(vm,collector),Some(Native::List(v)) if *v==[item,item]));
            assert!(buffer(vm, flow)
                .unwrap()
                .cursors
                .iter()
                .all(Option::is_none));
            Ok(JValue::Null)
        }),
    };
    let publish = scheduler::EntryPoint {
        roots: vec![flow.as_obj(), item.as_obj()],
        body: Box::new(move |vm| {
            for _ in 0..2 {
                assert_eq!(
                    vm.invoke_virtual_args(flow, "tryEmit", "(Ljava/lang/Object;)Z", vec![item])?,
                    JValue::Int(1)
                );
            }
            Ok(JValue::Null)
        }),
    };
    scheduler::run_all(
        &mut vm,
        std::sync::Arc::new(|_| panic!("unexpected HTTP")),
        || {},
        vec![observe, publish],
    )
    .unwrap();
}
