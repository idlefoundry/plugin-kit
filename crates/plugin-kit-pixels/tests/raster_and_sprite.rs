//! Pixel-exact parity, property, and adversarial edge-case tests for `Sparse`,
//! `convert_scaled*`, `Damage` propagation/clipping, `raster`, `SpriteCell`, and `CompactLayer`.

use plugin_kit_pixels::{
    CompactLayer, Damage, Rect, Sparse, SpriteCell, convert_region_scaled_into, convert_scaled,
    convert_scaled_into, over, raster,
    tiny_skia::{
        Color, FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Stroke, Transform,
    },
};

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 32) as u32
    }
    fn picture(&mut self, w: u32, h: u32) -> Pixmap {
        let mut p = Pixmap::new(w, h).expect("pixmap");
        for s in p.data_mut().chunks_exact_mut(4) {
            let r = self.next() % 5;
            let a = match r {
                0 => 0,
                1 | 2 => 255,
                _ => ((self.next() % 253) + 1) as u8,
            };
            for c in &mut s[..3] {
                *c = (self.next() % (u32::from(a) + 1)) as u8;
            }
            s[3] = a;
        }
        p
    }
}

fn diff_pixels(a: &Pixmap, b: &Pixmap) -> usize {
    assert_eq!((a.width(), a.height()), (b.width(), b.height()));
    a.data()
        .chunks_exact(4)
        .zip(b.data().chunks_exact(4))
        .filter(|(p, q)| p != q)
        .count()
}

fn rrect_quad_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> plugin_kit_pixels::tiny_skia::Path {
    let r = r.min(w * 0.5).min(h * 0.5);
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.quad_to(x + w, y, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.quad_to(x + w, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.quad_to(x, y + h, x, y + h - r);
    pb.line_to(x, y + r);
    pb.quad_to(x, y, x + r, y);
    pb.close();
    pb.finish().expect("rrect path")
}

fn diff_pixels_in_clip(got: &Pixmap, want_unclipped: &Pixmap, orig: &Pixmap, clip: Rect) -> usize {
    assert_eq!(
        (got.width(), got.height()),
        (want_unclipped.width(), want_unclipped.height())
    );
    let (w, h) = (got.width() as i32, got.height() as i32);
    let mut diffs = 0;
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) as usize * 4;
            let inside = x >= clip.left && x < clip.right && y >= clip.top && y < clip.bottom;
            let expected = if inside {
                &want_unclipped.data()[i..i + 4]
            } else {
                &orig.data()[i..i + 4]
            };
            if &got.data()[i..i + 4] != expected {
                diffs += 1;
            }
        }
    }
    diffs
}

#[test]
fn parity_negative_control_catches_single_bit_flip() {
    let mut a = Pixmap::new(32, 32).expect("a");
    a.fill(Color::from_rgba8(40, 80, 120, 255));
    let mut b = a.clone();
    assert_eq!(diff_pixels(&a, &b), 0);
    b.data_mut()[17 * 4] ^= 1;
    assert_eq!(diff_pixels(&a, &b), 1);
}

#[test]
fn sparse_over_matches_reference_exhaustively_for_every_nonzero_alpha_and_channel() {
    // Sweep every (src, dst) pair across all 255 non-zero alphas, including mixed opaque
    // interiors and non-premultiplied byte wrapping.
    let mut src = Pixmap::new(256, 256).expect("src");
    let mut dst = Pixmap::new(256, 256).expect("dst");
    let clip = Rect::new(0, 0, 256, 256);
    for offset in 0..=255u8 {
        for (i, (s, d)) in src
            .data_mut()
            .chunks_exact_mut(4)
            .zip(dst.data_mut().chunks_exact_mut(4))
            .enumerate()
        {
            let (x, y) = (i as u8, (i >> 8) as u8);
            let a = x.wrapping_add(offset);
            let alpha = if a == 0 { 255 } else { a };
            s.copy_from_slice(&[x, !x, x.wrapping_add(19), alpha]);
            d.copy_from_slice(&[y, y.wrapping_add(73), !y, y]);
        }
        let sparse = Sparse::from_pixmap(&src);
        let mut expected = dst.clone();
        sparse.over(&mut dst, (0, 0), clip);
        for (s, d) in src
            .data()
            .chunks_exact(4)
            .zip(expected.data_mut().chunks_exact_mut(4))
        {
            let keep = 255 - u16::from(s[3]);
            for c in 0..4 {
                d[c] = (u16::from(s[c]) + ((u16::from(d[c]) * keep + 255) >> 8)) as u8;
            }
        }
        assert_eq!(diff_pixels(&dst, &expected), 0, "offset {offset}");
    }
}

