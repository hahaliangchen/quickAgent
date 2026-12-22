use std::io::Cursor;

use anyhow::{Context, Result};
use image::{ImageFormat, Rgba, RgbaImage};

use crate::dicom_io::DecodedSlice;
use crate::model::{Annotation, AnnotationKind, LutKind, ViewportState};

/// Map normalized intensity `t` in `[0.0, 1.0]` through a medical colormap LUT.
pub fn apply_lut(lut: LutKind, t: f32) -> [u8; 3] {
    let t = t.clamp(0.0, 1.0);
    match lut {
        LutKind::Grayscale => {
            let v = (t * 255.0).round() as u8;
            [v, v, v]
        }
        LutKind::HotIron => {
            let r = (t * 3.0).clamp(0.0, 1.0);
            let g = (t * 3.0 - 1.0).clamp(0.0, 1.0);
            let b = (t * 3.0 - 2.0).clamp(0.0, 1.0);
            [
                (r * 255.0).round() as u8,
                (g * 255.0).round() as u8,
                (b * 255.0).round() as u8,
            ]
        }
        LutKind::Pet => {
            // Classic PET SUV colormap: black -> blue -> magenta -> red -> yellow -> white
            let stops: [(f32, [f32; 3]); 6] = [
                (0.00, [0.0, 0.0, 0.0]),
                (0.20, [0.0, 0.12, 0.72]),
                (0.45, [0.75, 0.05, 0.72]),
                (0.70, [0.95, 0.15, 0.05]),
                (0.88, [1.0, 0.88, 0.10]),
                (1.00, [1.0, 1.0, 1.0]),
            ];
            interp_stops(&stops, t)
        }
        LutKind::Rainbow => {
            let stops: [(f32, [f32; 3]); 6] = [
                (0.00, [0.0, 0.0, 0.25]),
                (0.20, [0.0, 0.35, 0.95]),
                (0.40, [0.0, 0.85, 0.75]),
                (0.65, [0.95, 0.90, 0.10]),
                (0.85, [0.95, 0.25, 0.05]),
                (1.00, [1.0, 1.0, 1.0]),
            ];
            interp_stops(&stops, t)
        }
        LutKind::CoolBlue => {
            let stops: [(f32, [f32; 3]); 4] = [
                (0.00, [0.02, 0.05, 0.10]),
                (0.45, [0.08, 0.38, 0.65]),
                (0.80, [0.40, 0.82, 0.95]),
                (1.00, [0.95, 0.99, 1.0]),
            ];
            interp_stops(&stops, t)
        }
        LutKind::BoneWarm => {
            let stops: [(f32, [f32; 3]); 4] = [
                (0.00, [0.0, 0.0, 0.0]),
                (0.40, [0.34, 0.32, 0.28]),
                (0.78, [0.85, 0.78, 0.62]),
                (1.00, [1.0, 0.98, 0.92]),
            ];
            interp_stops(&stops, t)
        }
    }
}

fn interp_stops(stops: &[(f32, [f32; 3])], t: f32) -> [u8; 3] {
    for win in stops.windows(2) {
        let (t0, c0) = win[0];
        let (t1, c1) = win[1];
        if t <= t1 {
            let f = if (t1 - t0).abs() < 1e-6 {
                0.0
            } else {
                ((t - t0) / (t1 - t0)).clamp(0.0, 1.0)
            };
            return [
                ((c0[0] + (c1[0] - c0[0]) * f) * 255.0).round() as u8,
                ((c0[1] + (c1[1] - c0[1]) * f) * 255.0).round() as u8,
                ((c0[2] + (c1[2] - c0[2]) * f) * 255.0).round() as u8,
            ];
        }
    }
    let last = stops.last().map(|s| s.1).unwrap_or([1.0, 1.0, 1.0]);
    [
        (last[0] * 255.0).round() as u8,
        (last[1] * 255.0).round() as u8,
        (last[2] * 255.0).round() as u8,
    ]
}

