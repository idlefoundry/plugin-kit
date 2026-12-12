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
    // A row can be skipped or copied wholesale only if the first alpha
    // permits it. OR and AND check the remaining alphas in parallel.
    let Some(first) = src.first() else { return };
    match first[3] {
        0 if src.iter().fold(0, |a, p| a | p[3]) == 0 => return,
        255 if src.iter().fold(255, |a, p| a & p[3]) == 255 => {
            dst.copy_from_slice(src);
            return;
        }
        _ => {}
    }
    for (d, s) in dst.iter_mut().zip(src) {
        let keep = u16::from(255 - s[3]);
        // The high byte of -alpha is 0 for transparent pixels and 0xff otherwise.
        // Ignore stray RGB at zero alpha without branching per pixel.
        let mask = (-i16::from(s[3]) >> 8) as u8;
        for c in 0..4 {
            // Exact rounded division by 255 for products up to 255². The
            // largest intermediate is 65407, so all four lanes fit in u16.
            let t = u16::from(d[c]) * keep + 128;
            let retained = (t + (t >> 8)) >> 8;
            d[c] = (s[c] & mask).wrapping_add(retained as u8);
        }
    }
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
