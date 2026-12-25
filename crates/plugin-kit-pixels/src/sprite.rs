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
                // Pixel-aligned 1:1 unrotated fast path: every tap lands on exact texels
                // with zero bilinear interpolation (`fx == 0 && fy == 0`).
                if du == ONE && fy == 0 && (u & (ONE - 1)) == 0 {
                    let i0 = u >> FRAC_BITS;
                    let i_last = i0 + (out.len() as i64 - 1);
                    if i0 >= 0 && i_last <= max_ix as i64 {
                        let src = &r0[i0 as usize..i0 as usize + out.len()];
                        stamp_row_1to1_opaque_dst(out, src);
                        continue;
                    }
                }
                if fy == 0 {
                    for px in out {
                        let (ix, jx, fx) = taps(u, max_ix);
                        u += du;
                        stamp_px_h(px, r0[ix], r0[jx], fx);
                    }
                } else {
                    for px in out {
                        let (ix, jx, fx) = taps(u, max_ix);
                        u += du;
                        stamp_px(px, r0[ix], r0[jx], r1[ix], r1[jx], fx, fy);
                    }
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

/// Horizontal-only bilinear stamp (`fy == 0`) onto an opaque destination pixel.
#[inline(always)]
fn stamp_px_h(px: &mut [u8; 4], w00: u32, w10: u32, fx: u64) {
    if (w00 | w10) == 0 {
        return;
    }
    let fg = if fx == 0 {
        lanes_u32(w00)
    } else {
        ((lanes_u32(w00) * (256 - fx) + lanes_u32(w10) * fx + ROUND) >> 8) & LANES
    };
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

/// Exact 1:1 unrotated pixel-aligned stamp onto an opaque destination row, matching
/// `stamp_px(..., fx=0, fy=0)` bit-for-bit with 16-pixel transparent-skip / opaque-copy
/// and 4-pixel SWAR SIMD blending.
#[inline]
fn stamp_row_1to1_opaque_dst(dst: &mut [[u8; 4]], src: &[u32]) {
    #[inline(always)]
    fn blend_one(px: &mut [u8; 4], sw: u32) {
        let alpha = sw >> 24;
        if alpha == 0 {
            return;
        }
        if alpha == 255 {
            *px = sw.to_le_bytes();
            return;
        }
        const L32: u32 = 0x00ff_00ff;
        let dw = u32::from_le_bytes(*px);
        let keep = 255 - alpha;
        let retained = |lanes: u32| {
            let t = lanes * keep + 0x0080_0080;
            ((t + ((t >> 8) & L32)) >> 8) & L32
        };
        let rb = ((sw & L32) + retained(dw & L32)) & L32;
        let g = ((((sw >> 8) & 0xff) + (retained((dw >> 8) & 0xff) & 0xff)) & 0xff) << 8;
        *px = (rb | g | 0xff00_0000).to_le_bytes();
    }

    let (d_blocks, d_rest) = dst.as_chunks_mut::<16>();
    let (s_blocks, s_rest) = src.as_chunks::<16>();
    for (db, sb) in d_blocks.iter_mut().zip(s_blocks) {
        let mut any = 0u32;
        let mut all = u32::MAX;
        for &w in sb {
            any |= w;
            all &= w;
        }
        if any & 0xff00_0000 == 0 {
            continue;
        }
        if all & 0xff00_0000 == 0xff00_0000 {
            for (d, &w) in db.iter_mut().zip(sb) {
                *d = w.to_le_bytes();
            }
            continue;
        }
        for (d, &w) in db.iter_mut().zip(sb) {
            blend_one(d, w);
        }
    }
    for (d, &w) in d_rest.iter_mut().zip(s_rest) {
        blend_one(d, w);
    }
}

#[derive(Clone, Copy, Debug)]
struct CompactRun {
    y: i32,
    left: i32,
    offset: usize,
    len: u32,
    /// Offset from `left` to the longest contiguous opaque span within this run.
    /// `u16::MAX` is a sentinel meaning the entire run is opaque (even when `len > u16::MAX`).
    opaque_off: u16,
    /// Length of the longest contiguous opaque span (`0` when no opaque interior exists).
    opaque_len: u16,
}

impl CompactRun {
    const ALL_OPAQUE_SENTINEL: u16 = u16::MAX;

    #[inline(always)]
    const fn is_all_opaque(self) -> bool {
        self.opaque_off == Self::ALL_OPAQUE_SENTINEL
    }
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
            const ALPHAS: u64 = 0xff00_0000_ff00_0000;
            let mut x = 0;
            while x < w {
                while let Some(chunk) = row[x..].first_chunk::<16>() {
                    let (any, _) = compose::alpha_bounds(chunk);
                    if any & ALPHAS == 0 {
                        x += 16;
                    } else {
                        break;
                    }
                }
                while x < w && row[x][3] == 0 {
                    x += 1;
                }
                if x >= w {
                    break;
                }
                let start = x;
                let mut all_opaque = true;
                let (mut best_op_lo, mut best_op_hi) = (start, start);
                let mut cur_op_lo = usize::MAX;
                while let Some(chunk) = row[x..].first_chunk::<16>() {
                    let mut any_zero = false;
                    let mut blk_all_op = true;
                    for p in chunk {
                        let a = p[3];
                        any_zero |= a == 0;
                        blk_all_op &= a == 255;
                    }
                    if any_zero {
                        break;
                    }
                    all_opaque &= blk_all_op;
                    if blk_all_op {
                        if cur_op_lo == usize::MAX {
                            cur_op_lo = x;
                        }
                    } else if cur_op_lo != usize::MAX {
                        if x - cur_op_lo > best_op_hi - best_op_lo {
                            best_op_lo = cur_op_lo;
                            best_op_hi = x;
                        }
                        cur_op_lo = usize::MAX;
                    }
                    x += 16;
                }
                if cur_op_lo != usize::MAX && x - cur_op_lo > best_op_hi - best_op_lo {
                    best_op_lo = cur_op_lo;
                    best_op_hi = x;
                }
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
                let run_len = x - start;
                let (opaque_off, opaque_len) = if all_opaque {
                    (CompactRun::ALL_OPAQUE_SENTINEL, 0)
                } else {
                    let off = best_op_lo - start;
                    let len = best_op_hi - best_op_lo;
                    if len > 0 && off < usize::from(u16::MAX) && len <= usize::from(u16::MAX) {
                        (off as u16, len as u16)
                    } else {
                        (0, 0)
                    }
                };
                runs.push(CompactRun {
                    y: yi,
                    left,
                    offset: pixels.len(),
                    len: run_len as u32,
                    opaque_off,
                    opaque_len,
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

    #[inline(always)]
    fn draw_run_span(
        &self,
        run: &CompactRun,
        run_left: i64,
        left: i64,
        right: i64,
        dst_pixels: &mut [[u8; 4]],
        dst_row_off: usize,
    ) {
        let n = (right - left) as usize;
        let si = run.offset + (left - run_left) as usize;
        let di = dst_row_off + left as usize;
        let src = &self.pixels[si..si + n];
        let out = &mut dst_pixels[di..di + n];
        if run.is_all_opaque() {
            out.copy_from_slice(src);
            return;
        }
        if run.opaque_len != 0 {
            let op_lo = (run_left + i64::from(run.opaque_off)).clamp(left, right);
            let op_hi = (run_left + i64::from(run.opaque_off) + i64::from(run.opaque_len))
                .clamp(left, right);
            if op_hi > op_lo {
                let pre = (op_lo - left) as usize;
                let op_end = (op_hi - left) as usize;
                if pre > 0 {
                    blend_compact_row(&mut out[..pre], &src[..pre]);
                }
                out[pre..op_end].copy_from_slice(&src[pre..op_end]);
                if op_end < n {
                    blend_compact_row(&mut out[op_end..], &src[op_end..]);
                }
                return;
            }
        }
        blend_compact_row(out, src);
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
        let (ax, ay) = (i64::from(at.0), i64::from(at.1));
        let (rl, rr, rb) = (i64::from(r.left), i64::from(r.right), i64::from(r.bottom));

        for run in &self.runs[first..] {
            let y = i64::from(run.y) + ay;
            if y >= rb {
                break;
            }
            let run_left = i64::from(run.left) + ax;
            let run_right = run_left + i64::from(run.len);
            let left = run_left.max(rl);
            let right = run_right.min(rr);
            if right <= left {
                continue;
            }
            self.draw_run_span(run, run_left, left, right, dst_pixels, y as usize * dst_w);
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
        let (ax, ay) = (i64::from(at.0), i64::from(at.1));
        let y1_64 = i64::from(y1);

        // Cache merged, sorted, disjoint active x-intervals across each constant vertical band
        // `[y, valid_until_y)` in a 128-slot stack buffer. When a scanline has >128 truly
        // disjoint intervals, sweep x-windows of at least 64 disjoint intervals per pass so
        // arbitrary damage counts remain zero-allocation and avoid O(N^2) per-interval scans.
        const IV_CAP: usize = 128;
        const IV_KEEP: usize = 64;

        #[inline]
        fn sort_and_merge_intervals(ivs: &mut [(i32, i32)], count: usize) -> usize {
            if count <= 1 {
                return count;
            }
            ivs[..count].sort_unstable();
            let mut m = 0usize;
            for k in 1..count {
                let (s, e) = ivs[k];
                if s <= ivs[m].1 {
                    ivs[m].1 = ivs[m].1.max(e);
                } else {
                    m += 1;
                    ivs[m] = (s, e);
                }
            }
            m + 1
        }

        #[inline]
        fn collect_window(
            rects: &[Rect],
            frame_box: Rect,
            y: i32,
            x_lo: i32,
            ivs: &mut [(i32, i32); IV_CAP],
            valid_until_y: Option<&mut i32>,
        ) -> (usize, i32) {
            let mut n = 0usize;
            let mut cutoff = frame_box.right;
            let mut valid = valid_until_y;
            for r in rects {
                if r.bottom <= y {
                    continue;
                }
                let hi = r.right.min(frame_box.right);
                if hi <= x_lo {
                    continue;
                }
                if r.top > y {
                    if let Some(v) = valid.as_deref_mut()
                        && r.left < frame_box.right
                    {
                        *v = (*v).min(r.top);
                    }
                    continue;
                }
                if let Some(v) = valid.as_deref_mut()
                    && r.left < frame_box.right
                {
                    *v = (*v).min(r.bottom);
                }
                let lo = r.left.max(x_lo);
                if lo >= hi || lo >= cutoff {
                    continue;
                }
                if n == IV_CAP {
                    n = sort_and_merge_intervals(ivs, n);
                    if n == IV_CAP {
                        cutoff = ivs[IV_KEEP].0;
                        n = IV_KEEP;
                        if lo >= cutoff {
                            continue;
                        }
                    }
                }
                ivs[n] = (lo, hi);
                n += 1;
            }
            n = sort_and_merge_intervals(ivs, n);
            (n, cutoff)
        }

        #[inline]
        fn draw_row_intervals(
            layer: &CompactLayer,
            row_runs: &[CompactRun],
            ivs: &[(i32, i32)],
            ax: i64,
            dst_pixels: &mut [[u8; 4]],
            dst_row_off: usize,
        ) {
            if ivs.is_empty() {
                return;
            }
            let mut iv_cursor = 0usize;
            let n_ivs = ivs.len();
            for run in row_runs {
                let run_left = i64::from(run.left) + ax;
                let run_right = run_left + i64::from(run.len);
                while iv_cursor < n_ivs && i64::from(ivs[iv_cursor].1) <= run_left {
                    iv_cursor += 1;
                }
                let mut k = iv_cursor;
                while k < n_ivs {
                    let (s, e) = ivs[k];
                    let s64 = i64::from(s);
                    if s64 >= run_right {
                        break;
                    }
                    let e64 = i64::from(e);
                    let left = run_left.max(s64);
                    let right = run_right.min(e64);
                    if left < right {
                        layer.draw_run_span(run, run_left, left, right, dst_pixels, dst_row_off);
                    }
                    if e64 <= run_right {
                        iv_cursor = k + 1;
                    }
                    k += 1;
                }
            }
        }

        let mut valid_until_y = i32::MIN;
        let mut row_ivs = [(0i32, 0i32); IV_CAP];
        let mut n_row_ivs = 0usize;

        let mut idx = first;
        while idx < self.runs.len() {
            let run_y = self.runs[idx].y;
            let y64 = i64::from(run_y) + ay;
            if y64 >= y1_64 {
                break;
            }
            let mut row_end = idx + 1;
            while row_end < self.runs.len() && self.runs[row_end].y == run_y {
                row_end += 1;
            }
            let row_runs = &self.runs[idx..row_end];
            idx = row_end;

            let y = y64 as i32;
            let dst_row_off = y as usize * dst_w;

            if y < valid_until_y {
                draw_row_intervals(
                    self,
                    row_runs,
                    &row_ivs[..n_row_ivs],
                    ax,
                    dst_pixels,
                    dst_row_off,
                );
                continue;
            }

            if nc <= clips.len() {
                n_row_ivs = 0;
                valid_until_y = y1;
                for c in &clips[..nc] {
                    if c.bottom <= y {
                        continue;
                    }
                    if c.top > y {
                        valid_until_y = valid_until_y.min(c.top);
                        continue;
                    }
                    valid_until_y = valid_until_y.min(c.bottom);
                    row_ivs[n_row_ivs] = (c.left, c.right);
                    n_row_ivs += 1;
                }
                n_row_ivs = sort_and_merge_intervals(&mut row_ivs, n_row_ivs);
                draw_row_intervals(
                    self,
                    row_runs,
                    &row_ivs[..n_row_ivs],
                    ax,
                    dst_pixels,
                    dst_row_off,
                );
            } else {
                valid_until_y = y1;
                let (n, cutoff) = collect_window(
                    damage.rects(),
                    frame_box,
                    y,
                    frame_box.left,
                    &mut row_ivs,
                    Some(&mut valid_until_y),
                );
                n_row_ivs = n;
                draw_row_intervals(self, row_runs, &row_ivs[..n], ax, dst_pixels, dst_row_off);
                if cutoff < frame_box.right {
                    valid_until_y = y + 1;
                    let mut x_lo = if n > 0 {
                        cutoff.max(row_ivs[n - 1].1)
                    } else {
                        cutoff
                    };
                    while x_lo < frame_box.right {
                        let (bn, next_cutoff) =
                            collect_window(damage.rects(), frame_box, y, x_lo, &mut row_ivs, None);
                        if bn == 0 {
                            break;
                        }
                        draw_row_intervals(
                            self,
                            row_runs,
                            &row_ivs[..bn],
                            ax,
                            dst_pixels,
                            dst_row_off,
                        );
                        x_lo = next_cutoff.max(row_ivs[bn - 1].1);
                    }
                }
            }
        }
    }
}

/// Source-over of one non-transparent premultiplied pixel (`s[3] > 0`) with rounded
/// division by 255, matching [`compose::blend_pixel`] without the zero-alpha branch.
#[inline(always)]
fn blend_nonzero_pixel(d: [u8; 4], s: [u8; 4]) -> [u8; 4] {
    const LANES: u32 = 0x00ff_00ff;
    let (dw, sw) = (u32::from_le_bytes(d), u32::from_le_bytes(s));
    let keep = 255 - (sw >> 24);
    let retained = |lanes: u32| {
        let t = lanes * keep + 0x0080_0080;
        ((t + ((t >> 8) & LANES)) >> 8) & LANES
    };
    let rb = ((sw & LANES) + retained(dw & LANES)) & LANES;
    let ga = (((sw >> 8) & LANES) + retained((dw >> 8) & LANES)) & LANES;
    (rb | (ga << 8)).to_le_bytes()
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
            *dp = blend_nonzero_pixel(*dp, *sp);
        }
    }
    for (dp, sp) in dst_rest.iter_mut().zip(src_rest) {
        *dp = blend_nonzero_pixel(*dp, *sp);
    }
}
