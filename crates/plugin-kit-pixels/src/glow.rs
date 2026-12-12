//! Coverage, blur and tint for phosphor and glow effects. No phosphor palette,
//! core brightness, blur width or screen dimensions are chosen here.

use std::fmt;

use crate::{
    Rect,
    tiny_skia::{
        FillRule, IntSize, LineCap, LineJoin, Mask, Paint, Path, PathBuilder, Pixmap, Stroke,
        Transform,
    },
};

/// A coverage mask, zero to one a pixel. Shapes add their coverage, capped at one.
///
/// [`Self::blur`] reuses its scratch buffer and [`Self::tint_clipped`] needs no
/// allocation. [`Self::disc`] and [`Self::stroke`] reuse a scratch [`Pixmap`],
/// but tiny-skia can still allocate internally for paths.
pub struct Coverage {
    width: u32,
    height: u32,
    data: Vec<f32>,
    blur_scratch: Vec<f32>,
    draw_pixmap: Option<Pixmap>,
    draw_dirty: Option<Rect>,
}

impl Clone for Coverage {
    fn clone(&self) -> Self {
        Self {
            width: self.width,
            height: self.height,
            data: self.data.clone(),
            blur_scratch: Vec::new(),
            draw_pixmap: None,
            draw_dirty: None,
        }
    }
}

impl fmt::Debug for Coverage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Coverage")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("data_len", &self.data.len())
            .finish_non_exhaustive()
    }
}

impl Coverage {
    /// Non-zero dimensions representable by tiny-skia and the signed pixel coordinates.
    pub fn new(width: u32, height: u32) -> Option<Self> {
        IntSize::from_wh(width, height)?;
        i32::try_from(width).ok()?;
        i32::try_from(height).ok()?;
        let len = (width as usize).checked_mul(height as usize)?;
        len.checked_mul(std::mem::size_of::<f32>())
            .filter(|&n| n <= isize::MAX as usize)?;
        Some(Self {
            width,
            height,
            data: vec![0.0; len],
            blur_scratch: Vec::new(),
            draw_pixmap: None,
            draw_dirty: None,
        })
    }

    /// Reserve the blur buffer and reusable drawing [`Pixmap`] at setup. Both
    /// [`Self::blur`] and [`Self::tint_clipped`] then allocate nothing from the
    /// first frame. [`Self::disc`] and [`Self::stroke`] still use tiny-skia's
    /// internal path allocator.
    pub fn reserve_scratch(&mut self) {
        if self.blur_scratch.len() != self.data.len() {
            self.blur_scratch.resize(self.data.len(), 0.0);
        }
        if self.draw_pixmap.is_none() {
            self.draw_pixmap = Pixmap::new(self.width, self.height);
            self.draw_dirty = None;
        }
    }

    pub fn width(&self) -> u32 {
        self.width
    }
    pub fn height(&self) -> u32 {
        self.height
    }
    pub fn data(&self) -> &[f32] {
        &self.data
    }
    pub fn data_mut(&mut self) -> &mut [f32] {
        &mut self.data
    }
    pub fn clear(&mut self) {
        self.data.fill(0.0);
    }