/// Map image coordinates `(ix, iy)` -> transformed output canvas coordinates `(ox, oy)`
/// for a square output canvas of size `(out_w, out_h)`.
pub fn image_to_canvas(
    ix: f64,
    iy: f64,
    cols: u32,
    rows: u32,
    vp: &ViewportState,
    out_w: u32,
    out_h: u32,
) -> (f64, f64) {
    let cw = cols.max(1) as f64;
    let ch = rows.max(1) as f64;
    let mut nx = ix / cw - 0.5;
    let mut ny = iy / ch - 0.5;
    if vp.flip_h {
        nx = -nx;
    }
    if vp.flip_v {
        ny = -ny;
    }
    let rot = ((vp.rotate_deg % 360) + 360) % 360;
    let (rx, ry) = match rot {
        90 => (-ny, nx),
        180 => (-nx, -ny),
        270 => (ny, -nx),
        _ => (nx, ny),
    };
    let zoom = vp.zoom.clamp(0.25, 16.0);
    let base_scale = (out_w as f64 / cw).min(out_h as f64 / ch) * zoom;
    let ox = out_w as f64 * 0.5 + rx * cw * base_scale + vp.pan_x * out_w as f64;
    let oy = out_h as f64 * 0.5 + ry * ch * base_scale + vp.pan_y * out_h as f64;
    (ox, oy)
}

/// Inverse mapping: canvas pixel `(ox, oy)` -> source DICOM image pixel `(ix, iy)`.
pub fn canvas_to_image(
    ox: f64,
    oy: f64,
    cols: u32,
    rows: u32,
    vp: &ViewportState,
    out_w: u32,
    out_h: u32,
) -> (f64, f64) {
    let cw = cols.max(1) as f64;
    let ch = rows.max(1) as f64;
    let zoom = vp.zoom.clamp(0.25, 16.0);
    let base_scale = (out_w as f64 / cw).min(out_h as f64 / ch) * zoom;
    let rx = (ox - out_w as f64 * 0.5 - vp.pan_x * out_w as f64) / (cw * base_scale);
    let ry = (oy - out_h as f64 * 0.5 - vp.pan_y * out_h as f64) / (ch * base_scale);
    let rot = ((vp.rotate_deg % 360) + 360) % 360;
    let (mut nx, mut ny) = match rot {
        90 => (ry, -rx),
        180 => (-rx, -ry),
        270 => (-ry, rx),
        _ => (rx, ry),
    };
    if vp.flip_h {
        nx = -nx;
    }
    if vp.flip_v {
        ny = -ny;
    }
    ((nx + 0.5) * cw, (ny + 0.5) * ch)
}

/// Unified clinical tone-mapping shared by 2D thin-slice (`render.rs`) and Orthogonal MPR/MIP (`volume3d.rs`):
/// - `black_bg_lock`: keeps FOV padding (`hu <= -1500`) and inverted exterior background pure darkroom black `[6, 9, 13]`
/// - `gamma`: non-linear mid-gray shaping (`> 1.0` deepens gray tones for clearer subtle lesions)
/// - `contrast`: S-stretch around mid-gray (`> 1.0` separates subtle GGO / soft-tissue densities)
#[inline]
pub fn map_hu_to_rgb(
    hu: f32,
    lo: f32,
    inv_ww: f32,
    vp: &ViewportState,
    invert_flag: bool,
    is_exterior_bg: bool,
) -> [u8; 3] {
    if vp.black_bg_lock && (hu <= -1500.0 || (invert_flag && is_exterior_bg)) {
        return [6, 9, 13];
    }
    let mut t = ((hu - lo) * inv_ww).clamp(0.0, 1.0);
    let gamma = vp.gamma.clamp(0.4, 2.2) as f32;
    if (gamma - 1.0).abs() > 1e-3 {
        t = t.powf(gamma);
    }
    let contrast = vp.contrast.clamp(0.5, 2.5) as f32;
    if (contrast - 1.0).abs() > 1e-3 {
        t = ((t - 0.5) * contrast + 0.5).clamp(0.0, 1.0);
    }
    if invert_flag {
        t = 1.0 - t;
    }
    apply_lut(vp.lut, t)
}

