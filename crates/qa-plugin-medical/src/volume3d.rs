//! Pure-Rust 3D medical volume reconstruction:
//! - Compact `i16` HU 3D volume with true anisotropic physical spacing (`dx`, `dy`, `dz` mm)
//! - 8x8x8 min/max macro-voxel brick grid for fast empty-space skipping
//! - Per-slice exterior-air mask so 3D Airways mode highlights internal trachea/bronchi cleanly
//! - Orthogonal MPR (Axial / Coronal / Sagittal) with thick-slab MIP / MinIP / Average & crosshairs
//! - Parallel (`rayon`) Ray-Marched 3D Volume Rendering with Blinn-Phong cinematic lighting,
//!   6 clinical transfer function presets, orbit camera (Yaw/Pitch), and interactive Clip Plane.

use std::collections::VecDeque;
use std::sync::OnceLock;

use image::{Rgba, RgbaImage};
use rayon::prelude::*;

use crate::dicom_io::DecodedSlice;
use crate::model::{LutKind, SlabMode, ViewMode, ViewportState, Volume3dPreset};
use crate::render::apply_lut;

const BRICK: usize = 8;

#[derive(Debug, Clone)]
pub struct Volume3d {
    pub nx: usize,
    pub ny: usize,
    pub nz: usize,
    /// Physical voxel size in mm: `[dx_mm, dy_mm, dz_mm]`.
    pub spacing: [f32; 3],
    /// Contiguous HU voxels in `[z][y][x]` order.
    pub voxels: Vec<i16>,
    /// Lazily computed per-voxel exterior-air mask (only built when `Airways` 3D preset is used).
    exterior_air: OnceLock<Vec<u8>>,
    /// Macro-voxel `(min_hu, max_hu)` bricks (`bx * by * bz`) for empty-space skipping.
    bx: usize,
    by: usize,
    bz: usize,
    bricks: Vec<(i16, i16)>,
}

impl Volume3d {
    /// Build a 3D volume from spatially sorted axial slices.
    pub fn from_slices(slices: &[DecodedSlice]) -> Option<Self> {
        let first = slices.first()?;
        let nx = first.cols as usize;
        let ny = first.rows as usize;
        let nz = slices.len();
        if nx == 0 || ny == 0 || nz == 0 {
            return None;
        }
        let dx = first.pixel_spacing[1].max(0.05) as f32;
        let dy = first.pixel_spacing[0].max(0.05) as f32;
        let dz = estimate_z_spacing(slices).max(0.1) as f32;

        let plane_len = nx * ny;
        let total = plane_len * nz;
        let mut voxels = vec![-1000i16; total];

        for (z, slice) in slices.iter().enumerate() {
            if slice.cols as usize == nx && slice.rows as usize == ny && slice.modality_pixels.len() >= plane_len {
                let dst = &mut voxels[z * plane_len..(z + 1) * plane_len];
                for (out, &val) in dst.iter_mut().zip(slice.modality_pixels.iter().take(plane_len)) {
                    *out = val.round().clamp(-3000.0, 6000.0) as i16;
                }
            }
        }

        // Build 8x8x8 min/max acceleration bricks in parallel.
        let bx = (nx + BRICK - 1) / BRICK;
        let by = (ny + BRICK - 1) / BRICK;
        let bz = (nz + BRICK - 1) / BRICK;
        let bricks: Vec<(i16, i16)> = (0..bz)
            .into_par_iter()
            .flat_map_iter(|gz| {
                let z0 = gz * BRICK;
                let z1 = (z0 + BRICK).min(nz);
                let mut row_bricks = Vec::with_capacity(by * bx);
                for gy in 0..by {
                    let y0 = gy * BRICK;
                    let y1 = (y0 + BRICK).min(ny);
                    for gx in 0..bx {
                        let x0 = gx * BRICK;
                        let x1 = (x0 + BRICK).min(nx);
                        let mut mn = i16::MAX;
                        let mut mx = i16::MIN;
                        for z in z0..z1 {
                            let z_off = z * plane_len;
                            for y in y0..y1 {
                                let y_off = z_off + y * nx;
                                for x in x0..x1 {
                                    let v = voxels[y_off + x];
                                    if v < mn {
                                        mn = v;
                                    }
                                    if v > mx {
                                        mx = v;
                                    }
                                }
                            }
                        }
                        row_bricks.push((mn, mx));
                    }
                }
                row_bricks
            })
            .collect();

        Some(Self {
            nx,
            ny,
            nz,
            spacing: [dx, dy, dz],
            voxels,
            exterior_air: OnceLock::new(),
            bx,
            by,
            bz,
            bricks,
        })
    }

