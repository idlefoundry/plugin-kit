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
/// source pixels replace too. From the CA-72's editor `compose` and `paste` (R58).
pub fn copy(dst: &mut Pixmap, src: &Pixmap, at: (i32, i32), clip: Rect) {
    let Some(r) = place(dst, src, at, clip) else {
        return;
    };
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
fn alpha_bounds(s: &[[u8; 4]; 16]) -> (u64, u64) {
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
fn blend_pixel(d: [u8; 4], s: [u8; 4]) -> [u8; 4] {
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

/// Turn only the damage into window words `0xffRRGGBB`, a row at a time (CA-72's window
/// `fill_places`, R48, R58). Coordinates are clipped to `source`; the rest of `target`,
/// including any trailing storage, is untouched. A short target fails before any write.
///
/// As in the source editor, RGB bytes are kept and alpha is forced opaque, for compositing
/// desktops too (R38). Compose onto an opaque background before conversion; this neither
/// demultiplies transparent pixels nor chooses a background colour for the plug-in.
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
            for (d, s) in target[start..end]
                .iter_mut()
                .zip(source.data()[start * 4..end * 4].as_chunks::<4>().0)
            {
                *d = 0xff00_0000 | (u32::from_be_bytes(*s) >> 8);
            }
        }
    }
    Ok(())
}