/// Fast 3x3 Unsharp Mask post-pass for subtle lesion/vessel edge enhancement (skips pure darkroom background).
pub fn apply_unsharp_mask(img: &mut RgbaImage, amount: f64) {
    let amt = amount.clamp(0.0, 1.5) as f32;
    if amt <= 0.01 {
        return;
    }
    let w = img.width() as usize;
    let h = img.height() as usize;
    if w < 3 || h < 3 {
        return;
    }
    let src = img.as_raw().clone();
    let dst = img.as_mut();
    for y in 1..(h - 1) {
        for x in 1..(w - 1) {
            let off = (y * w + x) * 4;
            if src[off] <= 8 && src[off + 1] <= 11 && src[off + 2] <= 15 {
                continue;
            }
            for c in 0..3 {
                let sum = src[((y - 1) * w + (x - 1)) * 4 + c] as f32
                    + src[((y - 1) * w + x) * 4 + c] as f32
                    + src[((y - 1) * w + (x + 1)) * 4 + c] as f32
                    + src[(y * w + (x - 1)) * 4 + c] as f32
                    + src[(y * w + x) * 4 + c] as f32
                    + src[(y * w + (x + 1)) * 4 + c] as f32
                    + src[((y + 1) * w + (x - 1)) * 4 + c] as f32
                    + src[((y + 1) * w + x) * 4 + c] as f32
                    + src[((y + 1) * w + (x + 1)) * 4 + c] as f32;
                let blur = sum * (1.0 / 9.0);
                let orig = src[off + c] as f32;
                let out = (orig + amt * (orig - blur)).clamp(0.0, 255.0);
                dst[off + c] = out.round() as u8;
            }
        }
    }
}

/// Flood-fill exterior air (`< -450 HU`) from slice edges so inverted 2D views keep outside-body background pure black.
fn slice_exterior_air_mask(pixels: &[f32], cols: u32, rows: u32) -> Vec<u8> {
    let nx = cols as usize;
    let ny = rows as usize;
    let mut mask = vec![0u8; nx * ny];
    if nx == 0 || ny == 0 || pixels.len() < nx * ny {
        return mask;
    }
    let mut queue = std::collections::VecDeque::with_capacity((nx + ny) * 2);
    let try_push = |x: usize, y: usize, mask: &mut [u8], q: &mut std::collections::VecDeque<(usize, usize)>| {
        let idx = y * nx + x;
        if mask[idx] == 0 && pixels[idx] < -450.0 {
            mask[idx] = 1;
            q.push_back((x, y));
        }
    };
    for x in 0..nx {
        try_push(x, 0, &mut mask, &mut queue);
        try_push(x, ny - 1, &mut mask, &mut queue);
    }
    for y in 0..ny {
        try_push(0, y, &mut mask, &mut queue);
        try_push(nx - 1, y, &mut mask, &mut queue);
    }
    while let Some((x, y)) = queue.pop_front() {
        if x > 0 {
            try_push(x - 1, y, &mut mask, &mut queue);
        }
        if x + 1 < nx {
            try_push(x + 1, y, &mut mask, &mut queue);
        }
        if y > 0 {
            try_push(x, y - 1, &mut mask, &mut queue);
        }
        if y + 1 < ny {
            try_push(x, y + 1, &mut mask, &mut queue);
        }
    }
    mask
}

