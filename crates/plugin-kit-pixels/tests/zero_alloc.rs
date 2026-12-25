//! Counting-allocator proof that every hot pixel, compositor, damage, rasterizer,
//! sprite-stamping, and coverage path performs ZERO heap allocations and ZERO frees
//! per frame, paired with a verified negative control.

#![allow(unsafe_code)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicUsize, Ordering};

use plugin_kit_pixels::{
    CompactLayer, Coverage, Damage, Rect, Sparse, SpriteCell, convert, convert_region_scaled_into,
    convert_scaled_into, copy, over, raster,
    tiny_skia::{Color, Pixmap},
};

struct CountingAlloc;

static ALLOCS: AtomicUsize = AtomicUsize::new(0);
static REALLOCS: AtomicUsize = AtomicUsize::new(0);
static DEALLOCS: AtomicUsize = AtomicUsize::new(0);
thread_local! {
    static ARMED: Cell<bool> = Cell::default();
}

// SAFETY: forwards directly to the system allocator; only counts while this thread is armed.
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if ARMED.try_with(Cell::get).unwrap_or(false) {
            ALLOCS.fetch_add(1, Ordering::SeqCst);
        }
        // SAFETY: caller's layout contract passed through unchanged.
        unsafe { System.alloc(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        if ARMED.try_with(Cell::get).unwrap_or(false) {
            REALLOCS.fetch_add(1, Ordering::SeqCst);
        }
        // SAFETY: forward the caller's original allocation, layout and new size unchanged.
        unsafe { System.realloc(ptr, layout, new_size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        if ARMED.try_with(Cell::get).unwrap_or(false) {
            DEALLOCS.fetch_add(1, Ordering::SeqCst);
        }
        // SAFETY: pointer previously returned by `System.alloc` with the same layout.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static GLOBAL: CountingAlloc = CountingAlloc;

fn count_allocs(f: impl FnOnce()) -> (usize, usize, usize) {
    ALLOCS.store(0, Ordering::SeqCst);
    REALLOCS.store(0, Ordering::SeqCst);
    DEALLOCS.store(0, Ordering::SeqCst);
    ARMED.with(|a| a.set(true));
    f();
    ARMED.with(|a| a.set(false));
    (
        ALLOCS.load(Ordering::SeqCst),
        REALLOCS.load(Ordering::SeqCst),
        DEALLOCS.load(Ordering::SeqCst),
    )
}

#[test]
fn all_hot_frame_paths_perform_zero_heap_allocations_with_verified_negative_control() {
    // 1. Verified negative control: confirm the counting allocator observes real allocations.
    let (neg_allocs, neg_reallocs, neg_deallocs) = count_allocs(|| {
        let mut v = std::hint::black_box(vec![42u8; 256]);
        v.reserve(256);
        std::hint::black_box(&v);
        drop(v);
    });
    assert!(
        neg_allocs >= 1 && neg_reallocs >= 1 && neg_deallocs >= 1,
        "negative control failed: allocs={neg_allocs}, reallocs={neg_reallocs}, deallocs={neg_deallocs}"
    );

    // 2. Setup buffers once (outside frame loop).
    let mut frame = Pixmap::new(4200, 256).expect("ultra-wide 4k+ band");
    frame.fill(Color::from_rgba8(24, 28, 34, 255));
    let bg = frame.clone();
    let mut sprite_px = Pixmap::new(160, 160).expect("sprite");
    raster::fill_circle(
        &mut sprite_px,
        80.0,
        80.0,
        52.0,
        Color::from_rgba8(220, 160, 80, 210),
    );

    let sparse = Sparse::from_pixmap(&sprite_px);
    let cell = SpriteCell::from_pixmap(&sprite_px);
    let compact = CompactLayer::new(&sprite_px);

    let mut window_1to1 = vec![0u32; 4200 * 256];
    let mut window_scaled = vec![0u32; 2100 * 128];
    let mut dmg = Damage::new();
    dmg.reserve(16);
    dmg.add(Rect::new(40, 20, 320, 210));
    dmg.add(Rect::new(1000, 10, 4150, 200)); // crosses 1024/2048px horizontal tiles
    let many = [70, 80, 100].map(|count| {
        let mut damage = Damage::new();
        for i in 0..count {
            // All clips intersect the same translucent run.
            damage.add(Rect::new(30 + i, 80, 32 + i, 81));
        }
        damage
    });
    // Disjoint same-row clips: 72 (in-cache) and 140 (>128 scanline overflow).
    let disjoint_72 = {
        let mut damage = Damage::new();
        for i in 0..72 {
            damage.add(Rect::new(i * 2, 70, i * 2 + 1, 90));
        }
        damage
    };
    let disjoint_140 = {
        let mut damage = Damage::new();
        for i in 0..140 {
            damage.add(Rect::new(i * 2, 70, i * 2 + 1, 90));
        }
        damage
    };
    let empty_dmg = Damage::new();
    let mut strip = Pixmap::new(1, 32).expect("strip");
    strip.fill(Color::WHITE);
    let strip = SpriteCell::from_pixmap(&strip);
    let mut tile = Pixmap::new(16, 16).expect("tile");
    tile.fill(Color::from_rgba8(80, 160, 240, 144));
    let tile = SpriteCell::from_pixmap(&tile);
    let mut dmg_scratch = Damage::new();
    dmg_scratch.reserve(16);
    let mut out_rects: Vec<Rect> = Vec::with_capacity(16);
    let elems = [
        Rect::new(40, 20, 320, 210),
        Rect::new(300, 180, 420, 240),
        Rect::new(3400, 10, 3600, 100),
    ];

    let mut cov = Coverage::new(256, 128).expect("cov");
    cov.reserve_scratch();
    for (i, v) in cov.data_mut().iter_mut().enumerate() {
        *v = if i % 97 == 0 { 0.8 } else { 0.0 };
    }

    let full = Rect::new(0, 0, 4200, 256);

    // 3. Measure allocations, reallocations and frees together.
    let counts = count_allocs(|| {
        copy(&mut frame, &bg, (0, 0), full);
        over(&mut frame, &sprite_px, (120, 40), full);
        sparse.over(&mut frame, (360, 40), full);
        cell.stamp(&mut frame, [680.0, 128.0], 1.0, 0.0, full);
        cell.stamp(&mut frame, [680.35, 128.0], 1.0, 0.0, full);
        cell.stamp(&mut frame, [920.0, 128.0], 0.9, 0.65, full);
        compact.over(&mut frame, (1120, 40), full);
        compact.over_damage(&mut frame, (1320, 40), &dmg);
        for damage in &many {
            compact.over_damage(&mut frame, (0, 0), damage);
        }
        compact.over_damage(&mut frame, (0, 0), &disjoint_72);
        compact.over_damage(&mut frame, (0, 0), &disjoint_140);
        strip.stamp(&mut frame, [80.0, 90.0], 2.5, 0.71, full);
        tile.stamp(&mut frame, [96.0, 96.0], 8.0, 0.0, full);
        tile.stamp(&mut frame, [0.0, 32.0], 8.0, 0.73, full);

        // Stack AA rasterizer (narrow, 257..=512, 4K single-pass, and >4096 tiled!).
        raster::fill_rect_clipped(
            &mut frame,
            20.0,
            20.0,
            120.0,
            40.0,
            Color::from_rgba8(200, 80, 40, 180),
            full,
        );
        raster::fill_rrect_clipped(
            &mut frame,
            10.0,
            10.0,
            300.0,
            32.0,
            8.0,
            Color::from_rgba8(60, 180, 220, 160),
            full,
        );
        raster::fill_rrect_clipped(
            &mut frame,
            10.0,
            10.0,
            3820.0,
            48.0,
            12.0,
            Color::from_rgba8(60, 180, 220, 160),
            full,
        );
        raster::fill_rrect_clipped(
            &mut frame,
            10.0,
            64.0,
            4180.0,
            48.0,
            12.0,
            Color::from_rgba8(60, 180, 220, 160),
            full,
        );
        raster::fill_poly_clipped(
            &mut frame,
            &[[100.0, 30.0], [220.0, 60.0], [180.0, 190.0], [70.0, 140.0]],
            Color::from_rgba8(255, 200, 90, 255),
            full,
        );
        raster::stroke_round_line_clipped(
            &mut frame,
            [300.0, 30.0],
            [4150.0, 210.0],
            8.0,
            Color::from_rgba8(255, 110, 40, 220),
            full,
        );
        raster::stroke_round_line(
            &mut frame,
            [640.0, 50.0],
            [1260.0, 210.0],
            1000.0,
            Color::WHITE,
        );
        raster::fill_circle_clipped(
            &mut frame,
            1500.0,
            128.0,
            48.0,
            Color::from_rgba8(90, 240, 180, 200),
            full,
        );

        // Zero-alloc damage operations.
        dmg.clip_into(Rect::new(0, 0, 2000, 256), &mut dmg_scratch);
        Damage::for_buffer_into(full, Some(&dmg), 1, true, &mut dmg_scratch);
        dmg_scratch.propagate(&elems, full);

        // Zero-alloc coverage blur + tint.
        cov.blur(3.0).expect("blur");
        cov.tint_clipped(&mut frame, [90, 240, 180], 0.8, (200, 50), full);

        // Zero-alloc 1:1, idle, & scaled 4K+ window conversions.
        convert(&frame, &mut window_1to1, &dmg).expect("convert");
        convert_scaled_into(
            &frame,
            &mut window_scaled,
            2100,
            128,
            &empty_dmg,
            &mut out_rects,
        )
        .expect("convert_scaled_into idle");
        convert_scaled_into(&frame, &mut window_scaled, 2100, 128, &dmg, &mut out_rects)
            .expect("convert_scaled_into");
        convert_region_scaled_into(
            &frame,
            Rect::new(0, 0, 4200, 200),
            &mut window_scaled,
            2100,
            128,
            &dmg,
            &mut out_rects,
        )
        .expect("convert_region_scaled_into");
    });

    assert_eq!(counts, (0, 0, 0), "frame allocs, reallocs, deallocs");
}
