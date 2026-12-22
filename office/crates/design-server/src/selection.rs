//! Pure-Rust Photoshop-grade Selection Mask engine:
//! - Magic Wand flood fill (contiguous BFS & global color match with tolerance)
//! - Freehand Lasso polygon & Rectangular marquee selection rasterization
//! - Separable box-blur feathering (`羽化`) & invert (`反选`)
//! - Constrained raster fill / erase & one-click Selection -> LayerMask conversion
//! - Crisp marching-edge overlay renderer for live Design Studio feedback

use crate::model::{BezierPoint, LayerMask, Rgba8};
use crate::raster::{TILE_SIZE, TiledBitmap};
use std::collections::VecDeque;
use tiny_skia::{FillRule, Mask, PathBuilder, Pixmap, Transform};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectionMask {
    pub width: u32,
    pub height: u32,
    /// Row-major `0..=255` selection intensity (`0` = unselected, `255` = selected).
    pub alpha: Vec<u8>,
}

impl SelectionMask {
    pub fn empty(width: u32, height: u32) -> Self {
        let w = width.max(1);
        let h = height.max(1);
        Self {
            width: w,
            height: h,
            alpha: vec![0u8; (w as usize) * (h as usize)],
        }
    }

    pub fn is_empty(&self) -> bool {
        !self.alpha.iter().any(|&a| a > 0)
    }

    pub fn selected_pixel_count(&self) -> usize {
        self.alpha.iter().filter(|&&a| a > 0).count()
    }

    pub fn bounds(&self) -> Option<[u32; 4]> {
        let w = self.width as usize;
        let h = self.height as usize;
        let mut min_x = w;
        let mut min_y = h;
        let mut max_x = 0usize;
        let mut max_y = 0usize;
        let mut any = false;
        for y in 0..h {
            let row = y * w;
            for x in 0..w {
                if self.alpha[row + x] > 0 {
                    any = true;
                    min_x = min_x.min(x);
                    min_y = min_y.min(y);
                    max_x = max_x.max(x);
                    max_y = max_y.max(y);
                }
            }
        }
        any.then_some([
            min_x as u32,
            min_y as u32,
            (max_x - min_x + 1) as u32,
            (max_y - min_y + 1) as u32,
        ])
    }

    /// Rectangular marquee selection in artboard pixel space.
    pub fn from_rect(width: u32, height: u32, x: f32, y: f32, rw: f32, rh: f32) -> Self {
        let mut mask = Self::empty(width, height);
        let x0 = (x.floor() as i32).clamp(0, width as i32) as usize;
        let y0 = (y.floor() as i32).clamp(0, height as i32) as usize;
        let x1 = ((x + rw).ceil() as i32).clamp(0, width as i32) as usize;
        let y1 = ((y + rh).ceil() as i32).clamp(0, height as i32) as usize;
        let w = width as usize;
        for py in y0..y1 {
            let row = py * w;
            for px in x0..x1 {
                mask.alpha[row + px] = 255;
            }
        }
        mask
    }