#[test]
fn raster_primitives_match_tiny_skia_pixel_exact_including_clipping_and_wide_spans() {
    let colors = [
        Color::from_rgba8(255, 195, 96, 255),
        Color::from_rgba8(58, 16, 3, 149),
        Color::from_rgba8(83, 255, 221, 201),
    ];

    // 1. Rounded rectangles (narrow, clipped, and wide > 512px tiled).
    for (w, h, rx, ry, rw, rh, rad, clip) in [
        (
            160u32,
            96u32,
            12.3f32,
            10.7f32,
            110.5f32,
            62.2f32,
            14.0f32,
            Rect::new(0, 0, 160, 96),
        ),
        (
            160,
            96,
            -8.5,
            -6.2,
            90.0,
            70.0,
            12.0,
            Rect::new(10, 12, 120, 80),
        ),
        (
            1200,
            64,
            15.25,
            8.5,
            1150.5,
            42.0,
            10.0,
            Rect::new(0, 0, 1200, 64),
        ),
        (
            1200,
            64,
            15.25,
            8.5,
            1150.5,
            42.0,
            10.0,
            Rect::new(300, 14, 900, 50),
        ),
    ] {
        for &color in &colors {
            let mut orig = Pixmap::new(w, h).expect("orig");
            orig.fill(Color::from_rgba8(24, 28, 34, 255));
            let mut got = orig.clone();
            let mut want = orig.clone();

            raster::fill_rrect_clipped(&mut got, rx, ry, rw, rh, rad, color, clip);

            let path = rrect_quad_path(rx, ry, rw, rh, rad);
            let mut paint = Paint {
                anti_alias: true,
                ..Paint::default()
            };
            paint.set_color(color);
            want.fill_path(
                &path,
                &paint,
                FillRule::Winding,
                Transform::identity(),
                None,
            );

            assert_eq!(
                diff_pixels_in_clip(&got, &want, &orig, clip),
                0,
                "rrect mismatch ({w}x{h}, clip={clip:?}, color={color:?})"
            );
        }
    }

    // 2. Polygons (including off-top clipped polygon testing edge advancement!).
    let poly = [
        [20.2, -12.4],
        [140.8, 18.6],
        [115.3, 112.9],
        [45.1, 78.2],
        [8.4, 34.7],
    ];
    for clip in [Rect::new(0, 0, 160, 120), Rect::new(25, 20, 130, 95)] {
        for &color in &colors {
            let mut orig = Pixmap::new(160, 120).expect("orig");
            orig.fill(Color::from_rgba8(18, 22, 26, 255));
            let mut got = orig.clone();
            let mut want = orig.clone();

            raster::fill_poly_clipped(&mut got, &poly, color, clip);

            let mut pb = PathBuilder::new();
            pb.move_to(poly[0][0], poly[0][1]);
            for &p in &poly[1..] {
                pb.line_to(p[0], p[1]);
            }
            pb.close();
            let path = pb.finish().expect("poly");
            let mut paint = Paint {
                anti_alias: true,
                ..Paint::default()
            };
            paint.set_color(color);
            want.fill_path(
                &path,
                &paint,
                FillRule::Winding,
                Transform::identity(),
                None,
            );

            assert_eq!(
                diff_pixels_in_clip(&got, &want, &orig, clip),
                0,
                "poly mismatch clip={clip:?}"
            );
        }
    }

    // 3. Circles (matching tiny-skia's exact conic circle decomposition, including clipped
    // top/left spans that exercise `StackEdge::advance_to`!).
    for (cx, cy, r, clip) in [
        (60.3, 52.7, 28.4, Rect::new(0, 0, 128, 128)),
        (40.0, 40.0, 32.0, Rect::new(35, 52, 90, 90)),
    ] {
        for &color in &colors {
            let mut orig = Pixmap::new(128, 128).expect("orig");
            orig.fill(Color::from_rgba8(30, 30, 30, 255));
            let mut got = orig.clone();
            let mut want = orig.clone();

            raster::fill_circle_clipped(&mut got, cx, cy, r, color, clip);

            let path = PathBuilder::from_circle(cx, cy, r).expect("circle");
            let mut paint = Paint {
                anti_alias: true,
                ..Paint::default()
            };
            paint.set_color(color);
            want.fill_path(
                &path,
                &paint,
                FillRule::Winding,
                Transform::identity(),
                None,
            );

            assert_eq!(
                diff_pixels_in_clip(&got, &want, &orig, clip),
                0,
                "circle mismatch clip={clip:?}"
            );
        }
    }

    // 4. Round-capped stroked lines (unclipped and clipped mid-segment).
    for (a, b, width, clip) in [
        ([12.4, 15.2], [110.7, 88.9], 7.5, Rect::new(0, 0, 128, 128)),
        (
            [40.0, 8.0],
            [95.0, 118.0],
            11.0,
            Rect::new(20, 30, 110, 105),
        ),
    ] {
        for &color in &colors {
            let mut orig = Pixmap::new(128, 128).expect("orig");
            orig.fill(Color::from_rgba8(20, 25, 30, 255));
            let mut got = orig.clone();
            let mut want = orig.clone();

            raster::stroke_round_line_clipped(&mut got, a, b, width, color, clip);

            let mut pb = PathBuilder::new();
            pb.move_to(a[0], a[1]);
            pb.line_to(b[0], b[1]);
            let path = pb.finish().expect("line");
            let mut paint = Paint {
                anti_alias: true,
                ..Paint::default()
            };
            paint.set_color(color);
            let stroke = Stroke {
                width,
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                ..Stroke::default()
            };
            want.stroke_path(&path, &paint, &stroke, Transform::identity(), None);

            assert_eq!(
                diff_pixels_in_clip(&got, &want, &orig, clip),
                0,
                "line mismatch clip={clip:?}"
            );
        }
    }

    // 5. Pixel-aligned and fractional rectangles.
    for (x, y, rw, rh, clip) in [
        (10.0, 12.0, 44.0, 28.0, Rect::new(0, 0, 96, 64)),
        (10.0, 12.0, 44.0, 28.0, Rect::new(20, 18, 50, 35)),
        (10.35, 12.6, 44.2, 28.15, Rect::new(0, 0, 96, 64)),
    ] {
        for &color in &colors {
            let mut orig = Pixmap::new(96, 64).expect("orig");
            orig.fill(Color::from_rgba8(15, 15, 20, 255));
            let mut got = orig.clone();
            let mut want = orig.clone();

            raster::fill_rect_clipped(&mut got, x, y, rw, rh, color, clip);

            let mut pb = PathBuilder::new();
            pb.push_rect(
                plugin_kit_pixels::tiny_skia::Rect::from_xywh(x, y, rw, rh).expect("rect"),
            );
            let path = pb.finish().expect("rect path");
            let mut paint = Paint {
                anti_alias: true,
                ..Paint::default()
            };
            paint.set_color(color);
            want.fill_path(
                &path,
                &paint,
                FillRule::Winding,
                Transform::identity(),
                None,
            );

            assert_eq!(
                diff_pixels_in_clip(&got, &want, &orig, clip),
                0,
                "rect mismatch ({x},{y},{rw},{rh})"
            );
        }
    }
}

