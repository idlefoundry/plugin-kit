//! Pure-safe-Rust, zero-allocation, clip-aware 4×4 super-sampled anti-aliased vector
//! rasterizer matching `tiny-skia`'s fixed-point scanline coverage and `div_256`
//! premultiplied source-over blending.
//!
//! Shapes of any width (including full 4K spans) are rasterized using stack-resident edge
//! and coverage tile buffers with zero heap allocations on hot frame loops.

use crate::{
    Rect,
    tiny_skia::{Color, FillRule, Paint, PathBuilder, Pixmap, Transform},
};

// Two sides plus four quarter-circle conics, each split into up to 16
// quadratics and one extra edge at a vertical extremum (70 in total).
const MAX_STACK_EDGES: usize = 96;
const SMALL_TILE_W: usize = 512;
const WIDE_TILE_W: usize = 4096;
const AA_SHIFT: i32 = 2;
/// Maximum coordinate magnitude safely representable in 24.6 fixed-point without overflow.
const MAX_COORD: f32 = 2_000_000.0;

#[inline]
fn valid_point(p: [f32; 2]) -> bool {
    p[0].is_finite() && p[1].is_finite() && p[0].abs() <= MAX_COORD && p[1].abs() <= MAX_COORD
}

#[derive(Clone, Copy, Default)]
struct StackEdge {
    x: i64,
    dx: i64,
    first_y: i32,
    last_y: i32,
    winding: i8,
    curve_count: i8,
    curve_shift: u8,
    qx: i64,
    qy: i64,
    qdx: i64,
    qdy: i64,
    qddx: i64,
    qddy: i64,
    q_last_x: i64,
    q_last_y: i64,
}

impl StackEdge {
    #[inline]
    fn fdot6_div(a: i64, b: i64) -> i64 {
        if b == 0 { 0 } else { (a << 16) / b }
    }

    fn new_line(p0: [f32; 2], p1: [f32; 2], shift: i32) -> Option<Self> {
        let sc = (1 << (shift + 6)) as f32;
        let (mut x0, mut y0) = ((p0[0] * sc) as i64, (p0[1] * sc) as i64);
        let (mut x1, mut y1) = ((p1[0] * sc) as i64, (p1[1] * sc) as i64);
        let mut winding = 1i8;
        if y0 > y1 {
            (x0, x1, y0, y1, winding) = (x1, x0, y1, y0, -1);
        }
        let (top, bot) = (((y0 + 32) >> 6) as i32, ((y1 + 32) >> 6) as i32);
        if top == bot {
            return None;
        }
        let dx = Self::fdot6_div(x1 - x0, y1 - y0);
        let dy = (i64::from(top) << 6) + 32 - y0;
        let x = (x0 + ((dx * dy) >> 16)) << 10;
        Some(Self {
            x,
            dx,
            first_y: top,
            last_y: bot - 1,
            winding,
            ..Self::default()
        })
    }

    fn update_line(&mut self, x0: i64, y0: i64, x1: i64, y1: i64) -> bool {
        let (y0, y1) = (y0 >> 10, y1 >> 10);
        let (top, bot) = (((y0 + 32) >> 6) as i32, ((y1 + 32) >> 6) as i32);
        if top == bot {
            return false;
        }
        let (x0, x1) = (x0 >> 10, x1 >> 10);
        let dx = Self::fdot6_div(x1 - x0, y1 - y0);
        let dy = (i64::from(top) << 6) + 32 - y0;
        self.x = (x0 + ((dx * dy) >> 16)) << 10;
        self.dx = dx;
        self.first_y = top;
        self.last_y = bot - 1;
        true
    }

