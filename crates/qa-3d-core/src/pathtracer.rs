//! Independent CPU offline path tracer operating on the exact evaluated `Scene3D`:
//! BVH, physical material sampling (Lambert/GGX/anisotropic metal/Charlie fabric/dielectric glass),
//! multi-bounce GI, deterministic fixed-seed RNG, progressive sampling, AOV edge-preserving denoising,
//! transparent background, cooperative cancellation, and native PNG + OpenEXR output.

mod bvh;
mod denoise;

use crate::{ExportBackground, LightKind, PbrMaterial, Scene3D, ToneMapping};
use anyhow::{Context, Result, bail, ensure};
pub use bvh::{BvhNode, TraceScene, Tri};
use bvh::srgb_to_linear_vec;
use denoise::{GuideAov, atrous_denoise};
use glam::{Mat3, Vec3};
use serde::{Deserialize, Serialize};
use std::f32::consts::{PI, TAU};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PathTraceOptions {
    pub width: u32,
    pub height: u32,
    pub samples: u32,
    pub max_bounces: u32,
    pub seed: u64,
    pub denoise: bool,
    pub background: ExportBackground,
}

impl Default for PathTraceOptions {
    fn default() -> Self {
        Self {
            width: 640,
            height: 360,
            samples: 16,
            max_bounces: 5,
            seed: 42,
            denoise: true,
            background: ExportBackground::Sky,
        }
    }
}

#[derive(Debug, Clone)]
pub struct PathTraceOutput {
    pub width: u32,
    pub height: u32,
    pub samples: u32,
    pub max_bounces: u32,
    pub seed: u64,
    pub denoised: bool,
    pub triangles: usize,
    pub rays_traced: u64,
    pub linear_hdr: Vec<[f32; 4]>,
    pub display_rgba: Vec<u8>,
    pub bvh_build_ms: f64,
    pub trace_ms: f64,
    pub denoise_ms: f64,
    pub total_ms: f64,
}

/// Deterministic SplitMix64 / PCG-like fast PRNG seeded independently per pixel + sample.
#[derive(Clone, Copy)]
struct Rng(u64);

impl Rng {
    #[inline]
    fn from_pixel(seed: u64, pixel: u64, sample: u64) -> Self {
        let mut x = seed
            .wrapping_add(pixel.wrapping_mul(0x9E37_79B9_7F4A_7C15))
            .wrapping_add(sample.wrapping_mul(0xBF58_476D_1CE4_E5B9));
        x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        Self((x ^ (x >> 31)) | 1)
    }

    #[inline]
    fn next_u32(&mut self) -> u32 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) >> 32) as u32
    }

    #[inline]
    fn f32(&mut self) -> f32 {
        (self.next_u32() >> 8) as f32 * (1.0 / 16_777_216.0)
    }
}

