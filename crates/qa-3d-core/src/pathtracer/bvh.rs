//! World-space triangle BVH for offline path tracing built from the exact evaluated Scene3D.

use crate::{PbrMaterial, ProceduralTex, Scene3D, scene::TextureImage};
use glam::{Vec2, Vec3};

#[derive(Clone, Copy)]
pub struct Tri {
    pub v0: Vec3,
    pub e1: Vec3,
    pub e2: Vec3,
    pub n0: Vec3,
    pub n1: Vec3,
    pub n2: Vec3,
    pub geom_n: Vec3,
    pub uv0: Vec2,
    pub uv1: Vec2,
    pub uv2: Vec2,
    pub mat_idx: u32,
    pub centroid: Vec3,
    pub min: Vec3,
    pub max: Vec3,
}

#[derive(Clone, Copy)]
pub struct BvhNode {
    pub min: Vec3,
    pub max: Vec3,
    /// When `count > 0`, `first` is start index in `tri_indices`. Otherwise `first` is left child (`first + 1` is right).
    pub first: u32,
    pub count: u32,
}

#[derive(Clone, Copy)]
pub(super) struct Hit {
    pub t: f32,
    pub pos: Vec3,
    pub normal: Vec3,
    pub geom_n: Vec3,
    pub uv: Vec2,
    pub mat_idx: u32,
    pub front_face: bool,
}

pub struct TraceScene {
    pub tris: Vec<Tri>,
    pub tri_indices: Vec<u32>,
    pub nodes: Vec<BvhNode>,
    pub materials: Vec<PbrMaterial>,
    pub cast_shadows: Vec<bool>,
    pub textures: Vec<TextureImage>,
}

impl TraceScene {
    pub fn build(scene: &Scene3D) -> Self {
        let mut tris = Vec::new();
        let mut materials = Vec::new();
        let mut cast_shadows = Vec::new();
        for row in scene.tree_rows() {
            let n = row.node;
            if !row.visible || n.is_group || n.mesh.indices.is_empty() {
                continue;
            }
            let mat_idx = materials.len() as u32;
            materials.push(n.material);
            cast_shadows.push(n.cast_shadow);
            let m = n.transform.matrix();
            let nm = m.inverse().transpose();
            for tri in n.mesh.indices.chunks_exact(3) {
                let [i0, i1, i2] = [tri[0] as usize, tri[1] as usize, tri[2] as usize];
                if i0 >= n.mesh.vertices.len()
                    || i1 >= n.mesh.vertices.len()
                    || i2 >= n.mesh.vertices.len()
                {
                    continue;
                }
                let a = n.mesh.vertices[i0];
                let b = n.mesh.vertices[i1];
                let c = n.mesh.vertices[i2];
                let v0 = m.transform_point3(Vec3::from_array(a.pos));
                let v1 = m.transform_point3(Vec3::from_array(b.pos));
                let v2 = m.transform_point3(Vec3::from_array(c.pos));
                let e1 = v1 - v0;
                let e2 = v2 - v0;
                let cross = e1.cross(e2);
                if cross.length_squared() < 1e-14 {
                    continue;
                }
                let geom_n = cross.normalize();
                let xform_n = |raw: [f32; 3]| {
                    let vn = nm.transform_vector3(Vec3::from_array(raw));
                    vn.try_normalize().unwrap_or(geom_n)
                };
                let min = v0.min(v1).min(v2);
                let max = v0.max(v1).max(v2);
                tris.push(Tri {
                    v0,
                    e1,
                    e2,
                    n0: xform_n(a.normal),
                    n1: xform_n(b.normal),
                    n2: xform_n(c.normal),
                    geom_n,
                    uv0: Vec2::from_array(a.uv),
                    uv1: Vec2::from_array(b.uv),
                    uv2: Vec2::from_array(c.uv),
                    mat_idx,
                    centroid: (v0 + v1 + v2) * (1.0 / 3.0),
                    min,
                    max,
                });
            }
        }
        let mut tri_indices: Vec<u32> = (0..tris.len() as u32).collect();
        let mut nodes = Vec::with_capacity(tris.len().max(1) * 2);
        if !tris.is_empty() {
            nodes.push(BvhNode {
                min: Vec3::ZERO,
                max: Vec3::ZERO,
                first: 0,
                count: tris.len() as u32,
            });
            build_node(0, &tris, &mut tri_indices, &mut nodes);
        }
        Self {
            tris,
            tri_indices,
            nodes,
            materials,
            cast_shadows,
            textures: scene.textures.clone(),
        }
    }