    fn new_quad(p0: [f32; 2], p1: [f32; 2], p2: [f32; 2], shift_aa: i32) -> Option<Self> {
        let sc = (1 << (shift_aa + 6)) as f32;
        let (mut x0, mut y0) = ((p0[0] * sc) as i64, (p0[1] * sc) as i64);
        let (x1, y1) = ((p1[0] * sc) as i64, (p1[1] * sc) as i64);
        let (mut x2, mut y2) = ((p2[0] * sc) as i64, (p2[1] * sc) as i64);
        let mut winding = 1i8;
        if y0 > y2 {
            (x0, x2, y0, y2, winding) = (x2, x0, y2, y0, -1);
        }
        if ((y0 + 32) >> 6) == ((y2 + 32) >> 6) {
            return None;
        }
        let (ax, ay) = (
            (((x1 << 1) - x0 - x2) >> 2).abs(),
            (((y1 << 1) - y0 - y2) >> 2).abs(),
        );
        let dist = ((if ax > ay {
            ax + (ay >> 1)
        } else {
            ay + (ax >> 1)
        }) + 16)
            >> (3 + shift_aa);
        let dist_u32 = dist.clamp(0, i64::from(u32::MAX)) as u32;
        let sh = ((32 - dist_u32.leading_zeros() as i32) >> 1).clamp(1, 6);
        let (ax_c, bx_c) = ((x0 - x1 - x1 + x2) << 9, (x1 - x0) << 10);
        let (ay_c, by_c) = ((y0 - y1 - y1 + y2) << 9, (y1 - y0) << 10);
        let mut edge = Self {
            winding,
            curve_count: 1 << sh,
            curve_shift: (sh - 1) as u8,
            qx: x0 << 10,
            qy: y0 << 10,
            qdx: bx_c + (ax_c >> sh),
            qdy: by_c + (ay_c >> sh),
            qddx: ax_c >> (sh - 1),
            qddy: ay_c >> (sh - 1),
            q_last_x: x2 << 10,
            q_last_y: y2 << 10,
            ..Self::default()
        };
        edge.step_quad().then_some(edge)
    }

    fn step_quad(&mut self) -> bool {
        let (mut count, mut ox, mut oy, mut dx, mut dy) =
            (self.curve_count, self.qx, self.qy, self.qdx, self.qdy);
        let mut ok;
        loop {
            count -= 1;
            let (nx, ny) = if count > 0 {
                let (nx, ny) = (ox + (dx >> self.curve_shift), oy + (dy >> self.curve_shift));
                dx += self.qddx;
                dy += self.qddy;
                (nx, ny)
            } else {
                (self.q_last_x, self.q_last_y)
            };
            ok = self.update_line(ox, oy, nx, ny);
            ox = nx;
            oy = ny;
            if count == 0 || ok {
                break;
            }
        }
        self.qx = ox;
        self.qy = oy;
        self.qdx = dx;
        self.qdy = dy;
        self.curve_count = count;
        ok
    }

    /// Advance this edge to `start_sy` when the clip top cuts below `first_y`.
    fn advance_to(&mut self, start_sy: i32) {
        if self.first_y >= start_sy {
            return;
        }
        while self.last_y < start_sy {
            if self.curve_count == 0 || !self.step_quad() {
                self.first_y = i32::MAX;
                self.last_y = i32::MIN;
                return;
            }
        }
        if self.first_y < start_sy {
            let steps = i64::from(start_sy - self.first_y);
            self.x += self.dx * steps;
            self.first_y = start_sy;
        }
    }
}

fn push_mono_quad(
    p0: [f32; 2],
    p1: [f32; 2],
    p2: [f32; 2],
    shift: i32,
    edges: &mut [StackEdge; MAX_STACK_EDGES],
    n: &mut usize,
) {
    let mut push = |a, b, c| {
        if let Some(e) = StackEdge::new_quad(a, b, c, shift) {
            edges[*n] = e;
            *n += 1;
        }
    };
    let (a, b, c) = (p0[1], p1[1], p2[1]);
    if (b < a && b < c) || (b > a && b > c) {
        let denom = a - 2.0 * b + c;
        if denom != 0.0 {
            let t = ((a - b) / denom).clamp(0.0, 1.0);
            if t > 0.0 && t < 1.0 {
                let s = 1.0 - t;
                let ab = [s * p0[0] + t * p1[0], s * p0[1] + t * p1[1]];
                let bc = [s * p1[0] + t * p2[0], s * p1[1] + t * p2[1]];
                let mid = [s * ab[0] + t * bc[0], s * ab[1] + t * bc[1]];
                push(p0, ab, mid);
                push(mid, bc, p2);
                return;
            }
        }
    }
    push(p0, p1, p2);
}

