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

// Inverse-map every destination pixel independently, without scanline clipping,
// fixed-point stepping, packed lanes or any production sampling/blending helpers.
fn scalar_stamp(
    src: &Pixmap,
    dst: &mut Pixmap,
    center: [f32; 2],
    scale: f32,
    angle: f32,
    clip: Rect,
) {
    let (sin, cos) = angle.sin_cos();
    let (sin, cos) = (f64::from(sin), f64::from(cos));
    let (w, h) = (src.width() as usize, src.height() as usize);
    let stride = dst.width() as usize;
    let lerp = |a: u32, b: u32, f: u32| (a * (256 - f) + b * f + 128) / 256;
    for (i, dst) in dst.data_mut().chunks_exact_mut(4).enumerate() {
        let (x, y) = ((i % stride) as i32, (i / stride) as i32);
        if x < clip.left || x >= clip.right || y < clip.top || y >= clip.bottom {
            continue;
        }
        let dx = f64::from(x) + 0.5 - f64::from(center[0]);
        let dy = f64::from(y) + 0.5 - f64::from(center[1]);
        let u = (dx * cos + dy * sin) / f64::from(scale) + w as f64 / 2.0;
        let v = (dy * cos - dx * sin) / f64::from(scale) + h as f64 / 2.0;
        if !(0.0..w as f64).contains(&u) || !(0.0..h as f64).contains(&v) {
            continue;
        }
        let u = (u - 0.5).clamp(0.0, (w - 1) as f64);
        let v = (v - 0.5).clamp(0.0, (h - 1) as f64);
        let (x0, y0) = (u as usize, v as usize);
        let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
        let (fx, fy) = ((u.fract() * 256.0) as u32, (v.fract() * 256.0) as u32);
        let sample = |c: usize| {
            let tap = |x: usize, y: usize| u32::from(src.data()[4 * (y * w + x) + c]);
            let row = |y| lerp(tap(x0, y), tap(x1, y), fx);
            lerp(row(y0), row(y1), fy)
        };
        let keep = 255 - sample(3);
        for (c, d) in dst.iter_mut().enumerate() {
            *d = (sample(c) + (u32::from(*d) * keep + 127) / 255) as u8;
        }
    }
}

#[test]
fn sprite_cell_stamp_matches_scalar_reference_and_slices_grid() {
    use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI};
    let mut rng = Rng(0x51a7_4e11);
    for (w, h, scale) in [
        (2, 2, 1.0),
        (8, 8, 1.0),
        (32, 2, 1.0),
        (16, 16, 1.0),
        (16, 16, 8.0),
        (32, 1, 1.0),
        (1, 32, 1.0),
        (1, 1, 1.0),
    ] {
        // The second cell has distinct edges, including a translucent corner.
        let mut sheet = rng.picture(2 * w, h);
        sheet.data_mut()[4 * w as usize..][..4].copy_from_slice(&[91, 37, 15, 128]);
        let src = sheet
            .clone_rect(
                plugin_kit_pixels::tiny_skia::IntRect::from_xywh(w as i32, 0, w, h).expect("cell"),
            )
            .expect("source");
        let cells = SpriteCell::slice_grid(&sheet, w, h, 2, 2);
        let center = [96.3, 95.7];
        for angle in [0.0, FRAC_PI_4, FRAC_PI_2, PI, 0.73, -1.42] {
            for clip in [Rect::new(-2, -2, 195, 195), Rect::new(95, 95, 130, 135)] {
                let mut got = Pixmap::new(192, 192).expect("frame");
                got.fill(Color::from_rgba8(32, 36, 42, 255));
                let mut want = got.clone();
                cells[1].stamp(&mut got, center, scale, angle, clip);
                scalar_stamp(&src, &mut want, center, scale, angle, clip);
                assert_eq!(
                    diff_pixels(&got, &want),
                    0,
                    "{w}x{h} scale={scale} angle={angle} {clip:?}"
                );
            }
        }
    }
}

#[test]
fn pixel_aligned_sprites_paint_the_entire_cell() {
    for (w, h) in [(2, 2), (8, 8), (32, 2), (16, 16)] {
        let mut src = Pixmap::new(w, h).expect("source");
        src.fill(Color::WHITE);
        let mut dst = Pixmap::new(w, h).expect("frame");
        let grid = SpriteCell::slice_grid(&src, w, h, 1, 1);
        for cell in [&SpriteCell::from_pixmap(&src), &grid[0]] {
            dst.fill(Color::BLACK);
            cell.stamp(
                &mut dst,
                [w as f32 / 2.0, h as f32 / 2.0],
                1.0,
                0.0,
                Rect::new(0, 0, w as i32, h as i32),
            );
            assert_eq!(diff_pixels(&dst, &src), 0, "{w}x{h}");
        }
    }
}

