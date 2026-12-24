//! Geometry connectivity is separate from render indices: e.g. a cube has 8 corners
//! and 24 UV vertices. Keep UV splits, but move both sides of a seam together.
use super::budget;
use crate::{MeshData, Vertex3D};
use anyhow::{Context, Result, ensure};
use glam::{Vec2, Vec3};
use std::collections::HashMap;

pub(crate) struct Weld {
    pub(crate) ids: Vec<usize>,
    pub(crate) positions: Vec<Vec3>,
}

impl Weld {
    pub(crate) fn new(m: &MeshData) -> Self {
        let mut by_pos = HashMap::new();
        let mut positions = Vec::new();
        let center = m.aabb.center();
        // Allow the tiny trigonometric roundoff at a lathe's first/last meridian.
        let scale = (m.aabb.max - m.aabb.min).max_element().max(1e-8) * 1e-6;
        let ids = m
            .vertices
            .iter()
            .map(|v| {
                let p = Vec3::from_array(v.pos);
                let key = ((p - center) / scale).round().as_ivec3();
                *by_pos.entry(key).or_insert_with(|| {
                    positions.push(p);
                    positions.len() - 1
                })
            })
            .collect();
        Self { ids, positions }
    }

    fn face_normals(&self, m: &MeshData, area_weighted: bool) -> Vec<Vec3> {
        let mut sums = vec![Vec3::ZERO; self.positions.len()];
        for face in m.indices.chunks_exact(3) {
            let ids = [0, 1, 2].map(|i| self.ids[face[i] as usize]);
            let p = ids.map(|i| self.positions[i]);
            let cross = (p[1] - p[0]).cross(p[2] - p[0]);
            let normal = if area_weighted {
                cross
            } else {
                cross.normalize_or_zero()
            };
            // Corner angles prevent bias towards the two ends of a triangulation diagonal.
            for i in 0..3 {
                let a = p[(i + 1) % 3] - p[i];
                let b = p[(i + 2) % 3] - p[i];
                sums[ids[i]] += normal * cross.length().atan2(a.dot(b));
            }
        }
        for n in &mut sums {
            *n = n.normalize_or_zero();
        }
        sums
    }
}

pub(super) fn normals(m: &mut MeshData, weight: f32, area_weighted: bool) {
    let weld = Weld::new(m);
    let sums = weld.face_normals(m, area_weighted);
    for (v, id) in m.vertices.iter_mut().zip(weld.ids) {
        let old = Vec3::from_array(v.normal);
        if sums[id] != Vec3::ZERO {
            v.normal = old
                .lerp(sums[id], weight)
                .try_normalize()
                .unwrap_or(sums[id])
                .to_array();
        }
    }
}

struct Edge {
    // First directed edge in render indices; opposites in welded indices.
    ends: [u32; 2],
    opposite: usize,
    other: Option<usize>,
}

fn key<T: Ord>(a: T, b: T) -> (T, T) {
    if a < b { (a, b) } else { (b, a) }
}

struct Topology {
    weld: Weld,
    faces: Vec<[u32; 3]>,
    edges: Vec<Edge>,
    lookup: HashMap<(usize, usize), usize>,
}

impl Topology {
    fn new(m: &MeshData) -> Result<Self> {
        let weld = Weld::new(m);
        let mut faces = Vec::new();
        let mut edges: Vec<Edge> = Vec::new();
        let mut lookup = HashMap::new();
        for tri in m.indices.chunks_exact(3) {
            let f = [tri[0], tri[1], tri[2]];
            let ids = f.map(|v| weld.ids[v as usize]);
            let [a, b, c] = ids;
            if a == b || b == c || c == a {
                continue;
            }
            faces.push(f);
            for i in 0..3 {
                let j = (i + 1) % 3;
                let opp = ids[(i + 2) % 3];
                let index = *lookup.entry(key(ids[i], ids[j])).or_insert(edges.len());
                if index == edges.len() {
                    edges.push(Edge {
                        ends: [f[i], f[j]],
                        opposite: opp,
                        other: None,
                    });
                } else {
                    let edge = &mut edges[index];
                    ensure!(
                        edge.other.is_none() && weld.ids[edge.ends[0] as usize] == ids[j],
                        "网格有非流形边或面朝向不一致"
                    );
                    edge.other = Some(opp);
                }
            }
        }
        ensure!(!faces.is_empty(), "找不到有效三角面");
        Ok(Self {
            weld,
            faces,
            edges,
            lookup,
        })
    }
}