/// Independent scalar reference for separable 8.8 fixed-point bilinear conversion.
fn reference_convert_region_scaled(
    src: &Pixmap,
    region: Rect,
    dst: &mut [u32],
    dw: u32,
    dh: u32,
    damage: &Damage,
) -> Vec<Rect> {
    let mut out = Vec::new();
    let Some(reg) = region.intersection(Rect::new(0, 0, src.width() as i32, src.height() as i32))
    else {
        return out;
    };
    let sw = reg.width() as usize;
    let sh = reg.height() as usize;
    let dw_u = dw as usize;
    let dh_u = dh as usize;
    let stride = src.width() as usize;
    let data = src.data();

    if sw == dw_u && sh == dh_u {
        for r in damage.rects().iter().filter_map(|r| r.intersection(reg)) {
            let dx0 = (r.left - reg.left) as usize;
            let dy0 = (r.top - reg.top) as usize;
            let dx1 = (r.right - reg.left) as usize;
            let dy1 = (r.bottom - reg.top) as usize;
            for row in 0..(dy1 - dy0) {
                for col in 0..(dx1 - dx0) {
                    let s = ((r.top as usize + row) * stride + r.left as usize + col) * 4;
                    dst[(dy0 + row) * dw_u + dx0 + col] =
                        u32::from_be_bytes([255, data[s], data[s + 1], data[s + 2]]);
                }
            }
            out.push(Rect::new(dx0 as i32, dy0 as i32, dx1 as i32, dy1 as i32));
        }
        return out;
    }

    let sx_scale = sw as f64 / dw_u as f64;
    let sy_scale = sh as f64 / dh_u as f64;
    let inv_sx = dw_u as f64 / sw as f64;
    let inv_sy = dh_u as f64 / sh as f64;
    let max_sx = sw.saturating_sub(2);
    let max_sy = sh.saturating_sub(2);

    for r in damage.rects().iter().filter_map(|r| r.intersection(reg)) {
        let dx0 =
            (((r.left - reg.left) as f64 * inv_sx).floor().max(0.0) as usize).saturating_sub(1);
        let dy0 = (((r.top - reg.top) as f64 * inv_sy).floor().max(0.0) as usize).saturating_sub(1);
        let dx1 = ((((r.right - reg.left) as f64 * inv_sx).ceil().max(0.0) as usize) + 1).min(dw_u);
        let dy1 = ((((r.bottom - reg.top) as f64 * inv_sy).ceil().max(0.0) as usize) + 1).min(dh_u);
        if dx1 <= dx0 || dy1 <= dy0 {
            continue;
        }
        for dy in dy0..dy1 {
            let (sy0, sy1, wy) = if sh == 1 {
                (reg.top as usize, reg.top as usize, 0u32)
            } else {
                let fy = ((dy as f64 + 0.5) * sy_scale - 0.5).clamp(0.0, (sh - 1) as f64);
                let iy = (fy.floor() as usize).min(max_sy);
                (
                    reg.top as usize + iy,
                    reg.top as usize + iy + 1,
                    ((fy - iy as f64) * 256.0).round() as u32,
                )
            };
            let iwy = 256 - wy;
            for dx in dx0..dx1 {
                let (sx0, sx1, wx) = if sw == 1 {
                    (reg.left as usize, reg.left as usize, 0u32)
                } else {
                    let fx = ((dx as f64 + 0.5) * sx_scale - 0.5).clamp(0.0, (sw - 1) as f64);
                    let ix = (fx.floor() as usize).min(max_sx);
                    (
                        reg.left as usize + ix,
                        reg.left as usize + ix + 1,
                        ((fx - ix as f64) * 256.0).round() as u32,
                    )
                };
                let iwx = 256 - wx;
                let p = |sy: usize, sx: usize| -> [u32; 3] {
                    let o = (sy * stride + sx) * 4;
                    [
                        u32::from(data[o]),
                        u32::from(data[o + 1]),
                        u32::from(data[o + 2]),
                    ]
                };
                let (c00, c10, c01, c11) = (p(sy0, sx0), p(sy0, sx1), p(sy1, sx0), p(sy1, sx1));
                let mut ch = [0u32; 3];
                for c in 0..3 {
                    let h0 = (c00[c] * iwx + c10[c] * wx + 128) >> 8;
                    let h1 = (c01[c] * iwx + c11[c] * wx + 128) >> 8;
                    ch[c] = (h0 * iwy + h1 * wy + 128) >> 8;
                }
                dst[dy * dw_u + dx] = 0xff00_0000 | (ch[0] << 16) | (ch[1] << 8) | ch[2];
            }
        }
        out.push(Rect::new(dx0 as i32, dy0 as i32, dx1 as i32, dy1 as i32));
    }
    out
}