    /// Return triangles reordered directly by `tri_indices` so GPU BVH leaves can index `0..count` contiguously.
    pub fn ordered_tris(&self) -> Vec<Tri> {
        self.tri_indices
            .iter()
            .map(|&idx| self.tris[idx as usize])
            .collect()
    }

    pub(super) fn intersect(&self, orig: Vec3, dir: Vec3, t_min: f32, mut t_max: f32) -> Option<Hit> {
        if self.nodes.is_empty() {
            return None;
        }
        let inv_dir = Vec3::new(
            if dir.x.abs() > 1e-12 { 1.0 / dir.x } else { f32::copysign(1e12, dir.x) },
            if dir.y.abs() > 1e-12 { 1.0 / dir.y } else { f32::copysign(1e12, dir.y) },
            if dir.z.abs() > 1e-12 { 1.0 / dir.z } else { f32::copysign(1e12, dir.z) },
        );
        let mut stack = [0u32; 64];
        let mut sp = 0usize;
        let mut cur = 0u32;
        let mut best: Option<(u32, f32, f32, f32)> = None;
        loop {
            let node = self.nodes[cur as usize];
            if node.count > 0 {
                let start = node.first as usize;
                let end = start + node.count as usize;
                for &ti in &self.tri_indices[start..end] {
                    let tr = &self.tris[ti as usize];
                    if let Some((t, u, v)) = hit_tri(tr, orig, dir, t_min, t_max) {
                        t_max = t;
                        best = Some((ti, t, u, v));
                    }
                }
                if sp == 0 {
                    break;
                }
                sp -= 1;
                cur = stack[sp];
            } else {
                let left = node.first;
                let right = left + 1;
                let dl = hit_aabb(self.nodes[left as usize].min, self.nodes[left as usize].max, orig, inv_dir, t_min, t_max);
                let dr = hit_aabb(self.nodes[right as usize].min, self.nodes[right as usize].max, orig, inv_dir, t_min, t_max);
                match (dl, dr) {
                    (Some(tl), Some(tr)) => {
                        let (near, far) = if tl <= tr { (left, right) } else { (right, left) };
                        if sp < stack.len() {
                            stack[sp] = far;
                            sp += 1;
                        }
                        cur = near;
                    }
                    (Some(_), None) => cur = left,
                    (None, Some(_)) => cur = right,
                    (None, None) => {
                        if sp == 0 {
                            break;
                        }
                        sp -= 1;
                        cur = stack[sp];
                    }
                }
            }
        }
        let (ti, t, u, v) = best?;
        let tr = &self.tris[ti as usize];
        let w = 1.0 - u - v;
        let interp_n = (tr.n0 * w + tr.n1 * u + tr.n2 * v).try_normalize().unwrap_or(tr.geom_n);
        let front_face = tr.geom_n.dot(dir) < 0.0;
        let geom_n = if front_face { tr.geom_n } else { -tr.geom_n };
        let normal = if interp_n.dot(geom_n) >= 0.0 { interp_n } else { -interp_n };
        Some(Hit {
            t,
            pos: orig + dir * t,
            normal,
            geom_n,
            uv: tr.uv0 * w + tr.uv1 * u + tr.uv2 * v,
            mat_idx: tr.mat_idx,
            front_face,
        })
    }

    /// Shadow transmittance in [0, 1] (transmissive glass attenuates shadows gently instead of solid black).
    pub fn shadow_transmittance(&self, mut orig: Vec3, dir: Vec3, t_max: f32) -> f32 {
        let mut trans = 1.0f32;
        let mut remaining = t_max;
        for _ in 0..4 {
            let Some(hit) = self.intersect(orig, dir, 1e-4, remaining) else {
                return trans;
            };
            let mat = &self.materials[hit.mat_idx as usize];
            if !self.cast_shadows[hit.mat_idx as usize] {
                remaining -= hit.t + 2e-4;
                if remaining <= 1e-4 {
                    return trans;
                }
                orig = hit.pos + dir * 2e-4;
                continue;
            }
            if mat.transmission <= 0.05 {
                return 0.0;
            }
            trans *= mat.transmission * 0.88;
            if trans < 0.02 {
                return 0.0;
            }
            remaining -= hit.t + 2e-4;
            if remaining <= 1e-4 {
                return trans;
            }
            orig = hit.pos + dir * 2e-4;
        }
        trans
    }

