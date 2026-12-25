//! Scene-linear equirectangular environment. Bake once on the import thread;
//! viewport snapshots and undo entries share the immutable radiance data.
use anyhow::{Result, ensure};
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::{
    f32::consts::{PI, TAU},
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
};

#[derive(Debug, Copy, Clone, Serialize, Deserialize)]
pub struct RectLight {
    pub position: [f32; 3],
    pub target: [f32; 3],
    pub size: [f32; 2],
    pub color: [f32; 3],
    pub radiance: f32,
    pub shadows: bool,
}

impl Default for RectLight {
    fn default() -> Self {
        Self {
            position: [-1.2, 1.9, 0.65],
            target: [0.0, 0.65, -0.25],
            size: [1.1, 0.75],
            color: [1.0, 0.95, 0.86],
            radiance: 3.0,
            shadows: true,
        }
    }
}

#[derive(Debug)]
pub struct Environment {
    pub name: String,
    pub id: u64,
    pub diffuse: [[f32; 4]; 9],
    pub levels: u32,
    pub width: u32,
    pub rgba16: Vec<u16>,
}

fn direction(u: f32, v: f32) -> Vec3 {
    let (sy, cy) = (PI * v).sin_cos();
    let (s, c) = ((u - 0.5) * TAU).sin_cos();
    Vec3::new(c * sy, cy, s * sy)
}

impl Environment {
    /// A restored environment must never reuse another open scene's GPU cache key.
    pub fn next_id() -> u64 {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        NEXT.fetch_add(1, Ordering::Relaxed)
    }

    /// Generate a lightweight built-in procedural HDRI panorama (`128×64` baked to SH + GGX mips)
    /// so scenes get crisp multi-softbox reflections and warm/cool atmosphere out of the box.
    pub fn preset(name: &str) -> Option<Result<Self>> {
        let key = name.trim().to_ascii_lowercase();
        let (title, make_rgb): (&str, Box<dyn Fn(Vec3) -> Vec3>) = match key.as_str() {
            "studio" => (
                "builtin:studio",
                Box::new(|d: Vec3| {
                    let floor = Vec3::new(0.14, 0.14, 0.16);
                    let wall = Vec3::new(0.42, 0.44, 0.48);
                    let ceil = Vec3::new(0.55, 0.58, 0.65);
                    let t_wall = ((d.y + 0.35) / 0.50).clamp(0.0, 1.0);
                    let t_ceil = ((d.y - 0.15) / 0.70).clamp(0.0, 1.0);
                    let mut c = floor.lerp(wall, t_wall).lerp(ceil, t_ceil);
                    let box_l = |dir: Vec3, center: Vec3, rad: f32, p: f32| -> f32 {
                        let ang = dir.dot(center.normalize()).clamp(-1.0, 1.0).acos();
                        let u = (1.0 - (ang / rad)).clamp(0.0, 1.0);
                        u.powf(p)
                    };
                    c += Vec3::new(5.8, 5.4, 4.9) * box_l(d, Vec3::new(-0.72, 0.38, 0.58), 0.55, 1.8);
                    c += Vec3::new(3.4, 3.8, 4.6) * box_l(d, Vec3::new(0.78, 0.28, 0.54), 0.48, 1.8);
                    c += Vec3::new(3.0, 3.1, 3.4) * box_l(d, Vec3::new(0.0, 0.96, 0.12), 0.62, 2.0);
                    c += Vec3::new(2.8, 2.6, 2.3) * box_l(d, Vec3::new(0.42, 0.45, -0.78), 0.46, 1.9);
                    c
                }),
            ),
            "sunset" | "golden" => (
                "builtin:sunset",
                Box::new(|d: Vec3| {
                    let gnd = Vec3::new(0.08, 0.06, 0.07);
                    let hor = Vec3::new(1.15, 0.52, 0.26);
                    let zen = Vec3::new(0.14, 0.26, 0.58);
                    let mut c = if d.y < 0.0 {
                        gnd.lerp(hor * 0.55, (1.0 + d.y * 2.5).clamp(0.0, 1.0))
                    } else {
                        hor.lerp(zen, d.y.powf(0.55))
                    };
                    let sun_dir = Vec3::new(-0.78, 0.22, 0.58).normalize();
                    let cos_s = d.dot(sun_dir).clamp(-1.0, 1.0);
                    c += Vec3::new(14.0, 7.5, 2.8) * cos_s.max(0.0).powf(64.0);
                    c += Vec3::new(2.2, 1.1, 0.55) * cos_s.max(0.0).powf(6.0);
                    c
                }),
            ),
            "daylight" | "sky" => (
                "builtin:daylight",
                Box::new(|d: Vec3| {
                    let gnd = Vec3::new(0.22, 0.20, 0.18);
                    let hor = Vec3::new(0.95, 0.96, 0.98);
                    let zen = Vec3::new(0.28, 0.52, 0.98);
                    let mut c = if d.y < 0.0 {
                        gnd.lerp(hor * 0.5, (1.0 + d.y * 2.5).clamp(0.0, 1.0))
                    } else {
                        hor.lerp(zen, d.y.powf(0.65))
                    };
                    let sun_dir = Vec3::new(-0.62, 0.64, 0.45).normalize();
                    let cos_s = d.dot(sun_dir).clamp(-1.0, 1.0);
                    c += Vec3::new(12.0, 11.2, 9.8) * cos_s.max(0.0).powf(96.0);
                    c += Vec3::new(1.2, 1.15, 1.05) * cos_s.max(0.0).powf(8.0);
                    c
                }),
            ),
            _ => return None,
        };
        let (w, h) = (128u32, 64u32);
        let mut rgb = Vec::with_capacity((w * h * 3) as usize);
        for y in 0..h {
            let v = (y as f32 + 0.5) / h as f32;
            for x in 0..w {
                let u = (x as f32 + 0.5) / w as f32;
                let col = make_rgb(direction(u, v));
                rgb.push(col.x);
                rgb.push(col.y);
                rgb.push(col.z);
            }
        }
        Some(Self::bake(title.into(), w, h, &rgb))
    }