/// Render a DICOM slice into an RGBA image with WL/WW, contrast/gamma/sharpen, LUT, transforms, annotations, and optional HUD.
pub fn render_slice_rgba(
    slice: &DecodedSlice,
    vp: &ViewportState,
    annotations: &[Annotation],
    out_w: u32,
    out_h: u32,
    burn_hud: bool,
) -> RgbaImage {
    let out_w = out_w.clamp(64, 1536);
    let out_h = out_h.clamp(64, 1536);
    let mut img = RgbaImage::from_pixel(out_w, out_h, Rgba([6, 9, 13, 255]));

    let ww = vp.window_width.max(1.0) as f32;
    let wc = vp.window_center as f32;
    let lo = wc - ww * 0.5;
    let inv_ww = 1.0 / ww;
    let invert_flag = vp.invert ^ slice.is_monochrome1();
    let cols = slice.cols.max(1);
    let rows = slice.rows.max(1);

    let use_rgb = slice.rgb_pixels.is_some() && vp.lut == LutKind::Grayscale;
    let ext_mask = if !use_rgb && vp.black_bg_lock && invert_flag {
        Some(slice_exterior_air_mask(&slice.modality_pixels, cols, rows))
    } else {
        None
    };

    for oy in 0..out_h {
        for ox in 0..out_w {
            let (ix, iy) = canvas_to_image(
                ox as f64 + 0.5,
                oy as f64 + 0.5,
                cols,
                rows,
                vp,
                out_w,
                out_h,
            );
            if ix < 0.0 || iy < 0.0 || ix >= cols as f64 || iy >= rows as f64 {
                continue;
            }
            if use_rgb {
                if let Some(ref rgb) = slice.rgb_pixels {
                    let px = (ix.floor() as u32).min(cols - 1);
                    let py = (iy.floor() as u32).min(rows - 1);
                    let off = ((py * cols + px) * 3) as usize;
                    if off + 2 < rgb.len() {
                        let (mut r, mut g, mut b) = (rgb[off], rgb[off + 1], rgb[off + 2]);
                        if vp.invert {
                            r = 255 - r;
                            g = 255 - g;
                            b = 255 - b;
                        }
                        img.put_pixel(ox, oy, Rgba([r, g, b, 255]));
                    }
                }
            } else {
                let hu = sample_bilinear_f32(&slice.modality_pixels, cols, rows, ix as f32, iy as f32);
                let is_ext = ext_mask.as_ref().is_some_and(|m| {
                    let px = (ix.floor() as u32).min(cols - 1) as usize;
                    let py = (iy.floor() as u32).min(rows - 1) as usize;
                    m[py * cols as usize + px] != 0
                });
                let rgb = map_hu_to_rgb(hu, lo, inv_ww, vp, invert_flag, is_ext);
                img.put_pixel(ox, oy, Rgba([rgb[0], rgb[1], rgb[2], 255]));
            }
        }
    }

    if vp.sharpen > 0.01 {
        apply_unsharp_mask(&mut img, vp.sharpen);
    }

    if vp.show_annotations {
        draw_annotations_overlay(&mut img, annotations, cols, rows, vp);
    }

    if burn_hud && vp.show_overlay {
        draw_hud_overlay(&mut img, vp, cols, rows);
    }

    img
}

/// Overlay vector measurements & clinical annotations onto any rendered Axial RGBA buffer
/// (shared across 2D thin-slice, MIP/MinIP/AVG slab, and crosshair-enabled Axial views).
pub fn draw_annotations_overlay(
    img: &mut RgbaImage,
    annotations: &[Annotation],
    cols: u32,
    rows: u32,
    vp: &ViewportState,
) {
    for ann in annotations {
        draw_annotation(img, ann, cols, rows, vp);
    }
}

/// Burn crisp 4-corner radiological HUD labels onto an RGBA buffer (used for AI visual captures).
pub fn draw_hud_overlay(img: &mut RgbaImage, vp: &ViewportState, cols: u32, rows: u32) {
    let out_w = img.width();
    let out_h = img.height();
    let top_left = format!("{} | {}", vp.modality, vp.series_description);
    let top_right = format!("S {}/{}", vp.slice_index + 1, vp.slice_count.max(1));
    let bot_left = format!(
        "W:{:.0} L:{:.0} ({})",
        vp.window_width, vp.window_center, vp.window_preset
    );
    let bot_right = vp
        .current_slice_z_mm
        .map(|z| format!("Z:{z:.1}mm"))
        .unwrap_or_else(|| format!("{}x{}", cols, rows));
    draw_text_5x7(img, 8, 8, &top_left, Rgba([167, 243, 208, 235]));
    let tr_x = out_w.saturating_sub((top_right.len() as u32) * 6 + 10);
    draw_text_5x7(img, tr_x, 8, &top_right, Rgba([226, 232, 240, 235]));
    let by = out_h.saturating_sub(16);
    draw_text_5x7(img, 8, by, &bot_left, Rgba([253, 224, 71, 235]));
    let br_x = out_w.saturating_sub((bot_right.len() as u32) * 6 + 10);
    draw_text_5x7(img, br_x, by, &bot_right, Rgba([148, 163, 184, 235]));
}

pub fn encode_png(img: &RgbaImage) -> Result<Vec<u8>> {
    let mut buf = Cursor::new(Vec::new());
    img.write_to(&mut buf, ImageFormat::Png)
        .context("failed to encode medical viewport PNG")?;
    Ok(buf.into_inner())
}

