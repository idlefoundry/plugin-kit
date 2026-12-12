//! Dev-dependency helpers for audio plug-ins. Install the allocator only in the
//! test binary that needs it, leaving other binaries free to choose their own.
//!
//! ```
//! use plugin_kit_test::{assert_no_alloc, CountingAlloc};
//! #[global_allocator]
//! static ALLOCATOR: CountingAlloc = CountingAlloc;
//!
//! let mut block = [0.5_f32; 8];
//! assert_no_alloc(|| block.iter_mut().for_each(|x| *x *= 0.5));
//! assert_eq!(block, [0.25; 8]);
//! ```

mod alloc;
pub mod clap_host;
pub mod fuzz_bounds;
pub mod softbuffer_copies;

pub use alloc::{AllocationGuard, CountingAlloc, Counts, assert_no_alloc, track};