    pub fn load(path: &Path) -> Result<Self> {
        let mut reader = image::ImageReader::open(path)?;
        ensure!(
            matches!(
                reader.format(),
                Some(image::ImageFormat::Hdr | image::ImageFormat::OpenExr)
            ),
            "请选择 HDR 或 EXR 全景图"
        );
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(8192);
        limits.max_image_height = Some(4096);
        limits.max_alloc = Some(512 << 20);
        reader.limits(limits);
        let img = reader.decode()?.into_rgb32f();
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        Self::bake(name, img.width(), img.height(), img.as_raw())
    }

    pub fn bake(name: String, width: u32, height: u32, rgb: &[f32]) -> Result<Self> {
        ensure!(
            (4..=8192).contains(&width) && width == height.saturating_mul(2),
            "环境图需为 2:1 经纬全景，最大 8192×4096"
        );
        ensure!(
            rgb.len() == width as usize * height as usize * 3,
            "环境像素不完整"
        );

        let w = width.next_power_of_two().min(1024);
        let h = w / 2;
        let mut base = vec![Vec3::ZERO; (w * h) as usize];
        // Box integrate all source pixels, retaining bright, sub-texel highlights.
        for y in 0..h {
            for x in 0..w {
                let mut sum = Vec3::ZERO;
                let mut count = 0;
                for j in y * height / h..((y + 1) * height / h).max(y * height / h + 1) {
                    for i in x * width / w..((x + 1) * width / w).max(x * width / w + 1) {
                        let p = Vec3::from_slice(&rgb[((j * width + i) * 3) as usize..]);
                        if p.is_finite() {
                            sum += p.clamp(Vec3::ZERO, Vec3::splat(65000.0));
                        }
                        count += 1;
                    }
                }
                base[(y * w + x) as usize] = sum / count as f32;
            }
        }
        // Real SH through l=2, with Lambert convolution factors (1, 2/3, 1/4).
        let mut sh = [Vec3::ZERO; 9];
        let mut weight = 0.0;
        for (i, &color) in base.iter().enumerate() {
            let u = ((i as u32 % w) as f32 + 0.5) / w as f32;
            let v = ((i as u32 / w) as f32 + 0.5) / h as f32;
            let Vec3 { x, y, z } = direction(u, v);
            let area = (v * PI).sin();
            weight += area;
            let basis = [
                1.0,
                2.0 * x,
                2.0 * y,
                2.0 * z,
                3.75 * x * y,
                3.75 * y * z,
                3.75 * z * x,
                0.9375 * (x * x - z * z),
                0.3125 * (3.0 * y * y - 1.0),
            ];
            for (slot, b) in sh.iter_mut().zip(basis) {
                *slot += color * (area * b);
            }
        }
        let levels = w.ilog2().min(6) + 1;
        let mut rgba16 = Vec::new();
        let mut push = |c: Vec3| {
            rgba16.extend(
                c.extend(1.0)
                    .to_array()
                    .map(|v| half::f16::from_f32(v).to_bits()),
            );
        };
        for &c in &base {
            push(c);
        }
        // GGX importance-sampled half vectors with V=N. Use a fixed sequence so
        // repeated imports, GPU backends and exports agree without random shimmer.
        for level in 1..levels {
            let (mw, mh) = (w >> level, (h >> level).max(1));
            let a = (level as f32 / (levels - 1) as f32).powi(2);
            let count = (8u32 << level).min(128);
            let mut taps = Vec::new();
            for i in 0..count {
                let t = (i as f32 + 0.5) / count as f32;
                let cos2 = (1.0 - t) / (1.0 + (a * a - 1.0) * t);
                let z = 2.0 * cos2 - 1.0;
                if z <= 0.0 {
                    continue;
                }
                let (s, c) = (TAU * (i.reverse_bits() as f32 / 4294967296.0)).sin_cos();
                let r = (1.0 - z * z).sqrt();
                taps.push((c * r, s * r, z));
            }
            for j in 0..mh {
                for i in 0..mw {
                    let n = direction((i as f32 + 0.5) / mw as f32, (j as f32 + 0.5) / mh as f32);
                    let (u, v) = n.any_orthonormal_pair();
                    let mut color = Vec3::ZERO;
                    let mut total = 0.0;
                    for &(x, y, z) in &taps {
                        let d = x * u + y * v + z * n;
                        let ix = (((d.z.atan2(d.x) / TAU + 0.5) * w as f32) as u32) % w;
                        let iy = ((d.y.clamp(-1.0, 1.0).acos() / PI * h as f32) as u32).min(h - 1);
                        color += base[(iy * w + ix) as usize] * z;
                        total += z;
                    }
                    push(color / total);
                }
            }
        }
        Ok(Self {
            name,
            id: Self::next_id(),
            width: w,
            levels,
            rgba16,
            diffuse: sh.map(|c| (c / weight).extend(0.0).to_array()),
        })
    }