#[test]
fn magnified_grid_cell_paints_all_four_edges_without_bleeding() {
    let mut sheet = Pixmap::new(32, 16).expect("sheet");
    sheet.fill(Color::WHITE);
    let cells = SpriteCell::slice_grid(&sheet, 16, 16, 2, 2);
    let mut dst = Pixmap::new(130, 130).expect("frame");
    dst.fill(Color::BLACK);
    cells[1].stamp(&mut dst, [65.0, 65.0], 8.0, 0.0, Rect::new(0, 0, 130, 130));
    for y in 0..130 {
        for x in 0..130 {
            let inside = (1..129).contains(&x) && (1..129).contains(&y);
            assert_eq!(
                dst.pixel(x, y).expect("pixel").red(),
                if inside { 255 } else { 0 },
                "{x},{y}"
            );
        }
    }
}

#[test]
fn sprite_footprint_includes_left_and_top_but_excludes_right_and_bottom() {
    let mut src = Pixmap::new(2, 2).expect("source");
    src.fill(Color::WHITE);
    let cell = SpriteCell::from_pixmap(&src);
    let clip = Rect::new(0, 0, 13, 13);
    for scale in [1.0, 3.0, 5.0, 6.0] {
        // Both edges land exactly on pixel centres even when 1/scale is inexact.
        let center = [scale + 0.5; 2];
        let mut dst = Pixmap::new(13, 13).expect("frame");
        dst.fill(Color::BLACK);
        let mut want = dst.clone();
        cell.stamp(&mut dst, center, scale, 0.0, clip);
        scalar_stamp(&src, &mut want, center, scale, 0.0, clip);
        assert_eq!(dst, want, "scale={scale}");
    }
}

#[test]
fn clipped_sprite_tiles_keep_the_same_bilinear_weights_as_a_full_redraw() {
    let src = Rng(0xd14c_27a9).picture(16, 16);
    let cell = SpriteCell::from_pixmap(&src);
    for (scale, angle) in [(3.0, 0.0), (7.0, 0.0), (3.5, 0.0), (2.7, 0.73)] {
        let mut full = Pixmap::new(160, 160).expect("frame");
        full.fill(Color::BLACK);
        let mut tiled = full.clone();
        let center = [80.0, 80.0];
        cell.stamp(&mut full, center, scale, angle, Rect::new(0, 0, 160, 160));
        for x in (0..160).step_by(10) {
            cell.stamp(
                &mut tiled,
                center,
                scale,
                angle,
                Rect::new(x, 0, x + 10, 160),
            );
        }
        assert_eq!(diff_pixels(&full, &tiled), 0, "{scale} at {angle}");
    }
}

#[test]
fn wide_cell_clips_to_the_last_texels_without_fixed_point_overflow() {
    let mut src = Pixmap::new(32768, 2).expect("source");
    src.fill(Color::WHITE);
    let mut dst = Pixmap::new(4, 2).expect("frame");
    dst.fill(Color::BLACK);
    let mut want = dst.clone();
    let clip = Rect::new(1, 0, 4, 2);
    SpriteCell::from_pixmap(&src).stamp(&mut dst, [-16381.0, 1.0], 1.0, 0.0, clip);
    scalar_stamp(&src, &mut want, [-16381.0, 1.0], 1.0, 0.0, clip);
    assert_eq!(dst, want);
}