    /// Add a same-sized tiny-skia mask. A mismatch changes nothing; invalid alpha adds nothing.
    pub fn add_mask(&mut self, mask: &Mask, alpha: f32) -> Result<(), &'static str> {
        if (mask.width(), mask.height()) != (self.width, self.height) {
            return Err("the coverage and mask have different sizes");
        }
        let alpha = unit(alpha);
        if alpha == 0.0 {
            return Ok(());
        }
        for (d, &s) in self.data.iter_mut().zip(mask.data()) {
            if s != 0 {
                *d = (*d + f32::from(s) / 255.0 * alpha).min(1.0);
            }
        }
        Ok(())
    }

    fn prepare_draw_pixmap(&mut self) -> &mut Pixmap {
        let p = self.draw_pixmap.get_or_insert_with(|| {
            Pixmap::new(self.width, self.height).expect("the coverage's size")
        });
        if let Some(dirty) = self.draw_dirty.take() {
            let bounds = Rect::new(0, 0, self.width as i32, self.height as i32);
            if let Some(r) = dirty.intersection(bounds) {
                let w = self.width as usize;
                let data = p.data_mut();
                if r.width() * 2 >= self.width as i32 {
                    let start = r.top as usize * w * 4;
                    let end = r.bottom as usize * w * 4;
                    data[start..end].fill(0);
                } else {
                    let span = (r.right - r.left) as usize * 4;
                    for y in r.top..r.bottom {
                        let start = (y as usize * w + r.left as usize) * 4;
                        data[start..start + span].fill(0);
                    }
                }
            }
        }
        p
    }

    fn accumulate_draw_pixmap(&mut self, rect: Rect, alpha: f32) {
        let alpha = unit(alpha);
        if alpha == 0.0 {
            return;
        }
        let bounds = Rect::new(0, 0, self.width as i32, self.height as i32);
        let Some(r) = rect.intersection(bounds) else {
            return;
        };
        let Some(p) = &self.draw_pixmap else {
            return;
        };
        const ALPHAS: u64 = 0xff00_0000_ff00_0000;
        let w = self.width as usize;
        let src = p.data().as_chunks::<4>().0;
        for y in r.top..r.bottom {
            let start = y as usize * w + r.left as usize;
            let end = y as usize * w + r.right as usize;
            let (dst_blocks, dst_rest) = self.data[start..end].as_chunks_mut::<16>();
            let (src_blocks, src_rest) = src[start..end].as_chunks::<16>();
            for (db, sb) in dst_blocks.iter_mut().zip(src_blocks) {
                let (any, _) = crate::compose::alpha_bounds(sb);
                if any & ALPHAS == 0 {
                    continue;
                }
                for (d, s) in db.iter_mut().zip(sb) {
                    *d = (*d + f32::from(s[3]) / 255.0 * alpha).min(1.0);
                }
            }
            for (d, s) in dst_rest.iter_mut().zip(src_rest) {
                let a = s[3];
                if a != 0 {
                    *d = (*d + f32::from(a) / 255.0 * alpha).min(1.0);
                }
            }
        }
    }

    /// Stroke in mask pixels, with round caps and joins as in the source scopes.
    pub fn stroke(&mut self, path: &Path, width: f32, alpha: f32) {
        if !width.is_finite() || width <= 0.0 || unit(alpha) == 0.0 {
            return;
        }
        let bounds = path.bounds();
        let pad = width * 0.5 + 2.0;
        let dirty = if bounds.left().is_finite()
            && bounds.top().is_finite()
            && bounds.right().is_finite()
            && bounds.bottom().is_finite()
        {
            Rect::new(
                (bounds.left() - pad).floor().max(0.0) as i32,
                (bounds.top() - pad).floor().max(0.0) as i32,
                (bounds.right() + pad).ceil().min(self.width as f32) as i32,
                (bounds.bottom() + pad).ceil().min(self.height as f32) as i32,
            )
        } else {
            Rect::new(0, 0, self.width as i32, self.height as i32)
        };
        if dirty.is_empty() {
            return;
        }
        let mut paint = Paint::default();
        paint.set_color_rgba8(255, 255, 255, 255);
        let stroke = Stroke {
            width,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        let p = self.prepare_draw_pixmap();
        p.stroke_path(path, &paint, &stroke, Transform::identity(), None);
        self.draw_dirty = Some(dirty);
        self.accumulate_draw_pixmap(dirty, alpha);
    }

    /// Fill a disc in mask pixels. Non-positive or non-finite radii draw nothing.
    pub fn disc(&mut self, at: (f32, f32), radius: f32, alpha: f32) {
        if !radius.is_finite()
            || radius <= 0.0
            || !at.0.is_finite()
            || !at.1.is_finite()
            || unit(alpha) == 0.0
        {
            return;
        }
        let Some(path) = PathBuilder::from_circle(at.0, at.1, radius) else {
            return;
        };
        let pad = radius + 2.0;
        let dirty = Rect::new(
            (at.0 - pad).floor().max(0.0) as i32,
            (at.1 - pad).floor().max(0.0) as i32,
            (at.0 + pad).ceil().min(self.width as f32) as i32,
            (at.1 + pad).ceil().min(self.height as f32) as i32,
        );
        if dirty.is_empty() {
            return;
        }
        let mut paint = Paint::default();
        paint.set_color_rgba8(255, 255, 255, 255);
        let p = self.prepare_draw_pixmap();
        p.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
        self.draw_dirty = Some(dirty);
        self.accumulate_draw_pixmap(dirty, alpha);
    }

    /// Three box passes each way, approximating a Gaussian of `sigma` pixels. Outside the
    /// mask is zero, so edge light can leave it. Below 0.3 pixels is unchanged, as in the
    /// source. Floating-point roundoff can leave values just outside the unit interval.
    /// These are retained because clamping can change byte rounding in [`Self::tint`].
    /// Invalid or unrepresentable spreads fail before changing the mask.
    pub fn blur(&mut self, sigma: f32) -> Result<(), &'static str> {
        if !sigma.is_finite() || sigma < 0.0 {
            return Err("the blur spread must be finite and non-negative");
        }
        if sigma < 0.3 {
            return Ok(());
        }
        let radius = (((12.0 * sigma * sigma / 3.0 + 1.0).sqrt() - 1.0) / 2.0)
            .round()
            .max(1.0);
        if radius >= i32::MAX as f32 {
            return Err("the blur radius is too large");
        }
        let radius = radius as usize;
        let len = self.data.len();
        if self.blur_scratch.len() != len {
            self.blur_scratch.resize(len, 0.0);
        }
        let (w, h) = (self.width as usize, self.height as usize);
        for _ in 0..3 {
            box_pass_h(&self.data, &mut self.blur_scratch, w, h, radius);
            box_pass_v(&self.blur_scratch, &mut self.data, w, h, radius);
        }
        Ok(())
    }

    /// Tint the whole mask over a premultiplied pixmap. The colour and opacity are the caller's.
    pub fn tint(&self, dst: &mut Pixmap, rgb: [u8; 3], opacity: f32, at: (i32, i32)) {
        self.tint_clipped(dst, rgb, opacity, at, Rect::pixmap(dst));
    }

    /// As [`Self::tint`], only inside `clip` in the target's pixels. Blur the complete mask
    /// first, then clip its tint; blurring separate damaged pieces would change their edges.
    pub fn tint_clipped(
        &self,
        dst: &mut Pixmap,
        rgb: [u8; 3],
        opacity: f32,
        at: (i32, i32),
        clip: Rect,
    ) {
        let opacity = unit(opacity);
        if opacity == 0.0 {
            return;
        }
        let bounds = Rect::new(
            at.0,
            at.1,
            at.0.saturating_add(self.width as i32),
            at.1.saturating_add(self.height as i32),
        );
        let Some(r) = clip
            .intersection(Rect::pixmap(dst))
            .and_then(|r| r.intersection(bounds))
        else {
            return;
        };
        let dst_w = dst.width() as usize;
        let cov_w = self.width as usize;
        let span = (r.right - r.left) as usize;
        let src_x0 = (i64::from(r.left) - i64::from(at.0)) as usize;
        let dst_x0 = r.left as usize;
        let (sr, sg, sb) = (f32::from(rgb[0]), f32::from(rgb[1]), f32::from(rgb[2]));
        // Adding 0.5 directly also rounds its immediate predecessor up to
        // one. The next smaller bias keeps that value below one, while ties
        // (including 0.5 itself) still round up without a scalar roundf call.
        let byte = |v: f32| (v + 0.5_f32.next_down()) as u8;
        let tint_pixel = |c: f32, px: &mut [u8; 4]| {
            let a = c * opacity;
            // Like the block check below, skip NaN as well as unlit coverage.
            if a > 0.0 {
                let keep = 1.0 - a;
                px[0] = byte(sr * a + f32::from(px[0]) * keep);
                px[1] = byte(sg * a + f32::from(px[1]) * keep);
                px[2] = byte(sb * a + f32::from(px[2]) * keep);
                px[3] = byte(255.0 * a + f32::from(px[3]) * keep);
            }
        };
        let dst_pixels = dst.data_mut().as_chunks_mut::<4>().0;

        for y in r.top..r.bottom {
            let sy = (i64::from(y) - i64::from(at.1)) as usize;
            let src_start = sy * cov_w + src_x0;
            let dst_start = y as usize * dst_w + dst_x0;
            let cov_row = &self.data[src_start..src_start + span];
            let dst_row = &mut dst_pixels[dst_start..dst_start + span];
            let (cov_blocks, cov_rest) = cov_row.as_chunks::<16>();
            let (dst_blocks, dst_rest) = dst_row.as_chunks_mut::<16>();
            for (cb, db) in cov_blocks.iter().zip(dst_blocks.iter_mut()) {
                // A non-short-circuit reduction lets the compiler test the whole
                // block with packed compares, including on baseline x86-64.
                if !cb.iter().fold(false, |lit, &v| lit | (v > 0.0)) {
                    continue;
                }
                for (&c, px) in cb.iter().zip(db.iter_mut()) {
                    tint_pixel(c, px);
                }
            }
            for (&c, px) in cov_rest.iter().zip(dst_rest.iter_mut()) {
                tint_pixel(c, px);
            }
        }
    }
}