    /// Bilinearly sample level-0 linear HDR radiance along world direction `dir` (rotated by `yaw_deg`).
    pub fn sample_linear(&self, dir: Vec3, yaw_deg: f32) -> Vec3 {
        let w = self.width as usize;
        let h = (self.width / 2) as usize;
        if w == 0 || h == 0 || self.rgba16.len() < w * h * 4 {
            return Vec3::ZERO;
        }
        let d = dir.normalize_or_zero();
        let (sn, cs) = yaw_deg.to_radians().sin_cos();
        let r = Vec3::new(d.x * cs - d.z * sn, d.y, d.z * cs + d.x * sn);
        let u = (r.z.atan2(r.x) / TAU + 0.5).rem_euclid(1.0);
        let v = (r.y.clamp(-1.0, 1.0).acos() / PI).clamp(0.0, 1.0);
        let fx = u * (w as f32);
        let fy = v * ((h - 1) as f32);
        let x0 = (fx.floor() as usize) % w;
        let x1 = (x0 + 1) % w;
        let y0 = (fy.floor() as usize).min(h - 1);
        let y1 = (y0 + 1).min(h - 1);
        let tx = fx - fx.floor();
        let ty = fy - fy.floor();
        let load = |x: usize, y: usize| {
            let i = (y * w + x) * 4;
            Vec3::new(
                half::f16::from_bits(self.rgba16[i]).to_f32(),
                half::f16::from_bits(self.rgba16[i + 1]).to_f32(),
                half::f16::from_bits(self.rgba16[i + 2]).to_f32(),
            )
        };
        let top = load(x0, y0).lerp(load(x1, y0), tx);
        let bot = load(x0, y1).lerp(load(x1, y1), tx);
        top.lerp(bot, ty).max(Vec3::ZERO)
    }