    pub fn extent_mm(&self) -> [f32; 3] {
        [
            self.nx as f32 * self.spacing[0],
            self.ny as f32 * self.spacing[1],
            self.nz as f32 * self.spacing[2],
        ]
    }

    pub fn slice_count_for_mode(&self, mode: ViewMode) -> usize {
        match mode {
            ViewMode::Axial => self.nz,
            ViewMode::Coronal => self.ny,
            ViewMode::Sagittal => self.nx,
            ViewMode::Volume3d => self.nz,
        }
    }

    #[inline]
    fn get_clamped(&self, x: usize, y: usize, z: usize) -> f32 {
        let cx = x.min(self.nx - 1);
        let cy = y.min(self.ny - 1);
        let cz = z.min(self.nz - 1);
        self.voxels[(cz * self.ny + cy) * self.nx + cx] as f32
    }

    fn exterior_air_mask(&self) -> &[u8] {
        self.exterior_air.get_or_init(|| {
            let plane_len = self.nx * self.ny;
            (0..self.nz)
                .into_par_iter()
                .flat_map_iter(|z| {
                    let slice_vox = &self.voxels[z * plane_len..(z + 1) * plane_len];
                    compute_slice_exterior_air(slice_vox, self.nx, self.ny)
                })
                .collect()
        })
    }

    #[inline]
    fn is_exterior_in(&self, mask: &[u8], x: usize, y: usize, z: usize) -> bool {
        let cx = x.min(self.nx - 1);
        let cy = y.min(self.ny - 1);
        let cz = z.min(self.nz - 1);
        mask[(cz * self.ny + cy) * self.nx + cx] != 0
    }

    #[inline]
    fn brick_minmax(&self, x: usize, y: usize, z: usize) -> (i16, i16) {
        let gx = (x / BRICK).min(self.bx - 1);
        let gy = (y / BRICK).min(self.by - 1);
        let gz = (z / BRICK).min(self.bz - 1);
        self.bricks[(gz * self.by + gy) * self.bx + gx]
    }

    #[inline]
    pub fn sample_trilinear(&self, fx: f32, fy: f32, fz: f32) -> f32 {
        let x = fx.clamp(0.0, (self.nx - 1) as f32);
        let y = fy.clamp(0.0, (self.ny - 1) as f32);
        let z = fz.clamp(0.0, (self.nz - 1) as f32);
        let x0 = x.floor() as usize;
        let y0 = y.floor() as usize;
        let z0 = z.floor() as usize;
        let x1 = (x0 + 1).min(self.nx - 1);
        let y1 = (y0 + 1).min(self.ny - 1);
        let z1 = (z0 + 1).min(self.nz - 1);
        let tx = x - x0 as f32;
        let ty = y - y0 as f32;
        let tz = z - z0 as f32;

        let c000 = self.get_clamped(x0, y0, z0);
        let c100 = self.get_clamped(x1, y0, z0);
        let c010 = self.get_clamped(x0, y1, z0);
        let c110 = self.get_clamped(x1, y1, z0);
        let c001 = self.get_clamped(x0, y0, z1);
        let c101 = self.get_clamped(x1, y0, z1);
        let c011 = self.get_clamped(x0, y1, z1);
        let c111 = self.get_clamped(x1, y1, z1);

        let c00 = c000 + (c100 - c000) * tx;
        let c10 = c010 + (c110 - c010) * tx;
        let c01 = c001 + (c101 - c001) * tx;
        let c11 = c011 + (c111 - c011) * tx;
        let c0 = c00 + (c10 - c00) * ty;
        let c1 = c01 + (c11 - c01) * ty;
        c0 + (c1 - c0) * tz
    }