/// Compose multiple rendered tiles into a labeled contact-sheet montage (for AI multi-slice or multi-window inspection).
pub fn compose_montage(tiles: &[(String, RgbaImage)], cols_grid: u32) -> RgbaImage {
    if tiles.is_empty() {
        return RgbaImage::from_pixel(256, 256, Rgba([6, 9, 13, 255]));
    }
    let cols_grid = cols_grid.max(1).min(tiles.len() as u32);
    let rows_grid = ((tiles.len() as u32) + cols_grid - 1) / cols_grid;
    let tw = tiles[0].1.width();
    let th = tiles[0].1.height();
    let gap = 4u32;
    let total_w = cols_grid * tw + (cols_grid + 1) * gap;
    let total_h = rows_grid * th + (rows_grid + 1) * gap;
    let mut canvas = RgbaImage::from_pixel(total_w, total_h, Rgba([15, 23, 42, 255]));

    for (idx, (caption, tile)) in tiles.iter().enumerate() {
        let gx = (idx as u32) % cols_grid;
        let gy = (idx as u32) / cols_grid;
        let ox = gap + gx * (tw + gap);
        let oy = gap + gy * (th + gap);
        for y in 0..tile.height().min(th) {
            for x in 0..tile.width().min(tw) {
                canvas.put_pixel(ox + x, oy + y, *tile.get_pixel(x, y));
            }
        }
        if !caption.is_empty() {
            draw_text_5x7(&mut canvas, ox + 6, oy + 6, caption, Rgba([56, 189, 248, 245]));
        }
    }
    canvas
}

fn sample_bilinear_f32(pixels: &[f32], cols: u32, rows: u32, x: f32, y: f32) -> f32 {
    let x = x.clamp(0.0, (cols - 1) as f32);
    let y = y.clamp(0.0, (rows - 1) as f32);
    let x0 = x.floor() as u32;
    let y0 = y.floor() as u32;
    let x1 = (x0 + 1).min(cols - 1);
    let y1 = (y0 + 1).min(rows - 1);
    let fx = x - x0 as f32;
    let fy = y - y0 as f32;
    let get = |px: u32, py: u32| -> f32 {
        pixels
            .get((py * cols + px) as usize)
            .copied()
            .unwrap_or(0.0)
    };
    let v00 = get(x0, y0);
    let v10 = get(x1, y0);
    let v01 = get(x0, y1);
    let v11 = get(x1, y1);
    let top = v00 + (v10 - v00) * fx;
    let bot = v01 + (v11 - v01) * fx;
    top + (bot - top) * fy
}

fn parse_hex_color(hex: &str) -> Rgba<u8> {
    let s = hex.trim().trim_start_matches('#');
    if s.len() == 6 {
        if let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&s[0..2], 16),
            u8::from_str_radix(&s[2..4], 16),
            u8::from_str_radix(&s[4..6], 16),
        ) {
            return Rgba([r, g, b, 245]);
        }
    }
    Rgba([52, 211, 153, 245])
}