    /// Rasterize a mathematical cubic Bézier path directly into an anti-aliased selection mask
    /// using `tiny_skia::PathBuilder::cubic_to` (exact Photoshop Pen `Ctrl+Enter` cutout edges).
    pub fn from_bezier_path(
        width: u32,
        height: u32,
        points: &[BezierPoint],
        closed: bool,
    ) -> Self {
        let w = width.max(1);
        let h = height.max(1);
        if points.len() < 2 {
            return Self::empty(w, h);
        }
        let mut pb = PathBuilder::new();
        pb.move_to(points[0].anchor[0], points[0].anchor[1]);
        let seg_count = if closed { points.len() } else { points.len() - 1 };
        for i in 0..seg_count {
            let p0 = &points[i];
            let p1 = &points[(i + 1) % points.len()];
            match (p0.handle_out, p1.handle_in) {
                (Some(c1), Some(c2)) => {
                    pb.cubic_to(c1[0], c1[1], c2[0], c2[1], p1.anchor[0], p1.anchor[1]);
                }
                (Some(c1), None) => {
                    pb.cubic_to(
                        c1[0],
                        c1[1],
                        p1.anchor[0],
                        p1.anchor[1],
                        p1.anchor[0],
                        p1.anchor[1],
                    );
                }
                (None, Some(c2)) => {
                    pb.cubic_to(
                        p0.anchor[0],
                        p0.anchor[1],
                        c2[0],
                        c2[1],
                        p1.anchor[0],
                        p1.anchor[1],
                    );
                }
                (None, None) => {
                    pb.line_to(p1.anchor[0], p1.anchor[1]);
                }
            }
        }
        pb.close();
        let Some(path) = pb.finish() else {
            return Self::empty(w, h);
        };
        let Some(mut mask) = Mask::new(w, h) else {
            return Self::empty(w, h);
        };
        mask.fill_path(&path, FillRule::Winding, true, Transform::identity());
        Self {
            width: w,
            height: h,
            alpha: mask.data().to_vec(),
        }
    }

    /// Extract selected pixels from a premultiplied `tiny_skia::Pixmap` into a brand-new straight-RGBA
    /// `TiledBitmap`, weighted by anti-aliased selection alpha (`Ctrl/Cmd + J` Photoshop cutout).
    pub fn extract_from_pixmap(&self, src: &Pixmap) -> TiledBitmap {
        let mut out = TiledBitmap::new();
        let w = self.width.min(src.width()) as usize;
        let h = self.height.min(src.height()) as usize;
        let pixels = src.pixels();
        let src_w = src.width() as usize;
        let sel_w = self.width as usize;

        for y in 0..h {
            let ty = (y as i32).div_euclid(TILE_SIZE);
            let ly = (y as i32).rem_euclid(TILE_SIZE) as usize;
            for x in 0..w {
                let ma = self.alpha[y * sel_w + x];
                if ma == 0 {
                    continue;
                }
                let px = pixels[y * src_w + x];
                if px.alpha() == 0 {
                    continue;
                }
                let demul = px.demultiply();
                let out_a = ((demul.alpha() as u32 * ma as u32 + 127) / 255) as u8;
                if out_a == 0 {
                    continue;
                }
                let tx = (x as i32).div_euclid(TILE_SIZE);
                let lx = (x as i32).rem_euclid(TILE_SIZE) as usize;
                let tile = out.tile_or_insert_mut(tx, ty);
                let idx = (ly * (TILE_SIZE as usize) + lx) * 4;
                tile[idx] = demul.red();
                tile[idx + 1] = demul.green();
                tile[idx + 2] = demul.blue();
                tile[idx + 3] = out_a;
            }
        }
        out
    }

    /// Freehand lasso / arbitrary polygon selection with smooth anti-aliased edges.
    pub fn from_polygon(width: u32, height: u32, points: &[[f32; 2]]) -> Self {
        let w = width.max(1);
        let h = height.max(1);
        if points.len() < 3 {
            return Self::empty(w, h);
        }
        let mut pb = PathBuilder::new();
        pb.move_to(points[0][0], points[0][1]);
        for pt in points.iter().skip(1) {
            pb.line_to(pt[0], pt[1]);
        }
        pb.close();
        let Some(path) = pb.finish() else {
            return Self::empty(w, h);
        };
        let Some(mut sk_mask) = Mask::new(w, h) else {
            return Self::empty(w, h);
        };
        sk_mask.fill_path(&path, FillRule::Winding, true, Transform::identity());
        Self {
            width: w,
            height: h,
            alpha: sk_mask.data().to_vec(),
        }
    }

