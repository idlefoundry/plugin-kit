use crate::{Damage, Rect, tiny_skia::Pixmap};

pub(crate) fn place(dst: &Pixmap, src: &Pixmap, at: (i32, i32), clip: Rect) -> Option<Rect> {
    clip.intersection(Rect::pixmap(dst))?
        .intersection(Rect::placed(src, at))
}

pub(crate) fn source_row(src: &Pixmap, at: (i32, i32), r: Rect, y: i32) -> &[u8] {
    let start = ((i64::from(y) - i64::from(at.1)) as usize * src.width() as usize
        + (i64::from(r.left) - i64::from(at.0)) as usize)
        * 4;
    &src.data()[start..start + (r.right - r.left) as usize * 4]
}

pub(crate) fn target_row(dst: &mut Pixmap, r: Rect, y: i32) -> &mut [u8] {
    let start = (y as usize * dst.width() as usize + r.left as usize) * 4;
    &mut dst.data_mut()[start..start + (r.right - r.left) as usize * 4]
}

/// Replace pixels inside `clip`, with `src`'s top left at `at` in `dst`'s pixels. Transparent
/// source pixels replace too.
pub fn copy(dst: &mut Pixmap, src: &Pixmap, at: (i32, i32), clip: Rect) {
    let Some(r) = place(dst, src, at, clip) else {
        return;
    };
    let dw = dst.width() as i32;
    if at.0 == 0 && r.left == 0 && r.right == dw && src.width() == dst.width() {
        let row_bytes = dw as usize * 4;
        let src_top = (i64::from(r.top) - i64::from(at.1)) as usize;
        let dst_top = r.top as usize;
        let len = (r.bottom - r.top) as usize * row_bytes;
        dst.data_mut()[dst_top * row_bytes..dst_top * row_bytes + len]
            .copy_from_slice(&src.data()[src_top * row_bytes..src_top * row_bytes + len]);
        return;
    }
    for y in r.top..r.bottom {
        target_row(dst, r, y).copy_from_slice(source_row(src, at, r, y));
    }
}

/// Source-over inside `clip`, with `src`'s top left at `at`. Both pixmaps are premultiplied.
/// Dense composition rounds the destination term to the nearest byte after dividing by 255.
/// [`crate::Sparse`] uses a different rounding rule.
pub fn over(dst: &mut Pixmap, src: &Pixmap, at: (i32, i32), clip: Rect) {
    let Some(r) = place(dst, src, at, clip) else {
        return;
    };
    for y in r.top..r.bottom {
        blend(target_row(dst, r, y), source_row(src, at, r, y));
    }
}

pub(crate) fn blend(dst: &mut [u8], src: &[u8]) {
    let (dst, _) = dst.as_chunks_mut::<4>();
    let (src, _) = src.as_chunks::<4>();
    // Start the blocks of a long row on a cache line of `dst`, so a block blended in
    // a sparse layer dirties one line rather than two. Short rows, such as a
    // sprite's, keep all their pixels in blocks.
    let head = if dst.len() >= 256 {
        dst.as_ptr().align_offset(64).min(dst.len())
    } else {
        0
    };
    let (dst_head, dst) = dst.split_at_mut(head);
    let (src_head, src) = src.split_at(head.min(src.len()));
    let (dst_blocks, dst_rest) = dst.as_chunks_mut::<16>();
    let (src_blocks, src_rest) = src.as_chunks::<16>();
    for (d, s) in dst_blocks.iter_mut().zip(src_blocks) {
        // A transparent block of 16 is skipped and an opaque one copied without
        // visiting its pixels.
        const ALPHAS: u64 = 0xff00_0000_ff00_0000;
        let (any, all) = alpha_bounds(s);
        if any & ALPHAS == 0 {
            continue;
        }
        if all & ALPHAS == ALPHAS {
            d.copy_from_slice(s);
            continue;
        }
        // No branch per pixel, so the block vectorises across pixels.
        for (d, s) in d.iter_mut().zip(s) {
            *d = blend_pixel(*d, *s);
        }
    }
    let ends = dst_head.iter_mut().zip(src_head);
    for (d, s) in ends.chain(dst_rest.iter_mut().zip(src_rest)) {
        if s[3] != 0 {
            *d = blend_pixel(*d, *s);
        }
    }
}