#[test]
fn sliced_and_direct_cells_agree_on_antialiased_discs() {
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

    // >96-vertex polygon fallback works cleanly.
    let mut big_poly = Vec::new();
    for i in 0..100 {
        let a = std::f32::consts::TAU * i as f32 / 100.0;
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

#[test]
fn thick_round_strokes_keep_both_caps_and_match_tiny_skia() {
    let (a, b) = ([540.0, 540.0], [980.0, 870.0]);
    let color = Color::from_rgba8(201, 125, 43, 193);
    let mut original = Pixmap::new(1520, 1410).expect("frame");
    original.fill(Color::from_rgba8(8, 16, 24, 255));
    let mut pb = PathBuilder::new();
    pb.move_to(a[0], a[1]);
    pb.line_to(b[0], b[1]);
    let path = pb.finish().expect("line");
    let mut paint = Paint::default();
    paint.set_color(color);
    for width in [530.0, 600.0, 1000.0] {
        let mut want = original.clone();
        let stroke = Stroke {
            width,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        want.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
        let mut got = original.clone();
        raster::stroke_round_line(&mut got, a, b, width, color);
        assert_eq!(diff_pixels(&got, &want), 0, "width {width}");
        let clip = Rect::new(222, 205, 1300, 1093);
        let mut got = original.clone();
        raster::stroke_round_line_clipped(&mut got, a, b, width, color, clip);
        assert_eq!(
            diff_pixels_in_clip(&got, &want, &original, clip),
            0,
            "clipped width {width}"
        );
    }
}

#[test]
fn upscaled_dirty_pixels_match_a_full_redraw_including_cropped_regions() {
    let mut rng = Rng(0x5566_7788);
    for (dw, dh) in [(56, 42), (64, 48), (128, 96), (128, 12), (16, 96)] {
        let mut src = Pixmap::new(16, 12).expect("source");
        let mut padded = Pixmap::new(23, 19).expect("backing");
        let region = Rect::new(3, 5, 19, 17);
        let mut got = vec![0xff00_0000; (dw * dh) as usize];
        let mut cropped = got.clone();
        let mut want = got.clone();
        let mut out = Vec::new();
        for i in 0..40 {
            let (x, y) = match i {
                0 => (6, 4),
                1 => (0, 0),
                2 => (15, 11),
                _ => ((rng.next() % 16) as i32, (rng.next() % 12) as i32),
            };
            let color = [255, (i * 5) as u8, 192, 255];
            let offset = (y * 16 + x) as usize * 4;
            src.data_mut()[offset..offset + 4].copy_from_slice(&color);
            let offset = ((y + 5) * 23 + x + 3) as usize * 4;
            padded.data_mut()[offset..offset + 4].copy_from_slice(&color);
            convert_scaled_into(
                &src,
                &mut want,
                dw,
                dh,
                &Damage::full(Rect::new(0, 0, 16, 12)),
                &mut out,
            )
            .expect("full");
            convert_scaled_into(
                &src,
                &mut got,
                dw,
                dh,
                &Damage::full(Rect::new(x, y, x + 1, y + 1)),
                &mut out,
            )
            .expect("dirty");
            convert_region_scaled_into(
                &padded,
                region,
                &mut cropped,
                dw,
                dh,
                &Damage::full(Rect::new(x + 3, y + 5, x + 4, y + 6)),
                &mut out,
            )
            .expect("cropped");
            for frame in [&got, &cropped] {
                let stale = frame.iter().zip(&want).filter(|(a, b)| a != b).count();
                assert_eq!(stale, 0, "{dw}x{dh}, source ({x},{y})");
            }
        }
    }
}

#[test]
fn compact_layer_many_rects_blend_only_the_exact_union_once() {
    let mut src = Pixmap::new(210, 120).expect("source");
    src.fill(Color::from_rgba8(200, 50, 90, 120));
    let layer = CompactLayer::new(&src);
    let mut base = src.clone();
    base.fill(Color::from_rgba8(30, 40, 50, 255));
    for count in [70, 100] {
        for diagonal in [true, false] {
            let mut damage = Damage::new();
            for i in (0..count).rev() {
                let (x, y) = if diagonal { (i, i) } else { (2 * i, 30) };
                damage.add(Rect::new(x, y, x + 1, y + 1));
            }
            let mut want = base.clone();
            for &r in damage.rects() {
                over(&mut want, &src, (0, 0), r);
            }
            let mut got = base.clone();
            layer.over_damage(&mut got, (0, 0), &damage);
            assert_eq!(diff_pixels(&got, &want), 0, "{count}, diagonal={diagonal}");
            // Duplicate the first and last clips across the stack capacity boundary.
            damage.add(damage.rects()[0]);
            damage.add(damage.rects()[count as usize - 1]);
            let mut got = base.clone();
            layer.over_damage(&mut got, (0, 0), &damage);
            assert_eq!(
                diff_pixels(&got, &want),
                0,
                "overlap, {count}, diagonal={diagonal}"
            );
        }
    }
}

#[test]
fn single_texel_axes_keep_their_footprint_and_interpolate_along_the_strip() {
    for (w, h) in [(32, 1), (1, 32), (1, 1)] {
        let mut src = Pixmap::new(w, h).expect("cell");
        for (i, p) in src.data_mut().chunks_exact_mut(4).enumerate() {
            let k = i as u8;
            p.copy_from_slice(&[4 * k, 128 - 3 * k, 2 * k, 128]);
        }
        let cell = SpriteCell::from_pixmap(&src);
        for (scale, angle) in [
            (1.0, 0.0),
            (2.0, 0.0),
            (1.0, std::f32::consts::FRAC_PI_2),
            (2.5, 0.71),
            (0.75, -0.4),
        ] {
            let mut got = Pixmap::new(100, 100).expect("frame");
            got.fill(Color::from_rgba8(30, 60, 90, 255));
            let mut want = got.clone();
            let clip = Rect::new(25, 19, 89, 80);
            cell.stamp(&mut got, [50.0, 50.0], scale, angle, clip);
            // Inverse-map destination pixel centres into the half-open source footprint.
            let (sin, cos) = angle.sin_cos();
            for y in clip.top..clip.bottom {
                for x in clip.left..clip.right {
                    let (dx, dy) = (x as f32 - 49.5, y as f32 - 49.5);
                    let u = (dx * cos + dy * sin) / scale + w as f32 / 2.0;
                    let v = (dy * cos - dx * sin) / scale + h as f32 / 2.0;
                    if !(0.0..w as f32).contains(&u) || !(0.0..h as f32).contains(&v) {
                        continue;
                    }
                    let last = (w.max(h) - 1) as usize;
                    let t = (if w > 1 { u - 0.5 } else { v - 0.5 }).clamp(0.0, last as f32);
                    let i = t.floor() as usize;
                    let j = (i + 1).min(last);
                    let f = (t.fract() * 256.0) as u32;
                    let offset = (y * 100 + x) as usize * 4;
                    for (c, dst) in want.data_mut()[offset..offset + 3].iter_mut().enumerate() {
                        let a = u32::from(src.data()[i * 4 + c]);
                        let b = u32::from(src.data()[j * 4 + c]);
                        let fg = (a * (256 - f) + b * f + 128) >> 8;
                        *dst = (fg + (u32::from(*dst) * 127 + 127) / 255) as u8;
                    }
                }
            }
            assert_eq!(diff_pixels(&got, &want), 0, "{w}x{h} at {scale} / {angle}");
        }
    }
}

#[test]
fn compact_layer_opaque_core_and_scanline_interval_cache_match_dense_over() {
    let mut rng = Rng(0x4142_4344);
    // Build a layer with translucent AA rims framing long opaque interiors on every row.
    let mut src = Pixmap::new(160, 48).expect("source");
    for y in 0..48usize {
        for x in 8..152usize {
            let i = (y * 160 + x) * 4;
            let a = if !(12..148).contains(&x) || !(3..45).contains(&y) {
                (20 + (rng.next() % 200)) as u8
            } else {
                255
            };
            let r = ((rng.next() % (u32::from(a) + 1)) & 255) as u8;
            let g = ((rng.next() % (u32::from(a) + 1)) & 255) as u8;
            let b = ((rng.next() % (u32::from(a) + 1)) & 255) as u8;
            src.data_mut()[i..i + 4].copy_from_slice(&[r, g, b, a]);
        }
    }
    let layer = CompactLayer::new(&src);
    let base = rng.picture(180, 64);

    // Clip across left AA edge, opaque core, right AA edge, and full bounds.
    for clip in [
        Rect::new(0, 0, 180, 64),
        Rect::new(10, 2, 24, 50),
        Rect::new(30, 10, 140, 40),
        Rect::new(145, 5, 175, 55),
        Rect::new(15, 0, 160, 64),
    ] {
        let mut got = base.clone();
        let mut want = base.clone();
        layer.over(&mut got, (10, 8), clip);
        over(&mut want, &src, (10, 8), clip);
        assert_eq!(diff_pixels(&got, &want), 0, "clip={clip:?}");
    }

    // >64 overlapping damage rects that collapse on scanlines, plus >64 truly disjoint
    // intervals on a single scanline to exercise `row_overflow`.
    let mut merged_dmg = Damage::new();
    for i in (0..80).rev() {
        let x = 10 + (i % 20) * 8;
        let y = 8 + (i / 20) * 12;
        merged_dmg.add(Rect::new(x, y, x + 20, y + 18));
    }
    let mut disjoint_dmg = Damage::new();
    for i in (0..72).rev() {
        disjoint_dmg.add(Rect::new(10 + i * 2, 12, 11 + i * 2, 44));
    }
    for dmg in [&merged_dmg, &disjoint_dmg] {
        let mut got = base.clone();
        layer.over_damage(&mut got, (10, 8), dmg);
        let mut want = base.clone();
        for y in 0..64i32 {
            for x in 0..180i32 {
                if dmg
                    .rects()
                    .iter()
                    .any(|&r| x >= r.left && x < r.right && y >= r.top && y < r.bottom)
                {
                    over(&mut want, &src, (10, 8), Rect::new(x, y, x + 1, y + 1));
                }
            }
        }
        assert_eq!(diff_pixels(&got, &want), 0);
    }
}

#[test]
fn sprite_cell_1to1_unrotated_and_fy_zero_match_scalar_reference() {
    let mut rng = Rng(0x7711_2233);
    let mut src = rng.picture(48, 36);
    // Include fully transparent, fully opaque, and mixed 16-pixel spans.
    for x in 0..16usize {
        src.data_mut()[x * 4..x * 4 + 4].copy_from_slice(&[0, 0, 0, 0]);
        src.data_mut()[(48 + x) * 4..(48 + x) * 4 + 4].copy_from_slice(&[200, 120, 40, 255]);
    }
    let cell = SpriteCell::from_pixmap(&src);
    let mut base = Pixmap::new(96, 80).expect("frame");
    base.fill(Color::from_rgba8(28, 34, 42, 255));

    for (center, scale, clip) in [
        ([48.0f32, 40.0f32], 1.0f32, Rect::new(0, 0, 96, 80)),
        ([48.0, 40.0], 1.0, Rect::new(30, 25, 68, 55)),
        ([48.35, 40.0], 1.0, Rect::new(10, 10, 86, 70)),
        ([48.0, 40.0], 2.0, Rect::new(0, 0, 96, 80)),
        ([48.25, 40.0], 0.5, Rect::new(20, 15, 76, 65)),
    ] {
        let mut got = base.clone();
        let mut want = base.clone();
        cell.stamp(&mut got, center, scale, 0.0, clip);
        scalar_stamp(&src, &mut want, center, scale, 0.0, clip);
        assert_eq!(
            diff_pixels(&got, &want),
            0,
            "center={center:?} scale={scale} clip={clip:?}"
        );
    }
}

#[test]
fn convert_scaled_separable_row_cache_matches_reference_on_upscale_half_and_subregions() {
    let mut rng = Rng(0x1357_2468);
    let src = rng.picture(1200, 240);
    for (region, dw, dh) in [
        (Rect::new(0, 0, 1200, 240), 600u32, 120u32), // exact 0.5x (wy == 128 everywhere)
        (Rect::new(0, 0, 1200, 240), 1800, 360),      // 1.5x upscale (>1024px tile + row reuse)
        (Rect::new(0, 0, 1200, 240), 800, 160),       // 0.67x fractional downscale
        (Rect::new(40, 20, 940, 200), 1350, 270),     // 1.5x cropped region upscale
        (Rect::new(0, 0, 1200, 1), 1500, 4),          // single-row source
        (Rect::new(0, 0, 1, 240), 4, 360),            // single-column source
    ] {
        let mut dmg = Damage::new();
        dmg.add(Rect::new(0, 0, 420, 140));
        dmg.add(Rect::new(350, 90, 1200, 240));
        let mut got = vec![0xdead_beefu32; (dw * dh) as usize + 3];
        let mut want = got.clone();
        let mut got_dmg = Vec::new();
        convert_region_scaled_into(&src, region, &mut got, dw, dh, &dmg, &mut got_dmg)
            .expect("convert");
        let want_dmg = reference_convert_region_scaled(&src, region, &mut want, dw, dh, &dmg);
        assert_eq!(got_dmg, want_dmg, "damage {dw}x{dh}");
        assert_eq!(got, want, "pixels {dw}x{dh}");
    }
}

#[test]
fn raster_aet_small_wide_and_ultra_wide_tiling_preserve_strip_parity() {
    // Exercises SMALL_TILE_W (<=512), WIDE_TILE_W (<=4096), and >4096 horizontal tiling
    // fallback without external tiny-skia path dependencies.
    let color = Color::from_rgba8(180, 120, 230, 195);
    let mut full = Pixmap::new(4200, 48).expect("ultra-wide");
    full.fill(Color::from_rgba8(16, 20, 28, 255));
    let mut tiled = full.clone();

    raster::fill_rrect(&mut full, 12.25, 6.5, 4175.5, 34.0, 11.0, color);
    raster::stroke_round_line(&mut full, [20.5, 10.2], [4180.3, 38.7], 9.0, color);

    for x in (0..4200).step_by(200) {
        let clip = Rect::new(x, 0, (x + 200).min(4200), 48);
        raster::fill_rrect_clipped(&mut tiled, 12.25, 6.5, 4175.5, 34.0, 11.0, color, clip);
        raster::stroke_round_line_clipped(
            &mut tiled,
            [20.5, 10.2],
            [4180.3, 38.7],
            9.0,
            color,
            clip,
        );
    }
    assert_eq!(diff_pixels(&full, &tiled), 0);
}

#[test]
fn raster_fill_poly_preserves_coincident_x_order_and_clip_top_invariance() {
    let color = Color::from_rgba8(255, 195, 96, 255);
    let mut base = Pixmap::new(64, 64).expect("frame");
    base.fill(Color::BLACK);

    // Opposite-winding edges coincide at x=10.5 with different top scanlines (y=8 vs y=10).
    // Clipping below y=8..11 clamps both edges to start_sy; pixel (10,11) must stay invariant
    // and match the base original-edge-order winding result [240, 183, 90, 255].
    let clip_self_poly = [
        [10.0f32, 12.0],
        [10.0, 11.75],
        [10.5, 10.0],
        [10.5, 12.0],
        [10.5, 8.0],
        [11.0, 8.0],
        [11.0, 12.0],
    ];
    let mut unclipped = base.clone();
    raster::fill_poly_clipped(
        &mut unclipped,
        &clip_self_poly,
        color,
        Rect::new(0, 0, 64, 20),
    );
    let p_ref = unclipped.pixel(10, 11).expect("px");
    assert_eq!(
        [p_ref.red(), p_ref.green(), p_ref.blue(), p_ref.alpha()],
        [240, 183, 90, 255]
    );
    for clip_top in [8, 9, 10, 11] {
        let clip = Rect::new(0, clip_top, 64, 20);
        let mut got = base.clone();
        raster::fill_poly_clipped(&mut got, &clip_self_poly, color, clip);
        assert_eq!(
            diff_pixels_in_clip(&got, &unclipped, &base, clip),
            0,
            "clip_top={clip_top}"
        );
    }

    // Shared vertical seam polygons with differing top scanlines and reversed lobe order.
    let seam_polys: &[(&str, &[[f32; 2]])] = &[
        (
            "shared_vertical_seam_diff_top",
            &[
                [10.0, 10.75],
                [10.5, 10.75],
                [10.5, 15.0],
                [10.5, 8.0],
                [11.0, 8.0],
                [11.0, 15.0],
                [10.0, 15.0],
            ],
        ),
        (
            "shared_vertical_seam_rev_order",
            &[
                [10.5, 8.0],
                [11.0, 8.0],
                [11.0, 15.0],
                [10.0, 15.0],
                [10.0, 10.75],
                [10.5, 10.75],
                [10.5, 15.0],
            ],
        ),
        (
            "multi_lobe_sort_order",
            &[
                [10.0, 10.75],
                [10.5, 10.75],
                [10.5, 11.0],
                [10.5, 5.0],
                [11.0, 5.0],
                [11.0, 11.0],
                [10.5, 11.0],
                [10.5, 15.0],
                [10.0, 15.0],
            ],
        ),
    ];
    for &(name, poly) in seam_polys {
        let mut full = base.clone();
        raster::fill_poly_clipped(&mut full, poly, color, Rect::new(0, 0, 64, 64));
        let p = full.pixel(10, 10).expect("px");
        assert_eq!(
            [p.red(), p.green(), p.blue(), p.alpha()],
            [160, 122, 60, 255],
            "{name}"
        );
        for clip_top in [5, 8, 10, 11] {
            let clip = Rect::new(0, clip_top, 64, 20);
            let mut clipped = base.clone();
            raster::fill_poly_clipped(&mut clipped, poly, color, clip);
            assert_eq!(
                diff_pixels_in_clip(&clipped, &full, &base, clip),
                0,
                "{name} clip_top={clip_top}"
            );
        }
    }
}

#[test]
fn compact_layer_alternating_overflow_bands_and_opaque_sentinel_limits() {
    // 1. Alternating bands: >128 disjoint (overflow), <=64 overlapping, >128 overlapping
    // collapsing under 128, >128 disjoint + full bridge, and 72 disjoint (cached in 128 slots).
    let mut rng = Rng(0x9182_7364);
    let src = rng.picture(320, 84);
    let layer = CompactLayer::new(&src);
    let base = rng.picture(320, 84);
    let mut dmg = Damage::new();
    for i in (0..140i32).rev() {
        dmg.add(Rect::new(i * 2, 4, i * 2 + 1, 18)); // >128 truly disjoint -> row_overflow
    }
    for i in 0..5i32 {
        dmg.add(Rect::new(i * 45, 18, i * 45 + 70, 32)); // small overlapping band
    }
    for i in (0..140i32).rev() {
        let bx = (i % 3) * 95 + (i % 11);
        dmg.add(Rect::new(bx, 32, bx + 24, 48)); // >128 rects collapsing to 3 intervals
    }
    for i in 0..135i32 {
        dmg.add(Rect::new(i * 2, 48, i * 2 + 1, 62));
    }
    dmg.add(Rect::new(0, 48, 320, 62)); // full bridge after overflow
    for i in (0..72i32).rev() {
        dmg.add(Rect::new(i * 4, 62, i * 4 + 2, 80)); // 72 disjoint -> fits in 128-slot cache
    }

    let mut got = base.clone();
    layer.over_damage(&mut got, (0, 0), &dmg);
    let mut want = base.clone();
    for y in 0..84i32 {
        for x in 0..320i32 {
            if dmg
                .rects()
                .iter()
                .any(|&r| x >= r.left && x < r.right && y >= r.top && y < r.bottom)
            {
                over(&mut want, &src, (0, 0), Rect::new(x, y, x + 1, y + 1));
            }
        }
    }
    assert_eq!(diff_pixels(&got, &want), 0, "alternating overflow mismatch");

    // 2. Opaque sentinel & u16::MAX boundary lengths/offsets in CompactRun.
    type OpaqueBoundaryCase = (&'static str, u32, fn(usize) -> [u8; 4]);
    let cases: [OpaqueBoundaryCase; 6] = [
        ("all_opaque_65535", 65535, |x| {
            [(x & 255) as u8, 120, 200, 255]
        }),
        ("all_opaque_65536", 65536, |x| {
            [(x & 255) as u8, 120, 200, 255]
        }),
        ("mixed_off_65534_len_5", 65545, |x| {
            if (65534..65539).contains(&x) {
                [200, 150, 100, 255]
            } else {
                [50, 40, 30, 128]
            }
        }),
        ("mixed_off_65535_sentinel_guard", 65550, |x| {
            if (65535..65545).contains(&x) {
                [200, 150, 100, 255]
            } else {
                [50, 40, 30, 128]
            }
        }),
        ("mixed_off_1_len_65536", 65538, |x| {
            if (1..65537).contains(&x) {
                [220, 180, 140, 255]
            } else {
                [60, 30, 20, 100]
            }
        }),
        ("mixed_off_65534_len_65535", 131072, |x| {
            if (65534..131069).contains(&x) {
                [210, 170, 130, 255]
            } else {
                [40, 20, 10, 90]
            }
        }),
    ];
    for (name, w, fill) in cases {
        let mut s = Pixmap::new(w, 1).expect("long src");
        for (x, px) in s.data_mut().chunks_exact_mut(4).enumerate() {
            px.copy_from_slice(&fill(x));
        }
        let cl = CompactLayer::new(&s);
        let mut d_base = Pixmap::new(w, 1).expect("long dst");
        for (x, px) in d_base.data_mut().chunks_exact_mut(4).enumerate() {
            px.copy_from_slice(&[(x % 97) as u8, 40, 60, 255]);
        }
        for clip in [
            Rect::new(0, 0, w as i32, 1),
            Rect::new(65530.min(w as i32 - 1), 0, 65546.min(w as i32), 1),
        ] {
            let mut got = d_base.clone();
            let mut want = d_base.clone();
            cl.over(&mut got, (0, 0), clip);
            over(&mut want, &s, (0, 0), clip);
            assert_eq!(diff_pixels(&got, &want), 0, "{name} clip={clip:?}");
        }
    }
}

#[test]
fn sprite_cell_odd_clipped_and_rotated_matches_scalar_reference() {
    use std::f32::consts::{FRAC_PI_2, PI};
    let mut rng = Rng(0x2468_ace0);
    for (w, h) in [(3u32, 3u32), (15, 15), (17, 17), (31, 19), (48, 36)] {
        let src = rng.picture(w, h);
        let cell = SpriteCell::from_pixmap(&src);
        let mut base = Pixmap::new(96, 96).expect("frame");
        base.fill(Color::from_rgba8(24, 30, 38, 255));
        for &(center, scale, angle, clip) in &[
            ([48.0f32, 48.0f32], 1.0f32, 0.0f32, Rect::new(0, 0, 96, 96)),
            ([48.5, 48.5], 1.0, 0.0, Rect::new(20, 20, 76, 76)),
            ([2.0, 48.0], 1.0, 0.0, Rect::new(0, 0, 96, 96)),
            ([94.0, 48.0], 1.0, 0.0, Rect::new(0, 0, 96, 96)),
            ([48.35, 48.5], 1.0, 0.0, Rect::new(15, 15, 80, 80)),
            ([48.3, 47.7], 1.0, PI, Rect::new(0, 0, 96, 96)),
            ([48.3, 47.7], 1.0, -PI, Rect::new(18, 18, 78, 78)),
            ([48.3, 47.7], 2.0, FRAC_PI_2, Rect::new(22, 24, 74, 72)),
            ([48.3, 47.7], 1.0, 0.73, Rect::new(25, 25, 70, 70)),
            ([48.3, 47.7], 1.0, -1.42, Rect::new(20, 22, 76, 74)),
        ] {
            let mut got = base.clone();
            let mut want = base.clone();
            cell.stamp(&mut got, center, scale, angle, clip);
            scalar_stamp(&src, &mut want, center, scale, angle, clip);
            assert_eq!(
                diff_pixels(&got, &want),
                0,
                "{w}x{h} center={center:?} scale={scale} angle={angle} clip={clip:?}"
            );
        }
        // Exact half-integer center at `-PI` and tiny angle where fixed-point `dv` rounds to 0:
        // verify full vs clipped-strip invariance.
        for &(center, angle) in &[([48.5f32, 48.5f32], -PI), ([48.0, 48.0], 1e-12)] {
            let mut full = base.clone();
            let mut strips = base.clone();
            cell.stamp(&mut full, center, 1.0, angle, Rect::new(0, 0, 96, 96));
            for x in (0..96).step_by(12) {
                cell.stamp(&mut strips, center, 1.0, angle, Rect::new(x, 0, x + 12, 96));
            }
            assert_eq!(
                diff_pixels(&full, &strips),
                0,
                "{w}x{h} strips center={center:?} angle={angle}"
            );
        }
    }
}

#[test]
fn convert_scaled_tile_seams_and_offset_1px_subregions_match_reference() {
    let mut rng = Rng(0x3141_5926);
    // Offset 1px-wide and 1px-tall subregions inside a larger backing pixmap.
    let sub_src = rng.picture(64, 48);
    for (region, dw, dh, rects) in [
        (
            Rect::new(31, 10, 32, 40),
            7u32,
            75u32,
            &[Rect::new(31, 12, 32, 35)][..],
        ),
        (
            Rect::new(10, 23, 55, 24),
            101,
            9,
            &[Rect::new(12, 23, 50, 24)][..],
        ),
        (
            Rect::new(62, 46, 64, 48),
            15,
            17,
            &[Rect::new(60, 45, 70, 55)][..],
        ),
    ] {
        let mut dmg = Damage::new();
        for &r in rects {
            dmg.add(r);
        }
        let mut got = vec![0xdead_beefu32; (dw * dh) as usize + 5];
        let mut want = got.clone();
        let mut got_dmg = Vec::new();
        convert_region_scaled_into(&sub_src, region, &mut got, dw, dh, &dmg, &mut got_dmg)
            .expect("convert");
        let want_dmg = reference_convert_region_scaled(&sub_src, region, &mut want, dw, dh, &dmg);
        assert_eq!(got_dmg, want_dmg, "subregion dmg {region:?} -> {dw}x{dh}");
        assert_eq!(got, want, "subregion px {region:?} -> {dw}x{dh}");
    }

    // Horizontal tile seam boundaries around TILE=1024 and 2048.
    let seam_src = rng.picture(1200, 19);
    let full_dmg = Damage::full(Rect::new(0, 0, 1200, 19));
    for dw in [1023u32, 1024, 1025, 2047, 2048, 2049] {
        let dh = 35u32;
        let mut got = vec![0xdead_beefu32; (dw * dh) as usize + 3];
        let mut want = got.clone();
        let mut got_dmg = Vec::new();
        convert_region_scaled_into(
            &seam_src,
            Rect::new(0, 0, 1200, 19),
            &mut got,
            dw,
            dh,
            &full_dmg,
            &mut got_dmg,
        )
        .expect("convert");
        let want_dmg = reference_convert_region_scaled(
            &seam_src,
            Rect::new(0, 0, 1200, 19),
            &mut want,
            dw,
            dh,
            &full_dmg,
        );
        assert_eq!(got_dmg, want_dmg, "seam dmg {dw}x{dh}");
        assert_eq!(got, want, "seam px {dw}x{dh}");
    }
}
