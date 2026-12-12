//! L1-resident sprite cells for zero-allocation rotated/scaled bilinear stamping, and
//! compacted run-length-encoded pixel layers for fast sparse compositing over multi-rect
//! dirty regions.

use crate::{Damage, Rect, compose, tiny_skia::Pixmap};

const LANES: u64 = 0x00ff_00ff_00ff_00ff;
const ROUND: u64 = 0x0080_0080_0080_0080;

#[inline(always)]
fn lanes_u32(w: u32) -> u64 {
    let w = u64::from(w);
    (w | (w << 24)) & LANES
}

#[inline(always)]
fn chord(cx: f32, x0: i32, x1: i32, r2: f32, dy: f32, pad: f32) -> Option<(i32, i32)> {
    let rem = r2 - dy * dy;
    if rem <= 0.0 {
        return None;
    }
    let s = rem.sqrt();
    let a = ((cx - s - pad).floor() as i32).max(x0);
    let b = ((cx + s + pad).ceil() as i32).min(x1);
    (a < b).then_some((a, b))
}

#[inline(always)]
fn clip_axis(v0: f64, dv: f64, lim: f64, lo: &mut i32, hi: &mut i32) {
    // Solve 0 <= v0 + k * dv < lim for integer k before quantising the
    // sampler step. Rounding 1/scale first can move a pixel on either edge.
    if dv > 0.0 {
        *lo = (*lo).max((-v0 / dv).ceil() as i32);
        *hi = (*hi).min(((lim - v0) / dv).ceil() as i32);
    } else if dv < 0.0 {
        *lo = (*lo).max((((lim - v0) / dv).floor() + 1.0) as i32);
        *hi = (*hi).min(((-v0 / dv).floor() + 1.0) as i32);
    } else if !(0.0..lim).contains(&v0) {
        *lo = *hi;
    }
}

// Keep extra precision for long rotated spans and room for dimensions beyond 32767.
const FRAC_BITS: u32 = 30;
const ONE: i64 = 1 << FRAC_BITS;

/// After footprint clipping and the half-texel shift, the first tap can be -1
/// and the second can be one past the end. Repeat the edge texel in either case.
#[inline(always)]
fn taps(t: i64, last: usize) -> (usize, usize, u64) {
    let i = t >> FRAC_BITS;
    let f = (t >> (FRAC_BITS - 8)) & 255;
    if (i as usize) < last {
        (i as usize, i as usize + 1, f as u64)
    } else {
        let edge = if i < 0 { 0 } else { last };
        (edge, edge, 0)
    }
}

/// Bilinear-sample four premultiplied `u32` RGBA texels in 4×16-bit SWAR lanes and
/// source-over blend onto an opaque destination pixel `px`.
#[inline(always)]
fn stamp_px(px: &mut [u8; 4], w00: u32, w10: u32, w01: u32, w11: u32, fx: u64, fy: u64) {
    if (w00 | w10 | w01 | w11) == 0 {
        return;
    }
    let ifx = 256 - fx;
    let t0 = ((lanes_u32(w00) * ifx + lanes_u32(w10) * fx + ROUND) >> 8) & LANES;
    let t1 = ((lanes_u32(w01) * ifx + lanes_u32(w11) * fx + ROUND) >> 8) & LANES;
    let fg = ((t0 * (256 - fy) + t1 * fy + ROUND) >> 8) & LANES;
    let al = fg >> 48;
    if al == 0 {
        return;
    }
    let rgb = if al == 255 {
        fg
    } else {
        let t = lanes_u32(u32::from_le_bytes(*px)) * (255 - al) + ROUND;
        fg + (((t + ((t >> 8) & LANES)) >> 8) & LANES)
    };
    *px = ((rgb | (rgb >> 24)) as u32 | 0xff00_0000).to_le_bytes();
}

/// An L1-friendly `u32`-packed premultiplied RGBA sprite cell with a precomputed tight
/// alpha bounding radius around its centre for fast rotated and scaled bilinear stamping.
#[derive(Clone, Debug)]
pub struct SpriteCell {
    width: u32,
    height: u32,
    pixels: Box<[u32]>,
    radius: f32,
}