    /// Render an orthogonal MPR plane (`Axial` / `Coronal` / `Sagittal`) with optional Thick-Slab
    /// (`Mip` / `MinIp` / `Average`) and anatomical physical-mm aspect ratio + optional crosshairs.
    pub fn render_mpr_rgba(
        &self,
        vp: &ViewportState,
        crosshair_norm: [f64; 3],
        out_w: u32,
        out_h: u32,
    ) -> RgbaImage {
        let out_w = out_w.clamp(64, 1536);
        let out_h = out_h.clamp(64, 1536);
        let ext = self.extent_mm();
        let (phys_u, phys_v, normal_spacing) = match vp.view_mode {
            ViewMode::Axial => (ext[0], ext[1], self.spacing[2]),
            ViewMode::Coronal => (ext[0], ext[2], self.spacing[1]),
            ViewMode::Sagittal => (ext[1], ext[2], self.spacing[0]),
            ViewMode::Volume3d => return self.render_volume_3d_rgba(vp, out_w, out_h),
        };

        let zoom = vp.zoom.clamp(0.25, 16.0) as f32;
        let max_phys = phys_u.max(phys_v).max(1.0);
        // Scale mm -> canvas pixels preserving 1:1 physical proportions
        let px_per_mm = (out_w.min(out_h) as f32 / max_phys) * zoom;
        let ww = vp.window_width.max(1.0) as f32;
        let wc = vp.window_center as f32;
        let lo = wc - ww * 0.5;
        let inv_ww = 1.0 / ww;
        let rot = ((vp.rotate_deg % 360) + 360) % 360;

        let half_slab_vox: i32 = if vp.slab_mode == SlabMode::Off {
            0
        } else {
            ((vp.slab_thickness_mm as f32 * 0.5) / normal_spacing.max(0.1))
                .round()
                .clamp(1.0, 24.0) as i32
        };

        let center_slice = vp.slice_index as i32;
        let max_n = (self.slice_count_for_mode(vp.view_mode).saturating_sub(1)) as i32;
        let s_lo = (center_slice - half_slab_vox).max(0);
        let s_hi = (center_slice + half_slab_vox).min(max_n);
        let ext_mask = (vp.black_bg_lock && vp.invert).then(|| self.exterior_air_mask());

        let mut raw = vec![0u8; (out_w * out_h * 4) as usize];
        raw.par_chunks_mut((out_w * 4) as usize)
            .enumerate()
            .for_each(|(oy, row_buf)| {
                let cy = oy as f32 + 0.5;
                for ox in 0..out_w {
                    let cx = ox as f32 + 0.5;
                    let rx = (cx - out_w as f32 * 0.5 - vp.pan_x as f32 * out_w as f32) / px_per_mm;
                    let ry = (cy - out_h as f32 * 0.5 - vp.pan_y as f32 * out_h as f32) / px_per_mm;
                    let (mut mu, mut mv) = match rot {
                        90 => (ry, -rx),
                        180 => (-rx, -ry),
                        270 => (-ry, rx),
                        _ => (rx, ry),
                    };
                    if vp.flip_h {
                        mu = -mu;
                    }
                    if vp.flip_v {
                        mv = -mv;
                    }
                    let u_mm = mu + phys_u * 0.5;
                    let v_mm = mv + phys_v * 0.5;
                    let off = (ox * 4) as usize;
                    if u_mm < 0.0 || v_mm < 0.0 || u_mm >= phys_u || v_mm >= phys_v {
                        row_buf[off] = 6;
                        row_buf[off + 1] = 9;
                        row_buf[off + 2] = 13;
                        row_buf[off + 3] = 255;
                        continue;
                    }

                    let (hu, is_ext) = match vp.view_mode {
                        ViewMode::Axial => {
                            let fx = u_mm / self.spacing[0];
                            let fy = v_mm / self.spacing[1];
                            let val = self.sample_slab(fx, fy, s_lo, s_hi, 2, vp.slab_mode);
                            let ext = ext_mask.is_some_and(|m| {
                                self.is_exterior_in(
                                    m,
                                    fx.max(0.0) as usize,
                                    fy.max(0.0) as usize,
                                    center_slice.max(0) as usize,
                                )
                            });
                            (val, ext)
                        }
                        ViewMode::Coronal => {
                            let fx = u_mm / self.spacing[0];
                            // Superior (highest Z) at top of coronal view!
                            let fz = ((phys_v - v_mm) / self.spacing[2]).clamp(0.0, (self.nz - 1) as f32);
                            let val = self.sample_slab(fx, fz, s_lo, s_hi, 1, vp.slab_mode);
                            let ext = ext_mask.is_some_and(|m| {
                                self.is_exterior_in(
                                    m,
                                    fx.max(0.0) as usize,
                                    center_slice.max(0) as usize,
                                    fz.max(0.0) as usize,
                                )
                            });
                            (val, ext)
                        }
                        ViewMode::Sagittal => {
                            let fy = u_mm / self.spacing[1];
                            let fz = ((phys_v - v_mm) / self.spacing[2]).clamp(0.0, (self.nz - 1) as f32);
                            let val = self.sample_slab(fy, fz, s_lo, s_hi, 0, vp.slab_mode);
                            let ext = ext_mask.is_some_and(|m| {
                                self.is_exterior_in(
                                    m,
                                    center_slice.max(0) as usize,
                                    fy.max(0.0) as usize,
                                    fz.max(0.0) as usize,
                                )
                            });
                            (val, ext)
                        }
                        ViewMode::Volume3d => (-1000.0, true),
                    };

                    let rgb = crate::render::map_hu_to_rgb(hu, lo, inv_ww, vp, vp.invert, is_ext);
                    row_buf[off] = rgb[0];
                    row_buf[off + 1] = rgb[1];
                    row_buf[off + 2] = rgb[2];
                    row_buf[off + 3] = 255;
                }
            });

        let mut img = RgbaImage::from_raw(out_w, out_h, raw).expect("rgba dimensions");
        if vp.sharpen > 0.01 {
            crate::render::apply_unsharp_mask(&mut img, vp.sharpen);
        }

        if vp.show_crosshair {
            let (u_norm, v_norm, h_col, v_col) = match vp.view_mode {
                ViewMode::Axial => (
                    crosshair_norm[0],
                    crosshair_norm[1],
                    Rgba([56, 189, 248, 210]),  // coronal line (cyan)
                    Rgba([250, 204, 21, 210]),  // sagittal line (amber)
                ),
                ViewMode::Coronal => (
                    crosshair_norm[0],
                    1.0 - crosshair_norm[2],
                    Rgba([52, 211, 153, 210]),  // axial line (emerald)
                    Rgba([250, 204, 21, 210]),  // sagittal line (amber)
                ),
                ViewMode::Sagittal => (
                    crosshair_norm[1],
                    1.0 - crosshair_norm[2],
                    Rgba([52, 211, 153, 210]),  // axial line (emerald)
                    Rgba([56, 189, 248, 210]),  // coronal line (cyan)
                ),
                ViewMode::Volume3d => (0.5, 0.5, Rgba([0, 0, 0, 0]), Rgba([0, 0, 0, 0])),
            };
            let cx = (out_w as f32 * 0.5
                + (u_norm as f32 - 0.5) * phys_u * px_per_mm
                + vp.pan_x as f32 * out_w as f32)
                .round() as i32;
            let cy = (out_h as f32 * 0.5
                + (v_norm as f32 - 0.5) * phys_v * px_per_mm
                + vp.pan_y as f32 * out_h as f32)
                .round() as i32;
            draw_crosshair(&mut img, cx, cy, h_col, v_col);
        }

        img
    }