    pub fn eval_surface(&self, mat: &PbrMaterial, uv_in: Vec2, world_pos: Vec3) -> (Vec3, f32, f32) {
        let (sn, cs) = mat.uv_rotation_deg.to_radians().sin_cos();
        let c = uv_in - Vec2::splat(0.5);
        let rot = Vec2::new(c.x * cs - c.y * sn, c.x * sn + c.y * cs) + Vec2::splat(0.5);
        let uv = rot * mat.uv_scale + Vec2::from_array(mat.uv_offset);

        let mut base = Vec3::new(mat.base_color[0], mat.base_color[1], mat.base_color[2]);
        let mut rough = mat.roughness;
        let mut sheen = mat.sheen;

        match mat.tex {
            ProceduralTex::WoodOak => {
                let p = Vec2::new(world_pos.x * 2.3, world_pos.z * 13.0);
                let warp = fbm2(Vec2::new(p.x * 1.35, p.y * 0.34)) * 2.15;
                let rings = 0.5 + 0.5 * (p.y * 2.85 + warp * 4.3).sin();
                let pores = noise2(Vec2::new(world_pos.x * 22.0, world_pos.z * 64.0));
                let plank_pos = (world_pos.z + 2.0) * 7.5;
                let plank = plank_pos.floor();
                let seam_dist = (plank_pos + 0.5).fract() - 0.5;
                let seam = if seam_dist.abs() < 0.03 { 0.91 } else { 1.0 };
                let tint = (hash21(Vec2::new(plank, 3.1)) - 0.5) * 0.06;
                let grain = (0.85 + 0.23 * (rings * 0.72 + pores * 0.28) + tint) * seam;
                base = (base * grain).clamp(Vec3::ZERO, Vec3::ONE);
                rough = (rough + (0.08 - 0.14 * rings)).clamp(0.06, 0.98);
            }
            ProceduralTex::Checkerboard => {
                let cx = (uv.x.floor() as i32) & 1;
                let cy = (uv.y.floor() as i32) & 1;
                let mult = if (cx ^ cy) == 0 { 1.04 } else { 0.72 };
                base = (base * mult).clamp(Vec3::ZERO, Vec3::ONE);
            }
            ProceduralTex::MeshFabric => {
                let cell = uv.fract();
                let d = (cell - Vec2::splat(0.5)).length();
                let hole = smoothstep(0.18, 0.42, d);
                let weave = ((uv.x * std::f32::consts::TAU).sin()
                    * (uv.y * std::f32::consts::TAU).sin())
                    * 0.5
                    + 0.5;
                let shade = 0.80 + 0.28 * (hole * 0.7 + weave * 0.3);
                base = (base * shade).clamp(Vec3::ZERO, Vec3::ONE);
                sheen = sheen.max(0.28);
            }
            ProceduralTex::BrushedMetal => {
                let brush = noise2(Vec2::new(uv.x * 12.0, uv.y * 2.0));
                base = (base * (0.96 + 0.08 * brush)).clamp(Vec3::ZERO, Vec3::ONE);
                rough = (rough + (brush - 0.5) * 0.05).clamp(0.06, 0.98);
            }
            ProceduralTex::Terracotta => {
                let bands = 0.5 + 0.5 * (world_pos.y * 420.0).sin();
                let speck = noise2(uv * 28.0);
                base = (base * (0.88 + 0.14 * bands + 0.08 * (speck - 0.5))).clamp(Vec3::ZERO, Vec3::ONE);
            }
            ProceduralTex::ForestWallpaper => {
                let u = uv.x.clamp(0.0, 1.0);
                let v = (1.0 - uv.y).clamp(0.0, 1.0);
                let sky = Vec3::new(0.94, 0.90, 0.72)
                    .lerp(Vec3::new(0.50, 0.70, 0.88), ((v - 0.42) * 2.0).clamp(0.0, 1.0));
                let canopy_n = fbm2(Vec2::new(u * 14.0, v * 10.0));
                let foliage = Vec3::new(0.11, 0.24, 0.08).lerp(Vec3::new(0.40, 0.50, 0.18), canopy_n);
                let mut col = foliage.lerp(
                    sky,
                    smoothstep(0.45, 0.94, v) * (0.35 + 0.65 * noise2(Vec2::new(u * 7.5, v * 5.0))),
                );
                let trail_center = 0.52 + (0.35 - v) * 0.35;
                let on_trail = (-((u - trail_center) * 4.8).powi(2)).exp();
                let ground = Vec3::new(0.18, 0.25, 0.10).lerp(Vec3::new(0.62, 0.46, 0.28), on_trail * 0.88);
                col = ground.lerp(col, smoothstep(0.25, 0.40, v));
                for layer in 0..2 {
                    let freq = if layer == 1 { 14.0 } else { 9.0 };
                    let phase = if layer == 1 { 0.63 } else { 0.19 };
                    let tg = (u * freq + phase).fract();
                    let tid = (u * freq + phase).floor();
                    let tw = (if layer == 1 { 0.055 } else { 0.085 })
                        + hash21(Vec2::new(tid, layer as f32 + 2.0)) * 0.06;
                    let td = (tg - 0.5).abs();
                    let mask = (1.0 - smoothstep(tw - 0.03, tw + 0.03, td)) * smoothstep(0.18, 0.30, v);
                    let tc = Vec3::new(0.22, 0.16, 0.11) * (0.68 + 0.55 * hash21(Vec2::new(tid, 7.0)));
                    col = col.lerp(tc, mask * if layer == 1 { 0.52 } else { 0.84 });
                }
                let sun = (-((Vec2::new(u, v) - Vec2::new(0.52, 0.68)) * Vec2::new(2.2, 2.6)).length()).exp();
                base = (col + Vec3::new(0.42, 0.32, 0.14) * sun).clamp(Vec3::ZERO, Vec3::ONE);
            }
            ProceduralTex::FrostedWindow => {
                let frost = fbm2(Vec2::new(uv.x * 16.0, uv.y * 16.0));
                let grad = Vec3::new(0.84, 0.90, 0.96).lerp(Vec3::new(0.98, 0.99, 1.0), uv.y.clamp(0.0, 1.0));
                base = (grad * (0.94 + 0.08 * frost)).clamp(Vec3::ZERO, Vec3::ONE);
                rough = rough.max(0.32);
            }
            ProceduralTex::Plaster => {
                let p = Vec2::new(world_pos.x + world_pos.z * 0.73, world_pos.y);
                let trowel = fbm2(p * 2.4);
                let fine = noise2(p * 22.0);
                let shade = 0.93 + 0.12 * (trowel * 0.75 + fine * 0.25);
                base = (base * shade).clamp(Vec3::ZERO, Vec3::ONE);
                rough = (rough + (0.5 - trowel) * 0.09).clamp(0.15, 0.98);
            }
            ProceduralTex::Marble => {
                let p = Vec2::new(world_pos.x + world_pos.z * 0.65, world_pos.y * 1.15) * 2.8;
                let warp = fbm2(p * 1.4) * 3.2;
                let vein = ((p.x * 2.1 + warp).sin().abs()).powf(0.32);
                let cloud = fbm2(p * 3.1 + Vec2::new(5.2, 1.7));
                let shade = 0.80 + 0.24 * (vein * 0.68 + cloud * 0.32);
                base = (base * shade).clamp(Vec3::ZERO, Vec3::ONE);
                rough = (rough + (1.0 - vein) * 0.12).clamp(0.06, 0.95);
            }
            ProceduralTex::Leather => {
                let p = uv * 28.0;
                let cell = fbm2(p);
                let pebble = noise2(p * 2.7);
                let shade = 0.90 + 0.18 * (cell * 0.55 + pebble * 0.45);
                base = (base * shade).clamp(Vec3::ZERO, Vec3::ONE);
                rough = (rough + (0.5 - pebble) * 0.14).clamp(0.18, 0.92);
                sheen = sheen.max(0.18);
            }
            ProceduralTex::LinenWeave => {
                let p = uv * 36.0;
                let warp = (p.x * std::f32::consts::TAU).sin() * 0.5 + 0.5;
                let weft = (p.y * std::f32::consts::TAU).sin() * 0.5 + 0.5;
                let slub = noise2(Vec2::new(p.x * 0.15, p.y * 0.85));
                let thread = warp * 0.45 + weft * 0.45 + slub * 0.10;
                let shade = 0.88 + 0.22 * thread;
                base = (base * shade).clamp(Vec3::ZERO, Vec3::ONE);
                rough = (rough + 0.05).clamp(0.45, 0.98);
                sheen = sheen.max(0.34);
            }
            _ => {}
        }

        let mut albedo = srgb_to_linear_vec(base);
        if let Some(slot) = mat.base_color_tex
            && let Some(img) = self.textures.get(slot as usize)
        {
            let sample = sample_image_srgb(img, uv);
            albedo *= sample;
        }
        (albedo, rough.clamp(0.035, 0.99), sheen.clamp(0.0, 1.0))
    }

