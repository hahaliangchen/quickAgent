//! Procedural UV-mapped 3D mesh builders (box, sphere, cylinder, cone, torus, plane, lathe,
//! extruded leaf/cushion) + normal computation and ray intersection.

use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3};
use serde::{Deserialize, Serialize};
use std::f32::consts::{PI, TAU};

use crate::math::{Aabb3, Ray3};

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable, Serialize, Deserialize)]
pub struct Vertex3D {
    pub pos: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
}

impl Vertex3D {
    pub fn new(pos: [f32; 3], normal: [f32; 3], uv: [f32; 2]) -> Self {
        Self { pos, normal, uv }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MeshData {
    pub vertices: Vec<Vertex3D>,
    pub indices: Vec<u32>,
    pub aabb: Aabb3,
    /// Optional per-vertex world/object-space tangents (`[tx, ty, tz, handedness]`),
    /// loaded from glTF `TANGENT` or computed smoothly via `compute_tangents()`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tangents: Vec<[f32; 4]>,
    /// Optional secondary UV channel (`TEXCOORD_1`) used by glTF baked AO/lightmap textures.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub uv1: Vec<[f32; 2]>,
}

impl MeshData {
    pub fn from_parts(vertices: Vec<Vertex3D>, indices: Vec<u32>) -> Self {
        let mut aabb = Aabb3::empty();
        for v in &vertices {
            aabb.include(Vec3::from_array(v.pos));
        }
        Self {
            vertices,
            indices,
            aabb,
            tangents: Vec::new(),
            uv1: Vec::new(),
        }
    }

    /// Compute smooth area-weighted vertex tangents with UV handedness (`±1.0`).
    /// Preserves any existing `tangents` if lengths already match `vertices`.
    pub fn ensure_tangents(&mut self) {
        if self.tangents.len() == self.vertices.len() || self.vertices.is_empty() || self.indices.len() < 3 {
            return;
        }
        let n_verts = self.vertices.len();
        let mut acc_t = vec![Vec3::ZERO; n_verts];
        let mut acc_b = vec![Vec3::ZERO; n_verts];
        for tri in self.indices.chunks_exact(3) {
            let [i0, i1, i2] = [tri[0] as usize, tri[1] as usize, tri[2] as usize];
            if i0 >= n_verts || i1 >= n_verts || i2 >= n_verts {
                continue;
            }
            let v0 = self.vertices[i0];
            let v1 = self.vertices[i1];
            let v2 = self.vertices[i2];
            let p0 = Vec3::from_array(v0.pos);
            let p1 = Vec3::from_array(v1.pos);
            let p2 = Vec3::from_array(v2.pos);
            let e1 = p1 - p0;
            let e2 = p2 - p0;
            let du1 = v1.uv[0] - v0.uv[0];
            let dv1 = v1.uv[1] - v0.uv[1];
            let du2 = v2.uv[0] - v0.uv[0];
            let dv2 = v2.uv[1] - v0.uv[1];
            let det = du1 * dv2 - du2 * dv1;
            if det.abs() < 1e-8 {
                continue;
            }
            let inv = 1.0 / det;
            let t = (e1 * dv2 - e2 * dv1) * inv;
            let b = (e2 * du1 - e1 * du2) * inv;
            if t.is_finite() && b.is_finite() {
                for i in [i0, i1, i2] {
                    acc_t[i] += t;
                    acc_b[i] += b;
                }
            }
        }
        self.tangents = (0..n_verts)
            .map(|i| {
                let n = Vec3::from_array(self.vertices[i].normal).normalize_or_zero();
                let t_raw = acc_t[i];
                let orth = t_raw - n * n.dot(t_raw);
                if let Some(t) = orth.try_normalize() {
                    let w = if n.cross(t).dot(acc_b[i]) < 0.0 { -1.0 } else { 1.0 };
                    [t.x, t.y, t.z, w]
                } else {
                    [0.0, 0.0, 0.0, 0.0]
                }
            })
            .collect();
    }

    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }

    pub fn recompute_aabb(&mut self) {
        let mut aabb = Aabb3::empty();
        for v in &self.vertices {
            aabb.include(Vec3::from_array(v.pos));
        }
        self.aabb = aabb;
    }

    pub fn merge_other(&mut self, other: &Self, transform: Mat4) {
        let base = self.vertices.len() as u32;
        let normal_mat = transform.inverse().transpose();
        let det_sign = if transform.determinant() < 0.0 { -1.0 } else { 1.0 };
        let keep_tangents = !self.tangents.is_empty() && other.tangents.len() == other.vertices.len();
        if !keep_tangents {
            self.tangents.clear();
        }
        for (vi, v) in other.vertices.iter().enumerate() {
            let p = transform.transform_point3(Vec3::from_array(v.pos));
            let n = normal_mat
                .transform_vector3(Vec3::from_array(v.normal))
                .normalize_or_zero();
            self.vertices.push(Vertex3D::new(
                p.to_array(),
                if n.length_squared() > 1e-6 { n.to_array() } else { [0.0, 1.0, 0.0] },
                v.uv,
            ));
            if keep_tangents {
                let raw = other.tangents[vi];
                let wt = transform.transform_vector3(Vec3::new(raw[0], raw[1], raw[2])).normalize_or_zero();
                if wt.length_squared() > 1e-6 {
                    self.tangents.push([wt.x, wt.y, wt.z, raw[3] * det_sign]);
                } else {
                    self.tangents.push([0.0, 0.0, 0.0, 0.0]);
                }
            }
            self.aabb.include(p);
        }
        for &idx in &other.indices {
            self.indices.push(base + idx);
        }
    }

    pub fn intersect_ray_world(&self, ray: &Ray3, model: Mat4) -> Option<f32> {
        self.intersect_ray_world_uv(ray, model).map(|(t, _)| t)
    }

    /// Exact Möller–Trumbore ray-mesh hit returning `(t_world, interpolated_uv)` for 3D surface painting.
    pub fn intersect_ray_world_uv(&self, ray: &Ray3, model: Mat4) -> Option<(f32, [f32; 2])> {
        self.intersect_ray_world_hit(ray, model)
            .map(|(t, uv, _)| (t, uv))
    }

    /// Exact Möller–Trumbore ray-mesh hit returning `(t_world, interpolated_uv, triangle_index)`.
    pub fn intersect_ray_world_hit(&self, ray: &Ray3, model: Mat4) -> Option<(f32, [f32; 2], usize)> {
        let world_aabb = self.aabb.transformed(model);
        world_aabb.intersect_ray(ray)?;
        let inv = model.inverse();
        let local_origin = inv.transform_point3(ray.origin);
        let local_dir = inv.transform_vector3(ray.dir);
        let dir_len = local_dir.length();
        if dir_len < 1e-8 {
            return None;
        }
        let local_ray = Ray3::new(local_origin, local_dir / dir_len);
        let mut best: Option<(f32, [f32; 2], usize)> = None;
        for (tri_idx, tri) in self.indices.chunks_exact(3).enumerate() {
            let a = &self.vertices[tri[0] as usize];
            let b = &self.vertices[tri[1] as usize];
            let c = &self.vertices[tri[2] as usize];
            let v0 = Vec3::from_array(a.pos);
            let v1 = Vec3::from_array(b.pos);
            let v2 = Vec3::from_array(c.pos);
            let e1 = v1 - v0;
            let e2 = v2 - v0;
            let h = local_ray.dir.cross(e2);
            let det = e1.dot(h);
            if det.abs() < 1e-7 {
                continue;
            }
            let inv_det = 1.0 / det;
            let s = local_ray.origin - v0;
            let u = inv_det * s.dot(h);
            if !(0.0..=1.0).contains(&u) {
                continue;
            }
            let q = s.cross(e1);
            let v = inv_det * local_ray.dir.dot(q);
            if v < 0.0 || u + v > 1.0 {
                continue;
            }
            let t_local = inv_det * e2.dot(q);
            if t_local <= 1e-5 {
                continue;
            }
            let hit_world = model.transform_point3(local_ray.origin + local_ray.dir * t_local);
            let t_world = (hit_world - ray.origin).dot(ray.dir);
            if t_world > 0.0 && best.is_none_or(|(bt, _, _)| t_world < bt) {
                let w = 1.0 - u - v;
                let uv = [
                    w * a.uv[0] + u * b.uv[0] + v * c.uv[0],
                    w * a.uv[1] + u * b.uv[1] + v * c.uv[1],
                ];
                best = Some((t_world, uv, tri_idx));
            }
        }
        best
    }

    /// Compute connected UV island ID per triangle via union-find over shared `(pos, uv)` edges.
    /// Two triangles belong to the same island iff they are topologically connected through edges
    /// whose endpoints match in both 3D position and UV coordinate (zero distance-threshold hacks).
    pub fn compute_uv_islands(&self) -> Vec<u32> {
        let tri_count = self.indices.len() / 3;
        if tri_count == 0 {
            return Vec::new();
        }
        let mut parent: Vec<usize> = (0..tri_count).collect();
        let find = |parent: &mut [usize], mut x: usize| -> usize {
            while parent[x] != x {
                parent[x] = parent[parent[x]];
                x = parent[x];
            }
            x
        };
        let quant = |v: f32| -> i64 { (v * 10_000.0).round() as i64 };
        let vkey = |idx: u32| -> [i64; 5] {
            let vert = &self.vertices[idx as usize];
            [
                quant(vert.pos[0]),
                quant(vert.pos[1]),
                quant(vert.pos[2]),
                quant(vert.uv[0]),
                quant(vert.uv[1]),
            ]
        };
        let mut edge_owner: std::collections::HashMap<([i64; 5], [i64; 5]), usize> =
            std::collections::HashMap::with_capacity(tri_count * 2);
        for (ti, tri) in self.indices.chunks_exact(3).enumerate() {
            let ks = [vkey(tri[0]), vkey(tri[1]), vkey(tri[2])];
            for &(a, b) in &[(0usize, 1usize), (1, 2), (2, 0)] {
                let ka = ks[a];
                let kb = ks[b];
                let edge = if ka <= kb { (ka, kb) } else { (kb, ka) };
                if let Some(&other_ti) = edge_owner.get(&edge) {
                    let ra = find(&mut parent, ti);
                    let rb = find(&mut parent, other_ti);
                    if ra != rb {
                        parent[ra] = rb;
                    }
                } else {
                    edge_owner.insert(edge, ti);
                }
            }
        }
        let mut root_to_id: std::collections::HashMap<usize, u32> = std::collections::HashMap::new();
        let mut islands = Vec::with_capacity(tri_count);
        for ti in 0..tri_count {
            let r = find(&mut parent, ti);
            let next_id = root_to_id.len() as u32;
            let id = *root_to_id.entry(r).or_insert(next_id);
            islands.push(id);
        }
        islands
    }
}

/// UV-mapped unit/sized box centered at origin.
pub fn box_mesh(sx: f32, sy: f32, sz: f32) -> MeshData {
    let hx = sx * 0.5;
    let hy = sy * 0.5;
    let hz = sz * 0.5;
    let faces: [([f32; 3], [[f32; 3]; 4]); 6] = [
        // +Z front
        ([0.0, 0.0, 1.0], [[-hx, -hy, hz], [hx, -hy, hz], [hx, hy, hz], [-hx, hy, hz]]),
        // -Z back
        ([0.0, 0.0, -1.0], [[hx, -hy, -hz], [-hx, -hy, -hz], [-hx, hy, -hz], [hx, hy, -hz]]),
        // +X right
        ([1.0, 0.0, 0.0], [[hx, -hy, hz], [hx, -hy, -hz], [hx, hy, -hz], [hx, hy, hz]]),
        // -X left
        ([-1.0, 0.0, 0.0], [[-hx, -hy, -hz], [-hx, -hy, hz], [-hx, hy, hz], [-hx, hy, -hz]]),
        // +Y top
        ([0.0, 1.0, 0.0], [[-hx, hy, hz], [hx, hy, hz], [hx, hy, -hz], [-hx, hy, -hz]]),
        // -Y bottom
        ([0.0, -1.0, 0.0], [[-hx, -hy, -hz], [hx, -hy, -hz], [hx, -hy, hz], [-hx, -hy, hz]]),
    ];
    let uvs = [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
    let mut vertices = Vec::with_capacity(24);
    let mut indices = Vec::with_capacity(36);
    for (normal, corners) in faces {
        let base = vertices.len() as u32;
        for (c, uv) in corners.iter().zip(uvs.iter()) {
            vertices.push(Vertex3D::new(*c, normal, *uv));
        }
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    MeshData::from_parts(vertices, indices)
}

/// UV-mapped horizontal plane (`Y = 0`) with configurable UV tiling.
pub fn plane_mesh(width: f32, depth: f32, uv_tile: f32) -> MeshData {
    let hw = width * 0.5;
    let hd = depth * 0.5;
    let n = [0.0, 1.0, 0.0];
    let vertices = vec![
        Vertex3D::new([-hw, 0.0, hd], n, [0.0, uv_tile]),
        Vertex3D::new([hw, 0.0, hd], n, [uv_tile, uv_tile]),
        Vertex3D::new([hw, 0.0, -hd], n, [uv_tile, 0.0]),
        Vertex3D::new([-hw, 0.0, -hd], n, [0.0, 0.0]),
    ];
    let indices = vec![0, 1, 2, 0, 2, 3];
    MeshData::from_parts(vertices, indices)
}

/// Smooth UV sphere centered at origin.
pub fn sphere_mesh(radius: f32, segs: u32, rings: u32) -> MeshData {
    let segs = segs.max(8);
    let rings = rings.max(6);
    let mut vertices = Vec::with_capacity(((segs + 1) * (rings + 1)) as usize);
    let mut indices = Vec::with_capacity((segs * rings * 6) as usize);

    for r in 0..=rings {
        let v = r as f32 / rings as f32;
        let phi = v * PI;
        let y = phi.cos();
        let sin_phi = phi.sin();
        for s in 0..=segs {
            let u = s as f32 / segs as f32;
            let theta = u * TAU;
            let x = sin_phi * theta.cos();
            let z = sin_phi * theta.sin();
            vertices.push(Vertex3D::new(
                [x * radius, y * radius, z * radius],
                [x, y, z],
                [u, v],
            ));
        }
    }
    let stride = segs + 1;
    for r in 0..rings {
        for s in 0..segs {
            let a = r * stride + s;
            let b = (r + 1) * stride + s;
            let c = b + 1;
            let d = a + 1;
            indices.extend_from_slice(&[a, c, b, a, d, c]);
        }
    }
    MeshData::from_parts(vertices, indices)
}

/// Smooth tapered cylinder / frustum along Y centered at origin.
pub fn cylinder_mesh(r_bottom: f32, r_top: f32, height: f32, segs: u32) -> MeshData {
    let segs = segs.max(8);
    let hy = height * 0.5;
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    let slope = (r_bottom - r_top) / height.max(1e-5);

    // Side surface
    let side_base = vertices.len() as u32;
    for i in 0..=segs {
        let u = i as f32 / segs as f32;
        let ang = u * TAU;
        let (sa, ca) = ang.sin_cos();
        let n = Vec3::new(ca, slope, sa).normalize_or_zero().to_array();
        vertices.push(Vertex3D::new([r_bottom * ca, -hy, r_bottom * sa], n, [u, 1.0]));
        vertices.push(Vertex3D::new([r_top * ca, hy, r_top * sa], n, [u, 0.0]));
    }
    for i in 0..segs {
        let b0 = side_base + i * 2;
        let t0 = b0 + 1;
        let b1 = b0 + 2;
        let t1 = b0 + 3;
        indices.extend_from_slice(&[b0, t0, b1, t0, t1, b1]);
    }

    // Top cap
    if r_top > 1e-5 {
        let center_idx = vertices.len() as u32;
        vertices.push(Vertex3D::new([0.0, hy, 0.0], [0.0, 1.0, 0.0], [0.5, 0.5]));
        for i in 0..=segs {
            let ang = (i as f32 / segs as f32) * TAU;
            let (sa, ca) = ang.sin_cos();
            vertices.push(Vertex3D::new(
                [r_top * ca, hy, r_top * sa],
                [0.0, 1.0, 0.0],
                [0.5 + 0.5 * ca, 0.5 + 0.5 * sa],
            ));
        }
        for i in 0..segs {
            indices.extend_from_slice(&[center_idx, center_idx + 1 + i + 1, center_idx + 1 + i]);
        }
    }

    // Bottom cap
    if r_bottom > 1e-5 {
        let center_idx = vertices.len() as u32;
        vertices.push(Vertex3D::new([0.0, -hy, 0.0], [0.0, -1.0, 0.0], [0.5, 0.5]));
        for i in 0..=segs {
            let ang = (i as f32 / segs as f32) * TAU;
            let (sa, ca) = ang.sin_cos();
            vertices.push(Vertex3D::new(
                [r_bottom * ca, -hy, r_bottom * sa],
                [0.0, -1.0, 0.0],
                [0.5 + 0.5 * ca, 0.5 - 0.5 * sa],
            ));
        }
        for i in 0..segs {
            indices.extend_from_slice(&[center_idx, center_idx + 1 + i, center_idx + 1 + i + 1]);
        }
    }

    MeshData::from_parts(vertices, indices)
}

pub fn cone_mesh(radius: f32, height: f32, segs: u32) -> MeshData {
    cylinder_mesh(radius, 0.002, height, segs)
}

/// Smooth UV torus in the XZ plane centered at origin.
pub fn torus_mesh(major_r: f32, minor_r: f32, major_segs: u32, minor_segs: u32) -> MeshData {
    let major_segs = major_segs.max(12);
    let minor_segs = minor_segs.max(8);
    let mut vertices = Vec::with_capacity(((major_segs + 1) * (minor_segs + 1)) as usize);
    let mut indices = Vec::with_capacity((major_segs * minor_segs * 6) as usize);

    for i in 0..=major_segs {
        let u = i as f32 / major_segs as f32;
        let phi = u * TAU;
        let (sp, cp) = phi.sin_cos();
        for j in 0..=minor_segs {
            let v = j as f32 / minor_segs as f32;
            let theta = v * TAU;
            let (st, ct) = theta.sin_cos();
            let r = major_r + minor_r * ct;
            let pos = [r * cp, minor_r * st, r * sp];
            let n = [ct * cp, st, ct * sp];
            vertices.push(Vertex3D::new(pos, n, [u, v]));
        }
    }
    let stride = minor_segs + 1;
    for i in 0..major_segs {
        for j in 0..minor_segs {
            let a = i * stride + j;
            let b = (i + 1) * stride + j;
            let c = b + 1;
            let d = a + 1;
            indices.extend_from_slice(&[a, b, c, a, c, d]);
        }
    }
    MeshData::from_parts(vertices, indices)
}

/// Lathe surface revolved around the Y axis from `(radius, y)` profile points (bottom to top).
pub fn lathe_mesh(profile: &[(f32, f32)], segs: u32) -> MeshData {
    if profile.len() < 2 {
        return box_mesh(0.2, 0.2, 0.2);
    }
    let segs = segs.max(6);
    let n_pts = profile.len();
    // Compute 2D outward profile normals
    let mut p_norms = Vec::with_capacity(n_pts);
    for i in 0..n_pts {
        let prev = profile[i.saturating_sub(1)];
        let next = profile[(i + 1).min(n_pts - 1)];
        let dr = next.0 - prev.0;
        let dy = next.1 - prev.1;
        // Outward normal for bottom->top profile: (dy, -dr)
        let len = (dr * dr + dy * dy).sqrt().max(1e-5);
        p_norms.push((dy / len, -dr / len));
    }

    let mut vertices = Vec::with_capacity(n_pts * (segs as usize + 1));
    let mut indices = Vec::with_capacity((n_pts - 1) * (segs as usize) * 6);

    for (pi, &(r, y)) in profile.iter().enumerate() {
        let v = pi as f32 / (n_pts - 1) as f32;
        let (nr, ny) = p_norms[pi];
        for s in 0..=segs {
            let u = s as f32 / segs as f32;
            let ang = u * TAU;
            let (sa, ca) = ang.sin_cos();
            let pos = [r * ca, y, r * sa];
            let norm = Vec3::new(nr * ca, ny, nr * sa)
                .normalize_or_zero()
                .to_array();
            vertices.push(Vertex3D::new(pos, norm, [u, 1.0 - v]));
        }
    }
    let stride = segs + 1;
    for pi in 0..(n_pts as u32 - 1) {
        for s in 0..segs {
            let a = pi * stride + s;
            let b = (pi + 1) * stride + s;
            let c = b + 1;
            let d = a + 1;
            indices.extend_from_slice(&[a, b, c, a, c, d]);
        }
    }
    MeshData::from_parts(vertices, indices)
}

/// Sculpted heart/arrowhead botanical leaf mesh (Syngonium / Alocasia) with subtle midrib fold
/// and natural tip droop, extending along `+Z` from petiole attachment `(0, 0, 0)`.
pub fn leaf_blade_mesh(length: f32, width: f32, arch: f32) -> MeshData {
    // 2D grid (u across width -1..1, v along length 0..1) shaped into arrowhead-heart leaf
    let u_segs = 8usize;
    let v_segs = 10usize;
    let mut vertices = Vec::with_capacity((u_segs + 1) * (v_segs + 1) * 2);
    let mut indices = Vec::new();

    let eval_pt = |u_norm: f32, v_norm: f32| -> (Vec3, [f32; 2]) {
        // v_norm in 0..1 from stem base lobes to pointed tip
        // Heart-shaped outline: wide twin lobes near base, tapering smoothly to a crisp point
        let half_w = if v_norm < 0.22 {
            let t = v_norm / 0.22;
            (0.28 + 0.72 * t.sqrt()) * width * 0.5
        } else {
            let t = (v_norm - 0.22) / 0.78;
            (1.0 - t.powf(1.35)).max(0.0) * width * 0.5
        };
        let x = u_norm * half_w;
        // Twin basal lobes dip backward slightly on the outer edges near v_norm == 0
        let lobe_back = (1.0 - v_norm).powi(3) * u_norm.abs().powf(0.8) * length * 0.20;
        let z = v_norm * length - lobe_back;
        // Arch lengthwise + gentle V-cup across midrib
        let y_arch = (v_norm * PI).sin() * arch - v_norm * v_norm * arch * 0.55;
        let y_cup = u_norm.abs() * width * 0.08 * (1.0 - v_norm * 0.5);
        let y = y_arch + y_cup;
        let uv = [0.5 + u_norm * 0.5, v_norm];
        (Vec3::new(x, y, z), uv)
    };

    // Build top surface + bottom surface so leaf is solid from every orbit angle
    for side in [1.0f32, -1.0f32] {
        let base = vertices.len() as u32;
        let y_off = side * 0.0025;
        for vi in 0..=v_segs {
            let vn = vi as f32 / v_segs as f32;
            for ui in 0..=u_segs {
                let un = (ui as f32 / u_segs as f32) * 2.0 - 1.0;
                let (p, uv) = eval_pt(un, vn);
                let (pu, _) = eval_pt((un + 0.05).min(1.0), vn);
                let (pv, _) = eval_pt(un, (vn + 0.05).min(1.0));
                let n = (pv - p).cross(pu - p).normalize_or_zero() * side;
                let norm = if n.length_squared() > 1e-6 {
                    n.to_array()
                } else {
                    [0.0, side, 0.0]
                };
                vertices.push(Vertex3D::new([p.x, p.y + y_off, p.z], norm, uv));
            }
        }
        let stride = (u_segs + 1) as u32;
        for vi in 0..(v_segs as u32) {
            for ui in 0..(u_segs as u32) {
                let a = base + vi * stride + ui;
                let b = a + 1;
                let c = base + (vi + 1) * stride + ui;
                let d = c + 1;
                if side > 0.0 {
                    indices.extend_from_slice(&[a, c, b, b, c, d]);
                } else {
                    indices.extend_from_slice(&[a, b, c, b, d, c]);
                }
            }
        }
    }

    MeshData::from_parts(vertices, indices)
}

/// Curved tube sweeping along 3D control points (used for plant stems & articulated cables).
pub fn tube_mesh(points: &[Vec3], r_start: f32, r_end: f32, radial_segs: u32) -> MeshData {
    if points.len() < 2 {
        return cylinder_mesh(r_start, r_end, 0.2, 8);
    }
    let segs = radial_segs.max(6);
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    let n = points.len();
    for (i, &p) in points.iter().enumerate() {
        let t = i as f32 / (n - 1) as f32;
        let radius = r_start + (r_end - r_start) * t;
        let tangent = if i == 0 {
            (points[1] - points[0]).normalize_or_zero()
        } else if i + 1 == n {
            (points[n - 1] - points[n - 2]).normalize_or_zero()
        } else {
            (points[i + 1] - points[i - 1]).normalize_or_zero()
        };
        let up_ref = if tangent.y.abs() < 0.92 { Vec3::Y } else { Vec3::X };
        let right = tangent.cross(up_ref).normalize_or_zero();
        let bitangent = right.cross(tangent).normalize_or_zero();

        for s in 0..=segs {
            let u = s as f32 / segs as f32;
            let ang = u * TAU;
            let (sa, ca) = ang.sin_cos();
            let dir = (right * ca + bitangent * sa).normalize_or_zero();
            let pos = p + dir * radius;
            vertices.push(Vertex3D::new(pos.to_array(), dir.to_array(), [u, t]));
        }
    }
    let stride = segs + 1;
    for i in 0..(n as u32 - 1) {
        for s in 0..segs {
            let a = i * stride + s;
            let b = (i + 1) * stride + s;
            let c = b + 1;
            let d = a + 1;
            indices.extend_from_slice(&[a, b, c, a, c, d]);
        }
    }
    MeshData::from_parts(vertices, indices)
}

/// Analytically smooth beveled box centered at origin with continuous rounded edges & corners.
/// Eliminates harsh 90-degree CG edges so real physical rim specular highlights appear on every edge.
pub fn beveled_box_mesh(sx: f32, sy: f32, sz: f32, bevel: f32, segs: u32) -> MeshData {
    rounded_box_grid(Vec3::new(sx, sy, sz), bevel, segs, 1)
}

// A face covers half of each adjoining fillet (0..45 degrees). Parameterize
// the flat span separately so even a very long, thin board has tangent rows
// exactly one radius from each edge. Deformed cushions also need interior rows.
fn rounded_box_grid(size: Vec3, bevel: f32, segs: u32, flat_steps: u32) -> MeshData {
    let half = (size * 0.5).max(Vec3::splat(1e-4));
    let r = bevel.max(1e-5).min(half.min_element() * 0.98);
    let inner = half - Vec3::splat(r);
    let n = segs.clamp(2, 12);
    // (position on the inner box, slope of the outward normal)
    let mut ts = Vec::new();
    let slope = |i: u32| {
        if i == n {
            1.0 // Identical seam positions and normals on both adjacent faces.
        } else {
            (i as f32 / n as f32 * (PI * 0.25)).tan()
        }
    };
    for i in (1..=n).rev() {
        ts.push((-1.0, -slope(i)));
    }
    for i in 0..=flat_steps {
        ts.push((2.0 * i as f32 / flat_steps as f32 - 1.0, 0.0));
    }
    for i in 1..=n {
        ts.push((1.0, slope(i)));
    }
    let grid = ts.len();
    let mut vertices = Vec::with_capacity(6 * grid * grid);
    let mut indices = Vec::with_capacity(6 * (grid - 1) * (grid - 1) * 6);

    let face_axes: [(Vec3, Vec3, Vec3); 6] = [
        (Vec3::Z, Vec3::X, Vec3::Y),
        (Vec3::NEG_Z, Vec3::NEG_X, Vec3::Y),
        (Vec3::X, Vec3::NEG_Z, Vec3::Y),
        (Vec3::NEG_X, Vec3::Z, Vec3::Y),
        (Vec3::Y, Vec3::X, Vec3::NEG_Z),
        (Vec3::NEG_Y, Vec3::X, Vec3::Z),
    ];

    for (axis_n, axis_u, axis_v) in face_axes {
        let base = vertices.len() as u32;
        let u_half = half.dot(axis_u.abs());
        let v_half = half.dot(axis_v.abs());
        for &(tv, sv) in &ts {
            for &(tu, su) in &ts {
                let center = inner * (axis_n + axis_u * tu + axis_v * tv);
                let dir = (axis_n + axis_u * su + axis_v * sv).normalize();
                let pos = center + dir * r;
                let u = (tu * (u_half - r) + r * su) / u_half;
                let v = (tv * (v_half - r) + r * sv) / v_half;
                let uv = [u * 0.5 + 0.5, 0.5 - v * 0.5];
                vertices.push(Vertex3D::new(pos.to_array(), dir.to_array(), uv));
            }
        }
        let stride = grid as u32;
        for iy in 0..(grid as u32 - 1) {
            for ix in 0..(grid as u32 - 1) {
                let a = base + iy * stride + ix;
                let b = a + 1;
                let c = base + (iy + 1) * stride + ix;
                let d = c + 1;
                indices.extend_from_slice(&[a, b, d, a, d, c]);
            }
        }
    }

    MeshData::from_parts(vertices, indices)
}

/// Sculpted S-curve ergonomic office chair backrest with lumbar arch and side wrap-around bolsters.
pub fn curved_ergonomic_backrest_mesh(w: f32, h: f32, thickness: f32) -> MeshData {
    let mut m = rounded_box_grid(Vec3::new(w, h, thickness), (thickness * 0.42).min(0.028), 4, 8);
    for v in &mut m.vertices {
        let nx = (v.pos[0] / (w * 0.5)).clamp(-1.0, 1.0);
        let ny = (v.pos[1] / (h * 0.5)).clamp(-1.0, 1.0);
        let lumbar = (-((ny + 0.22) * 2.1).powi(2)).exp() * 0.038;
        let shoulder = (ny - 0.1).max(0.0).powi(2) * -0.028;
        let wrap = (nx * nx) * 0.036;
        let taper = 1.0 - 0.09 * (ny * 0.5 + 0.5);
        v.pos[0] *= taper;
        v.pos[2] += lumbar + shoulder + wrap;
    }
    recompute_smooth_normals(&mut m);
    m.recompute_aabb();
    m
}

/// Sculpted ergonomic seat cushion with waterfall front lip and soft contoured depression.
pub fn curved_seat_cushion_mesh(w: f32, d: f32, thickness: f32) -> MeshData {
    let mut m = rounded_box_grid(Vec3::new(w, thickness, d), (thickness * 0.45).min(0.032), 4, 8);
    for v in &mut m.vertices {
        let nx = (v.pos[0] / (w * 0.5)).clamp(-1.0, 1.0);
        let nz = (v.pos[2] / (d * 0.5)).clamp(-1.0, 1.0);
        let waterfall = (nz - 0.40).max(0.0).powi(2) * -0.058;
        let dip = if v.pos[1] > 0.0 {
            -(1.0 - nx * nx) * (1.0 - nz * nz) * 0.013
        } else {
            0.0
        };
        v.pos[1] += waterfall + dip;
    }
    recompute_smooth_normals(&mut m);
    m.recompute_aabb();
    m
}

fn recompute_smooth_normals(mesh: &mut MeshData) {
    let mut accum = vec![Vec3::ZERO; mesh.vertices.len()];
    for tri in mesh.indices.chunks_exact(3) {
        let i0 = tri[0] as usize;
        let i1 = tri[1] as usize;
        let i2 = tri[2] as usize;
        let p0 = Vec3::from_array(mesh.vertices[i0].pos);
        let p1 = Vec3::from_array(mesh.vertices[i1].pos);
        let p2 = Vec3::from_array(mesh.vertices[i2].pos);
        let n = (p1 - p0).cross(p2 - p0);
        accum[i0] += n;
        accum[i1] += n;
        accum[i2] += n;
    }
    for (v, n) in mesh.vertices.iter_mut().zip(accum) {
        let unit = n.normalize_or_zero();
        if unit.length_squared() > 1e-6 {
            v.normal = unit.to_array();
        }
    }
}

#[cfg(test)]
mod bevel_tests {
    use super::*;

    #[test]
    fn thin_board_has_tangent_rows_and_uniform_angular_steps() {
        let board = beveled_box_mesh(1.56, 0.042, 0.74, 0.007, 3);
        let inner = Vec3::new(0.773, 0.014, 0.363);
        for v in &board.vertices {
            let p = Vec3::from_array(v.pos);
            let n = Vec3::from_array(v.normal);
            assert!((n.length() - 1.0).abs() < 1e-5);
            assert!((p - p.clamp(-inner, inner) - n * 0.007).length() < 1e-6);
        }
        for axis in [Vec3::X, Vec3::Z] {
            for i in 0..=3 {
                let angle = i as f32 * PI / 12.0;
                let expected = Vec3::Y * angle.cos() + axis * angle.sin();
                assert!(board.vertices.iter().any(|v| {
                    let p = Vec3::from_array(v.pos);
                    (Vec3::from_array(v.normal) - expected).length() < 1e-5
                        && ((p - inner).dot(axis) - angle.sin() * 0.007).abs() < 1e-6
                }));
            }
        }
    }
}