pub fn render_pathtrace(
    scene: &Scene3D,
    opts: PathTraceOptions,
    cancel: Option<&AtomicBool>,
) -> Result<PathTraceOutput> {
    let t_total = Instant::now();
    ensure!(
        (64..=3840).contains(&opts.width) && (64..=2160).contains(&opts.height),
        "路径追踪分辨率需在 64×64 到 3840×2160 之间"
    );
    ensure!((1..=256).contains(&opts.samples), "采样数需在 1 到 256 之间");
    ensure!((1..=12).contains(&opts.max_bounces), "反弹次数需在 1 到 12 之间");
    if cancel.is_some_and(|c| c.load(Ordering::Acquire)) {
        bail!("离线路径追踪已取消");
    }

    let t_bvh = Instant::now();
    let eval_scene = scene.export_geometry()?;
    let trace_scene = TraceScene::build(&eval_scene);
    let env_cdf = eval_scene.environment.as_ref().map(|e| e.build_cdf(128));
    let bvh_build_ms = t_bvh.elapsed().as_secs_f64() * 1000.0;

    let w = opts.width as usize;
    let h = opts.height as usize;
    let npix = w * h;
    let mut linear_hdr = vec![[0.0f32; 4]; npix];
    let mut guides = vec![GuideAov::default(); npix];

    // Precompute camera basis
    let cam = eval_scene.camera;
    let aspect = w as f32 / h as f32;
    let eye = cam.eye();
    let target = Vec3::from_array(cam.target);
    let forward = (target - eye).normalize_or_zero();
    let world_up = if cam.pitch_deg == 90.0 {
        -Vec3::Z
    } else if cam.pitch_deg == -90.0 {
        Vec3::Z
    } else {
        Vec3::Y
    };
    let right = forward.cross(world_up).normalize_or_zero();
    let up = right.cross(forward).normalize_or_zero();
    let half_h = if cam.orthographic {
        (cam.distance * 0.42).max(0.2)
    } else {
        (cam.fov_y_deg.to_radians() * 0.5).tan()
    };
    let half_w = half_h * aspect;
    let lens_radius = if !cam.orthographic && cam.f_stop >= 1.4 {
        let focal_m = cam.focal_length_mm.clamp(12.0, 200.0) * 0.001;
        0.5 * focal_m / cam.f_stop.clamp(1.4, 22.0)
    } else {
        0.0
    };
    let focus_dist = cam.focus_distance.max(0.05);

    let t_trace = Instant::now();
    let rays_traced = AtomicU64::new(0);
    let cancelled = AtomicBool::new(false);
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .min(h.max(1));
    let rows_per_chunk = h.div_ceil(threads);

    std::thread::scope(|s| {
        let mut hdr_rest = linear_hdr.as_mut_slice();
        let mut guide_rest = guides.as_mut_slice();
        for chunk_idx in 0..threads {
            let y_start = chunk_idx * rows_per_chunk;
            if y_start >= h {
                break;
            }
            let y_end = (y_start + rows_per_chunk).min(h);
            let count = (y_end - y_start) * w;
            let (hdr_chunk, hdr_tail) = hdr_rest.split_at_mut(count);
            hdr_rest = hdr_tail;
            let (guide_chunk, guide_tail) = guide_rest.split_at_mut(count);
            guide_rest = guide_tail;

            let trace_ref = &trace_scene;
            let scene_ref = &eval_scene;
            let cdf_ref = env_cdf.as_ref();
            let rays_ref = &rays_traced;
            let cancelled_ref = &cancelled;
            s.spawn(move || {
                let mut local_rays = 0u64;
                for ly in 0..(y_end - y_start) {
                    if cancel.is_some_and(|c| c.load(Ordering::Acquire)) {
                        cancelled_ref.store(true, Ordering::Release);
                        return;
                    }
                    let y = y_start + ly;
                    for x in 0..w {
                        let pixel_id = (y * w + x) as u64;
                        let mut accum = Vec3::ZERO;
                        let mut alpha_accum = 0.0f32;
                        let mut g_albedo = Vec3::ZERO;
                        let mut g_normal = Vec3::ZERO;
                        let mut g_depth = 0.0f32;
                        let mut g_hits = 0u32;

                        for smp in 0..opts.samples {
                            let mut rng = Rng::from_pixel(opts.seed, pixel_id, smp as u64);
                            let u = ((x as f32 + rng.f32()) / w as f32) * 2.0 - 1.0;
                            let v = 1.0 - ((y as f32 + rng.f32()) / h as f32) * 2.0;

                            let (mut orig, mut dir) = if cam.orthographic {
                                (eye + right * (u * half_w) + up * (v * half_h), forward)
                            } else {
                                let d = (forward + right * (u * half_w) + up * (v * half_h)).normalize();
                                (eye, d)
                            };
                            if lens_radius > 0.0 {
                                let (dx, dy) = sample_disk(&mut rng);
                                let focus_pt = orig + dir * (focus_dist / dir.dot(forward).max(0.1));
                                orig += right * (dx * lens_radius) + up * (dy * lens_radius);
                                dir = (focus_pt - orig).normalize();
                            }

                            let (rad, hit_alpha, primary_aov) = trace_ray(
                                trace_ref,
                                scene_ref,
                                cdf_ref,
                                orig,
                                dir,
                                opts.max_bounces,
                                opts.background,
                                &mut rng,
                                &mut local_rays,
                            );
                            // Firefly clamping preserves specular highlights while stopping single-sample spikes
                            let peak = rad.x.max(rad.y).max(rad.z);
                            let clamped = if peak > 18.0 { rad * (18.0 / peak) } else { rad };
                            accum += clamped;
                            alpha_accum += hit_alpha;
                            if let Some(aov) = primary_aov {
                                g_albedo += aov.albedo;
                                g_normal += aov.normal;
                                g_depth += aov.depth;
                                g_hits += 1;
                            }
                        }
                        let inv_s = 1.0 / opts.samples as f32;
                        let rgb = accum * inv_s;
                        let out_idx = ly * w + x;
                        hdr_chunk[out_idx] = [rgb.x, rgb.y, rgb.z, (alpha_accum * inv_s).clamp(0.0, 1.0)];
                        if g_hits > 0 {
                            let inv_h = 1.0 / g_hits as f32;
                            guide_chunk[out_idx] = GuideAov {
                                albedo: g_albedo * inv_h,
                                normal: g_normal.try_normalize().unwrap_or(Vec3::Y),
                                depth: g_depth * inv_h,
                            };
                        }
                    }
                }
                rays_ref.fetch_add(local_rays, Ordering::Relaxed);
            });
        }
    });

    if cancelled.load(Ordering::Acquire) || cancel.is_some_and(|c| c.load(Ordering::Acquire)) {
        bail!("离线路径追踪已取消");
    }
    let trace_ms = t_trace.elapsed().as_secs_f64() * 1000.0;

    let t_denoise = Instant::now();
    if opts.denoise {
        linear_hdr = atrous_denoise(&linear_hdr, &guides, w, h);
    }
    let denoise_ms = if opts.denoise {
        t_denoise.elapsed().as_secs_f64() * 1000.0
    } else {
        0.0
    };

    let display_rgba = tonemap_linear_to_rgba8(&linear_hdr, eval_scene.exposure_ev, eval_scene.tone_mapping);

    Ok(PathTraceOutput {
        width: opts.width,
        height: opts.height,
        samples: opts.samples,
        max_bounces: opts.max_bounces,
        seed: opts.seed,
        denoised: opts.denoise,
        triangles: trace_scene.tris.len(),
        rays_traced: rays_traced.load(Ordering::Relaxed),
        linear_hdr,
        display_rgba,
        bvh_build_ms,
        trace_ms,
        denoise_ms,
        total_ms: t_total.elapsed().as_secs_f64() * 1000.0,
    })
}