    pub(super) fn eval_surface_maps(
        &self,
        mat: &PbrMaterial,
        uv_in: Vec2,
        world_pos: Vec3,
    ) -> (Vec3, f32, f32, f32, Vec3, f32) {
        let (albedo, mut rough, sheen) = self.eval_surface(mat, uv_in, world_pos);
        let uv = Vec2::from_array(mat.transform_uv(uv_in.to_array()));
        let mut metallic = mat.metallic;
        if let Some(slot) = mat.metallic_roughness_tex
            && let Some(img) = self.textures.get(slot as usize)
        {
            let mr = sample_image_linear(img, uv);
            rough = (rough * mr.y).clamp(0.035, 0.99);
            metallic = (metallic * mr.z).clamp(0.0, 1.0);
        }
        let mut ao = 1.0;
        if let Some(slot) = mat.occlusion_tex
            && let Some(img) = self.textures.get(slot as usize)
        {
            let occ = sample_image_linear(img, uv).x;
            ao = (1.0 + mat.occlusion_strength.clamp(0.0, 1.0) * (occ - 1.0)).clamp(0.0, 1.0);
        }
        let mut emissive = Vec3::from_array(mat.emissive);
        if let Some(slot) = mat.emissive_tex
            && let Some(img) = self.textures.get(slot as usize)
        {
            emissive *= sample_image_srgb(img, uv);
        }
        (albedo, metallic, rough, sheen, emissive, ao)
    }
}