    #[inline]
    fn sample_slab(
        &self,
        a: f32,
        b: f32,
        s_lo: i32,
        s_hi: i32,
        normal_axis: usize,
        slab: SlabMode,
    ) -> f32 {
        let eval = |s: f32| -> f32 {
            match normal_axis {
                2 => self.sample_trilinear(a, b, s), // Axial: (x, y, z=s)
                1 => self.sample_trilinear(a, s, b), // Coronal: (x, y=s, z)
                _ => self.sample_trilinear(s, a, b), // Sagittal: (x=s, y, z)
            }
        };
        if s_lo >= s_hi || slab == SlabMode::Off {
            return eval(s_lo as f32);
        }
        match slab {
            SlabMode::Mip => {
                let mut best = f32::NEG_INFINITY;
                for s in s_lo..=s_hi {
                    let v = eval(s as f32);
                    if v > best {
                        best = v;
                    }
                }
                best
            }
            SlabMode::MinIp => {
                let mut best = f32::INFINITY;
                for s in s_lo..=s_hi {
                    let v = eval(s as f32);
                    if v < best {
                        best = v;
                    }
                }
                best
            }
            SlabMode::Average => {
                let mut sum = 0.0f32;
                let count = (s_hi - s_lo + 1) as f32;
                for s in s_lo..=s_hi {
                    sum += eval(s as f32);
                }
                sum / count
            }
            SlabMode::Off => eval(s_lo as f32),
        }
    }

    /// Parallel Ray-Marched 3D Volume Rendering with Blinn-Phong cinematic lighting,
    /// 8x8x8 empty-space brick skipping, clinical transfer function presets, and Clip Plane.
    pub fn render_volume_3d_rgba(&self, vp: &ViewportState, out_w: u32, out_h: u32) -> RgbaImage {
        self.render_volume_3d_rgba_quality(vp, out_w, out_h, false)
    }