#[test]
fn convert_scaled_matches_scalar_reference_across_scales_regions_and_wide_tiles() {
    let mut rng = Rng(0x7777_beef);
    let src = rng.picture(1280, 320);

    for (region, dw, dh) in [
        (Rect::new(0, 0, 1280, 320), 1280u32, 320u32), // 1:1
        (Rect::new(0, 0, 1280, 320), 640, 160),        // 2x downscale (crosses 512px tile!)
        (Rect::new(0, 0, 1280, 200), 913, 143),        // odd ratio + active sub-height
        (Rect::new(100, 40, 400, 180), 620, 290),      // upscale + cropped region
    ] {
        let mut dmg = Damage::new();
        dmg.add(Rect::new(-20, -10, 260, 120));
        dmg.add(Rect::new(500, 80, 1300, 250));
        dmg.add(Rect::new(1500, 0, 1600, 50)); // completely out of bounds

        let mut got = vec![0xdead_beef; (dw * dh) as usize + 5];
        let mut want = got.clone();
        let mut got_dmg = Vec::new();
        convert_region_scaled_into(&src, region, &mut got, dw, dh, &dmg, &mut got_dmg)
            .expect("convert_region_scaled_into");
        let want_dmg = reference_convert_region_scaled(&src, region, &mut want, dw, dh, &dmg);

        assert_eq!(got_dmg, want_dmg, "damage mismatch ({dw}x{dh})");
        assert_eq!(got, want, "pixel mismatch ({dw}x{dh})");
    }

    // 1x1 source edge case + convert_scaled wrapper + short target error check.
    let one = rng.picture(1, 1);
    let mut dst = vec![0u32; 16];
    let dmg = convert_scaled(&one, &mut dst, 4, 4, &Damage::full(Rect::new(0, 0, 1, 1)))
        .expect("1x1 upscale");
    assert_eq!(dmg, vec![Rect::new(0, 0, 4, 4)]);
    let px = one.data();
    let expected_word = u32::from_be_bytes([255, px[0], px[1], px[2]]);
    assert!(dst.iter().all(|&w| w == expected_word));

    let mut short = vec![0x1111_2222; 15];
    assert!(
        convert_scaled_into(
            &one,
            &mut short,
            4,
            4,
            &Damage::full(Rect::new(0, 0, 1, 1)),
            &mut Vec::new()
        )
        .is_err()
    );
    assert!(short.iter().all(|&w| w == 0x1111_2222));
}