impl SpriteCell {
    /// Pack a `Pixmap` into a `SpriteCell`, computing the tightest non-transparent radius
    /// around its geometric centre plus bilinear margin.
    pub fn from_pixmap(image: &Pixmap) -> Self {
        let (w, h) = (image.width(), image.height());
        let (cx, cy) = ((w as f32 - 1.0) * 0.5, (h as f32 - 1.0) * 0.5);
        let mut r2 = 0.0f32;
        let mut has_opaque = false;
        let mut pixels = vec![0u32; (w as usize) * (h as usize)].into_boxed_slice();
        for (y, row) in image
            .data()
            .as_chunks::<4>()
            .0
            .chunks_exact(w as usize)
            .enumerate()
        {
            let dy = y as f32 - cy;
            let dst_row = &mut pixels[y * w as usize..(y + 1) * w as usize];
            for (x, &p) in row.iter().enumerate() {
                if p[3] != 0 {
                    has_opaque = true;
                    let dx = x as f32 - cx;
                    r2 = r2.max(dx * dx + dy * dy);
                }
                dst_row[x] = u32::from_le_bytes(p);
            }
        }
        Self {
            width: w,
            height: h,
            pixels,
            radius: if has_opaque { r2.sqrt() + 1.5 } else { 0.0 },
        }
    }

    /// Slice a regular sprite sheet (`cols` cells per row, each `cell_w` × `cell_h`) into
    /// `count` L1-resident `SpriteCell`s without allocating intermediate `Pixmap`s.
    pub fn slice_grid(
        sheet: &Pixmap,
        cell_w: u32,
        cell_h: u32,
        cols: u32,
        count: usize,
    ) -> Vec<Self> {
        if cell_w == 0 || cell_h == 0 || cols == 0 || count == 0 {
            return Vec::new();
        }
        let sheet_w = sheet.width() as usize;
        let sheet_h = sheet.height() as usize;
        let cw = cell_w as usize;
        let ch = cell_h as usize;
        let src = sheet.data().as_chunks::<4>().0;
        let (cx, cy) = ((cell_w as f32 - 1.0) * 0.5, (cell_h as f32 - 1.0) * 0.5);
        let mut out = Vec::with_capacity(count);
        for idx in 0..count {
            let ox = (idx % cols as usize) * cw;
            let oy = (idx / cols as usize) * ch;
            if ox + cw > sheet_w || oy + ch > sheet_h {
                break;
            }
            let mut r2 = 0.0f32;
            let mut has_opaque = false;
            let mut pixels = vec![0u32; cw * ch].into_boxed_slice();
            for y in 0..ch {
                let dy = y as f32 - cy;
                let s_row = &src[(oy + y) * sheet_w + ox..(oy + y) * sheet_w + ox + cw];
                let d_row = &mut pixels[y * cw..(y + 1) * cw];
                for (x, &p) in s_row.iter().enumerate() {
                    if p[3] != 0 {
                        has_opaque = true;
                        let dx = x as f32 - cx;
                        r2 = r2.max(dx * dx + dy * dy);
                    }
                    d_row[x] = u32::from_le_bytes(p);
                }
            }
            out.push(Self {
                width: cell_w,
                height: cell_h,
                pixels,
                radius: if has_opaque { r2.sqrt() + 1.5 } else { 0.0 },
            });
        }
        out
    }

    pub const fn width(&self) -> u32 {
        self.width
    }

    pub const fn height(&self) -> u32 {
        self.height
    }

    /// Tight non-transparent bounding radius around the cell centre, in cell pixels.
    pub const fn radius(&self) -> f32 {
        self.radius
    }