    /// Quality-selectable 3D Volume Renderer: `draft == true` renders at fast interactive step size
    /// (~5-7x faster for 60 FPS live orbiting), while `draft == false` renders crisp full quality
    /// with interleaved ray jittering (eliminating wood-grain banding) and cinematic Phong lighting.
    pub fn render_volume_3d_rgba_quality(
        &self,
        vp: &ViewportState,
        out_w: u32,
        out_h: u32,
        draft: bool,
    ) -> RgbaImage {
        let out_w = out_w.clamp(64, 1024);
        let out_h = out_h.clamp(64, 1024);
        let ext = self.extent_mm();
        let half = [ext[0] * 0.5, ext[1] * 0.5, ext[2] * 0.5];
        let diag = (ext[0] * ext[0] + ext[1] * ext[1] + ext[2] * ext[2]).sqrt().max(1.0);

        // Camera orbit in patient space (X=Left, Y=Posterior, Z=Superior)
        // Yaw=0 looks from Anterior (-Y) toward Posterior (+Y) with Superior (+Z) UP!
        let yaw = (vp.vr_yaw_deg as f32).to_radians();
        let pitch = (vp.vr_pitch_deg as f32).clamp(-85.0, 85.0).to_radians();
        let dist = diag * 1.15;

        let cam_dir = normalize3([
            yaw.sin() * pitch.cos(),
            -yaw.cos() * pitch.cos(),
            pitch.sin(),
        ]);
        let cam_pos = [cam_dir[0] * dist, cam_dir[1] * dist, cam_dir[2] * dist];
        let forward = [-cam_dir[0], -cam_dir[1], -cam_dir[2]];
        let world_up = [0.0f32, 0.0, 1.0];
        let right = normalize3(cross3(forward, world_up));
        let up = normalize3(cross3(right, forward));

        // Dual cinematic light rig (warm key top-left-front + cool rim right-bottom)
        let key_light = normalize3([
            -right[0] * 0.45 + up[0] * 0.55 - forward[0] * 0.70,
            -right[1] * 0.45 + up[1] * 0.55 - forward[1] * 0.70,
            -right[2] * 0.45 + up[2] * 0.55 - forward[2] * 0.70,
        ]);
        let rim_light = normalize3([
            right[0] * 0.65 - up[0] * 0.35 - forward[0] * 0.45,
            right[1] * 0.65 - up[1] * 0.35 - forward[1] * 0.45,
            right[2] * 0.65 - up[2] * 0.35 - forward[2] * 0.45,
        ]);

        let zoom = vp.zoom.clamp(0.35, 8.0) as f32;
        let ortho_span = (diag * 0.68) / zoom;
        let base_step = self.spacing[0].min(self.spacing[1]).min(self.spacing[2]);
        let step_mm = if draft {
            (base_step * 2.4).max(1.6)
        } else {
            (base_step * 1.45).max(0.95)
        };
        let brick_skip_mm = (BRICK as f32 * base_step) * 0.80;

        // Clip bounds in normalized [0..1] volume coordinates
        let clip_frac = vp.vr_clip.clamp(0.0, 0.92) as f32;
        let mut box_min = [-half[0], -half[1], -half[2]];
        let mut box_max = [half[0], half[1], half[2]];
        if clip_frac > 0.001 {
            match vp.vr_clip_axis.as_str() {
                "x" => box_min[0] = -half[0] + ext[0] * clip_frac,
                "z" => box_max[2] = half[2] - ext[2] * clip_frac,
                _ => box_min[1] = -half[1] + ext[1] * clip_frac, // default "y": cut anterior chest wall!
            }
        }

        let preset = vp.vr_preset;
        let ext_mask: Option<&[u8]> = if preset == Volume3dPreset::Airways {
            Some(self.exterior_air_mask())
        } else {
            None
        };
        let (tf_min_hu, tf_max_hu) = preset_active_hu_range(preset);
        let inv_sp = [1.0 / self.spacing[0], 1.0 / self.spacing[1], 1.0 / self.spacing[2]];
        let pan_x = vp.pan_x as f32;
        let pan_y = vp.pan_y as f32;
        let use_lut = vp.lut != LutKind::Grayscale;

        let mut raw = vec![0u8; (out_w * out_h * 4) as usize];
        raw.par_chunks_mut((out_w * 4) as usize)
            .enumerate()
            .for_each(|(oy, row_buf)| {
                let ny = 0.5 - ((oy as f32 + 0.5) / out_h as f32) + pan_y;
                // Subtle clinical dark slate-blue studio vignette background
                let v_grad = oy as f32 / out_h.max(1) as f32;
                let bg_r = 7.0 + v_grad * 7.0;
                let bg_g = 11.0 + v_grad * 9.0;
                let bg_b = 17.0 + v_grad * 13.0;

                for ox in 0..out_w {
                    let nx = ((ox as f32 + 0.5) / out_w as f32) - 0.5 - pan_x;
                    let origin = [
                        cam_pos[0] + (right[0] * nx + up[0] * ny) * ortho_span,
                        cam_pos[1] + (right[1] * nx + up[1] * ny) * ortho_span,
                        cam_pos[2] + (right[2] * nx + up[2] * ny) * ortho_span,
                    ];

                    let off = (ox * 4) as usize;
                    let Some((mut t, t_far)) = intersect_aabb(origin, forward, box_min, box_max) else {
                        row_buf[off] = bg_r as u8;
                        row_buf[off + 1] = bg_g as u8;
                        row_buf[off + 2] = bg_b as u8;
                        row_buf[off + 3] = 255;
                        continue;
                    };
                    // Interleaved gradient noise ray-start jitter removes slicing / wood-grain banding!
                    let jitter = ((ox as f32 * 0.75487766 + oy as f32 * 0.56984029).fract()).abs();
                    t += jitter * step_mm;

                    let mut acc_r = 0.0f32;
                    let mut acc_g = 0.0f32;
                    let mut acc_b = 0.0f32;
                    let mut acc_a = 0.0f32;

                    while t < t_far && acc_a < 0.985 {
                        let px = origin[0] + forward[0] * t;
                        let py = origin[1] + forward[1] * t;
                        let pz = origin[2] + forward[2] * t;

                        let vx = (px + half[0]) * inv_sp[0];
                        let vy = (py + half[1]) * inv_sp[1];
                        let vz = (pz + half[2]) * inv_sp[2];
                        let ix = (vx as usize).min(self.nx - 1);
                        let iy = (vy as usize).min(self.ny - 1);
                        let iz = (vz as usize).min(self.nz - 1);

                        // Fast 8x8x8 brick empty-space skipping!
                        let (bmin, bmax) = self.brick_minmax(ix, iy, iz);
                        if bmax < tf_min_hu || bmin > tf_max_hu {
                            t += brick_skip_mm;
                            continue;
                        }

                        if let Some(mask) = ext_mask
                            && self.is_exterior_in(mask, ix, iy, iz)
                        {
                            t += step_mm * 2.0;
                            continue;
                        }

                        let hu = self.sample_trilinear(vx, vy, vz);
                        let (cr, cg, cb, alpha) = transfer_function(preset, hu);
                        if alpha > 0.004 {
                            // Fast central-difference 3D gradient normal (6 direct voxel reads -> 8x faster shading)
                            let gx = self.get_clamped(ix + 1, iy, iz)
                                - self.get_clamped(ix.saturating_sub(1), iy, iz);
                            let gy = self.get_clamped(ix, iy + 1, iz)
                                - self.get_clamped(ix, iy.saturating_sub(1), iz);
                            let gz = self.get_clamped(ix, iy, iz + 1)
                                - self.get_clamped(ix, iy, iz.saturating_sub(1));
                            let gmag = (gx * gx + gy * gy + gz * gz).sqrt();

                            let (sr, sg, sb) = if gmag > 12.0 {
                                // Gradient points toward higher HU; outward surface normal points opposite
                                let n = [-gx / gmag, -gy / gmag, -gz / gmag];
                                let ndotl = dot3(n, key_light).abs();
                                let rim = dot3(n, rim_light).max(0.0);
                                let half_vec = normalize3([
                                    key_light[0] - forward[0],
                                    key_light[1] - forward[1],
                                    key_light[2] - forward[2],
                                ]);
                                let spec = dot3(n, half_vec).abs().powf(28.0) * 0.42;
                                let diff = 0.24 + 0.78 * ndotl;
                                (
                                    (cr * diff + spec * 1.0 + rim * 0.14 * 0.55).min(1.0),
                                    (cg * diff + spec * 0.98 + rim * 0.16 * 0.80).min(1.0),
                                    (cb * diff + spec * 0.95 + rim * 0.22 * 1.0).min(1.0),
                                )
                            } else {
                                (cr * 0.65, cg * 0.65, cb * 0.65)
                            };

                            let step_a = 1.0 - (1.0 - alpha).powf(step_mm / 1.5);
                            let w = (1.0 - acc_a) * step_a;
                            acc_r += w * sr;
                            acc_g += w * sg;
                            acc_b += w * sb;
                            acc_a += w;
                        }
                        t += step_mm;
                    }

                    let mut r = (acc_r * 255.0 + (1.0 - acc_a) * bg_r).clamp(0.0, 255.0) as u8;
                    let mut g = (acc_g * 255.0 + (1.0 - acc_a) * bg_g).clamp(0.0, 255.0) as u8;
                    let mut b = (acc_b * 255.0 + (1.0 - acc_a) * bg_b).clamp(0.0, 255.0) as u8;
                    if use_lut {
                        let luma = (0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32) / 255.0;
                        let mapped = apply_lut(vp.lut, luma);
                        r = mapped[0];
                        g = mapped[1];
                        b = mapped[2];
                    }
                    if vp.invert {
                        r = 255 - r;
                        g = 255 - g;
                        b = 255 - b;
                    }
                    row_buf[off] = r;
                    row_buf[off + 1] = g;
                    row_buf[off + 2] = b;
                    row_buf[off + 3] = 255;
                }
            });

        RgbaImage::from_raw(out_w, out_h, raw).expect("3d rgba dimensions")
    }
}