    /// Downsample level 0 into compact HDR RGBE packed `u32` words (zero extra GPU bind groups).
    pub fn pack_rgbe_u32(&self, max_w: u32) -> (u32, u32, Vec<u32>) {
        let src_w = self.width;
        let src_h = self.width / 2;
        if src_w == 0 || src_h == 0 || self.rgba16.len() < (src_w * src_h * 4) as usize {
            return (0, 0, Vec::new());
        }
        let dst_w = src_w.min(max_w.max(16));
        let dst_h = (dst_w / 2).max(8);
        let mut out = Vec::with_capacity((dst_w * dst_h) as usize);
        for y in 0..dst_h {
            let sy0 = y * src_h / dst_h;
            let sy1 = ((y + 1) * src_h / dst_h).max(sy0 + 1).min(src_h);
            for x in 0..dst_w {
                let sx0 = x * src_w / dst_w;
                let sx1 = ((x + 1) * src_w / dst_w).max(sx0 + 1).min(src_w);
                let mut sum = Vec3::ZERO;
                let mut cnt = 0.0f32;
                for sy in sy0..sy1 {
                    for sx in sx0..sx1 {
                        let i = ((sy * src_w + sx) * 4) as usize;
                        sum += Vec3::new(
                            half::f16::from_bits(self.rgba16[i]).to_f32(),
                            half::f16::from_bits(self.rgba16[i + 1]).to_f32(),
                            half::f16::from_bits(self.rgba16[i + 2]).to_f32(),
                        );
                        cnt += 1.0;
                    }
                }
                let c = (sum / cnt.max(1.0)).clamp(Vec3::ZERO, Vec3::splat(65000.0));
                out.push(encode_rgbe_u32(c));
            }
        }
        (dst_w, dst_h, out)
    }

