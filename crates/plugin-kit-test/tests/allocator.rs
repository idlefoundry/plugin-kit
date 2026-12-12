use plugin_kit_test::{AllocationGuard, CountingAlloc, Counts, assert_no_alloc, track};
use std::hint::black_box;

#[global_allocator]
static ALLOCATOR: CountingAlloc = CountingAlloc;

#[test]
fn counted_operations_are_distinct_and_nestable() {
    let outer = AllocationGuard::start();
    let (mut bytes, alloc) = track(|| black_box(Vec::<u8>::with_capacity(black_box(16))));
    assert_eq!(
        alloc,
        Counts {
            allocations: 1,
            ..Counts::default()
        }
    );
    let (_, grow) = track(|| black_box(&mut bytes).reserve_exact(black_box(4096)));
    assert_eq!(
        grow,
        Counts {
            reallocations: 1,
            ..Counts::default()
        }
    );
    let (_, free) = track(|| drop(black_box(bytes)));
    assert_eq!(
        free,
        Counts {
            frees: 1,
            ..Counts::default()
        }
    );
    let (zeros, zeroed) = track(|| black_box(vec![0_u8; black_box(64)]));
    assert_eq!(zeroed, alloc);
    assert_eq!(
        outer.counts(),
        Counts {
            allocations: 2,
            frees: 1,
            reallocations: 1
        }
    );
    drop(zeros);
    assert_eq!(outer.counts().frees, 2);
}

#[test]
fn negative_controls_trip_individually_and_unwind_cleanly() {
    use std::panic::{AssertUnwindSafe, catch_unwind};
    assert!(catch_unwind(|| assert_no_alloc(|| black_box(Box::new(42)))).is_err());
    let mut bytes = black_box(Vec::<u8>::with_capacity(8));
    assert!(catch_unwind(AssertUnwindSafe(|| assert_no_alloc(|| bytes.reserve(1024)))).is_err());
    assert!(catch_unwind(|| assert_no_alloc(|| drop(black_box(bytes)))).is_err());
    assert_eq!(assert_no_alloc(|| assert_no_alloc(|| 17)), 17);
}

#[test]
fn another_threads_heap_activity_is_excluded() {
    use std::sync::atomic::{AtomicU8, Ordering};
    let state = AtomicU8::new(0);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            while state.load(Ordering::Acquire) == 0 {
                std::hint::spin_loop();
            }
            let (_, counts) = track(|| drop(black_box(Box::new(5))));
            state.store(2, Ordering::Release);
            assert_eq!(counts.allocations, 1);
            assert_eq!(counts.frees, 1);
        });
        assert_no_alloc(|| {
            state.store(1, Ordering::Release);
            while state.load(Ordering::Acquire) != 2 {
                std::hint::spin_loop();
            }
        });
    });
}