fn preset_active_hu_range(preset: Volume3dPreset) -> (i16, i16) {
    match preset {
        Volume3dPreset::Bone => (160, 4000),
        Volume3dPreset::Thorax => (-550, 4000),
        Volume3dPreset::Vessels => (90, 4000),
        Volume3dPreset::Airways => (-1050, -680),
        Volume3dPreset::SoftTissue => (-70, 4000),
        Volume3dPreset::Skin => (-280, 4000),
    }
}

/// Piecewise linear clinical 3D transfer functions: returns `(r, g, b, opacity)` in `0..1`.
#[inline]
fn transfer_function(preset: Volume3dPreset, hu: f32) -> (f32, f32, f32, f32) {
    match preset {
        Volume3dPreset::Bone => {
            if hu < 165.0 {
                (0.0, 0.0, 0.0, 0.0)
            } else if hu < 320.0 {
                let f = (hu - 165.0) / 155.0;
                (0.72 + f * 0.20, 0.58 + f * 0.28, 0.42 + f * 0.34, f * 0.38)
            } else if hu < 900.0 {
                let f = (hu - 320.0) / 580.0;
                (0.92 + f * 0.07, 0.86 + f * 0.11, 0.76 + f * 0.18, 0.38 + f * 0.54)
            } else {
                (0.99, 0.97, 0.94, 0.94)
            }
        }
        Volume3dPreset::Thorax => {
            if hu < -540.0 {
                (0.0, 0.0, 0.0, 0.0)
            } else if hu < -120.0 {
                // Pulmonary vessels & nodules in translucent teal-amber
                let f = (hu + 540.0) / 420.0;
                (0.28 + f * 0.45, 0.62 + f * 0.12, 0.85 - f * 0.35, f * 0.055)
            } else if hu < 180.0 {
                // Soft tissue very subtle so lung interior & ribs show through
                let f = (hu + 120.0) / 300.0;
                (0.75 + f * 0.12, 0.38 + f * 0.12, 0.32 + f * 0.08, 0.025 + f * 0.04)
            } else if hu < 500.0 {
                let f = (hu - 180.0) / 320.0;
                (0.90 + f * 0.08, 0.82 + f * 0.13, 0.70 + f * 0.20, 0.25 + f * 0.55)
            } else {
                (0.98, 0.96, 0.92, 0.88)
            }
        }
        Volume3dPreset::Vessels => {
            // Weasis-inspired cinematic CTA: deep crimson-scarlet myocardium & vessels + glossy ivory ribs/spine
            if hu < 85.0 {
                (0.0, 0.0, 0.0, 0.0)
            } else if hu < 190.0 {
                let f = (hu - 85.0) / 105.0;
                (0.76 + f * 0.18, 0.09 + f * 0.09, 0.10 + f * 0.07, f * 0.34)
            } else if hu < 340.0 {
                let f = (hu - 190.0) / 150.0;
                (0.94 + f * 0.04, 0.18 + f * 0.24, 0.17 + f * 0.16, 0.34 + f * 0.38)
            } else if hu < 700.0 {
                let f = (hu - 340.0) / 360.0;
                (0.98, 0.76 + f * 0.18, 0.62 + f * 0.28, 0.45 + f * 0.42)
            } else {
                (0.99, 0.96, 0.92, 0.90)
            }
        }
        Volume3dPreset::Airways => {
            // Highlight internal trachea, bronchi & air-filled lung spaces in luminous cyan-teal
            if hu > -700.0 || hu < -1040.0 {
                (0.0, 0.0, 0.0, 0.0)
            } else if hu < -900.0 {
                // Deep airway lumen (trachea / main bronchi)
                let f = (hu + 1040.0) / 140.0;
                (0.18 + f * 0.18, 0.82 + f * 0.14, 0.96, 0.32)
            } else {
                // Lung parenchyma edge
                let f = 1.0 - (hu + 900.0) / 200.0;
                (0.14, 0.58 + f * 0.25, 0.82 + f * 0.12, f * 0.06)
            }
        }
        Volume3dPreset::SoftTissue => {
            if hu < -65.0 {
                (0.0, 0.0, 0.0, 0.0)
            } else if hu < 160.0 {
                let f = (hu + 65.0) / 225.0;
                (0.78 + f * 0.10, 0.44 + f * 0.08, 0.36 + f * 0.06, f * 0.28)
            } else if hu < 500.0 {
                let f = (hu - 160.0) / 340.0;
                (0.90 + f * 0.08, 0.80 + f * 0.15, 0.68 + f * 0.22, 0.36 + f * 0.50)
            } else {
                (0.98, 0.96, 0.92, 0.92)
            }
        }
        Volume3dPreset::Skin => {
            if hu < -260.0 {
                (0.0, 0.0, 0.0, 0.0)
            } else if hu < 80.0 {
                let f = (hu + 260.0) / 340.0;
                (0.88, 0.72, 0.60, f * 0.75)
            } else {
                (0.92, 0.78, 0.68, 0.85)
            }
        }
    }
}