fn push_conic_quads(
    p0: [f32; 2],
    p1: [f32; 2],
    p2: [f32; 2],
    w: f32,
    shift: i32,
    edges: &mut [StackEdge; MAX_STACK_EDGES],
    n: &mut usize,
) {
    let k = (w - 1.0) / (4.0 * (1.0 + w));
    let mut err = (k * (p0[0] - 2.0 * p1[0] + p2[0])).hypot(k * (p0[1] - 2.0 * p1[1] + p2[1]));
    let mut pow2 = 0u8;
    while pow2 < 4 && err > 0.25 {
        err *= 0.25;
        pow2 += 1;
    }
    #[allow(clippy::too_many_arguments)]
    fn sub(
        p0: [f32; 2],
        p1: [f32; 2],
        p2: [f32; 2],
        w: f32,
        lvl: u8,
        sh: i32,
        edges: &mut [StackEdge; MAX_STACK_EDGES],
        n: &mut usize,
    ) {
        if lvl == 0 {
            return push_mono_quad(p0, p1, p2, sh, edges, n);
        }
        let sc = 1.0 / (1.0 + w);
        let wp = [w * p1[0], w * p1[1]];
        let mut q0 = [(p0[0] + wp[0]) * sc, (p0[1] + wp[1]) * sc];
        let mut q1 = [(wp[0] + p2[0]) * sc, (wp[1] + p2[1]) * sc];
        let mut mid = [
            (p0[0] + (wp[0] + wp[0]) + p2[0]) * sc * 0.5,
            (p0[1] + (wp[1] + wp[1]) + p2[1]) * sc * 0.5,
        ];
        let between = |a: f32, b: f32, c: f32| (a - b) * (c - b) <= 0.0;
        if between(p0[1], p1[1], p2[1]) {
            if !between(p0[1], mid[1], p2[1]) {
                mid[1] = if (mid[1] - p0[1]).abs() < (mid[1] - p2[1]).abs() {
                    p0[1]
                } else {
                    p2[1]
                };
            }
            if !between(p0[1], q0[1], mid[1]) {
                q0[1] = p0[1];
            }
            if !between(mid[1], q1[1], p2[1]) {
                q1[1] = p2[1];
            }
        }
        let wn = (0.5 + w * 0.5).sqrt();
        sub(p0, q0, mid, wn, lvl - 1, sh, edges, n);
        sub(mid, q1, p2, wn, lvl - 1, sh, edges, n);
    }
    sub(p0, p1, p2, w, pow2.max(1), shift, edges, n);
}

/// Premultiplied source-over with coverage `cov` (0..=255), matching `tiny-skia`'s
/// `(x + 255) >> 8` rounding rule using 2×16-bit SWAR lanes.
#[inline(always)]
fn blend_cov_swar(px: &mut [u8; 4], pm: [u8; 4], pm_rb: u32, pm_ga: u32, cov: u8) {
    const LANES: u32 = 0x00ff_00ff;
    if pm[3] == 255 {
        if cov == 255 {
            *px = pm;
            return;
        }
        let c = u32::from(cov);
        let inv = 255 - c;
        let dw = u32::from_le_bytes(*px);
        let rb = (((dw & LANES) * inv + pm_rb * c + LANES) >> 8) & LANES;
        let ga = ((((dw >> 8) & LANES) * inv + pm_ga * c + LANES) >> 8) & LANES;
        *px = (rb | (ga << 8)).to_le_bytes();
        return;
    }
    let (s_rb, s_ga, s_a) = if cov == 255 {
        (pm_rb, pm_ga, u32::from(pm[3]))
    } else {
        let c = u32::from(cov);
        let rb = ((pm_rb * c + LANES) >> 8) & LANES;
        let ga = ((pm_ga * c + LANES) >> 8) & LANES;
        (rb, ga, ga >> 16)
    };
    let inv = 255 - s_a;
    let dw = u32::from_le_bytes(*px);
    let rb = (s_rb + ((((dw & LANES) * inv + LANES) >> 8) & LANES)) & LANES;
    let ga = (s_ga + (((((dw >> 8) & LANES) * inv + LANES) >> 8) & LANES)) & LANES;
    *px = (rb | (ga << 8)).to_le_bytes();
}