fn unit(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Horizontal sliding-window box blur preserving exact IEEE-754 recurrence order.
/// Processes 4 independent rows in parallel to hide FP addition latency.
fn box_pass_h(from: &[f32], to: &mut [f32], w: usize, h: usize, r: usize) {
    let k = 1.0 / (2 * r + 1) as f32;
    let init_end = r.min(w - 1);
    let mut y = 0usize;
    if w > 2 * r + 1 {
        let mid_end = w - r - 1;
        while y + 4 <= h {
            let (b0, b1, b2, b3) = (y * w, (y + 1) * w, (y + 2) * w, (y + 3) * w);
            let s0 = &from[b0..b0 + w];
            let s1 = &from[b1..b1 + w];
            let s2 = &from[b2..b2 + w];
            let s3 = &from[b3..b3 + w];
            let mut sum0: f32 = s0[..=init_end].iter().copied().sum();
            let mut sum1: f32 = s1[..=init_end].iter().copied().sum();
            let mut sum2: f32 = s2[..=init_end].iter().copied().sum();
            let mut sum3: f32 = s3[..=init_end].iter().copied().sum();

            let (d0, rest) = to[b0..b3 + w].split_at_mut(w);
            let (d1, rest) = rest.split_at_mut(w);
            let (d2, d3) = rest.split_at_mut(w);

            for i in 0..r {
                d0[i] = sum0 * k;
                d1[i] = sum1 * k;
                d2[i] = sum2 * k;
                d3[i] = sum3 * k;
                let a = i + r + 1;
                sum0 += s0[a] - 0.0;
                sum1 += s1[a] - 0.0;
                sum2 += s2[a] - 0.0;
                sum3 += s3[a] - 0.0;
            }
            for i in r..mid_end {
                d0[i] = sum0 * k;
                d1[i] = sum1 * k;
                d2[i] = sum2 * k;
                d3[i] = sum3 * k;
                let a = i + r + 1;
                let b = i - r;
                sum0 += s0[a] - s0[b];
                sum1 += s1[a] - s1[b];
                sum2 += s2[a] - s2[b];
                sum3 += s3[a] - s3[b];
            }
            for i in mid_end..w {
                d0[i] = sum0 * k;
                d1[i] = sum1 * k;
                d2[i] = sum2 * k;
                d3[i] = sum3 * k;
                let b = i - r;
                sum0 += 0.0 - s0[b];
                sum1 += 0.0 - s1[b];
                sum2 += 0.0 - s2[b];
                sum3 += 0.0 - s3[b];
            }
            y += 4;
        }
    }
    while y < h {
        let base = y * w;
        let src = &from[base..base + w];
        let dst = &mut to[base..base + w];
        let mut sum: f32 = src[..=init_end].iter().copied().sum();
        if w > 2 * r + 1 {
            let mid_end = w - r - 1;
            for (o, &add) in dst[..r].iter_mut().zip(&src[r + 1..2 * r + 1]) {
                *o = sum * k;
                sum += add - 0.0;
            }
            for ((o, &add), &sub) in dst[r..mid_end]
                .iter_mut()
                .zip(&src[2 * r + 1..w])
                .zip(&src[..mid_end - r])
            {
                *o = sum * k;
                sum += add - sub;
            }
            for (o, &sub) in dst[mid_end..w].iter_mut().zip(&src[mid_end - r..w - r]) {
                *o = sum * k;
                sum += 0.0 - sub;
            }
        } else {
            for (i, o) in dst.iter_mut().enumerate() {
                *o = sum * k;
                let add = if i + r + 1 < w { src[i + r + 1] } else { 0.0 };
                let sub = if i >= r { src[i - r] } else { 0.0 };
                sum += add - sub;
            }
        }
        y += 1;
    }
}

/// Cache-tiled row-major vertical box blur preserving bit-exact IEEE-754 recurrence order.
///
/// Sweeps 64 contiguous columns at a time so every load/store is cache-line sequential and
/// the inner column loop vectorises cleanly across SIMD lanes.
fn box_pass_v(from: &[f32], to: &mut [f32], w: usize, h: usize, r: usize) {
    const TILE: usize = 64;
    let k = 1.0 / (2 * r + 1) as f32;
    let init_end = r.min(h - 1);
    let mut sums = [0.0f32; TILE];

    let mut x0 = 0usize;
    while x0 < w {
        let len = (w - x0).min(TILE);
        let acc = &mut sums[..len];
        acc.fill(0.0);
        for y in 0..=init_end {
            let row = &from[y * w + x0..y * w + x0 + len];
            for (s, &v) in acc.iter_mut().zip(row) {
                *s += v;
            }
        }
        if h > 2 * r + 1 {
            let mid_end = h - r - 1;
            for y in 0..r {
                let dst = &mut to[y * w + x0..y * w + x0 + len];
                let add = &from[(y + r + 1) * w + x0..(y + r + 1) * w + x0 + len];
                for ((o, s), &a) in dst.iter_mut().zip(acc.iter_mut()).zip(add) {
                    *o = *s * k;
                    *s += a - 0.0;
                }
            }
            for y in r..mid_end {
                let dst = &mut to[y * w + x0..y * w + x0 + len];
                let add = &from[(y + r + 1) * w + x0..(y + r + 1) * w + x0 + len];
                let sub = &from[(y - r) * w + x0..(y - r) * w + x0 + len];
                for (((o, s), &a), &b) in dst.iter_mut().zip(acc.iter_mut()).zip(add).zip(sub) {
                    *o = *s * k;
                    *s += a - b;
                }
            }
            for y in mid_end..h {
                let dst = &mut to[y * w + x0..y * w + x0 + len];
                let sub = &from[(y - r) * w + x0..(y - r) * w + x0 + len];
                for ((o, s), &b) in dst.iter_mut().zip(acc.iter_mut()).zip(sub) {
                    *o = *s * k;
                    *s += 0.0 - b;
                }
            }
        } else {
            for y in 0..h {
                let dst = &mut to[y * w + x0..y * w + x0 + len];
                let add = (y + r + 1 < h)
                    .then(|| &from[(y + r + 1) * w + x0..(y + r + 1) * w + x0 + len]);
                let sub = (y >= r).then(|| &from[(y - r) * w + x0..(y - r) * w + x0 + len]);
                match (add, sub) {
                    (Some(a), Some(b)) => {
                        for (((o, s), &av), &bv) in dst.iter_mut().zip(acc.iter_mut()).zip(a).zip(b)
                        {
                            *o = *s * k;
                            *s += av - bv;
                        }
                    }
                    (Some(a), None) => {
                        for ((o, s), &av) in dst.iter_mut().zip(acc.iter_mut()).zip(a) {
                            *o = *s * k;
                            *s += av - 0.0;
                        }
                    }
                    (None, Some(b)) => {
                        for ((o, s), &bv) in dst.iter_mut().zip(acc.iter_mut()).zip(b) {
                            *o = *s * k;
                            *s += 0.0 - bv;
                        }
                    }
                    (None, None) => {
                        for (o, s) in dst.iter_mut().zip(acc.iter_mut()) {
                            *o = *s * k;
                            *s += 0.0;
                        }
                    }
                }
            }
        }
        x0 += len;
    }
}