#[test]
fn sprite_cell_stamp_matches_scalar_reference_and_slices_grid() {
    let mut rng = Rng(0x5a5a_1234);
    let mut sheet = Pixmap::new(128, 64).expect("sheet");
    // Paint two 64x64 cells with opaque cores + AA rims.
    for cell_idx in 0..2 {
        let ox = cell_idx * 64;
        for y in 0..64 {
            for x in 0..64 {
                let dx = x as f32 - 31.5;
                let dy = y as f32 - 31.5;
                let d = dx.hypot(dy);
                let a = if d < 22.0 {
                    255
                } else if d < 25.0 {
                    ((25.0 - d) / 3.0 * 255.0) as u8
                } else {
                    0
                };
                if a > 0 {
                    let i = (y * 128 + ox + x) * 4;
                    let r = (((x * 4 + cell_idx * 70) as u32 * u32::from(a)) / 255) as u8;
                    let g = (((y * 4) as u32 * u32::from(a)) / 255) as u8;
                    let b = (((rng.next() % 200) * u32::from(a)) / 255) as u8;
                    sheet.data_mut()[i..i + 4].copy_from_slice(&[r, g, b, a]);
                }
            }
        }
    }
    let cells = SpriteCell::slice_grid(&sheet, 64, 64, 2, 2);
    assert_eq!(cells.len(), 2);
    assert_eq!((cells[0].width(), cells[0].height()), (64, 64));
    assert!(cells[0].radius() > 24.0 && cells[0].radius() < 28.0);

    // Verify slice_grid matches from_pixmap on extracted rect.
    let sub = sheet
        .clone_rect(plugin_kit_pixels::tiny_skia::IntRect::from_xywh(64, 0, 64, 64).expect("rect"))
        .expect("sub");
    let cell_direct = SpriteCell::from_pixmap(&sub);
    for (angle, scale, clip) in [
        (0.0f32, 1.0f32, Rect::new(0, 0, 160, 160)),
        (0.73, 0.85, Rect::new(20, 25, 130, 135)),
        (-1.42, 1.25, Rect::new(0, 0, 160, 160)),
    ] {
        let mut a = Pixmap::new(160, 160).expect("a");
        a.fill(Color::from_rgba8(32, 36, 42, 255));
        let mut b = a.clone();
        cells[1].stamp(&mut a, [80.3, 79.7], scale, angle, clip);
        cell_direct.stamp(&mut b, [80.3, 79.7], scale, angle, clip);
        assert_eq!(diff_pixels(&a, &b), 0);
        // Pixels outside clip must remain completely untouched.
        for y in 0..160i32 {
            for x in 0..160i32 {
                if x < clip.left || x >= clip.right || y < clip.top || y >= clip.bottom {
                    let p = a.pixel(x as u32, y as u32).expect("px");
                    assert_eq!((p.red(), p.green(), p.blue(), p.alpha()), (32, 36, 42, 255));
                }
            }
        }
        // Centre pixel must have been painted when inside clip.
        let center = a.pixel(80, 80).expect("center");
        assert_ne!((center.red(), center.green(), center.blue()), (32, 36, 42));
    }
}

