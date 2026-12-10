use std::alloc::{GlobalAlloc, Layout};
use std::cell::Cell;
use std::sync::{LockResult, Mutex, MutexGuard, TryLockResult};

use serde::Serialize;

#[derive(Debug, Default, Clone, Copy, Serialize)]
pub struct RtCounts {
    pub allocations: u64,
    pub reallocations: u64,
    pub deallocations: u64,
    pub lock_attempts: u64,
}

impl RtCounts {
    pub(crate) fn add(&mut self, counts: Self) {
        self.allocations += counts.allocations;
        self.reallocations += counts.reallocations;
        self.deallocations += counts.deallocations;
        self.lock_attempts += counts.lock_attempts;
    }

    pub(crate) fn heap_traffic(self) -> bool {
        self.allocations != 0 || self.reallocations != 0 || self.deallocations != 0
    }
}

thread_local! {
    static COUNTS: Cell<Option<RtCounts>> = const { Cell::new(None) };
}

fn record(update: impl FnOnce(&mut RtCounts)) {
    let _ = COUNTS.try_with(|slot| {
        if let Some(mut counts) = slot.get() {
            update(&mut counts);
            slot.set(Some(counts));
        }
    });
}

struct Scope;

impl Drop for Scope {
    fn drop(&mut self) {
        COUNTS.with(|slot| slot.set(None));
    }
}

pub(crate) fn observe(callback: impl FnOnce()) -> RtCounts {
    let initial = COUNTS.with(|slot| slot.get());
    assert!(initial.is_none(), "nested audio-thread observation");
    COUNTS.with(|slot| slot.set(Some(RtCounts::default())));
    let _scope = Scope;
    callback();
    COUNTS.with(|slot| slot.get().unwrap_or_default())
}

/// Wrap the test executable's `#[global_allocator]` in this type. Only the thread running
/// the callback is counted. Native allocators and library-specific heaps bypass this hook.
#[derive(Debug)]
pub struct TrackingAllocator<A>(pub A);

// SAFETY: the wrapper forwards the requested layout, pointer and size unchanged and
// uses only const-initialized thread-local storage to observe allocator calls.
unsafe impl<A: GlobalAlloc> GlobalAlloc for TrackingAllocator<A> {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        record(|counts| counts.allocations += 1);
        // SAFETY: the caller meets GlobalAlloc::alloc's preconditions.
        unsafe { self.0.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        record(|counts| counts.allocations += 1);
        // SAFETY: the caller meets GlobalAlloc::alloc_zeroed's preconditions.
        unsafe { self.0.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        record(|counts| counts.reallocations += 1);
        // SAFETY: the caller meets GlobalAlloc::realloc's preconditions.
        unsafe { self.0.realloc(ptr, layout, size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        record(|counts| counts.deallocations += 1);
        // SAFETY: the caller meets GlobalAlloc::dealloc's preconditions.
        unsafe { self.0.dealloc(ptr, layout) }
    }
}

pub(crate) fn allocator_installed() -> bool {
    let counts = observe(|| {
        let mut buffer = Vec::with_capacity(std::hint::black_box(1));
        buffer.push(0_u8);
        std::hint::black_box(&buffer);
        buffer.reserve_exact(std::hint::black_box(8));
        std::hint::black_box(buffer);
    });
    counts.allocations != 0 && counts.reallocations != 0 && counts.deallocations != 0
}

/// Count an acquisition attempt before entering a lock or wait path, including try-locks.
/// Raw std/native locks bypass this hook. Audit or instrument the callback call graph.
pub fn record_lock_attempt() {
    record(|counts| counts.lock_attempts += 1);
}

#[derive(Debug, Default)]
pub struct TrackedMutex<T>(Mutex<T>);

impl<T> TrackedMutex<T> {
    pub const fn new(value: T) -> Self {
        Self(Mutex::new(value))
    }

    pub fn lock(&self) -> LockResult<MutexGuard<'_, T>> {
        record_lock_attempt();
        self.0.lock()
    }

    pub fn try_lock(&self) -> TryLockResult<MutexGuard<'_, T>> {
        record_lock_attempt();
        self.0.try_lock()
    }
}
