//! Verify partial presentation from captured pixels and tile identities. Call
//! the renderer separately, so these checks work without a native window.

/// Half-open rectangle in top-left pixel coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl Rect {
    fn intersects(self, other: Self) -> bool {
        self.width > 0
            && self.height > 0
            && self.x < other.x.saturating_add(other.width)
            && self.y < other.y.saturating_add(other.height)
            && other.x < self.x.saturating_add(self.width)
            && other.y < self.y.saturating_add(self.height)
    }
}

/// Compare a partial redraw with both the preceding frame and an independent
/// full redraw. A change outside declared damage fails even if the screen
/// happens to match the full redraw. Frames are tightly packed in row order.
pub fn verify_frame<T: PartialEq>(
    size: (u32, u32),
    damage: &[Rect],
    before: &[T],
    full: &[T],
    presented: &[T],
) -> Result<(), String> {
    let (width, height) = size;
    check_lengths(width, height, &[before.len(), full.len(), presented.len()])?;
    for (index, pixel) in presented.iter().enumerate() {
        let x = (index % width as usize) as u32;
        let y = (index / width as usize) as u32;
        if *pixel != full[index] {
            return Err(format!(
                "partial redraw differs from full redraw at ({x}, {y})"
            ));
        }
        if *pixel != before[index]
            && !damage.iter().any(|rect| {
                rect.intersects(Rect {
                    x,
                    y,
                    width: 1,
                    height: 1,
                })
            })
        {
            return Err(format!("undeclared change at ({x}, {y})"));
        }
    }
    Ok(())
}

/// Check that exactly the tiles touched by damage were replaced. Supply
/// stable identity tokens in row order, keeping both captures alive. Include
/// partial right and bottom tiles. Compare only frames of the same size.
pub fn verify_tiles<T: PartialEq>(
    size: (u32, u32),
    tile: (u32, u32),
    damage: &[Rect],
    before: &[T],
    after: &[T],
) -> Result<(), String> {
    let (width, height) = size;
    let (w, h) = tile;
    if w == 0 || h == 0 {
        return Err("empty tile".into());
    }
    let columns = width.div_ceil(w);
    check_lengths(columns, height.div_ceil(h), &[before.len(), after.len()])?;
    for (index, (old, new)) in before.iter().zip(after).enumerate() {
        let x = (index % columns as usize) as u32 * w;
        let y = (index / columns as usize) as u32 * h;
        let tile = Rect {
            x,
            y,
            width: w.min(width - x),
            height: h.min(height - y),
        };
        let touched = damage.iter().any(|r| r.intersects(tile));
        if touched != (old != new) {
            return Err(format!(
                "tile {index} replacement disagrees with damage at ({x}, {y})"
            ));
        }
    }
    Ok(())
}

fn check_lengths(width: u32, height: u32, lengths: &[usize]) -> Result<(), String> {
    let n = u64::from(width) * u64::from(height);
    if n == 0 || lengths.iter().any(|&len| len as u64 != n) {
        return Err(format!("expected a nonempty {width} by {height} capture"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONE: Rect = Rect {
        x: 2,
        y: 1,
        width: 1,
        height: 1,
    };

    #[test]
    fn stale_and_unreported_pixels_are_distinct_failures() {
        let old = [0; 6];
        let new = [0, 0, 0, 0, 0, 7];
        verify_frame((3, 2), &[ONE], &old, &new, &new).expect("one pixel");
        assert!(
            verify_frame((3, 2), &[ONE], &old, &new, &old)
                .expect_err("stale")
                .contains("full")
        );
        assert!(
            verify_frame((3, 2), &[], &old, &new, &new)
                .expect_err("undeclared")
                .contains("undeclared")
        );
        assert!(verify_frame((3, 2), &[], &old, &new, &[]).is_err());
    }

    #[test]
    fn only_intersections_replace_tiles_including_the_clipped_edge() {
        let before = [1, 2, 3, 4];
        let after = [1, 5, 3, 4];
        let verify =
            |damage: &[Rect], next: &[i32]| verify_tiles((3, 3), (2, 2), damage, &before, next);
        verify(&[ONE, ONE], &after).expect("overlap");
        assert!(verify(&[ONE], &before).is_err());
        assert!(verify(&[ONE], &[5, 6, 7, 8]).is_err());
        verify(
            &[
                Rect {
                    x: 3,
                    width: u32::MAX,
                    ..ONE
                },
                Rect { height: 0, ..ONE },
            ],
            &before,
        )
        .expect("offscreen");
        verify(
            &[Rect {
                x: 1,
                width: u32::MAX,
                height: 4,
                ..ONE
            }],
            &[5, 6, 7, 8],
        )
        .expect("spans all");
        assert!(verify(&[], &[]).is_err());
        assert!(verify_tiles((3, 3), (0, 2), &[], &before, &before).is_err());
    }
}