    /// Photoshop Magic Wand (`魔棒`) on a composited premultiplied `Pixmap`.
    /// `tolerance` is `0..=128`; `contiguous = true` runs 4-connected BFS flood fill,
    /// `false` selects all color-similar pixels across the artboard.
    pub fn magic_wand_from_pixmap(
        pixmap: &Pixmap,
        seed_x: i32,
        seed_y: i32,
        tolerance: u8,
        contiguous: bool,
    ) -> Self {
        let w = pixmap.width() as usize;
        let h = pixmap.height() as usize;
        let mut out = Self::empty(pixmap.width(), pixmap.height());
        if w == 0 || h == 0 || seed_x < 0 || seed_y < 0 || seed_x >= w as i32 || seed_y >= h as i32
        {
            return out;
        }
        let data = pixmap.data();
        let unpremul = |idx: usize| -> [i32; 4] {
            let a = data[idx + 3] as i32;
            if a == 0 {
                [0, 0, 0, 0]
            } else if a == 255 {
                [data[idx] as i32, data[idx + 1] as i32, data[idx + 2] as i32, 255]
            } else {
                [
                    (data[idx] as i32 * 255 / a).min(255),
                    (data[idx + 1] as i32 * 255 / a).min(255),
                    (data[idx + 2] as i32 * 255 / a).min(255),
                    a,
                ]
            }
        };
        let sx = seed_x as usize;
        let sy = seed_y as usize;
        let target = unpremul((sy * w + sx) * 4);
        let tol = tolerance as i32;
        let tol_sq = (tol * tol) * 3;
        let soft_sq = ((tol + 6) * (tol + 6)) * 3;

        let eval_match = |px: [i32; 4]| -> u8 {
            if (px[3] - target[3]).abs() > tol.max(12) {
                return 0;
            }
            let dr = px[0] - target[0];
            let dg = px[1] - target[1];
            let db = px[2] - target[2];
            let d2 = dr * dr + dg * dg + db * db;
            if d2 <= tol_sq {
                255
            } else if d2 < soft_sq {
                let frac = 1.0 - ((d2 - tol_sq) as f32 / (soft_sq - tol_sq).max(1) as f32);
                (frac.clamp(0.0, 1.0) * 255.0).round() as u8
            } else {
                0
            }
        };

        if !contiguous {
            for y in 0..h {
                let row = y * w;
                for x in 0..w {
                    out.alpha[row + x] = eval_match(unpremul((row + x) * 4));
                }
            }
            return out;
        }

        let mut visited = vec![false; w * h];
        let mut queue = VecDeque::with_capacity(4096);
        let start = sy * w + sx;
        visited[start] = true;
        out.alpha[start] = 255;
        queue.push_back((sx, sy));

        while let Some((cx, cy)) = queue.pop_front() {
            let neighbors = [
                (cx.wrapping_sub(1), cy),
                (cx + 1, cy),
                (cx, cy.wrapping_sub(1)),
                (cx, cy + 1),
            ];
            for (nx, ny) in neighbors {
                if nx >= w || ny >= h {
                    continue;
                }
                let idx = ny * w + nx;
                if visited[idx] {
                    continue;
                }
                visited[idx] = true;
                let m = eval_match(unpremul(idx * 4));
                if m > 0 {
                    out.alpha[idx] = m;
                    if m >= 128 {
                        queue.push_back((nx, ny));
                    }
                }
            }
        }
        out
    }

    /// Invert selection (`反选`).
    pub fn invert(&mut self) {
        for a in &mut self.alpha {
            *a = 255 - *a;
        }
    }

    /// Fast 2-pass separable box blur feathering (`羽化`) in pixels.
    pub fn feather(&mut self, radius_px: f32) {
        let r = radius_px.round().clamp(0.0, 64.0) as usize;
        if r == 0 || self.width < 2 || self.height < 2 {
            return;
        }
        let w = self.width as usize;
        let h = self.height as usize;
        let mut tmp = vec![0u8; w * h];
        for _ in 0..2 {
            blur_alpha_h(&self.alpha, &mut tmp, w, h, r);
            blur_alpha_v(&tmp, &mut self.alpha, w, h, r);
        }
    }