#[test]
fn compact_layer_matches_dense_over_and_avoids_double_blending_overlapping_damage() {
    let mut rng = Rng(0xc0de_9999);
    let src = rng.picture(97, 73);
    let layer = CompactLayer::new(&src);
    assert!(!layer.is_empty());
    assert!(layer.pixel_count() < 97 * 73);

    for at in [(0, 0), (-15, 11), (42, -9), (200, 200)] {
        let base = rng.picture(128, 100);
        let mut got = base.clone();
        let mut want = base.clone();
        let clip = Rect::new(12, 8, 115, 92);
        layer.over(&mut got, at, clip);
        over(&mut want, &src, at, clip);
        assert_eq!(
            diff_pixels(&got, &want),
            0,
            "compact over mismatch at {at:?}"
        );
    }

    // Overlapping damage rectangles MUST NOT double-blend semi-transparent pixels!
    let mut base = Pixmap::new(128, 100).expect("base");
    base.fill(Color::from_rgba8(40, 50, 60, 255));
    let mut dmg = Damage::new();
    dmg.add(Rect::new(10, 10, 80, 70));
    dmg.add(Rect::new(40, 30, 110, 90)); // overlaps [40..80, 30..70]
    let mut got = base.clone();
    layer.over_damage(&mut got, (15, 12), &dmg);

    let mut want = base.clone();
    // Reference: composite over union of exact pixels touched by any damage rect (each pixel once).
    for y in 0..100i32 {
        for x in 0..128i32 {
            let touched = dmg
                .rects()
                .iter()
                .any(|&r| x >= r.left && x < r.right && y >= r.top && y < r.bottom);
            if touched {
                over(&mut want, &src, (15, 12), Rect::new(x, y, x + 1, y + 1));
            }
        }
    }
    assert_eq!(
        diff_pixels(&got, &want),
        0,
        "overlapping damage double-blended"
    );
}

#[test]
fn damage_propagate_and_into_helpers_preserve_non_inflating_bounds() {
    let bounds = Rect::new(0, 0, 400, 400);
    // Two diagonally placed controls (a, b) with a static neighbor (c) sitting in the
    // bounding-box corner between them; a fourth control (d) overlaps (a) directly.
    let a = Rect::new(10, 10, 60, 60);
    let b = Rect::new(200, 200, 250, 250);
    let c = Rect::new(200, 10, 250, 60); // static neighbor — must NOT be pulled in!
    let d = Rect::new(50, 50, 110, 110); // touches a

    let mut dmg = Damage::new();
    dmg.add(a);
    dmg.add(b);
    dmg.propagate(&[a, b, c, d], bounds);
    assert!(dmg.rects().contains(&a));
    assert!(dmg.rects().contains(&b));
    assert!(dmg.rects().contains(&d));
    assert!(
        !dmg.rects().contains(&c),
        "static diagonal neighbor inflated"
    );

    let mut clipped = Damage::new();
    dmg.clip_into(Rect::new(0, 0, 100, 100), &mut clipped);
    assert_eq!(clipped, dmg.clipped(Rect::new(0, 0, 100, 100)));

    let mut buf = Damage::new();
    Damage::for_buffer_into(bounds, Some(&dmg), 1, true, &mut buf);
    assert_eq!(buf, Damage::for_buffer(bounds, Some(&dmg), 1, true));
    Damage::for_buffer_into(bounds, Some(&dmg), 0, true, &mut buf);
    assert_eq!(buf, Damage::full(bounds));
}