#[allow(clippy::too_many_arguments)]
fn trace_ray(
    ts: &TraceScene,
    scene: &Scene3D,
    env_cdf: Option<&crate::lighting::EnvCdf>,
    mut orig: Vec3,
    mut dir: Vec3,
    max_bounces: u32,
    background: ExportBackground,
    rng: &mut Rng,
    rays: &mut u64,
) -> (Vec3, f32, Option<GuideAov>) {
    let mut throughput = Vec3::ONE;
    let mut radiance = Vec3::ZERO;
    let mut primary_aov = None;
    let mut hit_alpha = 0.0f32;
    let mut prev_bsdf_pdf = 0.0f32;
    let mut prev_specular = false;

    for bounce in 0..=max_bounces {
        *rays += 1;
        let Some(hit) = ts.intersect(orig, dir, 1e-4, 1e4) else {
            if bounce == 0 {
                if background == ExportBackground::Transparent {
                    return (Vec3::ZERO, 0.0, None);
                }
                hit_alpha = 1.0;
                radiance += throughput * eval_sky(scene, dir, true);
            } else {
                let mut mis = 1.0f32;
                if !prev_specular
                    && prev_bsdf_pdf > 0.0
                    && let (Some(env), Some(cdf)) = (&scene.environment, env_cdf)
                {
                    let pdf_env = env.pdf_direction(cdf, dir, scene.environment_yaw);
                    let a = prev_bsdf_pdf * prev_bsdf_pdf;
                    mis = a / (a + pdf_env * pdf_env).max(1e-8);
                }
                radiance += throughput * eval_sky(scene, dir, false) * mis;
            }
            break;
        };

        let mat = &ts.materials[hit.mat_idx as usize];
        let (albedo, metallic, roughness, sheen, emissive, ao) =
            ts.eval_surface_maps(mat, hit.uv, hit.pos);
        if bounce == 0 {
            hit_alpha = if background == ExportBackground::Sky {
                1.0
            } else if mat.transmission > 0.01 {
                let f0 = ((mat.ior - 1.0) / (mat.ior + 1.0)).powi(2);
                let ndv = hit.normal.dot(-dir).clamp(0.0, 1.0);
                let fr = f0 + (1.0 - f0) * (1.0 - ndv).powi(5);
                (1.0 - mat.transmission).max(fr * 0.85 + 0.18).clamp(0.12, 1.0)
            } else {
                mat.base_color[3].clamp(0.0, 1.0)
            };
            primary_aov = Some(GuideAov {
                albedo: albedo + emissive,
                normal: hit.normal,
                depth: hit.t,
            });
        } else if background == ExportBackground::Transparent && mat.transmission < 0.01 {
            hit_alpha = hit_alpha.max(mat.base_color[3].clamp(0.0, 1.0));
        }

        // Emissive contribution (modulated by emissive_tex when present)
        if emissive.length_squared() > 0.0 {
            radiance += throughput * emissive;
        }

        let n = hit.normal;
        let v = -dir;
        let ndv = n.dot(v).max(1e-4);

        // Next-Event Estimation (direct lights + softbox + HDRI MIS) on non-mirror surfaces
        if mat.transmission < 0.85 || roughness > 0.12 {
            let direct = eval_direct_lights(ts, scene, env_cdf, hit.pos, n, hit.geom_n, v, albedo, mat, metallic, roughness, sheen, rng, rays);
            radiance += throughput * direct;
        }

        if bounce == max_bounces {
            break;
        }

        // Russian roulette after bounce 2
        if bounce >= 2 {
            let p_survive = throughput.max_element().clamp(0.12, 0.95);
            if rng.f32() > p_survive {
                break;
            }
            throughput /= p_survive;
        }

        // Physical BSDF sampling: Glass dielectric transmission/refraction vs Metal/Diffuse
        if mat.transmission > 0.01 && rng.f32() < mat.transmission {
            let ior = mat.ior.clamp(1.0, 2.5);
            let eta = if hit.front_face { 1.0 / ior } else { ior };
            let f0 = ((ior - 1.0) / (ior + 1.0)).powi(2);
            let fresnel = f0 + (1.0 - f0) * (1.0 - ndv).powi(5);
            let cos_i = ndv.min(1.0);
            let sin2_t = eta * eta * (1.0 - cos_i * cos_i);
            let cannot_refract = sin2_t > 1.0;

            let micro_n = sample_ggx_normal(n, roughness * 0.5, rng);
            prev_specular = true;
            prev_bsdf_pdf = 0.0;
            if cannot_refract || rng.f32() < fresnel {
                let refl = reflect_vec(dir, micro_n);
                orig = hit.pos + hit.geom_n * 3e-4;
                dir = refl.normalize();
            } else {
                let refr = refract_vec(dir, micro_n, eta).unwrap_or_else(|| reflect_vec(dir, micro_n));
                orig = hit.pos - hit.geom_n * 3e-4;
                dir = refr.normalize();
                // Subtle Beer-Lambert tint on transmission
                throughput *= Vec3::ONE.lerp(albedo, 0.25);
            }
            continue;
        }

        let f0 = Vec3::splat(((mat.ior.clamp(1.0, 2.5) - 1.0) / (mat.ior.clamp(1.0, 2.5) + 1.0)).powi(2))
            .lerp(albedo, metallic);
        let fresnel = f0 + (Vec3::ONE - f0) * (1.0 - ndv).powi(5);
        let spec_w = fresnel.max_element() * (1.0 - roughness * 0.55);
        let diff_w = (1.0 - metallic) * albedo.max_element().max(0.05);
        let spec_prob = (spec_w / (spec_w + diff_w).max(1e-4))
            .clamp(0.08, 0.85)
            .max(metallic * 0.9);

        if rng.f32() < spec_prob {
            let h = sample_ggx_normal(n, roughness, rng);
            let next_dir = reflect_vec(dir, h);
            if next_dir.dot(hit.geom_n) <= 0.0 {
                break;
            }
            let ndh = n.dot(h).max(0.0);
            let hdv = h.dot(v).max(1e-4);
            let a = roughness * roughness;
            let a2 = a * a;
            let denom = ndh * ndh * (a2 - 1.0) + 1.0;
            let ndf = a2 / (PI * denom * denom).max(1e-5);
            prev_bsdf_pdf = (spec_prob * ndf * ndh / (4.0 * hdv)).max(1e-4);
            prev_specular = roughness < 0.06;
            throughput *= (fresnel * (1.0 + 0.45 * (ao - 1.0))) / spec_prob;
            orig = hit.pos + hit.geom_n * 3e-4;
            dir = next_dir.normalize();
        } else {
            let next_dir = sample_cosine_hemisphere(n, rng);
            let kd = (Vec3::ONE - fresnel) * (1.0 - metallic);
            let sheen_boost = if sheen > 0.01 {
                let s_f = (1.0 - ndv).powi(4) * sheen * 0.10 * (1.0 - metallic);
                albedo.lerp(srgb_to_linear_vec(Vec3::from_array(mat.sheen_tint)), 0.5) * s_f
            } else {
                Vec3::ZERO
            };
            prev_bsdf_pdf = ((1.0 - spec_prob) * next_dir.dot(n).max(0.0) / PI).max(1e-4);
            prev_specular = false;
            throughput *= ((kd * albedo + sheen_boost) * ao) / (1.0 - spec_prob).max(0.15);
            orig = hit.pos + hit.geom_n * 3e-4;
            dir = next_dir;
        }
    }

    (radiance, hit_alpha, primary_aov)
}