fn sample_image_linear(img: &TextureImage, uv: Vec2) -> Vec3 {
    if img.width == 0 || img.height == 0 || img.rgba.len() < (img.width * img.height * 4) as usize {
        return Vec3::ONE;
    }
    let u = uv.x.rem_euclid(1.0);
    let v = uv.y.rem_euclid(1.0);
    let x = ((u * (img.width - 1) as f32).round() as u32).min(img.width - 1);
    let y = ((v * (img.height - 1) as f32).round() as u32).min(img.height - 1);
    let idx = ((y * img.width + x) * 4) as usize;
    Vec3::new(
        img.rgba[idx] as f32 / 255.0,
        img.rgba[idx + 1] as f32 / 255.0,
        img.rgba[idx + 2] as f32 / 255.0,
    )
}

fn build_node(node_idx: usize, tris: &[Tri], indices: &mut [u32], nodes: &mut Vec<BvhNode>) {
    let first = nodes[node_idx].first as usize;
    let count = nodes[node_idx].count as usize;
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    let mut cmin = Vec3::splat(f32::INFINITY);
    let mut cmax = Vec3::splat(f32::NEG_INFINITY);
    for &ti in &indices[first..first + count] {
        let t = &tris[ti as usize];
        min = min.min(t.min);
        max = max.max(t.max);
        cmin = cmin.min(t.centroid);
        cmax = cmax.max(t.centroid);
    }
    nodes[node_idx].min = min;
    nodes[node_idx].max = max;
    if count <= 4 {
        return;
    }
    let extent = cmax - cmin;
    let axis = if extent.x >= extent.y && extent.x >= extent.z {
        0
    } else if extent.y >= extent.z {
        1
    } else {
        2
    };
    if extent[axis] <= 1e-6 {
        return;
    }
    let mid = 0.5 * (cmin[axis] + cmax[axis]);
    let slice = &mut indices[first..first + count];
    let mut i = 0usize;
    let mut j = slice.len();
    while i < j {
        if tris[slice[i] as usize].centroid[axis] < mid {
            i += 1;
        } else {
            j -= 1;
            slice.swap(i, j);
        }
    }
    let left_count = if i == 0 || i == count { count / 2 } else { i };
    let left_idx = nodes.len();
    nodes.push(BvhNode {
        min: Vec3::ZERO,
        max: Vec3::ZERO,
        first: first as u32,
        count: left_count as u32,
    });
    nodes.push(BvhNode {
        min: Vec3::ZERO,
        max: Vec3::ZERO,
        first: (first + left_count) as u32,
        count: (count - left_count) as u32,
    });
    nodes[node_idx].first = left_idx as u32;
    nodes[node_idx].count = 0;
    build_node(left_idx, tris, indices, nodes);
    build_node(left_idx + 1, tris, indices, nodes);
}