fn estimate_z_spacing(slices: &[DecodedSlice]) -> f64 {
    if slices.len() >= 2 {
        let mut diffs = Vec::new();
        for w in slices.windows(2) {
            if let (Some(z0), Some(z1)) = (w[0].z_position(), w[1].z_position()) {
                let d = (z1 - z0).abs();
                if d > 0.05 && d < 50.0 {
                    diffs.push(d);
                }
            }
        }
        if !diffs.is_empty() {
            diffs.sort_by(|a, b| a.total_cmp(b));
            return diffs[diffs.len() / 2];
        }
    }
    slices
        .first()
        .and_then(|s| s.slice_thickness)
        .filter(|&t| t > 0.05)
        .unwrap_or(1.5)
}

fn compute_slice_exterior_air(slice_vox: &[i16], nx: usize, ny: usize) -> Vec<u8> {
    let mut mask = vec![0u8; nx * ny];
    let mut q = VecDeque::new();
    let thresh = -450i16;
    for x in 0..nx {
        for y in [0, ny - 1] {
            let idx = y * nx + x;
            if slice_vox[idx] < thresh && mask[idx] == 0 {
                mask[idx] = 1;
                q.push_back((x, y));
            }
        }
    }
    for y in 0..ny {
        for x in [0, nx - 1] {
            let idx = y * nx + x;
            if slice_vox[idx] < thresh && mask[idx] == 0 {
                mask[idx] = 1;
                q.push_back((x, y));
            }
        }
    }
    while let Some((cx, cy)) = q.pop_front() {
        for (dx, dy) in [(-1isize, 0), (1, 0), (0, -1), (0, 1)] {
            let nx_i = cx as isize + dx;
            let ny_i = cy as isize + dy;
            if nx_i >= 0 && nx_i < nx as isize && ny_i >= 0 && ny_i < ny as isize {
                let ux = nx_i as usize;
                let uy = ny_i as usize;
                let idx = uy * nx + ux;
                if mask[idx] == 0 && slice_vox[idx] < thresh {
                    mask[idx] = 1;
                    q.push_back((ux, uy));
                }
            }
        }
    }
    mask
}