#[allow(clippy::too_many_arguments)]
fn eval_direct_lights(
    ts: &TraceScene,
    scene: &Scene3D,
    env_cdf: Option<&crate::lighting::EnvCdf>,
    pos: Vec3,
    n: Vec3,
    geom_n: Vec3,
    v: Vec3,
    albedo: Vec3,
    mat: &PbrMaterial,
    metallic: f32,
    roughness: f32,
    sheen: f32,
    rng: &mut Rng,
    rays: &mut u64,
) -> Vec3 {
    let mut out = Vec3::ZERO;
    let ndv = n.dot(v).max(1e-4);
    let f0 = Vec3::splat(((mat.ior.clamp(1.0, 2.5) - 1.0) / (mat.ior.clamp(1.0, 2.5) + 1.0)).powi(2))
        .lerp(albedo, metallic);

    let sun_half_rad = (scene.sun_diameter_deg.clamp(0.0, 12.0).to_radians() * 0.5).tan();
    for (idx, light) in scene.lights.iter().take(8).enumerate() {
        if light.intensity <= 0.0 {
            continue;
        }
        let (l_dir, dist, atten) = match light.kind {
            LightKind::Directional => {
                let Some(base_d) = Vec3::from_array(light.position_or_dir).try_normalize() else {
                    continue;
                };
                let d = if idx == 0 && sun_half_rad > 1e-4 {
                    let (dx, dy) = sample_disk(rng);
                    let (t, b) = ortho_basis(base_d);
                    (base_d + (t * dx + b * dy) * sun_half_rad).normalize()
                } else {
                    base_d
                };
                (d, 1e4_f32, 1.0_f32)
            }
            LightKind::Point => {
                let to_l = Vec3::from_array(light.position_or_dir) - pos;
                let d_len = to_l.length().max(0.05);
                (to_l / d_len, d_len, 1.0 / (1.0 + 0.35 * d_len * d_len))
            }
        };
        let ndl = n.dot(l_dir);
        if ndl <= 0.0 {
            continue;
        }
        let vis = if light.cast_shadows {
            *rays += 1;
            ts.shadow_transmittance(pos + geom_n * 3e-4, l_dir, dist - 2e-3)
        } else {
            1.0
        };
        if vis <= 0.0 {
            continue;
        }
        let li = Vec3::from_array(light.color) * light.intensity * atten * vis;
        out += eval_brdf(n, v, l_dir, ndv, ndl, albedo, f0, metallic, roughness, mat.transmission, sheen, mat.sheen_tint) * li * ndl;
    }

    // Rectangular area softbox light
    if let Some(rect) = scene.rect_light
        && rect.radiance > 0.0
    {
        let center = Vec3::from_array(rect.position);
        let target = Vec3::from_array(rect.target);
        let p_norm = (target - center).try_normalize().unwrap_or(-Vec3::Y);
        let (pt, pb) = ortho_basis(p_norm);
        let sx = (rng.f32() - 0.5) * rect.size[0];
        let sy = (rng.f32() - 0.5) * rect.size[1];
        let sample_pt = center + pt * sx + pb * sy;
        let to_l = sample_pt - pos;
        let dist = to_l.length().max(0.05);
        let l_dir = to_l / dist;
        let ndl = n.dot(l_dir);
        let facing = p_norm.dot(-l_dir);
        if ndl > 0.0 && facing > 0.0 {
            let vis = if rect.shadows {
                *rays += 1;
                ts.shadow_transmittance(pos + geom_n * 3e-4, l_dir, dist - 2e-3)
            } else {
                1.0
            };
            if vis > 0.0 {
                let area = rect.size[0] * rect.size[1];
                let atten = facing * area / (dist * dist).max(0.01);
                let li = Vec3::from_array(rect.color) * rect.radiance * atten * vis;
                out += eval_brdf(n, v, l_dir, ndv, ndl, albedo, f0, metallic, roughness, mat.transmission, sheen, mat.sheen_tint) * li * ndl;
            }
        }
    }
    // HDRI Environment Next-Event Estimation with Power Heuristic MIS
    if let (Some(env), Some(cdf)) = (&scene.environment, env_cdf)
        && scene.ambient_intensity > 0.001
    {
        let u1 = rng.f32();
        let u2 = rng.f32();
        let (l_dir, env_rad, pdf_env) = env.sample_importance(cdf, u1, u2, scene.environment_yaw);
        let ndl = n.dot(l_dir);
        if ndl > 0.0 && pdf_env > 1e-5 {
            *rays += 1;
            let vis = ts.shadow_transmittance(pos + geom_n * 3e-4, l_dir, 1e4);
            if vis > 0.0 {
                let h = (v + l_dir).normalize_or_zero();
                let ndh = n.dot(h).max(0.0);
                let hdv = h.dot(v).max(1e-4);
                let a = roughness * roughness;
                let a2 = a * a;
                let denom = ndh * ndh * (a2 - 1.0) + 1.0;
                let ndf = a2 / (PI * denom * denom).max(1e-5);
                let spec_w = f0.max_element() * (1.0 - roughness * 0.55);
                let diff_w = (1.0 - metallic) * albedo.max_element().max(0.05);
                let spec_prob = (spec_w / (spec_w + diff_w).max(1e-4)).clamp(0.08, 0.85).max(metallic * 0.9);
                let pdf_bsdf = spec_prob * ndf * ndh / (4.0 * hdv) + (1.0 - spec_prob) * ndl / PI;
                let pe2 = pdf_env * pdf_env;
                let mis = pe2 / (pe2 + pdf_bsdf * pdf_bsdf).max(1e-8);
                let li = env_rad * scene.ambient_intensity * vis;
                let contrib = eval_brdf(n, v, l_dir, ndv, ndl, albedo, f0, metallic, roughness, mat.transmission, sheen, mat.sheen_tint) * li * ndl * (mis / pdf_env);
                let peak = contrib.max_element();
                out += if peak > 12.0 { contrib * (12.0 / peak) } else { contrib };
            }
        }
    }

    out
}