    /// Stamp this sprite cell centred at `center` with uniform `scale` and clockwise
    /// rotation `angle_rad` onto an opaque `dst` pixmap inside `clip`, with zero heap
    /// allocations.
    pub fn stamp(
        &self,
        dst: &mut Pixmap,
        center: [f32; 2],
        scale: f32,
        angle_rad: f32,
        clip: Rect,
    ) {
        if self.radius <= 0.0
            || self.width == 0
            || self.height == 0
            || !center[0].is_finite()
            || !center[1].is_finite()
            || !scale.is_finite()
            || scale <= 1e-6
            || !angle_rad.is_finite()
        {
            return;
        }
        let rad = self.radius * scale;
        if !rad.is_finite() || rad > 65536.0 {
            return;
        }
        let [cx, cy] = center;
        let shape = Rect::new(
            (cx - rad).floor() as i32,
            (cy - rad).floor() as i32,
            (cx + rad).ceil() as i32,
            (cy + rad).ceil() as i32,
        );
        let Some(r) = shape
            .intersection(clip)
            .and_then(|r| r.intersection(Rect::pixmap(dst)))
        else {
            return;
        };

        let (sin, cos) = angle_rad.sin_cos();
        if self.width == 1 || self.height == 1 {
            // Inverse-map pixel centres into the half-open cell. Only the long
            // axis needs interpolation. For a single texel both taps coincide.
            let (w, h) = (self.width as f32, self.height as f32);
            let last = self.pixels.len() - 1;
            let stride = dst.width() as usize;
            let pixels = dst.data_mut().as_chunks_mut::<4>().0;
            for y in r.top..r.bottom {
                let dy = y as f32 + 0.5 - cy;
                let row = y as usize * stride;
                let out = &mut pixels[row + r.left as usize..row + r.right as usize];
                for (i, px) in out.iter_mut().enumerate() {
                    let dx = (r.left as usize + i) as f32 + 0.5 - cx;
                    let u = (cos * dx + sin * dy) / scale + w * 0.5;
                    let v = (cos * dy - sin * dx) / scale + h * 0.5;
                    if !(0.0..w).contains(&u) || !(0.0..h).contains(&v) {
                        continue;
                    }
                    let along = if self.width == 1 { v } else { u };
                    let t = (along - 0.5).clamp(0.0, last as f32);
                    let ix = (t as usize).min(last);
                    let f = ((t - ix as f32) * 256.0) as u64;
                    let a = self.pixels[ix];
                    let b = self.pixels[(ix + 1).min(last)];
                    stamp_px(px, a, b, a, b, f, 0);
                }
            }
            return;
        }

        // Clip in scaled cell coordinates. The inner loop only needs fixed-point
        // additions and the usual 8-bit weights for the packed bilinear blend.
        let (cos, sin, scale) = (f64::from(cos), f64::from(sin), f64::from(scale));
        let lim_u = f64::from(self.width) * scale;
        let lim_v = f64::from(self.height) * scale;
        let step = ONE as f64 / scale;
        let du = (cos * step).round() as i64;
        let dv = (-sin * step).round() as i64;
        let max_ix = (self.width - 1) as usize;
        let max_iy = (self.height - 1) as usize;
        let cw = self.width as usize;
        let r2 = (rad + 1.5) * (rad + 1.5);
        let stride = dst.width() as usize;
        let dst_pixels = dst.data_mut().as_chunks_mut::<4>().0;

        for j in r.top..r.bottom {
            let dy = f64::from(j) + 0.5 - f64::from(cy);
            // Anchor the fixed-point walk at the same chord origin for every
            // dirty rectangle. Restarting it at a clip edge changes weights.
            let Some((rx0, rx1)) = chord(cx, shape.left, r.right, r2, dy as f32, 0.5) else {
                continue;
            };
            let dx = f64::from(rx0) + 0.5 - f64::from(cx);
            let u0 = lim_u * 0.5 + (cos * dx + sin * dy);
            let v0 = lim_v * 0.5 + (cos * dy - sin * dx);
            let (mut k0, mut k1) = ((r.left - rx0).max(0), rx1 - rx0);
            clip_axis(u0, cos, lim_u, &mut k0, &mut k1);
            clip_axis(v0, -sin, lim_v, &mut k0, &mut k1);
            if k0 >= k1 {
                continue;
            }
            let mut u = (u0 * step).round() as i64 + i64::from(k0) * du - ONE / 2;
            let mut v = (v0 * step).round() as i64 + i64::from(k0) * dv - ONE / 2;
            let start = j as usize * stride + (rx0 + k0) as usize;
            let out = &mut dst_pixels[start..start + (k1 - k0) as usize];
            if dv == 0 {
                let (iy, jy, fy) = taps(v, max_iy);
                let r0 = &self.pixels[iy * cw..(iy + 1) * cw];
                let r1 = &self.pixels[jy * cw..(jy + 1) * cw];
                for px in out {
                    let (ix, jx, fx) = taps(u, max_ix);
                    u += du;
                    stamp_px(px, r0[ix], r0[jx], r1[ix], r1[jx], fx, fy);
                }
            } else {
                for px in out {
                    let (ix, jx, fx) = taps(u, max_ix);
                    let (iy, jy, fy) = taps(v, max_iy);
                    u += du;
                    v += dv;
                    let row0 = iy * cw;
                    let row1 = jy * cw;
                    stamp_px(
                        px,
                        self.pixels[row0 + ix],
                        self.pixels[row0 + jx],
                        self.pixels[row1 + ix],
                        self.pixels[row1 + jx],
                        fx,
                        fy,
                    );
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct CompactRun {
    y: i32,
    left: i32,
    offset: usize,
    len: u32,
    opaque: bool,
}

/// An L1-hot compacted run-length-encoded premultiplied pixel layer storing only
/// non-transparent runs contiguously in memory (ideal for sparse overlays such as patch
/// cables, drop shadows, or dial legends).
///
/// Unlike [`crate::Sparse`], `CompactLayer` discards transparent pixels entirely and uses
/// rounded division by 255 matching [`crate::over`].
#[derive(Clone, Debug, Default)]
pub struct CompactLayer {
    bounds: Rect,
    runs: Vec<CompactRun>,
    pixels: Vec<[u8; 4]>,
}

impl CompactLayer {
    /// Extract all non-transparent runs of `image` into compact contiguous storage.
    pub fn new(image: &Pixmap) -> Self {
        let w = image.width() as usize;
        let mut runs = Vec::new();
        let mut pixels = Vec::new();
        let (mut min_x, mut min_y, mut max_x, mut max_y) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);

        for (y, row) in image.data().as_chunks::<4>().0.chunks_exact(w).enumerate() {
            let mut x = 0;
            while x < w {
                if row[x][3] == 0 {
                    x += 1;
                    continue;
                }
                let start = x;
                let mut all_opaque = row[x][3] == 255;
                x += 1;
                while x < w && row[x][3] != 0 {
                    all_opaque &= row[x][3] == 255;
                    x += 1;
                }
                let yi = y as i32;
                let left = start as i32;
                let right = x as i32;
                min_x = min_x.min(left);
                min_y = min_y.min(yi);
                max_x = max_x.max(right);
                max_y = max_y.max(yi + 1);
                runs.push(CompactRun {
                    y: yi,
                    left,
                    offset: pixels.len(),
                    len: (x - start) as u32,
                    opaque: all_opaque,
                });
                pixels.extend_from_slice(&row[start..x]);
            }
        }
        let bounds = if runs.is_empty() {
            Rect::default()
        } else {
            Rect::new(min_x, min_y, max_x, max_y)
        };
        Self {
            bounds,
            runs,
            pixels,
        }
    }

    /// Tight bounding rectangle of non-transparent pixels in layer-local coordinates.
    pub const fn bounds(&self) -> Rect {
        self.bounds
    }

    pub fn is_empty(&self) -> bool {
        self.runs.is_empty()
    }

    /// Number of stored non-transparent pixels.
    pub fn pixel_count(&self) -> usize {
        self.pixels.len()
    }

    /// Premultiplied source-over (rounded division by 255) onto `dst` at `at`, clipped to
    /// `clip`, with zero heap allocations.
    pub fn over(&self, dst: &mut Pixmap, at: (i32, i32), clip: Rect) {
        if self.runs.is_empty() {
            return;
        }
        let placed = Rect::new(
            at.0.saturating_add(self.bounds.left),
            at.1.saturating_add(self.bounds.top),
            at.0.saturating_add(self.bounds.right),
            at.1.saturating_add(self.bounds.bottom),
        );
        let Some(r) = clip
            .intersection(Rect::pixmap(dst))
            .and_then(|r| r.intersection(placed))
        else {
            return;
        };
        let top = i64::from(r.top) - i64::from(at.1);
        let first = self.runs.partition_point(|run| i64::from(run.y) < top);
        let dst_w = dst.width() as usize;
        let dst_pixels = dst.data_mut().as_chunks_mut::<4>().0;

        for run in &self.runs[first..] {
            let y = i64::from(run.y) + i64::from(at.1);
            if y >= i64::from(r.bottom) {
                break;
            }
            let run_left = i64::from(run.left) + i64::from(at.0);
            let run_right = run_left + i64::from(run.len);
            let left = run_left.max(i64::from(r.left));
            let right = run_right.min(i64::from(r.right));
            if right <= left {
                continue;
            }
            let n = (right - left) as usize;
            let si = run.offset + (left - run_left) as usize;
            let di = y as usize * dst_w + left as usize;
            let src = &self.pixels[si..si + n];
            let out = &mut dst_pixels[di..di + n];
            if run.opaque {
                out.copy_from_slice(src);
            } else {
                blend_compact_row(out, src);
            }
        }
    }

    /// Composite over multiple damage rectangles in one scanline pass without double-blending
    /// pixels where damage rectangles overlap, with zero heap allocations.
    pub fn over_damage(&self, dst: &mut Pixmap, at: (i32, i32), damage: &Damage) {
        if self.runs.is_empty() || damage.is_empty() {
            return;
        }
        let placed = Rect::new(
            at.0.saturating_add(self.bounds.left),
            at.1.saturating_add(self.bounds.top),
            at.0.saturating_add(self.bounds.right),
            at.1.saturating_add(self.bounds.bottom),
        );
        let Some(frame_box) = placed.intersection(Rect::pixmap(dst)) else {
            return;
        };
        let mut clips = [Rect::default(); 64];
        let mut nc = 0usize;
        let (mut y0, mut y1) = (i32::MAX, i32::MIN);
        for r in damage
            .rects()
            .iter()
            .filter_map(|r| r.intersection(frame_box))
        {
            y0 = y0.min(r.top);
            y1 = y1.max(r.bottom);
            if nc < clips.len() {
                clips[nc] = r;
            }
            nc += 1;
        }
        if nc == 0 {
            return;
        }
        if nc == 1 {
            self.over(dst, at, clips[0]);
            return;
        }
        let top = i64::from(y0) - i64::from(at.1);
        let first = self.runs.partition_point(|run| i64::from(run.y) < top);
        let dst_w = dst.width() as usize;
        let dst_pixels = dst.data_mut().as_chunks_mut::<4>().0;
        let mut ivs = [(0i32, 0i32); 64];

        for run in &self.runs[first..] {
            let y64 = i64::from(run.y) + i64::from(at.1);
            if y64 >= i64::from(y1) {
                break;
            }
            let y = y64 as i32;
            let run_left = i64::from(run.left) + i64::from(at.0);
            let run_right = run_left + i64::from(run.len);
            let mut draw = |x: i32, end: i32| {
                let n = (end - x) as usize;
                let si = run.offset + (i64::from(x) - run_left) as usize;
                let di = y as usize * dst_w + x as usize;
                let src = &self.pixels[si..si + n];
                let out = &mut dst_pixels[di..di + n];
                if run.opaque {
                    out.copy_from_slice(src);
                } else {
                    blend_compact_row(out, src);
                }
            };
            if nc > clips.len() {
                // Find the next covered interval directly. Advance past every
                // blended pixel even when the rectangles overlap or are unsorted.
                let mut x = run_left.max(i64::from(frame_box.left)) as i32;
                let end = run_right.min(i64::from(frame_box.right)) as i32;
                while x < end {
                    let Some(r) = damage
                        .rects()
                        .iter()
                        .filter(|c| c.top <= y && y < c.bottom && c.right > x && c.left < end)
                        .min_by_key(|c| c.left)
                    else {
                        break;
                    };
                    let right = r.right.min(end);
                    draw(x.max(r.left), right);
                    x = right;
                }
                continue;
            }
            let mut ni = 0usize;
            for c in &clips[..nc] {
                if c.top <= y && y < c.bottom {
                    let lo = run_left.max(i64::from(c.left));
                    let hi = run_right.min(i64::from(c.right));
                    if lo < hi {
                        ivs[ni] = (lo as i32, hi as i32);
                        ni += 1;
                    }
                }
            }
            if ni > 1 {
                ivs[..ni].sort_unstable();
            }
            let mut until = i32::MIN;
            for &(s, e) in &ivs[..ni] {
                let x = until.max(s);
                if x < e {
                    draw(x, e);
                    until = e;
                }
            }
        }
    }
}

#[inline]
fn blend_compact_row(dst: &mut [[u8; 4]], src: &[[u8; 4]]) {
    const ALPHAS: u64 = 0xff00_0000_ff00_0000;
    let (dst_blocks, dst_rest) = dst.as_chunks_mut::<16>();
    let (src_blocks, src_rest) = src.as_chunks::<16>();
    for (d, s) in dst_blocks.iter_mut().zip(src_blocks) {
        let (_, all) = compose::alpha_bounds(s);
        if all & ALPHAS == ALPHAS {
            d.copy_from_slice(s);
            continue;
        }
        for (dp, sp) in d.iter_mut().zip(s) {
            *dp = compose::blend_pixel(*dp, *sp);
        }
    }
    for (dp, sp) in dst_rest.iter_mut().zip(src_rest) {
        *dp = compose::blend_pixel(*dp, *sp);
    }
}