/// One Loop subdivision pass on triangle topology. Boundary vertices follow the
/// cubic boundary rule. UVs are linearly subdivided in their own per-chart topology.
pub(super) fn subdivide(m: &MeshData) -> Result<MeshData> {
    budget(m.vertices.len(), m.triangle_count() * 4)?;
    let t = Topology::new(m)?;
    let pos = &t.weld.positions;
    let ids = &t.weld.ids;
    let mut neighbors = vec![(Vec3::ZERO, 0u32); pos.len()];
    let mut boundary = neighbors.clone();
    for e in &t.edges {
        let [a, b] = e.ends.map(|v| ids[v as usize]);
        for (i, j) in [(a, b), (b, a)] {
            neighbors[i].0 += pos[j];
            neighbors[i].1 += 1;
            if e.other.is_none() {
                boundary[i].0 += pos[j];
                boundary[i].1 += 1;
            }
        }
    }
    let mut vertices = m.vertices.clone();
    for (v, &id) in vertices.iter_mut().zip(ids) {
        let (sum, n) = neighbors[id];
        let (rim, count) = boundary[id];
        ensure!(count == 0 || count == 2, "边界存在分叉，无法细分");
        let new = if count == 2 {
            pos[id] * 0.75 + rim * 0.125
        } else if n < 3 {
            pos[id]
        } else {
            let n = n as f32;
            let beta = (0.625 - (0.375 + 0.25 * (std::f32::consts::TAU / n).cos()).powi(2)) / n;
            pos[id] * (1. - n * beta) + sum * beta
        };
        v.pos = new.to_array();
    }
    let mut indices = Vec::with_capacity(t.faces.len() * 12);
    let mut split = HashMap::new();
    for [a, b, c] in t.faces {
        let [ab, bc, ca] = [(a, b), (b, c), (c, a)].map(|(i, j)| {
            *split.entry(key(i, j)).or_insert_with(|| {
                let (u, v) = key(ids[i as usize], ids[j as usize]);
                let edge = &t.edges[t.lookup[&(u, v)]];
                let p = if let Some(other) = edge.other {
                    (pos[u] + pos[v]) * 0.375 + (pos[edge.opposite] + pos[other]) * 0.125
                } else {
                    (pos[u] + pos[v]) * 0.5
                };
                let uv = |x: u32| Vec2::from_array(m.vertices[x as usize].uv);
                vertices.push(Vertex3D::new(
                    p.to_array(),
                    [0.; 3],
                    ((uv(i) + uv(j)) * 0.5).to_array(),
                ));
                (vertices.len() - 1) as u32
            })
        });
        budget(vertices.len(), indices.len() / 3)?;
        indices.extend([a, ab, ca, b, bc, ab, c, ca, bc, ab, bc, ca]);
    }
    let mut result = MeshData::from_parts(vertices, indices);
    normals(&mut result, 1., false);
    Ok(result)
}

/// Keep the original outer surface, offset a reversed inner shell and bridge only
/// genuine boundary edges. Separate rim vertices keep side normals and UVs sharp.
pub(super) fn solidify(m: &MeshData, thickness: f32) -> Result<MeshData> {
    budget(m.vertices.len() * 2, m.triangle_count() * 2)?;
    let t = Topology::new(m)?;
    let rim = t.edges.iter().filter(|e| e.other.is_none()).count();
    budget(m.vertices.len() * 2 + rim * 4, t.faces.len() * 2 + rim * 2)?;
    let sums = t.weld.face_normals(m, false);
    let mut vertices = m.vertices.clone();
    let n = vertices.len() as u32;
    for (v, &id) in m.vertices.iter().zip(&t.weld.ids) {
        let dir = sums[id];
        let pos = t.weld.positions[id] - dir * thickness;
        vertices.push(Vertex3D::new(pos.to_array(), v.normal.map(|x| -x), v.uv));
    }
    let mut indices = Vec::new();
    for [a, b, c] in t.faces {
        indices.extend([a, b, c, c + n, b + n, a + n]);
    }
    for edge in t.edges.iter().filter(|e| e.other.is_none()) {
        let [a, b] = edge.ends;
        let [p, q, r, s] = [a, a + n, b + n, b].map(|i| Vec3::from_array(vertices[i as usize].pos));
        let normal = (q - p)
            .cross(s - p)
            .try_normalize()
            .context("边界无法生成侧壁")?
            .to_array();
        let start = vertices.len() as u32;
        for (v, uv) in [(p, [0., 0.]), (q, [0., 1.]), (r, [1., 1.]), (s, [1., 0.])] {
            vertices.push(Vertex3D::new(v.to_array(), normal, uv));
        }
        indices.extend([0, 1, 2, 0, 2, 3].map(|i| start + i));
    }
    Ok(MeshData::from_parts(vertices, indices))
}