#[allow(clippy::too_many_arguments)]
fn eval_brdf(
    n: Vec3,
    v: Vec3,
    l: Vec3,
    ndv: f32,
    ndl: f32,
    albedo: Vec3,
    f0: Vec3,
    metallic: f32,
    roughness: f32,
    transmission: f32,
    sheen: f32,
    sheen_tint: [f32; 3],
) -> Vec3 {
    let h = (v + l).normalize_or_zero();
    let ndh = n.dot(h).max(0.0);
    let hdv = h.dot(v).max(0.0);
    let a = roughness * roughness;
    let a2 = a * a;
    let denom = ndh * ndh * (a2 - 1.0) + 1.0;
    let ndf = a2 / (PI * denom * denom).max(1e-5);
    let r = roughness + 1.0;
    let k = (r * r) * 0.125;
    let g = (ndv / (ndv * (1.0 - k) + k)) * (ndl / (ndl * (1.0 - k) + k));
    let fresnel = f0 + (Vec3::ONE - f0) * (1.0 - hdv).powi(5);
    let spec = (ndf * g * fresnel) / (4.0 * ndv * ndl).max(1e-3);
    let kd = (Vec3::ONE - fresnel) * (1.0 - metallic) * (1.0 - transmission);
    let mut brdf = kd * albedo / PI + spec;
    if sheen > 0.01 {
        let inv_r = 1.0 / (roughness * roughness).max(0.08);
        let sin2h = (1.0 - ndh * ndh).max(0.008);
        let charlie = (2.0 + inv_r) * sin2h.powf(inv_r * 0.5) / TAU;
        brdf += srgb_to_linear_vec(Vec3::from_array(sheen_tint)) * charlie * sheen * 0.18;
    }
    brdf
}