fn draw_annotation(
    img: &mut RgbaImage,
    ann: &Annotation,
    cols: u32,
    rows: u32,
    vp: &ViewportState,
) {
    let color = parse_hex_color(&ann.color);
    let out_w = img.width();
    let out_h = img.height();
    let pts: Vec<(f64, f64)> = if ann.normalized {
        ann.points
            .iter()
            .map(|p| (p[0] * out_w as f64, p[1] * out_h as f64))
            .collect()
    } else {
        ann.points
            .iter()
            .map(|p| image_to_canvas(p[0], p[1], cols, rows, vp, out_w, out_h))
            .collect()
    };
    if pts.is_empty() {
        return;
    }

    match ann.kind {
        AnnotationKind::Ruler => {
            if pts.len() >= 2 {
                draw_line(img, pts[0], pts[1], color);
                draw_handle(img, pts[0], color);
                draw_handle(img, pts[1], color);
                if let Some(len) = ann.length_mm {
                    let mid = ((pts[0].0 + pts[1].0) * 0.5, (pts[0].1 + pts[1].1) * 0.5);
                    draw_text_5x7(
                        img,
                        (mid.0 as i32 + 6).max(2) as u32,
                        (mid.1 as i32 - 10).max(2) as u32,
                        &format!("{len:.1}mm"),
                        color,
                    );
                }
            }
        }
        AnnotationKind::Recist => {
            if pts.len() >= 2 {
                draw_line(img, pts[0], pts[1], color);
                draw_handle(img, pts[0], color);
                draw_handle(img, pts[1], color);
            }
            if pts.len() >= 4 {
                let sec = Rgba([250, 204, 21, 245]);
                draw_line(img, pts[2], pts[3], sec);
                draw_handle(img, pts[2], sec);
                draw_handle(img, pts[3], sec);
            }
            if let Some(l1) = ann.length_mm {
                let txt = match ann.secondary_length_mm {
                    Some(l2) => format!("{l1:.1}x{l2:.1}mm"),
                    None => format!("{l1:.1}mm"),
                };
                draw_text_5x7(
                    img,
                    (pts[0].0 as i32 + 6).max(2) as u32,
                    (pts[0].1 as i32 - 12).max(2) as u32,
                    &txt,
                    color,
                );
            }
        }
        AnnotationKind::Angle => {
            if pts.len() >= 3 {
                draw_line(img, pts[0], pts[1], color);
                draw_line(img, pts[1], pts[2], color);
                for p in &pts[0..3] {
                    draw_handle(img, *p, color);
                }
                if let Some(deg) = ann.angle_deg {
                    draw_text_5x7(
                        img,
                        (pts[1].0 as i32 + 6).max(2) as u32,
                        (pts[1].1 as i32 - 10).max(2) as u32,
                        &format!("{deg:.1}deg"),
                        color,
                    );
                }
            }
        }
        AnnotationKind::Cobb => {
            if pts.len() >= 4 {
                draw_line(img, pts[0], pts[1], color);
                draw_line(img, pts[2], pts[3], color);
                for p in &pts[0..4] {
                    draw_handle(img, *p, color);
                }
                if let Some(deg) = ann.angle_deg {
                    draw_text_5x7(
                        img,
                        (pts[1].0 as i32 + 6).max(2) as u32,
                        (pts[1].1 as i32).max(2) as u32,
                        &format!("Cobb {deg:.1}deg"),
                        color,
                    );
                }
            }
        }
        AnnotationKind::RoiEllipse => {
            if pts.len() >= 2 {
                let cx = (pts[0].0 + pts[1].0) * 0.5;
                let cy = (pts[0].1 + pts[1].1) * 0.5;
                let rx = ((pts[1].0 - pts[0].0).abs() * 0.5).max(2.0);
                let ry = ((pts[1].1 - pts[0].1).abs() * 0.5).max(2.0);
                let steps = 64usize;
                for i in 0..steps {
                    let a0 = (i as f64 / steps as f64) * std::f64::consts::TAU;
                    let a1 = ((i + 1) as f64 / steps as f64) * std::f64::consts::TAU;
                    draw_line(
                        img,
                        (cx + rx * a0.cos(), cy + ry * a0.sin()),
                        (cx + rx * a1.cos(), cy + ry * a1.sin()),
                        color,
                    );
                }
                if let Some(ref st) = ann.roi_stats {
                    draw_text_5x7(
                        img,
                        (cx - rx).max(4.0) as u32,
                        (cy + ry + 4.0).min((out_h.saturating_sub(12)) as f64) as u32,
                        &format!("M:{:.0} SD:{:.0} A:{:.0}", st.mean_hu, st.std_hu, st.area_mm2),
                        color,
                    );
                }
            }
        }
        AnnotationKind::RoiRect => {
            if pts.len() >= 2 {
                let (x0, y0) = (pts[0].0.min(pts[1].0), pts[0].1.min(pts[1].1));
                let (x1, y1) = (pts[0].0.max(pts[1].0), pts[0].1.max(pts[1].1));
                draw_line(img, (x0, y0), (x1, y0), color);
                draw_line(img, (x1, y0), (x1, y1), color);
                draw_line(img, (x1, y1), (x0, y1), color);
                draw_line(img, (x0, y1), (x0, y0), color);
                if let Some(ref st) = ann.roi_stats {
                    draw_text_5x7(
                        img,
                        x0.max(4.0) as u32,
                        (y1 + 4.0).min((out_h.saturating_sub(12)) as f64) as u32,
                        &format!("M:{:.0} SD:{:.0} A:{:.0}", st.mean_hu, st.std_hu, st.area_mm2),
                        color,
                    );
                }
            }
        }
        AnnotationKind::RoiPolygon => {
            if pts.len() >= 2 {
                for i in 0..pts.len() {
                    let next = pts[(i + 1) % pts.len()];
                    draw_line(img, pts[i], next, color);
                }
                if let Some(ref st) = ann.roi_stats {
                    draw_text_5x7(
                        img,
                        (pts[0].0 as i32 + 4).max(2) as u32,
                        (pts[0].1 as i32 - 10).max(2) as u32,
                        &format!("M:{:.0} A:{:.0}", st.mean_hu, st.area_mm2),
                        color,
                    );
                }
            }
        }
        AnnotationKind::Arrow => {
            if pts.len() >= 2 {
                draw_line(img, pts[0], pts[1], color);
                // Arrowhead at pts[1]
                let dx = pts[0].0 - pts[1].0;
                let dy = pts[0].1 - pts[1].1;
                let len = (dx * dx + dy * dy).sqrt().max(1e-6);
                let ux = dx / len;
                let uy = dy / len;
                let head = 8.0;
                let left = (
                    pts[1].0 + head * (ux * 0.85 - uy * 0.52),
                    pts[1].1 + head * (uy * 0.85 + ux * 0.52),
                );
                let right = (
                    pts[1].0 + head * (ux * 0.85 + uy * 0.52),
                    pts[1].1 + head * (uy * 0.85 - ux * 0.52),
                );
                draw_line(img, pts[1], left, color);
                draw_line(img, pts[1], right, color);
                if !ann.label.is_empty() {
                    draw_text_5x7(
                        img,
                        (pts[0].0 as i32 + 4).max(2) as u32,
                        (pts[0].1 as i32 - 10).max(2) as u32,
                        &ann.label,
                        color,
                    );
                }
            }
        }
        AnnotationKind::Text => {
            draw_handle(img, pts[0], color);
            if !ann.label.is_empty() {
                draw_text_5x7(
                    img,
                    (pts[0].0 as i32 + 6).max(2) as u32,
                    (pts[0].1 as i32 - 6).max(2) as u32,
                    &ann.label,
                    color,
                );
            }
        }
        AnnotationKind::Probe => {
            let (x, y) = pts[0];
            draw_line(img, (x - 6.0, y), (x + 6.0, y), color);
            draw_line(img, (x, y - 6.0), (x, y + 6.0), color);
            if let Some(hu) = ann.hu_value {
                draw_text_5x7(
                    img,
                    (x as i32 + 8).max(2) as u32,
                    (y as i32 - 8).max(2) as u32,
                    &format!("{hu:.0}HU"),
                    color,
                );
            }
        }
        AnnotationKind::Freehand => {
            for win in pts.windows(2) {
                draw_thick_line(img, win[0], win[1], color);
            }
            if !ann.label.is_empty() {
                draw_text_5x7(
                    img,
                    (pts[0].0 as i32 + 6).max(2) as u32,
                    (pts[0].1 as i32 - 12).max(2) as u32,
                    &ann.label,
                    color,
                );
            }
        }
        AnnotationKind::FreehandLoop => {
            if pts.len() >= 2 {
                for i in 0..pts.len() {
                    let next = pts[(i + 1) % pts.len()];
                    draw_thick_line(img, pts[i], next, color);
                }
                if !ann.label.is_empty() {
                    draw_text_5x7(
                        img,
                        (pts[0].0 as i32 + 6).max(2) as u32,
                        (pts[0].1 as i32 - 12).max(2) as u32,
                        &ann.label,
                        color,
                    );
                }
            }
        }
    }
}

