use crate::{Rect, compose, tiny_skia::Pixmap};

#[derive(Clone, Copy, Debug)]
struct Run {
    top: i32,
    left: i32,
    right: i32,
    /// Offset from `left` to the longest contiguous opaque span within `[left, right)`.
    opaque_off: u16,
    /// Length of that opaque span (`0` when no opaque interior exists).
    opaque_len: u16,
}

/// An owned picture with runs of non-transparent pixels.
/// Built once, then laid only where it has pixels. Its pixels cannot be changed without
/// rebuilding the runs. Translation and clipping are in the target's pixels.
#[derive(Clone, Debug)]
pub struct Sparse {
    pixmap: Pixmap,
    runs: Vec<Run>,
}

impl Sparse {
    pub fn new(pixmap: Pixmap) -> Self {
        let w = pixmap.width() as usize;
        let mut runs = Vec::new();
        for (y, row) in pixmap.data().as_chunks::<4>().0.chunks_exact(w).enumerate() {
            let mut x = 0;
            while x < w {
                if row[x][3] == 0 {
                    x += 1;
                    continue;
                }
                let start = x;
                let (mut best_lo, mut best_hi) = (start, start);
                let mut cur_lo: Option<usize> = None;
                while x < w && row[x][3] != 0 {
                    if row[x][3] == 255 {
                        cur_lo.get_or_insert(x);
                    } else if let Some(lo) = cur_lo.take()
                        && x - lo > best_hi - best_lo
                    {
                        best_lo = lo;
                        best_hi = x;
                    }
                    x += 1;
                }
                if let Some(lo) = cur_lo
                    && x - lo > best_hi - best_lo
                {
                    best_lo = lo;
                    best_hi = x;
                }
                let off = best_lo - start;
                let len = best_hi - best_lo;
                let (opaque_off, opaque_len) =
                    if len > 0 && off <= usize::from(u16::MAX) && len <= usize::from(u16::MAX) {
                        (off as u16, len as u16)
                    } else {
                        (0, 0)
                    };
                runs.push(Run {
                    top: y as i32,
                    left: start as i32,
                    right: x as i32,
                    opaque_off,
                    opaque_len,
                });
            }
        }
        Self { pixmap, runs }
    }

    pub fn from_pixmap(pixmap: &Pixmap) -> Self {
        Self::new(pixmap.clone())
    }
    pub fn pixmap(&self) -> &Pixmap {
        &self.pixmap
    }

    /// Source-over with tiny-skia’s integer pipeline division by 256,
    /// without visiting transparent runs. Dense `over` retains rounded division by 255.
    pub fn over(&self, target: &mut Pixmap, at: (i32, i32), clip: Rect) {
        let Some(r) = compose::place(target, &self.pixmap, at, clip) else {
            return;
        };
        let top = i64::from(r.top) - i64::from(at.1);
        let first = self.runs.partition_point(|run| i64::from(run.top) < top);
        let src_w = self.pixmap.width() as usize;
        let dst_w = target.width() as usize;
        let src_data = self.pixmap.data().as_chunks::<4>().0;
        let dst_data = target.data_mut().as_chunks_mut::<4>().0;
        let (ax, ay) = (i64::from(at.0), i64::from(at.1));
        let (rl, rr, rb) = (i64::from(r.left), i64::from(r.right), i64::from(r.bottom));

        for run in &self.runs[first..] {
            let y = i64::from(run.top) + ay;
            if y >= rb {
                break;
            }
            let run_left = i64::from(run.left) + ax;
            let left = run_left.max(rl);
            let right = (i64::from(run.right) + ax).min(rr);
            if right <= left {
                continue;
            }
            let n = (right - left) as usize;
            let src_start = run.top as usize * src_w + (left - ax) as usize;
            let dst_start = y as usize * dst_w + left as usize;
            let src = &src_data[src_start..src_start + n];
            let dst = &mut dst_data[dst_start..dst_start + n];

            if run.opaque_len != 0 {
                let op_lo = (run_left + i64::from(run.opaque_off)).clamp(left, right);
                let op_hi = (run_left + i64::from(run.opaque_off) + i64::from(run.opaque_len))
                    .clamp(left, right);
                if op_hi > op_lo {
                    let pre = (op_lo - left) as usize;
                    let op_end = (op_hi - left) as usize;
                    if pre > 0 {
                        blend_sparse_row(&mut dst[..pre], &src[..pre]);
                    }
                    dst[pre..op_end].copy_from_slice(&src[pre..op_end]);
                    if op_end < n {
                        blend_sparse_row(&mut dst[op_end..], &src[op_end..]);
                    }
                    continue;
                }
            }
            blend_sparse_row(dst, src);
        }
    }
}

/// Source-over a run of non-transparent pixels (`s[3] > 0` for every pixel) using
/// tiny-skia's `(d * keep + 255) >> 8` rule, skipping opaque 16-pixel blocks via memcpy
/// and blending translucent blocks branchlessly in 2×16-bit SWAR lanes.
#[inline(always)]
pub(crate) fn blend_sparse_row(dst: &mut [[u8; 4]], src: &[[u8; 4]]) {
    if dst.len() >= 16 {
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
                *dp = blend_sparse_pixel(*dp, *sp);
            }
        }
        for (dp, sp) in dst_rest.iter_mut().zip(src_rest) {
            *dp = blend_sparse_pixel(*dp, *sp);
        }
    } else {
        for (dp, sp) in dst.iter_mut().zip(src) {
            *dp = blend_sparse_pixel(*dp, *sp);
        }
    }
}

/// Exact SWAR equivalent of `s[c] + ((d[c] * (255 - s[3]) + 255) >> 8)` for `s[3] > 0`.
///
/// Max intermediate lane value is `255 * 254 + 255 = 65025 <= 65535`, so neither 16-bit
/// lane carries into the next; final byte wrapping matches `as u8`.
#[inline(always)]
pub(crate) fn blend_sparse_pixel(d: [u8; 4], s: [u8; 4]) -> [u8; 4] {
    const LANES: u32 = 0x00ff_00ff;
    let (dw, sw) = (u32::from_le_bytes(d), u32::from_le_bytes(s));
    let keep = 255 - (sw >> 24);
    let rb = ((sw & LANES) + ((((dw & LANES) * keep + LANES) >> 8) & LANES)) & LANES;
    let ga = (((sw >> 8) & LANES) + (((((dw >> 8) & LANES) * keep + LANES) >> 8) & LANES)) & LANES;
    (rb | (ga << 8)).to_le_bytes()
}
