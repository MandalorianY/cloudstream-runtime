//! Execution-limited allocator and shared native heap accounting.

use super::*;
use crate::vm::{execution::ExecutionControl, object::NativeHeapBudget};
use rquickjs::allocator::{Allocator, RustAllocator};

pub(super) const MAX_SCRIPT_HEAP: usize = 12 * 1024 * 1024;

pub(super) struct ScriptAllocator {
    pub(super) execution: ExecutionControl,
    pub(super) budget: Rc<NativeHeapBudget>,
    pub(super) since_check: usize,
    pub(super) denied: Rc<Cell<usize>>,
}

impl ScriptAllocator {
    // RustAllocator aligns to u64 and stores one aligned size header.
    const ALIGNMENT: usize = std::mem::align_of::<u64>();
    const HEADER: usize = if Self::ALIGNMENT > std::mem::size_of::<usize>() {
        Self::ALIGNMENT
    } else {
        std::mem::size_of::<usize>()
    };

    fn admit(&mut self, size: usize, previous: usize) -> bool {
        if size > MAX_SCRIPT_HEAP
            || !self.budget.permits_growth(
                (size.next_multiple_of(Self::ALIGNMENT) + Self::HEADER).saturating_sub(previous),
            )
        {
            self.denied.set(self.denied.get().max(size));
            return false;
        }
        self.since_check += size;
        if self.since_check < 64 * 1024 && size < 16 * 1024 {
            return true;
        }
        let growth = std::mem::take(&mut self.since_check);
        if self.execution.permits_exact_allocation(growth) {
            return true;
        }
        self.denied.set(self.denied.get().max(size));
        false
    }

    unsafe fn charged_size(pointer: *mut u8) -> usize {
        (unsafe { RustAllocator::usable_size(pointer) }) + Self::HEADER
    }

    fn record(&self, pointer: *mut u8, previous: usize) -> *mut u8 {
        if !pointer.is_null() {
            self.budget
                .resize(previous, unsafe { Self::charged_size(pointer) });
        }
        pointer
    }
}

// Every pointer and its allocation metadata come from RustAllocator.
unsafe impl Allocator for ScriptAllocator {
    fn alloc(&mut self, size: usize) -> *mut u8 {
        if !self.admit(size, 0) {
            return std::ptr::null_mut();
        }
        self.record(RustAllocator.alloc(size), 0)
    }

    fn calloc(&mut self, count: usize, size: usize) -> *mut u8 {
        if !count
            .checked_mul(size)
            .is_some_and(|bytes| self.admit(bytes, 0))
        {
            return std::ptr::null_mut();
        }
        self.record(RustAllocator.calloc(count, size), 0)
    }

    unsafe fn dealloc(&mut self, pointer: *mut u8) {
        let previous = unsafe { Self::charged_size(pointer) };
        unsafe { RustAllocator.dealloc(pointer) };
        self.budget.resize(previous, 0);
    }

    unsafe fn realloc(&mut self, pointer: *mut u8, size: usize) -> *mut u8 {
        if pointer.is_null() {
            return self.alloc(size);
        }
        if size == 0 {
            unsafe { self.dealloc(pointer) };
            return std::ptr::null_mut();
        }
        let previous = unsafe { Self::charged_size(pointer) };
        if size > previous - Self::HEADER && !self.admit(size, previous) {
            return std::ptr::null_mut();
        }
        self.record(unsafe { RustAllocator.realloc(pointer, size) }, previous)
    }

    unsafe fn usable_size(pointer: *mut u8) -> usize {
        unsafe { RustAllocator::usable_size(pointer) }
    }
}

#[test]
fn script_realms_share_live_bytes_and_return_freed_capacity() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    vm.arena.enforce_limits = true;
    vm.arena.limits.bytes = 128;
    let budget = vm.arena.native_heap_budget();
    let allocator = || ScriptAllocator {
        execution: ExecutionControl::default(),
        budget: budget.clone(),
        since_check: 0,
        denied: Rc::new(Cell::new(0)),
    };
    let mut first = allocator();
    let mut second = allocator();
    let a = first.alloc(80);
    assert!(!a.is_null());
    assert!(second.calloc(1, 48).is_null());
    let shrunk = unsafe { first.realloc(a, 32) };
    assert!(!shrunk.is_null());
    let b = second.calloc(1, 48);
    assert!(!b.is_null());
    assert!(unsafe { second.realloc(b, 96) }.is_null());
    unsafe {
        first.dealloc(shrunk);
        second.dealloc(b);
    }
    assert_eq!(vm.arena.remaining_charged_bytes(), 128);
}