fn draw_thick_line(img: &mut RgbaImage, a: (f64, f64), b: (f64, f64), color: Rgba<u8>) {
    draw_line(img, a, b, color);
    draw_line(img, (a.0 + 1.0, a.1), (b.0 + 1.0, b.1), color);
    draw_line(img, (a.0, a.1 + 1.0), (b.0, b.1 + 1.0), color);
}

fn draw_handle(img: &mut RgbaImage, p: (f64, f64), color: Rgba<u8>) {
    let cx = p.0.round() as i32;
    let cy = p.1.round() as i32;
    for dy in -2..=2 {
        for dx in -2..=2 {
            put_clamped(img, cx + dx, cy + dy, color);
        }
    }
}

fn draw_line(img: &mut RgbaImage, p0: (f64, f64), p1: (f64, f64), color: Rgba<u8>) {
    let dx = p1.0 - p0.0;
    let dy = p1.1 - p0.1;
    let steps = dx.abs().max(dy.abs()).ceil().max(1.0) as i32;
    for i in 0..=steps {
        let t = i as f64 / steps as f64;
        let x = (p0.0 + dx * t).round() as i32;
        let y = (p0.1 + dy * t).round() as i32;
        put_clamped(img, x, y, color);
        put_clamped(img, x + 1, y, color);
    }
}