#[inline(always)]
fn premul_swar(color: Color) -> ([u8; 4], u32, u32) {
    const LANES: u32 = 0x00ff_00ff;
    let pm = color.premultiply().to_color_u8();
    let bytes = [pm.red(), pm.green(), pm.blue(), pm.alpha()];
    let w = u32::from_le_bytes(bytes);
    (bytes, w & LANES, (w >> 8) & LANES)
}

#[allow(clippy::too_many_arguments)]
fn fill_edges_tile<const TILE_W: usize>(
    dst: &mut Pixmap,
    edges: &mut [StackEdge],
    x0: i32,
    x1: i32,
    y0: i32,
    y1: i32,
    pm: [u8; 4],
    pm_rb: u32,
    pm_ga: u32,
) {
    let span_w = (x1 - x0) as usize;
    let start_sy = y0 << AA_SHIFT;
    let end_sy = y1 << AA_SHIFT;
    for e in edges.iter_mut() {
        e.advance_to(start_sy);
    }
    // Keep `edges` in original creation order and index live edges via a stack order table
    // sorted by entry scanline `first_y`. Breaking coincident-`x` ties by original edge index
    // preserves exact clip-invariant scanline winding order.
    let mut order = [0u8; MAX_STACK_EDGES];
    let mut n_live = 0usize;
    for (idx, e) in edges.iter().enumerate() {
        if e.first_y < end_sy {
            order[n_live] = idx as u8;
            n_live += 1;
        }
    }
    if n_live == 0 {
        return;
    }
    order[..n_live].sort_unstable_by_key(|&idx| edges[usize::from(idx)].first_y);

    let stride = dst.width() as usize;
    let pixels = dst.data_mut().as_chunks_mut::<4>().0;
    let mut active = [0usize; MAX_STACK_EDGES];
    let mut na = 0usize;
    let mut next_edge = 0usize;
    let mut cov = [0u16; TILE_W];
    let clip_sl = i64::from(x0 << AA_SHIFT);
    let clip_sr = i64::from(x1 << AA_SHIFT);

    for py in y0..y1 {
        let (mut rx0, mut rx1) = (span_w, 0usize);
        for sub in 0..4 {
            let sy = (py << AA_SHIFT) + sub;
            let max_val = if sub == 3 { 63u16 } else { 64 };
            while next_edge < n_live {
                let idx = usize::from(order[next_edge]);
                if edges[idx].first_y > sy {
                    break;
                }
                if edges[idx].last_y >= sy {
                    active[na] = idx;
                    na += 1;
                }
                next_edge += 1;
            }
            if na == 0 {
                continue;
            }
            for i in 1..na {
                let (key, mut j) = (active[i], i);
                let kx = edges[key].x;
                while j > 0 {
                    let prev = active[j - 1];
                    let px = edges[prev].x;
                    if px > kx || (px == kx && prev > key) {
                        active[j] = prev;
                        j -= 1;
                    } else {
                        break;
                    }
                }
                active[j] = key;
            }
            let (mut wind, mut lx) = (0i32, 0i64);
            for &idx in &active[..na] {
                let e = &edges[idx];
                let prev = wind;
                wind += i32::from(e.winding);
                if prev == 0 && wind != 0 {
                    lx = (e.x + 32768) >> 16;
                } else if prev != 0 && wind == 0 {
                    let sl = lx.max(clip_sl);
                    let sr = ((e.x + 32768) >> 16).min(clip_sr);
                    if sr > sl {
                        let px0 = (sl >> AA_SHIFT) as i32;
                        let px1 = ((sr - 1) >> AA_SHIFT) as i32;
                        rx0 = rx0.min((px0 - x0) as usize);
                        rx1 = rx1.max((px1 - x0) as usize + 1);
                        let sl32 = sl as i32;
                        let sr32 = sr as i32;
                        if px0 == px1 {
                            let c = (sr32 - sl32) as u16;
                            cov[(px0 - x0) as usize] += if c == 4 { max_val } else { c << 4 };
                        } else {
                            let c_left = (((px0 + 1) << AA_SHIFT) - sl32) as u16;
                            cov[(px0 - x0) as usize] +=
                                if c_left == 4 { max_val } else { c_left << 4 };
                            let mid_lo = (px0 + 1 - x0) as usize;
                            let mid_hi = (px1 - x0) as usize;
                            for cv in &mut cov[mid_lo..mid_hi] {
                                *cv += max_val;
                            }
                            let c_right = (sr32 - (px1 << AA_SHIFT)) as u16;
                            cov[mid_hi] += if c_right == 4 { max_val } else { c_right << 4 };
                        }
                    }
                }
            }
            let mut keep = 0usize;
            for i in 0..na {
                let idx = active[i];
                let e = &mut edges[idx];
                if sy >= e.last_y {
                    if e.curve_count > 0 && e.step_quad() {
                        active[keep] = idx;
                        keep += 1;
                    } else {
                        e.first_y = i32::MAX;
                        e.last_y = i32::MIN;
                    }
                } else {
                    e.x += e.dx;
                    active[keep] = idx;
                    keep += 1;
                }
            }
            na = keep;
        }
        if rx0 < rx1 {
            let base = py as usize * stride + x0 as usize + rx0;
            let row = &mut pixels[base..base + (rx1 - rx0)];
            for (c, px) in cov[rx0..rx1].iter_mut().zip(row.iter_mut()) {
                let cv = *c;
                *c = 0;
                if cv > 0 {
                    blend_cov_swar(px, pm, pm_rb, pm_ga, (cv - (cv >> 8)) as u8);
                }
            }
        }
    }
}

