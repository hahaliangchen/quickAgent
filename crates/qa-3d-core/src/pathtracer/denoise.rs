//! Edge-preserving À-Trous wavelet denoiser guided by primary-hit Albedo, Normal, and Depth AOVs.

use glam::Vec3;

#[derive(Clone, Copy, Default)]
pub(super) struct GuideAov {
    pub albedo: Vec3,
    pub normal: Vec3,
    pub depth: f32,
}

/// Denoise a linear HDR RGBA image using 3 passes of edge-avoiding À-Trous filtering (step 1, 2, 4)
/// guided by world-space normal, albedo, and depth discontinuities. Preserves alpha & sharp edges.
pub(super) fn atrous_denoise(
    src: &[[f32; 4]],
    guides: &[GuideAov],
    width: usize,
    height: usize,
) -> Vec<[f32; 4]> {
    const KERNEL: [f32; 3] = [1.0, 2.0 / 3.0, 1.0 / 6.0];
    let mut cur = src.to_vec();
    let mut next = vec![[0.0f32; 4]; src.len()];

    for pass in 0..3 {
        let step = 1i32 << pass;
        let sigma_c = 0.55_f32 / (1.0 + 0.35 * pass as f32);
        let sigma_n = 0.20_f32;
        let sigma_a = 0.06_f32;
        let sigma_d = 0.10_f32;

        for y in 0..height {
            for x in 0..width {
                let idx = y * width + x;
                let c0 = cur[idx];
                let g0 = guides[idx];
                // Do not blur pure sky background pixels into objects
                if g0.depth <= 0.0 {
                    next[idx] = c0;
                    continue;
                }
                let rgb0 = Vec3::new(c0[0], c0[1], c0[2]);
                let mut accum = rgb0;
                let mut wsum = 1.0_f32;

                for dy in -2i32..=2 {
                    let ny = (y as i32 + dy * step).clamp(0, height as i32 - 1) as usize;
                    let ky = KERNEL[dy.unsigned_abs() as usize];
                    for dx in -2i32..=2 {
                        if dx == 0 && dy == 0 {
                            continue;
                        }
                        let nx = (x as i32 + dx * step).clamp(0, width as i32 - 1) as usize;
                        let nidx = ny * width + nx;
                        let g1 = guides[nidx];
                        if g1.depth <= 0.0 {
                            continue;
                        }
                        let c1 = cur[nidx];
                        let rgb1 = Vec3::new(c1[0], c1[1], c1[2]);
                        let dc = (rgb0 - rgb1).length() / (0.15 + rgb0.length().max(rgb1.length()));
                        let dn = (1.0 - g0.normal.dot(g1.normal).clamp(-1.0, 1.0)).max(0.0);
                        let da = (g0.albedo - g1.albedo).length();
                        let dd = (g0.depth - g1.depth).abs() / g0.depth.max(0.1);
                        let w = KERNEL[dx.unsigned_abs() as usize]
                            * ky
                            * (-dc * dc / (2.0 * sigma_c * sigma_c)).exp()
                            * (-dn * dn / (2.0 * sigma_n * sigma_n)).exp()
                            * (-da * da / (2.0 * sigma_a * sigma_a)).exp()
                            * (-dd * dd / (2.0 * sigma_d * sigma_d)).exp();
                        accum += rgb1 * w;
                        wsum += w;
                    }
                }
                let out = accum / wsum;
                next[idx] = [out.x, out.y, out.z, c0[3]];
            }
        }
        std::mem::swap(&mut cur, &mut next);
    }
    cur
}