fn eval_sky(scene: &Scene3D, dir: Vec3, primary: bool) -> Vec3 {
    if let Some(env) = &scene.environment {
        let rad = env.sample_linear(dir, scene.environment_yaw);
        let scale = if primary {
            if scene.ambient_intensity <= 0.001 {
                0.0
            } else {
                scene.ambient_intensity.max(0.85)
            }
        } else {
            scene.ambient_intensity.max(0.0)
        };
        return rad * scale;
    }
    let top = srgb_to_linear_vec(Vec3::from_array(scene.sky_top));
    let hor = srgb_to_linear_vec(Vec3::from_array(scene.sky_horizon));
    let t = dir.y.clamp(0.0, 1.0).powf(0.75);
    let base = hor.lerp(top, t);
    if primary {
        base
    } else {
        base * (0.65 + scene.ambient_intensity.max(0.0) * 1.4)
    }
}

fn ortho_basis(n: Vec3) -> (Vec3, Vec3) {
    let up = if n.y.abs() > 0.92 { Vec3::X } else { Vec3::Y };
    let t = up.cross(n).normalize();
    let b = n.cross(t).normalize();
    (t, b)
}

fn sample_disk(rng: &mut Rng) -> (f32, f32) {
    let r = rng.f32().sqrt();
    let theta = rng.f32() * TAU;
    (r * theta.cos(), r * theta.sin())
}

fn sample_cosine_hemisphere(n: Vec3, rng: &mut Rng) -> Vec3 {
    let (dx, dy) = sample_disk(rng);
    let z = (1.0 - dx * dx - dy * dy).max(0.0).sqrt();
    let (t, b) = ortho_basis(n);
    (t * dx + b * dy + n * z).normalize()
}

fn sample_ggx_normal(n: Vec3, roughness: f32, rng: &mut Rng) -> Vec3 {
    let a = (roughness * roughness).max(0.002);
    let u1 = rng.f32().clamp(1e-5, 0.99999);
    let u2 = rng.f32();
    let phi = TAU * u2;
    let cos_theta = ((1.0 - u1) / (1.0 + (a * a - 1.0) * u1)).sqrt();
    let sin_theta = (1.0 - cos_theta * cos_theta).max(0.0).sqrt();
    let (t, b) = ortho_basis(n);
    (t * (sin_theta * phi.cos()) + b * (sin_theta * phi.sin()) + n * cos_theta).normalize()
}