fn fill_edges_aa(
    dst: &mut Pixmap,
    edges: &mut [StackEdge],
    shape_bounds: Rect,
    clip: Rect,
    color: Color,
) {
    if edges.is_empty() {
        return;
    }
    let (pm, pm_rb, pm_ga) = premul_swar(color);
    if pm[3] == 0 {
        return;
    }
    let Some(r) = shape_bounds
        .intersection(clip)
        .and_then(|r| r.intersection(Rect::pixmap(dst)))
    else {
        return;
    };
    let span_w = (r.right - r.left) as usize;
    if span_w <= SMALL_TILE_W {
        fill_edges_tile::<SMALL_TILE_W>(
            dst, edges, r.left, r.right, r.top, r.bottom, pm, pm_rb, pm_ga,
        );
        return;
    }
    if span_w <= WIDE_TILE_W {
        fill_edges_tile::<WIDE_TILE_W>(
            dst, edges, r.left, r.right, r.top, r.bottom, pm, pm_rb, pm_ga,
        );
        return;
    }
    // Ultra-wide shapes (> 4096 px): tile horizontally using a stack snapshot of edges so
    // arbitrary widths still require zero heap allocations.
    let mut saved = [StackEdge::default(); MAX_STACK_EDGES];
    let n = edges.len();
    saved[..n].copy_from_slice(edges);
    let mut tx = r.left;
    while tx < r.right {
        let tx1 = (tx + WIDE_TILE_W as i32).min(r.right);
        edges.copy_from_slice(&saved[..n]);
        fill_edges_tile::<WIDE_TILE_W>(dst, edges, tx, tx1, r.top, r.bottom, pm, pm_rb, pm_ga);
        tx = tx1;
    }
}