    /// Convert this selection into a non-destructive `LayerMask` (reveals only selected pixels).
    pub fn to_layer_mask(&self) -> LayerMask {
        let mut bitmap = TiledBitmap::new();
        let w = self.width as usize;
        let h = self.height as usize;
        for y in 0..h {
            let ty = (y as i32).div_euclid(TILE_SIZE);
            let ly = (y as i32).rem_euclid(TILE_SIZE) as usize;
            let row = y * w;
            for x in 0..w {
                let a = self.alpha[row + x];
                if a == 0 {
                    continue;
                }
                let tx = (x as i32).div_euclid(TILE_SIZE);
                let lx = (x as i32).rem_euclid(TILE_SIZE) as usize;
                let tile = bitmap.tile_or_insert_mut(tx, ty);
                let idx = (ly * (TILE_SIZE as usize) + lx) * 4;
                tile[idx] = 255;
                tile[idx + 1] = 255;
                tile[idx + 2] = 255;
                tile[idx + 3] = a;
            }
        }
        LayerMask {
            inverted: false,
            bitmap,
        }
    }

    /// Fill the selected pixels into a `TiledBitmap` with `color` and `opacity`.
    pub fn fill_on_bitmap(&self, bitmap: &mut TiledBitmap, color: Rgba8, opacity: f32) {
        let w = self.width as usize;
        let h = self.height as usize;
        let op = opacity.clamp(0.0, 1.0) * color.alpha_f32();
        if op <= 0.001 {
            return;
        }
        let sr = color.r as f32 / 255.0;
        let sg = color.g as f32 / 255.0;
        let sb = color.b as f32 / 255.0;
        let off_x = bitmap.offset[0].round() as i32;
        let off_y = bitmap.offset[1].round() as i32;

        for y in 0..h {
            let gy = y as i32 - off_y;
            let ty = gy.div_euclid(TILE_SIZE);
            let ly = gy.rem_euclid(TILE_SIZE) as usize;
            let row = y * w;
            for x in 0..w {
                let ma = self.alpha[row + x];
                if ma == 0 {
                    continue;
                }
                let alpha = (ma as f32 / 255.0) * op;
                let gx = x as i32 - off_x;
                let tx = gx.div_euclid(TILE_SIZE);
                let lx = gx.rem_euclid(TILE_SIZE) as usize;
                let tile = bitmap.tile_or_insert_mut(tx, ty);
                let idx = (ly * (TILE_SIZE as usize) + lx) * 4;
                let dr = tile[idx] as f32 / 255.0;
                let dg = tile[idx + 1] as f32 / 255.0;
                let db = tile[idx + 2] as f32 / 255.0;
                let da = tile[idx + 3] as f32 / 255.0;
                let out_a = alpha + da * (1.0 - alpha);
                if out_a > 1e-5 {
                    let inv = 1.0 / out_a;
                    tile[idx] = (((sr * alpha + dr * da * (1.0 - alpha)) * inv).clamp(0.0, 1.0)
                        * 255.0)
                        .round() as u8;
                    tile[idx + 1] = (((sg * alpha + dg * da * (1.0 - alpha)) * inv).clamp(0.0, 1.0)
                        * 255.0)
                        .round() as u8;
                    tile[idx + 2] = (((sb * alpha + db * da * (1.0 - alpha)) * inv).clamp(0.0, 1.0)
                        * 255.0)
                        .round() as u8;
                    tile[idx + 3] = (out_a.clamp(0.0, 1.0) * 255.0).round() as u8;
                }
            }
        }
    }