/// OR and AND of a block's pixels, two little-endian pixels per word. The alpha bytes of
/// the results are the OR and AND of the block's alphas.
#[inline(always)]
pub(crate) fn alpha_bounds(s: &[[u8; 4]; 16]) -> (u64, u64) {
    s.as_flattened()
        .as_chunks::<8>()
        .0
        .iter()
        .fold((0, u64::MAX), |(o, a), p| {
            let w = u64::from_le_bytes(*p);
            (o | w, a & w)
        })
}

/// Source-over of one premultiplied pixel, two channels per 32-bit multiply.
///
/// Each 16-bit lane holds one channel `d` times `keep = 255 - alpha`. With
/// `t = d * keep + 128`, the rounded division by 255 is `(t + (t >> 8)) >> 8`; the
/// largest lane sum is 65407, so no lane carries into the next. Zero alpha keeps the
/// destination exactly (`d * 255 / 255`) and masks out any stray source RGB; alpha 255
/// keeps nothing, so the source is copied. Each final lane holds at most 510 and
/// masking it wraps the byte as the original `u8` cast did.
#[inline(always)]
pub(crate) fn blend_pixel(d: [u8; 4], s: [u8; 4]) -> [u8; 4] {
    const LANES: u32 = 0x00ff_00ff;
    let (dw, sw) = (u32::from_le_bytes(d), u32::from_le_bytes(s));
    let alpha = sw >> 24;
    let keep = 255 - alpha;
    let sw = if alpha == 0 { 0 } else { sw };
    let retained = |lanes: u32| {
        let t = lanes * keep + 0x0080_0080;
        ((t + ((t >> 8) & LANES)) >> 8) & LANES
    };
    let rb = ((sw & LANES) + retained(dw & LANES)) & LANES;
    let ga = (((sw >> 8) & LANES) + retained((dw >> 8) & LANES)) & LANES;
    (rb | (ga << 8)).to_le_bytes()
}

/// Pack a row of RGBA pixels into window words `0xffRRGGBB`.
#[inline(always)]
fn pack_row_opaque(dst: &mut [u32], src: &[[u8; 4]]) {
    for (d, s) in dst.iter_mut().zip(src) {
        *d = 0xff00_0000 | (u32::from_be_bytes(*s) >> 8);
    }
}

/// Turn only the damage into window words `0xffRRGGBB`, a row at a time. Coordinates are
/// clipped to `source`; the rest of `target`, including any trailing storage, is untouched.
/// A short target fails before any write.
///
/// RGB bytes are kept and alpha is forced opaque, for compositing desktops too. Compose onto
/// an opaque background before conversion; this neither demultiplies transparent pixels nor
/// chooses a background colour for the plug-in.
pub fn convert(source: &Pixmap, target: &mut [u32], damage: &Damage) -> Result<(), &'static str> {
    let required = source.pixels().len();
    if target.len() < required {
        return Err("the window buffer is smaller than the frame");
    }
    let w = source.width() as usize;
    // Eagerly merged rectangles are already separated by more than their gap.
    // Clipping can only shrink them, so no second merge or temporary list is needed.
    let bounds = Rect::pixmap(source);
    for r in damage.rects().iter().filter_map(|r| r.intersection(bounds)) {
        for y in r.top..r.bottom {
            let start = y as usize * w + r.left as usize;
            let end = y as usize * w + r.right as usize;
            pack_row_opaque(
                &mut target[start..end],
                source.data()[start * 4..end * 4].as_chunks::<4>().0,
            );
        }
    }
    Ok(())
}

/// Convert damaged rectangles from `source` into a `dst_width` by `dst_height` window buffer
/// of `0xffRRGGBB` words, using a 1:1 fast copy when sizes match and a zero-allocation
/// tiled fixed-point SWAR bilinear filter otherwise.
///
/// Returns the destination-space damaged rectangles written.
pub fn convert_scaled(
    source: &Pixmap,
    target: &mut [u32],
    dst_width: u32,
    dst_height: u32,
    damage: &Damage,
) -> Result<Vec<Rect>, &'static str> {
    let mut out = Vec::with_capacity(damage.rects().len());
    convert_scaled_into(source, target, dst_width, dst_height, damage, &mut out)?;
    Ok(out)
}

/// Zero-allocation version of [`convert_scaled`], appending written destination rectangles
/// into `out_damage` after clearing it.
pub fn convert_scaled_into(
    source: &Pixmap,
    target: &mut [u32],
    dst_width: u32,
    dst_height: u32,
    damage: &Damage,
    out_damage: &mut Vec<Rect>,
) -> Result<(), &'static str> {
    convert_region_scaled_into(
        source,
        Rect::pixmap(source),
        target,
        dst_width,
        dst_height,
        damage,
        out_damage,
    )
}