#[inline]
fn reflect_vec(i: Vec3, n: Vec3) -> Vec3 {
    i - 2.0 * i.dot(n) * n
}

#[inline]
fn refract_vec(i: Vec3, n: Vec3, eta: f32) -> Option<Vec3> {
    let cos_i = (-i).dot(n).clamp(-1.0, 1.0);
    let k = 1.0 - eta * eta * (1.0 - cos_i * cos_i);
    if k < 0.0 {
        None
    } else {
        Some(i * eta + n * (eta * cos_i - k.sqrt()))
    }
}

fn tonemap(c: Vec3, mode: ToneMapping) -> Vec3 {
    let x = c.max(Vec3::ZERO);
    match mode {
        ToneMapping::Aces => ((x * (2.51 * x + Vec3::splat(0.03)))
            / (x * (2.43 * x + Vec3::splat(0.59)) + Vec3::splat(0.14)))
            .clamp(Vec3::ZERO, Vec3::ONE),
        ToneMapping::Agx => {
            let inset = Mat3::from_cols(
                Vec3::new(0.84247906, 0.04232824, 0.04237565),
                Vec3::new(0.07843360, 0.87846864, 0.07843360),
                Vec3::new(0.07922375, 0.07916613, 0.87914297),
            );
            let outset = Mat3::from_cols(
                Vec3::new(1.19687900, -0.05289685, -0.05297164),
                Vec3::new(-0.09802088, 1.15190313, -0.09804345),
                Vec3::new(-0.09902974, -0.09896118, 1.15107367),
            );
            let mut v = (inset * x).max(Vec3::splat(1e-10));
            v = Vec3::new(v.x.log2(), v.y.log2(), v.z.log2());
            v = ((v - Vec3::splat(-12.47393)) / (4.026069 - (-12.47393))).clamp(Vec3::ZERO, Vec3::ONE);
            let x2 = v * v;
            let x4 = x2 * x2;
            v = 15.5 * x4 * x2 - 40.14 * x4 * v + 31.96 * x4 - 6.868 * x2 * v
                + 0.4298 * x2
                + 0.1191 * v
                - Vec3::splat(0.00232);
            v = (outset * v).clamp(Vec3::ZERO, Vec3::ONE);
            Vec3::new(v.x.powf(2.2), v.y.powf(2.2), v.z.powf(2.2))
        }
        ToneMapping::Neutral => {
            let start = 0.76;
            let x_min = x.x.min(x.y).min(x.z);
            let offset = if x_min < 0.08 { x_min - 6.25 * x_min * x_min } else { 0.04 };
            let mut v = x - Vec3::splat(offset);
            let peak = v.max_element();
            if peak < start {
                return v.clamp(Vec3::ZERO, Vec3::ONE);
            }
            let d = 1.0 - start;
            let new_peak = 1.0 - d * d / (peak + d - start);
            v *= new_peak / peak.max(1e-6);
            let g = 1.0 - 1.0 / (0.15 * (peak - new_peak) + 1.0);
            v.lerp(Vec3::splat(new_peak), g).clamp(Vec3::ZERO, Vec3::ONE)
        }
    }
}

