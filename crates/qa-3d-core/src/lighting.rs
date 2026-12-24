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
    }
}