    /// Build a compact 2D conditional CDF table for HDRI importance sampling (MIS / NEE).
    /// Weights incorporate solid-angle `sin(theta)` so pole texels are never oversampled.
    pub fn build_cdf(&self, max_w: u32) -> EnvCdf {
        let src_w = self.width;
        let src_h = self.width / 2;
        if src_w == 0 || src_h == 0 || self.rgba16.len() < (src_w * src_h * 4) as usize {
            return EnvCdf::default();
        }
        let cw = src_w.min(max_w.max(16));
        let ch = (cw / 2).max(8);
        let mut weights = vec![0.0f32; (cw * ch) as usize];
        let mut row_totals = vec![0.0f32; ch as usize];
        for y in 0..ch {
            let sin_t = (PI * (y as f32 + 0.5) / ch as f32).sin().max(1e-4);
            let sy0 = y * src_h / ch;
            let sy1 = ((y + 1) * src_h / ch).max(sy0 + 1).min(src_h);
            let mut rsum = 0.0f32;
            for x in 0..cw {
                let sx0 = x * src_w / cw;
                let sx1 = ((x + 1) * src_w / cw).max(sx0 + 1).min(src_w);
                let mut lsum = 0.0f32;
                let mut cnt = 0.0f32;
                for sy in sy0..sy1 {
                    for sx in sx0..sx1 {
                        let i = ((sy * src_w + sx) * 4) as usize;
                        let r = half::f16::from_bits(self.rgba16[i]).to_f32().max(0.0);
                        let g = half::f16::from_bits(self.rgba16[i + 1]).to_f32().max(0.0);
                        let b = half::f16::from_bits(self.rgba16[i + 2]).to_f32().max(0.0);
                        let luma = (0.2126 * r + 0.7152 * g + 0.0722 * b).min(200.0);
                        lsum += luma;
                        cnt += 1.0;
                    }
                }
                let w = (lsum / cnt.max(1.0) + 1e-4) * sin_t;
                weights[(y * cw + x) as usize] = w;
                rsum += w;
            }
            row_totals[y as usize] = rsum;
        }
        let total_weight: f32 = row_totals.iter().sum();
        if total_weight <= 1e-6 || !total_weight.is_finite() {
            return EnvCdf::default();
        }
        let mut row_cdf = Vec::with_capacity(ch as usize);
        let mut acc_r = 0.0f32;
        for &rt in &row_totals {
            acc_r += rt / total_weight;
            row_cdf.push(acc_r);
        }
        if let Some(last) = row_cdf.last_mut() {
            *last = 1.0;
        }
        let mut col_cdf = vec![0.0f32; (cw * ch) as usize];
        for y in 0..ch as usize {
            let rt = row_totals[y].max(1e-8);
            let mut acc_c = 0.0f32;
            let row_base = y * cw as usize;
            for x in 0..cw as usize {
                acc_c += weights[row_base + x] / rt;
                col_cdf[row_base + x] = acc_c;
            }
            col_cdf[row_base + cw as usize - 1] = 1.0;
        }
        EnvCdf {
            width: cw,
            height: ch,
            total_weight,
            row_cdf,
            col_cdf,
        }
    }

    /// Solid-angle PDF of sampling world direction `dir` under `cdf`.
    pub fn pdf_direction(&self, cdf: &EnvCdf, dir: Vec3, yaw_deg: f32) -> f32 {
        if cdf.total_weight <= 1e-6 || cdf.width == 0 || cdf.height == 0 {
            return 0.0;
        }
        let d = dir.normalize_or_zero();
        let (sn, cs) = yaw_deg.to_radians().sin_cos();
        let r = Vec3::new(d.x * cs - d.z * sn, d.y, d.z * cs + d.x * sn);
        let u = (r.z.atan2(r.x) / TAU + 0.5).rem_euclid(1.0);
        let theta = r.y.clamp(-1.0, 1.0).acos();
        let v = (theta / PI).clamp(0.0, 1.0);
        let x = ((u * cdf.width as f32) as usize).min(cdf.width as usize - 1);
        let y = ((v * cdf.height as f32) as usize).min(cdf.height as usize - 1);
        let row_p = if y == 0 {
            cdf.row_cdf[0]
        } else {
            cdf.row_cdf[y] - cdf.row_cdf[y - 1]
        };
        let row_base = y * cdf.width as usize;
        let col_p = if x == 0 {
            cdf.col_cdf[row_base]
        } else {
            cdf.col_cdf[row_base + x] - cdf.col_cdf[row_base + x - 1]
        };
        let sin_t = theta.sin().max(1e-4);
        let p_texel = (row_p * col_p).max(0.0);
        p_texel * (cdf.width * cdf.height) as f32 / (2.0 * PI * PI * sin_t)
    }