/// Fill an axis-aligned rectangle with anti-aliased edges, zero heap allocations.
pub fn fill_rect(dst: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, color: Color) {
    fill_rect_clipped(dst, x, y, w, h, color, Rect::pixmap(dst));
}

/// Clip-aware version of [`fill_rect`].
pub fn fill_rect_clipped(
    dst: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    color: Color,
    clip: Rect,
) {
    if !x.is_finite() || !y.is_finite() || !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0
    {
        return;
    }
    let (x1, y1) = (x + w, y + h);
    if !valid_point([x, y]) || !valid_point([x1, y1]) {
        return;
    }
    let (pm, pm_rb, pm_ga) = premul_swar(color);
    if pm[3] == 0 {
        return;
    }
    // Fast path for pixel-aligned rectangles: pure fill / SWAR blend without scan conversion.
    if x.fract() == 0.0 && y.fract() == 0.0 && w.fract() == 0.0 && h.fract() == 0.0 {
        let rect = Rect::new(x as i32, y as i32, x1 as i32, y1 as i32);
        let Some(r) = rect
            .intersection(clip)
            .and_then(|r| r.intersection(Rect::pixmap(dst)))
        else {
            return;
        };
        let stride = dst.width() as usize;
        let pixels = dst.data_mut().as_chunks_mut::<4>().0;
        let span = (r.right - r.left) as usize;
        for py in r.top..r.bottom {
            let start = py as usize * stride + r.left as usize;
            let row = &mut pixels[start..start + span];
            if pm[3] == 255 {
                row.fill(pm);
            } else {
                for px in row {
                    blend_cov_swar(px, pm, pm_rb, pm_ga, 255);
                }
            }
        }
        return;
    }
    fill_poly_clipped(dst, &[[x, y], [x1, y], [x1, y1], [x, y1]], color, clip);
}

/// Fill a rounded rectangle with quadratic corners (matching `tiny-skia` `quad_to` corners),
/// zero heap allocations at any width.
pub fn fill_rrect(dst: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, radius: f32, color: Color) {
    fill_rrect_clipped(dst, x, y, w, h, radius, color, Rect::pixmap(dst));
}

/// Clip-aware version of [`fill_rrect`].
#[allow(clippy::too_many_arguments)]
pub fn fill_rrect_clipped(
    dst: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    radius: f32,
    color: Color,
    clip: Rect,
) {
    if !x.is_finite()
        || !y.is_finite()
        || !w.is_finite()
        || !h.is_finite()
        || !radius.is_finite()
        || w <= 0.0
        || h <= 0.0
    {
        return;
    }
    let (x1, y1) = (x + w, y + h);
    if !valid_point([x, y]) || !valid_point([x1, y1]) {
        return;
    }
    let r = radius.max(0.0).min(w * 0.5).min(h * 0.5);
    if r <= 0.0 {
        fill_rect_clipped(dst, x, y, w, h, color, clip);
        return;
    }
    let mut edges = [StackEdge::default(); MAX_STACK_EDGES];
    let mut n = 0usize;
    for (a, b) in [
        ([x + r, y], [x1 - r, y]),
        ([x1, y + r], [x1, y1 - r]),
        ([x1 - r, y1], [x + r, y1]),
        ([x, y1 - r], [x, y + r]),
    ] {
        if let Some(e) = StackEdge::new_line(a, b, AA_SHIFT) {
            edges[n] = e;
            n += 1;
        }
    }
    for (a, b, c) in [
        ([x1 - r, y], [x1, y], [x1, y + r]),
        ([x1, y1 - r], [x1, y1], [x1 - r, y1]),
        ([x + r, y1], [x, y1], [x, y1 - r]),
        ([x, y + r], [x, y], [x + r, y]),
    ] {
        push_mono_quad(a, b, c, AA_SHIFT, &mut edges, &mut n);
    }
    let bounds = Rect::new(
        x.floor() as i32 - 1,
        y.floor() as i32 - 1,
        x1.ceil() as i32 + 1,
        y1.ceil() as i32 + 1,
    );
    fill_edges_aa(dst, &mut edges[..n], bounds, clip, color);
}