fn put_clamped(img: &mut RgbaImage, x: i32, y: i32, color: Rgba<u8>) {
    if x >= 0 && y >= 0 && (x as u32) < img.width() && (y as u32) < img.height() {
        img.put_pixel(x as u32, y as u32, color);
    }
}

/// Minimal crisp 5x7 ASCII bitmap font for burned-in diagnostic HUD labels.
fn draw_text_5x7(img: &mut RgbaImage, x: u32, y: u32, text: &str, color: Rgba<u8>) {
    let shadow = Rgba([0, 0, 0, 220]);
    let mut cx = x as i32;
    let cy = y as i32;
    for ch in text.chars() {
        let glyph = glyph_5x7(ch.to_ascii_uppercase());
        for (row, bits) in glyph.iter().enumerate() {
            for col in 0..5 {
                if (bits >> (4 - col)) & 1 == 1 {
                    put_clamped(img, cx + col as i32 + 1, cy + row as i32 + 1, shadow);
                    put_clamped(img, cx + col as i32, cy + row as i32, color);
                }
            }
        }
        cx += 6;
    }
}

fn glyph_5x7(ch: char) -> [u8; 7] {
    match ch {
        '0' => [0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E],
        '1' => [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E],
        '2' => [0x0E, 0x11, 0x01, 0x02, 0x04, 0x08, 0x1F],
        '3' => [0x1F, 0x02, 0x04, 0x02, 0x01, 0x11, 0x0E],
        '4' => [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02],
        '5' => [0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E],
        '6' => [0x06, 0x08, 0x10, 0x1E, 0x11, 0x11, 0x0E],
        '7' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
        '8' => [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E],
        '9' => [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C],
        'A' => [0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'B' => [0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E],
        'C' => [0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E],
        'D' => [0x1C, 0x12, 0x11, 0x11, 0x11, 0x12, 0x1C],
        'E' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F],
        'F' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x10],
        'G' => [0x0E, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0F],
        'H' => [0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'I' => [0x0E, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E],
        'J' => [0x07, 0x02, 0x02, 0x02, 0x02, 0x12, 0x0C],
        'K' => [0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11],
        'L' => [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1F],
        'M' => [0x11, 0x1B, 0x15, 0x15, 0x11, 0x11, 0x11],
        'N' => [0x11, 0x11, 0x19, 0x15, 0x13, 0x11, 0x11],
        'O' => [0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'P' => [0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10, 0x10],
        'Q' => [0x0E, 0x11, 0x11, 0x11, 0x15, 0x12, 0x0D],
        'R' => [0x1E, 0x11, 0x11, 0x1E, 0x14, 0x12, 0x11],
        'S' => [0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E],
        'T' => [0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        'U' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'V' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x0A, 0x04],
        'W' => [0x11, 0x11, 0x11, 0x15, 0x15, 0x1B, 0x11],
        'X' => [0x11, 0x11, 0x0A, 0x04, 0x0A, 0x11, 0x11],
        'Y' => [0x11, 0x11, 0x0A, 0x04, 0x04, 0x04, 0x04],
        'Z' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1F],
        '.' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x0C, 0x0C],
        ':' => [0x00, 0x0C, 0x0C, 0x00, 0x0C, 0x0C, 0x00],
        '-' => [0x00, 0x00, 0x00, 0x1F, 0x00, 0x00, 0x00],
        '+' => [0x00, 0x04, 0x04, 0x1F, 0x04, 0x04, 0x00],
        '/' => [0x01, 0x02, 0x02, 0x04, 0x08, 0x08, 0x10],
        '(' => [0x02, 0x04, 0x08, 0x08, 0x08, 0x04, 0x02],
        ')' => [0x08, 0x04, 0x02, 0x02, 0x02, 0x04, 0x08],
        '|' => [0x04, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        _ => [0x00; 7],
    }
}