fn linear_to_srgb(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.0031308 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

/// Convert linear HDR RGBA pixels to display-ready sRGB RGBA8 bytes using the exact studio tone mapper.
pub fn tonemap_linear_to_rgba8(
    linear_hdr: &[[f32; 4]],
    exposure_ev: f32,
    tone_mapping: ToneMapping,
) -> Vec<u8> {
    let exposure_mul = 2.0_f32.powf(exposure_ev.clamp(-6.0, 6.0));
    let mut display_rgba = Vec::with_capacity(linear_hdr.len() * 4);
    for px in linear_hdr {
        let lin = Vec3::new(px[0], px[1], px[2]) * exposure_mul;
        let mapped = tonemap(lin, tone_mapping);
        display_rgba.push((linear_to_srgb(mapped.x) * 255.0).round().clamp(0.0, 255.0) as u8);
        display_rgba.push((linear_to_srgb(mapped.y) * 255.0).round().clamp(0.0, 255.0) as u8);
        display_rgba.push((linear_to_srgb(mapped.z) * 255.0).round().clamp(0.0, 255.0) as u8);
        display_rgba.push((px[3] * 255.0).round().clamp(0.0, 255.0) as u8);
    }
    display_rgba
}

pub fn write_exr(path: &Path, width: u32, height: u32, linear_hdr: &[[f32; 4]]) -> Result<()> {
    ensure!(linear_hdr.len() == (width as usize) * (height as usize), "EXR 像素尺寸不匹配");
    let mut flat = Vec::with_capacity(linear_hdr.len() * 4);
    for px in linear_hdr {
        flat.extend_from_slice(px);
    }
    let img = image::Rgba32FImage::from_raw(width, height, flat)
        .context("构建 EXR 浮点图像失败")?;
    img.save_with_format(path, image::ImageFormat::OpenExr)
        .with_context(|| format!("写入 OpenEXR 失败：{}", path.display()))?;
    Ok(())
}

pub fn write_png(path: &Path, width: u32, height: u32, display_rgba: &[u8]) -> Result<()> {
    image::save_buffer_with_format(
        path,
        display_rgba,
        width,
        height,
        image::ColorType::Rgba8,
        image::ImageFormat::Png,
    )
    .with_context(|| format!("写入 PNG 失败：{}", path.display()))?;
    Ok(())
}

impl PathTraceOutput {
    pub fn encode_png(&self) -> Result<Vec<u8>> {
        use image::ImageEncoder;
        let mut png = Vec::new();
        image::codecs::png::PngEncoder::new(&mut png).write_image(
            &self.display_rgba,
            self.width,
            self.height,
            image::ExtendedColorType::Rgba8,
        )?;
        Ok(png)
    }

    pub fn write_png(&self, path: &Path) -> Result<()> {
        write_png(path, self.width, self.height, &self.display_rgba)
    }

    pub fn write_exr(&self, path: &Path) -> Result<()> {
        write_exr(path, self.width, self.height, &self.linear_hdr)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{LightingPreset, Transform3D, mesh::{box_mesh, sphere_mesh}};

    #[test]
    fn pathtracer_fixed_seed_reproducible_denoises_glass_transparent_exr_and_cancels() {
        let mut s = Scene3D::new("pt_ref");
        s.apply_lighting_preset(LightingPreset::Studio);
        s.tone_mapping = ToneMapping::Agx;
        s.camera.target = [0.0, 0.2, 0.0];
        s.camera.yaw_deg = 20.0;
        s.camera.pitch_deg = 16.0;
        s.camera.distance = 2.0;

        s.add_node(
            "台面",
            "",
            Transform3D::from_pos(0.0, -0.02, 0.0),
            PbrMaterial::solid(0.75, 0.62, 0.45, 0.0, 0.45).with_tex(crate::ProceduralTex::WoodOak, 1.0),
            box_mesh(1.6, 0.04, 1.2),
        );
        let mut glass = PbrMaterial::solid(0.95, 0.99, 1.0, 0.0, 0.06);
        glass.transmission = 0.92;
        glass.ior = 1.5;
        s.add_node("玻璃球", "", Transform3D::from_pos(0.22, 0.22, 0.0), glass, sphere_mesh(0.22, 20, 12));
        s.add_node(
            "金属球",
            "",
            Transform3D::from_pos(-0.26, 0.22, 0.0),
            PbrMaterial::solid(0.85, 0.87, 0.90, 0.95, 0.20),
            sphere_mesh(0.22, 20, 12),
        );

        let opts = PathTraceOptions {
            width: 128,
            height: 72,
            samples: 8,
            max_bounces: 4,
            seed: 1337,
            denoise: true,
            background: ExportBackground::Transparent,
        };
        let a = render_pathtrace(&s, opts, None).unwrap();
        let b = render_pathtrace(&s, opts, None).unwrap();
        // Fixed seed must be bit-for-bit reproducible even across multi-threaded execution!
        assert_eq!(a.display_rgba, b.display_rgba);
        assert_eq!(a.linear_hdr, b.linear_hdr);
        assert!(a.rays_traced > 0);
        // Transparent background leaves sky corner alpha = 0
        assert_eq!(a.display_rgba[3], 0);
        // Raw vs denoised must differ (denoiser actually ran!)
        let raw = render_pathtrace(&s, PathTraceOptions { denoise: false, ..opts }, None).unwrap();
        assert_ne!(a.linear_hdr, raw.linear_hdr);

        // OpenEXR roundtrip verification
        let tmp = std::env::temp_dir().join("qa_3d_pathtracer_test.exr");
        write_exr(&tmp, a.width, a.height, &a.linear_hdr).unwrap();
        let reloaded = image::open(&tmp).unwrap().to_rgba32f();
        assert_eq!(reloaded.dimensions(), (128, 72));
        let _ = std::fs::remove_file(&tmp);

        // Cooperative cancellation aborts immediately
        let cancel = AtomicBool::new(true);
        let err = render_pathtrace(&s, opts, Some(&cancel)).unwrap_err();
        assert!(err.to_string().contains("已取消"), "{err}");
    }
}