/// Convert damaged rectangles from `source_region` inside `source` into a `dst_width` by
/// `dst_height` window buffer of `0xffRRGGBB` words without heap allocations.
///
/// Useful when only an active sub-region (such as an expandable panel height) of a larger
/// backing `Pixmap` is presented to the window.
pub fn convert_region_scaled_into(
    source: &Pixmap,
    source_region: Rect,
    target: &mut [u32],
    dst_width: u32,
    dst_height: u32,
    damage: &Damage,
    out_damage: &mut Vec<Rect>,
) -> Result<(), &'static str> {
    out_damage.clear();
    let Some(required) = (dst_width as usize).checked_mul(dst_height as usize) else {
        return Err("the window buffer dimensions overflow");
    };
    if target.len() < required {
        return Err("the window buffer is smaller than the target dimensions");
    }
    if dst_width == 0 || dst_height == 0 || damage.is_empty() {
        return Ok(());
    }
    let Some(region) = source_region.intersection(Rect::pixmap(source)) else {
        return Ok(());
    };
    let sw = region.width() as usize;
    let sh = region.height() as usize;
    let dw = dst_width as usize;
    let dh = dst_height as usize;
    let src_stride = source.width() as usize;
    let src_pixels = source.data().as_chunks::<4>().0;

    if sw == dw && sh == dh {
        for r in damage.rects().iter().filter_map(|r| r.intersection(region)) {
            let dx0 = (r.left - region.left) as usize;
            let dy0 = (r.top - region.top) as usize;
            let dx1 = (r.right - region.left) as usize;
            let dy1 = (r.bottom - region.top) as usize;
            let span = dx1 - dx0;
            for row in 0..(dy1 - dy0) {
                let sy = r.top as usize + row;
                let s_off = sy * src_stride + r.left as usize;
                let d_off = (dy0 + row) * dw + dx0;
                pack_row_opaque(
                    &mut target[d_off..d_off + span],
                    &src_pixels[s_off..s_off + span],
                );
            }
            out_damage.push(Rect::new(dx0 as i32, dy0 as i32, dx1 as i32, dy1 as i32));
        }
        return Ok(());
    }

    // Separable 8.8 fixed-point bilinear scaler operating strictly on dirty tiles, tiled
    // horizontally into 1024-pixel L1-resident stack buffers (zero heap allocations at any
    // destination width). Two cached horizontally resampled source rows eliminate redundant
    // horizontal work whenever consecutive destination rows share a source row, and storing
    // contiguous `[u8; 4]` RGBA pixels lets both horizontal (2-pixel/8-byte) and vertical
    // (4-pixel/16-byte) passes vectorize cleanly in 16-bit SIMD lanes.
    const TILE: usize = 1024;

    struct TileRow {
        sy: usize,
        px: [[u8; 4]; TILE],
    }

    #[inline(never)]
    fn resample_row_h(
        src_row: &[[u8; 4]],
        x_idx: &[u32],
        x_wx: &[u16],
        x_step_one: usize,
        out: &mut [[u8; 4]],
    ) {
        if x_step_one == 0 {
            if let Some(&idx) = x_idx.first()
                && let Some(&p) = src_row.get(idx as usize)
            {
                out.fill(p);
            }
            return;
        }
        if src_row.len() < 2 {
            return;
        }
        let s0 = &src_row[..src_row.len() - 1];
        let s1 = &src_row[1..];
        let max_ix = s0.len() - 1;

        let (out_pairs, out_rest) = out.as_chunks_mut::<2>();
        let (idx_pairs, idx_rest) = x_idx.as_chunks::<2>();
        let (wx_pairs, wx_rest) = x_wx.as_chunks::<2>();
        for ((d, ixs), wxs) in out_pairs.iter_mut().zip(idx_pairs).zip(wx_pairs) {
            let i0 = (ixs[0] as usize).min(max_ix);
            let i1 = (ixs[1] as usize).min(max_ix);
            let p0 = s0[i0];
            let q0 = s1[i0];
            let p1 = s0[i1];
            let q1 = s1[i1];
            let a = [p0[0], p0[1], p0[2], p0[3], p1[0], p1[1], p1[2], p1[3]];
            let b = [q0[0], q0[1], q0[2], q0[3], q1[0], q1[1], q1[2], q1[3]];
            let w0 = wxs[0];
            let w1 = wxs[1];
            let iw0 = 256 - w0;
            let iw1 = 256 - w1;
            let w = [w0, w0, w0, w0, w1, w1, w1, w1];
            let iw = [iw0, iw0, iw0, iw0, iw1, iw1, iw1, iw1];
            let mut res = [0u8; 8];
            for k in 0..8 {
                res[k] = ((u16::from(a[k]) * iw[k] + u16::from(b[k]) * w[k] + 128) >> 8) as u8;
            }
            d[0] = [res[0], res[1], res[2], res[3]];
            d[1] = [res[4], res[5], res[6], res[7]];
        }
        for ((d, &ix), &wx) in out_rest.iter_mut().zip(idx_rest).zip(wx_rest) {
            let ix = (ix as usize).min(max_ix);
            let p0 = s0[ix];
            let p1 = s1[ix];
            let iwx = 256 - wx;
            for c in 0..4 {
                d[c] = ((u16::from(p0[c]) * iwx + u16::from(p1[c]) * wx + 128) >> 8) as u8;
            }
        }
    }

    #[inline(never)]
    fn blend_tile_rows(dst_row: &mut [u32], row0: &[[u8; 4]], row1: &[[u8; 4]], wy: u16) {
        if wy == 128 {
            for ((d, &p0), &p1) in dst_row.iter_mut().zip(row0).zip(row1) {
                let r = ((u16::from(p0[0]) + u16::from(p1[0]) + 1) >> 1) as u8;
                let g = ((u16::from(p0[1]) + u16::from(p1[1]) + 1) >> 1) as u8;
                let b = ((u16::from(p0[2]) + u16::from(p1[2]) + 1) >> 1) as u8;
                *d = u32::from_be_bytes([0xff, r, g, b]);
            }
            return;
        }
        let iwy = 256 - wy;
        // Blend contiguous `[u8; 4]` RGBA pixels in 16-bit SIMD lanes without nested
        // chunk unrolling, then pack `[R, G, B, A]` -> `0xffRRGGBB`.
        for ((d, &p0), &p1) in dst_row.iter_mut().zip(row0).zip(row1) {
            let r = ((u16::from(p0[0]) * iwy + u16::from(p1[0]) * wy + 128) >> 8) as u8;
            let g = ((u16::from(p0[1]) * iwy + u16::from(p1[1]) * wy + 128) >> 8) as u8;
            let b = ((u16::from(p0[2]) * iwy + u16::from(p1[2]) * wy + 128) >> 8) as u8;
            *d = u32::from_be_bytes([0xff, r, g, b]);
        }
    }

    let sx_scale = sw as f64 / dw as f64;
    let sy_scale = sh as f64 / dh as f64;
    let inv_sx = dw as f64 / sw as f64;
    let inv_sy = dh as f64 / sh as f64;
    // A changed texel contributes half a source pixel beyond its edges.
    // Destination centres are inset by half a destination pixel. Round the
    // remaining support outwards, retaining the one-pixel minimum margin.
    let margin_x = (((inv_sx - 1.0) * 0.5).ceil() as usize).max(1);
    let margin_y = (((inv_sy - 1.0) * 0.5).ceil() as usize).max(1);
    let max_sx = sw.saturating_sub(2);
    let max_sy = sh.saturating_sub(2);
    let x_step_one = usize::from(sw >= 2);
    let y_step_one = usize::from(sh >= 2);

    let mut x_idx = [0u32; TILE];
    let mut x_wx = [0u16; TILE];
    let mut rows = [
        TileRow {
            sy: usize::MAX,
            px: [[0; 4]; TILE],
        },
        TileRow {
            sy: usize::MAX,
            px: [[0; 4]; TILE],
        },
    ];

    for r in damage.rects().iter().filter_map(|r| r.intersection(region)) {
        let rx0 = (r.left - region.left) as f64;
        let ry0 = (r.top - region.top) as f64;
        let rx1 = (r.right - region.left) as f64;
        let ry1 = (r.bottom - region.top) as f64;
        let dx0 = (rx0 * inv_sx).floor().max(0.0) as usize;
        let dy0 = (ry0 * inv_sy).floor().max(0.0) as usize;
        let dx0 = dx0.saturating_sub(margin_x);
        let dy0 = dy0.saturating_sub(margin_y);
        let dx1 = ((rx1 * inv_sx).ceil().max(0.0) as usize + margin_x).min(dw);
        let dy1 = ((ry1 * inv_sy).ceil().max(0.0) as usize + margin_y).min(dh);
        if dx1 <= dx0 || dy1 <= dy0 {
            continue;
        }

        let mut tile_x = dx0;
        while tile_x < dx1 {
            let tw = (dx1 - tile_x).min(TILE);
            for k in 0..tw {
                if sw == 1 {
                    x_idx[k] = region.left as u32;
                    x_wx[k] = 0;
                } else {
                    let fx =
                        (((tile_x + k) as f64 + 0.5) * sx_scale - 0.5).clamp(0.0, (sw - 1) as f64);
                    let ix = (fx.floor() as usize).min(max_sx);
                    x_idx[k] = (region.left as usize + ix) as u32;
                    x_wx[k] = ((fx - ix as f64) * 256.0).round() as u16;
                }
            }
            // Invalidate row cache for the new horizontal tile.
            rows[0].sy = usize::MAX;
            rows[1].sy = usize::MAX;

            let idx_slice = &x_idx[..tw];
            let wx_slice = &x_wx[..tw];

            for dy in dy0..dy1 {
                let (sy0, sy1, wy) = if sh == 1 {
                    (region.top as usize, region.top as usize, 0u16)
                } else {
                    let fy = ((dy as f64 + 0.5) * sy_scale - 0.5).clamp(0.0, (sh - 1) as f64);
                    let iy = (fy.floor() as usize).min(max_sy);
                    let sy = region.top as usize + iy;
                    (
                        sy,
                        sy + y_step_one,
                        ((fy - iy as f64) * 256.0).round() as u16,
                    )
                };
                let dst_row = &mut target[dy * dw + tile_x..dy * dw + tile_x + tw];

                if wy == 0 || sy0 == sy1 {
                    let slot = if rows[0].sy == sy0 {
                        0
                    } else if rows[1].sy == sy0 {
                        1
                    } else {
                        let src_row = &src_pixels[sy0 * src_stride..(sy0 + 1) * src_stride];
                        resample_row_h(
                            src_row,
                            idx_slice,
                            wx_slice,
                            x_step_one,
                            &mut rows[0].px[..tw],
                        );
                        rows[0].sy = sy0;
                        0
                    };
                    pack_row_opaque(dst_row, &rows[slot].px[..tw]);
                    continue;
                }
                if wy == 256 {
                    let slot = if rows[1].sy == sy1 {
                        1
                    } else if rows[0].sy == sy1 {
                        0
                    } else {
                        let src_row = &src_pixels[sy1 * src_stride..(sy1 + 1) * src_stride];
                        resample_row_h(
                            src_row,
                            idx_slice,
                            wx_slice,
                            x_step_one,
                            &mut rows[1].px[..tw],
                        );
                        rows[1].sy = sy1;
                        1
                    };
                    pack_row_opaque(dst_row, &rows[slot].px[..tw]);
                    continue;
                }

                // Reuse any cached row slot matching `sy0` or `sy1` with zero copies.
                let i0 = if rows[0].sy == sy0 {
                    0
                } else if rows[1].sy == sy0 {
                    1
                } else {
                    let slot = usize::from(rows[0].sy == sy1);
                    let src0 = &src_pixels[sy0 * src_stride..(sy0 + 1) * src_stride];
                    resample_row_h(
                        src0,
                        idx_slice,
                        wx_slice,
                        x_step_one,
                        &mut rows[slot].px[..tw],
                    );
                    rows[slot].sy = sy0;
                    slot
                };
                let i1 = 1 - i0;
                if rows[i1].sy != sy1 {
                    let src1 = &src_pixels[sy1 * src_stride..(sy1 + 1) * src_stride];
                    resample_row_h(
                        src1,
                        idx_slice,
                        wx_slice,
                        x_step_one,
                        &mut rows[i1].px[..tw],
                    );
                    rows[i1].sy = sy1;
                }
                blend_tile_rows(dst_row, &rows[i0].px[..tw], &rows[i1].px[..tw], wy);
            }
            tile_x += tw;
        }
        out_damage.push(Rect::new(dx0 as i32, dy0 as i32, dx1 as i32, dy1 as i32));
    }
    Ok(())
}