#[test]
fn adversarial_edge_cases_never_panic_on_nan_extreme_or_degenerate_inputs() {
    let mut one = Pixmap::new(1, 1).expect("1x1");
    one.fill(Color::from_rgba8(10, 20, 30, 255));
    let before = one.clone();
    let empty_clip = Rect::new(5, 5, 5, 5);
    let red = Color::from_rgba8(255, 0, 0, 255);

    // NaN, infinity, extreme, zero/negative dimensions, empty clip.
    raster::fill_rect_clipped(
        &mut one,
        f32::NAN,
        0.0,
        10.0,
        10.0,
        red,
        Rect::new(0, 0, 1, 1),
    );
    raster::fill_rect_clipped(&mut one, 0.0, 0.0, -5.0, 10.0, red, Rect::new(0, 0, 1, 1));
    raster::fill_rect_clipped(&mut one, 0.0, 0.0, 1e30, 1e30, red, Rect::new(0, 0, 1, 1));
    raster::fill_rrect_clipped(
        &mut one,
        0.0,
        0.0,
        10.0,
        10.0,
        f32::NAN,
        red,
        Rect::new(0, 0, 1, 1),
    );
    raster::fill_rrect_clipped(&mut one, 0.0, 0.0, 10.0, 10.0, 2.0, red, empty_clip);
    raster::fill_poly(
        &mut one,
        &[[f32::INFINITY, 0.0], [1.0, 1.0], [0.0, 1.0]],
        red,
    );
    raster::fill_poly(&mut one, &[[0.0, 0.0], [1.0, 1.0]], red);
    raster::stroke_round_line(&mut one, [0.0, 0.0], [1.0, 1.0], f32::NAN, red);
    raster::stroke_round_line(&mut one, [0.0, 0.0], [1.0, 1.0], -2.0, red);
    raster::fill_circle(&mut one, f32::NAN, 0.0, 5.0, red);
    raster::fill_circle(&mut one, 0.0, 0.0, 0.0, red);
    assert_eq!(one, before);

    // 1x1 SpriteCell + NaN / Inf / zero scale / extreme angle.
    let cell1 = SpriteCell::from_pixmap(&one);
    cell1.stamp(&mut one, [f32::NAN, 0.0], 1.0, 0.0, Rect::new(0, 0, 1, 1));
    cell1.stamp(&mut one, [0.0, 0.0], 0.0, 0.0, Rect::new(0, 0, 1, 1));
    cell1.stamp(
        &mut one,
        [0.0, 0.0],
        f32::INFINITY,
        0.0,
        Rect::new(0, 0, 1, 1),
    );
    cell1.stamp(&mut one, [0.0, 0.0], 1.0, f32::NAN, Rect::new(0, 0, 1, 1));
    cell1.stamp(&mut one, [0.5, 0.5], 1.0, 0.5, Rect::new(0, 0, 1, 1));

    // >64-vertex polygon fallback works cleanly.
    let mut big_poly = Vec::new();
    for i in 0..80 {
        let a = std::f32::consts::TAU * i as f32 / 80.0;
        big_poly.push([32.0 + 20.0 * a.cos(), 32.0 + 20.0 * a.sin()]);
    }
    let mut canvas = Pixmap::new(64, 64).expect("canvas");
    raster::fill_poly(&mut canvas, &big_poly, red);
    assert_eq!(canvas.pixel(32, 32).expect("center").red(), 255);

    // 4K full-width rounded rect renders cleanly without panic.
    let mut four_k = Pixmap::new(3840, 40).expect("4k strip");
    raster::fill_rrect(&mut four_k, 10.0, 4.0, 3820.0, 32.0, 8.0, red);
    assert_eq!(four_k.pixel(1920, 20).expect("mid").red(), 255);
}
