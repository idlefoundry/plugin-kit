#![allow(unsafe_code)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::marker::PhantomData;

/// Counts allocator calls on one thread. Allocations include zeroed allocations.
/// A reallocation is one call, independent of whether the pointer moved.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Counts {
    pub allocations: usize,
    pub frees: usize,
    pub reallocations: usize,
}

thread_local! {
    // No destructor or lazy allocation in the global allocator. Monotonic counters
    // let scopes overlap and unwind without rearming any shared switch.
    static COUNTS: Cell<Counts> = const { Cell::new(Counts {
        allocations: 0, frees: 0, reallocations: 0,
    }) };
}

fn record(change: impl FnOnce(&mut Counts) -> &mut usize) {
    let _ = COUNTS.try_with(|slot| {
        let mut counts = slot.get();
        let n = change(&mut counts);
        *n = n.wrapping_add(1);
        slot.set(counts);
    });
}

/// System allocator with thread-local accounting. This sees calls routed through
/// this binary's Rust global allocator. A separately loaded library can use its own.
#[derive(Debug)]
pub struct CountingAlloc;

// SAFETY: all requests go unchanged to System. Accounting cannot allocate or panic.
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        record(|c| &mut c.allocations);
        // SAFETY: the caller supplied a valid nonzero layout.
        unsafe { System.alloc(layout) }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        record(|c| &mut c.allocations);
        // SAFETY: same contract as GlobalAlloc::alloc_zeroed.
        unsafe { System.alloc_zeroed(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        record(|c| &mut c.frees);
        // SAFETY: the original pointer and layout belong to System.
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        record(|c| &mut c.reallocations);
        // SAFETY: same allocator, pointer, layout and requested size.
        unsafe { System.realloc(ptr, layout, size) }
    }
}

/// A thread-bound snapshot. Nest freely, including around a panicking callback.
#[derive(Debug)]
#[must_use]
pub struct AllocationGuard(Counts, PhantomData<*const ()>);

impl AllocationGuard {
    /// Start a measurement. When the thread has never seen the allocator, make
    /// one probe before taking the snapshot to detect a missing installation.
    /// Warm up on the measured thread before starting a real-time loop.
    pub fn start() -> Self {
        if COUNTS.get() == Counts::default() {
            // An opaque call prevents the optimizer eliding the probe.
            let alloc = std::hint::black_box(std::alloc::alloc as unsafe fn(Layout) -> *mut u8);
            let layout = Layout::new::<u8>();
            // SAFETY: a valid nonzero layout, freed once if allocation succeeded.
            unsafe {
                let ptr = alloc(layout);
                if !ptr.is_null() {
                    std::alloc::dealloc(ptr, layout);
                }
            }
            assert!(
                COUNTS.get().allocations > 0,
                "install CountingAlloc as #[global_allocator] in this test binary"
            );
        }
        Self(COUNTS.get(), PhantomData)
    }

    pub fn counts(&self) -> Counts {
        let now = COUNTS.get();
        Counts {
            allocations: now.allocations.wrapping_sub(self.0.allocations),
            frees: now.frees.wrapping_sub(self.0.frees),
            reallocations: now.reallocations.wrapping_sub(self.0.reallocations),
        }
    }
}

/// Measure only the callback. The returned value can be dropped after measurement.
pub fn track<T>(f: impl FnOnce() -> T) -> (T, Counts) {
    let guard = AllocationGuard::start();
    let value = f();
    (value, guard.counts())
}

/// Fail on any allocation, free or reallocation on this thread.
#[track_caller]
pub fn assert_no_alloc<T>(f: impl FnOnce() -> T) -> T {
    let (value, counts) = track(f);
    assert_eq!(counts, Counts::default(), "heap activity in measured scope");
    value
}