/// Fill a closed polygon with winding rule and 4×4 AA. Zero heap allocations for polygons
/// with up to 96 vertices.
pub fn fill_poly(dst: &mut Pixmap, pts: &[[f32; 2]], color: Color) {
    fill_poly_clipped(dst, pts, color, Rect::pixmap(dst));
}

/// Clip-aware version of [`fill_poly`].
pub fn fill_poly_clipped(dst: &mut Pixmap, pts: &[[f32; 2]], color: Color, clip: Rect) {
    if pts.len() < 3 || !pts.iter().copied().all(valid_point) {
        return;
    }
    if pts.len() > MAX_STACK_EDGES {
        let Some(r) = clip.intersection(Rect::pixmap(dst)) else {
            return;
        };
        let mut pb = PathBuilder::new();
        pb.move_to(pts[0][0], pts[0][1]);
        for &p in &pts[1..] {
            pb.line_to(p[0], p[1]);
        }
        pb.close();
        if let Some(path) = pb.finish() {
            let mut paint = Paint {
                anti_alias: true,
                ..Paint::default()
            };
            paint.set_color(color);
            if r == Rect::pixmap(dst) {
                dst.fill_path(
                    &path,
                    &paint,
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            } else if let Some(mut mask) = crate::tiny_skia::Mask::new(dst.width(), dst.height()) {
                let mut mpb = PathBuilder::new();
                if let Some(rr) = crate::tiny_skia::Rect::from_ltrb(
                    r.left as f32,
                    r.top as f32,
                    r.right as f32,
                    r.bottom as f32,
                ) {
                    mpb.push_rect(rr);
                    if let Some(mp) = mpb.finish() {
                        mask.fill_path(&mp, FillRule::Winding, false, Transform::identity());
                        dst.fill_path(
                            &path,
                            &paint,
                            FillRule::Winding,
                            Transform::identity(),
                            Some(&mask),
                        );
                    }
                }
            }
        }
        return;
    }
    let mut edges = [StackEdge::default(); MAX_STACK_EDGES];
    let mut n = 0usize;
    let (mut x0, mut y0, mut x1, mut y1) = (
        f32::INFINITY,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NEG_INFINITY,
    );
    for i in 0..pts.len() {
        let p = pts[i];
        x0 = x0.min(p[0]);
        y0 = y0.min(p[1]);
        x1 = x1.max(p[0]);
        y1 = y1.max(p[1]);
        if let Some(e) = StackEdge::new_line(p, pts[(i + 1) % pts.len()], AA_SHIFT) {
            edges[n] = e;
            n += 1;
        }
    }
    let bounds = Rect::new(
        x0.floor() as i32 - 1,
        y0.floor() as i32 - 1,
        x1.ceil() as i32 + 1,
        y1.ceil() as i32 + 1,
    );
    fill_edges_aa(dst, &mut edges[..n], bounds, clip, color);
}

/// Stroke a line segment with round end-caps and 4×4 AA, zero heap allocations.
///
/// Widths at or below one pixel use the geometric stroke outline. In this range
/// `tiny-skia` may attenuate a hairline instead, producing different coverage.
pub fn stroke_round_line(dst: &mut Pixmap, a: [f32; 2], b: [f32; 2], width: f32, color: Color) {
    stroke_round_line_clipped(dst, a, b, width, color, Rect::pixmap(dst));
}

/// Clip-aware version of [`stroke_round_line`].
pub fn stroke_round_line_clipped(
    dst: &mut Pixmap,
    a: [f32; 2],
    b: [f32; 2],
    width: f32,
    color: Color,
    clip: Rect,
) {
    if !valid_point(a) || !valid_point(b) || !width.is_finite() || width <= 0.0 || width > MAX_COORD
    {
        return;
    }
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len = dx.hypot(dy);
    if len <= 1e-6 {
        fill_circle_clipped(dst, a[0], a[1], width * 0.5, color, clip);
        return;
    }
    let r = width * 0.5;
    let (ux, uy) = (dx / len * r, dy / len * r);
    let (nx, ny) = (-uy, ux);
    let (ap, an, bp, bn) = (
        [a[0] + nx, a[1] + ny],
        [a[0] - nx, a[1] - ny],
        [b[0] + nx, b[1] + ny],
        [b[0] - nx, b[1] - ny],
    );
    let (at, bt, w) = (
        [a[0] - ux, a[1] - uy],
        [b[0] + ux, b[1] + uy],
        std::f32::consts::FRAC_1_SQRT_2,
    );
    let mut edges = [StackEdge::default(); MAX_STACK_EDGES];
    let mut n = 0usize;
    for (p0, p1) in [(ap, bp), (bn, an)] {
        if let Some(e) = StackEdge::new_line(p0, p1, AA_SHIFT) {
            edges[n] = e;
            n += 1;
        }
    }
    for (p0, p1, p2) in [
        (bp, [bt[0] + nx, bt[1] + ny], bt),
        (bt, [bt[0] - nx, bt[1] - ny], bn),
        (an, [at[0] - nx, at[1] - ny], at),
        (at, [at[0] + nx, at[1] + ny], ap),
    ] {
        push_conic_quads(p0, p1, p2, w, AA_SHIFT, &mut edges, &mut n);
    }
    let bounds = Rect::new(
        (a[0].min(b[0]) - r).floor() as i32 - 1,
        (a[1].min(b[1]) - r).floor() as i32 - 1,
        (a[0].max(b[0]) + r).ceil() as i32 + 1,
        (a[1].max(b[1]) + r).ceil() as i32 + 1,
    );
    fill_edges_aa(dst, &mut edges[..n], bounds, clip, color);
}

/// Fill a circle with 4×4 AA matching `tiny-skia`'s conic circle decomposition, zero heap
/// allocations at any diameter.
pub fn fill_circle(dst: &mut Pixmap, cx: f32, cy: f32, radius: f32, color: Color) {
    fill_circle_clipped(dst, cx, cy, radius, color, Rect::pixmap(dst));
}

/// Clip-aware version of [`fill_circle`].
pub fn fill_circle_clipped(
    dst: &mut Pixmap,
    cx: f32,
    cy: f32,
    radius: f32,
    color: Color,
    clip: Rect,
) {
    if !valid_point([cx, cy]) || !radius.is_finite() || radius <= 0.0 || radius > MAX_COORD {
        return;
    }
    let (l, t, ri, b) = (
        cx - radius,
        cy - radius,
        (cx - radius) + (radius + radius),
        (cy - radius) + (radius + radius),
    );
    if !valid_point([l, t]) || !valid_point([ri, b]) {
        return;
    }
    let (mx, my) = (l * 0.5 + ri * 0.5, t * 0.5 + b * 0.5);
    let oval = [[mx, b], [l, my], [mx, t], [ri, my]];
    let rect = [[ri, b], [l, b], [l, t], [ri, t]];
    let mut edges = [StackEdge::default(); MAX_STACK_EDGES];
    let mut n = 0usize;
    let mut prev = oval[3];
    for (&rp, &op) in rect.iter().zip(oval.iter()) {
        push_conic_quads(
            prev,
            rp,
            op,
            std::f32::consts::FRAC_1_SQRT_2,
            AA_SHIFT,
            &mut edges,
            &mut n,
        );
        prev = op;
    }
    let bounds = Rect::new(
        l.floor() as i32,
        t.floor() as i32,
        ri.ceil() as i32,
        b.ceil() as i32,
    );
    fill_edges_aa(dst, &mut edges[..n], bounds, clip, color);
}