    /// Clear (erase) the selected pixels from a `TiledBitmap`.
    pub fn clear_on_bitmap(&self, bitmap: &mut TiledBitmap) {
        let w = self.width as usize;
        let h = self.height as usize;
        let off_x = bitmap.offset[0].round() as i32;
        let off_y = bitmap.offset[1].round() as i32;
        for y in 0..h {
            let gy = y as i32 - off_y;
            let ty = gy.div_euclid(TILE_SIZE);
            let ly = gy.rem_euclid(TILE_SIZE) as usize;
            let row = y * w;
            for x in 0..w {
                let ma = self.alpha[row + x];
                if ma == 0 {
                    continue;
                }
                let gx = x as i32 - off_x;
                let tx = gx.div_euclid(TILE_SIZE);
                let Some(tile) = bitmap.tile_mut(tx, ty) else {
                    continue;
                };
                let lx = gx.rem_euclid(TILE_SIZE) as usize;
                let idx = (ly * (TILE_SIZE as usize) + lx) * 4;
                if tile[idx + 3] == 0 {
                    continue;
                }
                let keep = 1.0 - (ma as f32 / 255.0);
                let out_a = ((tile[idx + 3] as f32) * keep).round().clamp(0.0, 255.0) as u8;
                tile[idx + 3] = out_a;
                if out_a == 0 {
                    tile[idx] = 0;
                    tile[idx + 1] = 0;
                    tile[idx + 2] = 0;
                }
            }
        }
        bitmap.prune_empty_tiles();
    }

    /// Render a straight-RGBA8 visual overlay showing a subtle translucent selection tint
    /// plus crisp dashed black/white marching-ants border around the selected region.
    pub fn to_overlay_rgba(&self) -> Vec<u8> {
        let w = self.width as usize;
        let h = self.height as usize;
        let mut out = vec![0u8; w * h * 4];
        for y in 0..h {
            let row = y * w;
            for x in 0..w {
                let a = self.alpha[row + x];
                if a == 0 {
                    continue;
                }
                let inside = a >= 128;
                let is_edge = inside
                    && (x == 0
                        || y == 0
                        || x + 1 == w
                        || y + 1 == h
                        || self.alpha[row + x - 1] < 128
                        || self.alpha[row + x + 1] < 128
                        || self.alpha[(y - 1) * w + x] < 128
                        || self.alpha[(y + 1) * w + x] < 128);
                let idx = (row + x) * 4;
                if is_edge {
                    let stripe = ((x + y) / 4) % 2 == 0;
                    if stripe {
                        out[idx] = 16;
                        out[idx + 1] = 185;
                        out[idx + 2] = 129;
                        out[idx + 3] = 240;
                    } else {
                        out[idx] = 255;
                        out[idx + 1] = 255;
                        out[idx + 2] = 255;
                        out[idx + 3] = 240;
                    }
                } else {
                    // Subtle airy emerald selection tint
                    out[idx] = 16;
                    out[idx + 1] = 185;
                    out[idx + 2] = 129;
                    out[idx + 3] = ((a as u16 * 34) / 255) as u8;
                }
            }
        }
        out
    }
}

fn blur_alpha_h(src: &[u8], dst: &mut [u8], w: usize, h: usize, r: usize) {
    let inv = 1.0 / (2 * r + 1) as f32;
    for y in 0..h {
        let row = y * w;
        let first = src[row] as f32;
        let mut acc = first * (r + 1) as f32;
        for j in 0..r {
            acc += src[row + j.min(w - 1)] as f32;
        }
        for x in 0..w {
            if x > 0 {
                let add = src[row + (x + r).min(w - 1)] as f32;
                let sub = if x > r { src[row + x - r - 1] as f32 } else { first };
                acc += add - sub;
            }
            dst[row + x] = (acc * inv).clamp(0.0, 255.0).round() as u8;
        }
    }
}

fn blur_alpha_v(src: &[u8], dst: &mut [u8], w: usize, h: usize, r: usize) {
    let inv = 1.0 / (2 * r + 1) as f32;
    for x in 0..w {
        let first = src[x] as f32;
        let mut acc = first * (r + 1) as f32;
        for j in 0..r {
            acc += src[j.min(h - 1) * w + x] as f32;
        }
        for y in 0..h {
            if y > 0 {
                let add = src[(y + r).min(h - 1) * w + x] as f32;
                let sub = if y > r { src[(y - r - 1) * w + x] as f32 } else { first };
                acc += add - sub;
            }
            dst[y * w + x] = (acc * inv).clamp(0.0, 255.0).round() as u8;
        }
    }
}