fn draw_crosshair(
    img: &mut RgbaImage,
    cx: i32,
    cy: i32,
    h_col: Rgba<u8>,
    v_col: Rgba<u8>,
) {
    let w = img.width() as i32;
    let h = img.height() as i32;
    let gap = 10;
    if cy >= 0 && cy < h {
        for x in 0..w {
            if (x - cx).abs() > gap {
                blend_px(img, x as u32, cy as u32, h_col);
            }
        }
    }
    if cx >= 0 && cx < w {
        for y in 0..h {
            if (y - cy).abs() > gap {
                blend_px(img, cx as u32, y as u32, v_col);
            }
        }
    }
}

#[inline]
fn blend_px(img: &mut RgbaImage, x: u32, y: u32, src: Rgba<u8>) {
    let dst = img.get_pixel(x, y);
    let a = src[3] as f32 / 255.0;
    let ia = 1.0 - a;
    let out = Rgba([
        (src[0] as f32 * a + dst[0] as f32 * ia) as u8,
        (src[1] as f32 * a + dst[1] as f32 * ia) as u8,
        (src[2] as f32 * a + dst[2] as f32 * ia) as u8,
        255,
    ]);
    img.put_pixel(x, y, out);
}

#[inline]
fn dot3(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[inline]
fn cross3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

#[inline]
fn normalize3(v: [f32; 3]) -> [f32; 3] {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-6);
    [v[0] / len, v[1] / len, v[2] / len]
}

#[inline]
fn intersect_aabb(
    orig: [f32; 3],
    dir: [f32; 3],
    bmin: [f32; 3],
    bmax: [f32; 3],
) -> Option<(f32, f32)> {
    let mut tmin = f32::NEG_INFINITY;
    let mut tmax = f32::INFINITY;
    for i in 0..3 {
        if dir[i].abs() < 1e-7 {
            if orig[i] < bmin[i] || orig[i] > bmax[i] {
                return None;
            }
        } else {
            let inv = 1.0 / dir[i];
            let mut t0 = (bmin[i] - orig[i]) * inv;
            let mut t1 = (bmax[i] - orig[i]) * inv;
            if t0 > t1 {
                std::mem::swap(&mut t0, &mut t1);
            }
            if t0 > tmin {
                tmin = t0;
            }
            if t1 < tmax {
                tmax = t1;
            }
            if tmax < tmin {
                return None;
            }
        }
    }
    let t_enter = tmin.max(0.0);
    if tmax <= t_enter {
        return None;
    }
    Some((t_enter, tmax))
}