#[inline]
fn hit_aabb(min: Vec3, max: Vec3, orig: Vec3, inv_dir: Vec3, t_min: f32, t_max: f32) -> Option<f32> {
    let t0 = (min - orig) * inv_dir;
    let t1 = (max - orig) * inv_dir;
    let lo = t0.min(t1);
    let hi = t0.max(t1);
    let near = lo.x.max(lo.y).max(lo.z).max(t_min);
    let far = hi.x.min(hi.y).min(hi.z).min(t_max);
    (far >= near).then_some(near)
}

#[inline]
fn hit_tri(tr: &Tri, orig: Vec3, dir: Vec3, t_min: f32, t_max: f32) -> Option<(f32, f32, f32)> {
    let pvec = dir.cross(tr.e2);
    let det = tr.e1.dot(pvec);
    if det.abs() < 1e-10 {
        return None;
    }
    let inv_det = 1.0 / det;
    let tvec = orig - tr.v0;
    let u = tvec.dot(pvec) * inv_det;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let qvec = tvec.cross(tr.e1);
    let v = dir.dot(qvec) * inv_det;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = tr.e2.dot(qvec) * inv_det;
    (t >= t_min && t <= t_max).then_some((t, u, v))
}

#[inline]
pub(super) fn srgb_to_linear(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

#[inline]
pub(super) fn srgb_to_linear_vec(v: Vec3) -> Vec3 {
    Vec3::new(srgb_to_linear(v.x), srgb_to_linear(v.y), srgb_to_linear(v.z))
}

fn sample_image_srgb(img: &TextureImage, uv: Vec2) -> Vec3 {
    if img.width == 0 || img.height == 0 || img.rgba.len() < (img.width * img.height * 4) as usize {
        return Vec3::ONE;
    }
    let u = uv.x.rem_euclid(1.0);
    let v = uv.y.rem_euclid(1.0);
    let x = ((u * img.width as f32) as u32).min(img.width - 1);
    let y = ((v * img.height as f32) as u32).min(img.height - 1);
    let idx = ((y * img.width + x) * 4) as usize;
    srgb_to_linear_vec(Vec3::new(
        img.rgba[idx] as f32 / 255.0,
        img.rgba[idx + 1] as f32 / 255.0,
        img.rgba[idx + 2] as f32 / 255.0,
    ))
}

fn hash21(p: Vec2) -> f32 {
    let mut q = (p * Vec2::new(123.34, 456.21)).fract();
    q += Vec2::splat(q.dot(q + Vec2::splat(45.32)));
    (q.x * q.y).fract()
}

fn noise2(p: Vec2) -> f32 {
    let i = p.floor();
    let f = p.fract();
    let u = f * f * (Vec2::splat(3.0) - f * 2.0);
    let a = hash21(i);
    let b = hash21(i + Vec2::new(1.0, 0.0));
    let c = hash21(i + Vec2::new(0.0, 1.0));
    let d = hash21(i + Vec2::ONE);
    let top = a + (b - a) * u.x;
    let bot = c + (d - c) * u.x;
    top + (bot - top) * u.y
}

fn fbm2(mut p: Vec2) -> f32 {
    let mut v = 0.0;
    let mut amp = 0.5;
    for _ in 0..4 {
        v += amp * noise2(p);
        p = p * 2.03 + Vec2::new(17.1, 31.7);
        amp *= 0.5;
    }
    v
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