    /// Importance-sample a world-space direction, returning `(dir, linear_radiance, pdf)`.
    pub fn sample_importance(&self, cdf: &EnvCdf, u1: f32, u2: f32, yaw_deg: f32) -> (Vec3, Vec3, f32) {
        if cdf.total_weight <= 1e-6 || cdf.width == 0 || cdf.height == 0 {
            return (Vec3::Y, Vec3::ZERO, 0.0);
        }
        let u1 = u1.clamp(0.0, 0.999_999);
        let u2 = u2.clamp(0.0, 0.999_999);
        let y = cdf.row_cdf.partition_point(|&v| v < u2).min(cdf.height as usize - 1);
        let row_base = y * cdf.width as usize;
        let row_slice = &cdf.col_cdf[row_base..row_base + cdf.width as usize];
        let x = row_slice.partition_point(|&v| v < u1).min(cdf.width as usize - 1);
        let u = (x as f32 + 0.5) / cdf.width as f32;
        let v = (y as f32 + 0.5) / cdf.height as f32;
        let local_d = direction(u, v);
        // Rotate by -yaw to undo the forward yaw rotation in `sample_linear`.
        let (sn, cs) = (-yaw_deg).to_radians().sin_cos();
        let dir = Vec3::new(
            local_d.x * cs - local_d.z * sn,
            local_d.y,
            local_d.z * cs + local_d.x * sn,
        )
        .normalize_or_zero();
        let rad = self.sample_linear(dir, yaw_deg);
        let pdf = self.pdf_direction(cdf, dir, yaw_deg);
        (dir, rad, pdf)
    }
}

#[derive(Debug, Clone, Default)]
pub struct EnvCdf {
    pub width: u32,
    pub height: u32,
    pub total_weight: f32,
    pub row_cdf: Vec<f32>,
    pub col_cdf: Vec<f32>,
}

fn encode_rgbe_u32(c: Vec3) -> u32 {
    let peak = c.x.max(c.y).max(c.z);
    if peak < 1e-32 || !peak.is_finite() {
        return 0;
    }
    let exp = peak.log2().floor() as i32 + 1;
    let scale = (2.0_f32.powi(-exp)) * 255.0;
    let r = (c.x * scale).round().clamp(0.0, 255.0) as u32;
    let g = (c.y * scale).round().clamp(0.0, 255.0) as u32;
    let b = (c.z * scale).round().clamp(0.0, 255.0) as u32;
    let e = (exp + 128).clamp(0, 255) as u32;
    r | (g << 8) | (b << 16) | (e << 24)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn constant_hdr_preserves_energy_and_is_not_clamped_to_display_white() {
        let e = Environment::bake("test".into(), 64, 32, &vec![4.0; 64 * 32 * 3]).unwrap();
        assert!((e.diffuse[0][0] - 4.0).abs() < 0.001);
        assert!(e.diffuse[1..].iter().all(|c| c[0].abs() < 0.01));
        assert!(
            e.rgba16
                .chunks_exact(4)
                .all(|p| half::f16::from_bits(p[0]).to_f32() == 4.0)
        );
        assert!(Environment::bake(String::new(), 8, 8, &[]).is_err());
        let s = e.sample_linear(Vec3::X, 0.0);
        assert!((s.x - 4.0).abs() < 0.01);
        let (rw, rh, rgbe) = e.pack_rgbe_u32(32);
        assert_eq!((rw, rh), (32, 16));
        assert_eq!(rgbe.len(), 32 * 16);
        let p = rgbe[0];
        let exp = ((p >> 24) & 0xFF) as i32 - 128;
        let val = (p & 0xFF) as f32 * 2.0_f32.powi(exp) / 255.0;
        assert!((val - 4.0).abs() < 0.05, "rgbe decoded {val}");
        let cdf = e.build_cdf(32);
        let (dir, rad, pdf) = e.sample_importance(&cdf, 0.35, 0.6, 0.0);
        assert!(dir.is_normalized());
        assert!((rad.x - 4.0).abs() < 0.05);
        assert!(pdf > 0.01 && pdf.is_finite());
        let pdf_check = e.pdf_direction(&cdf, dir, 0.0);
        assert!((pdf - pdf_check).abs() < 1e-4);
    }
}
