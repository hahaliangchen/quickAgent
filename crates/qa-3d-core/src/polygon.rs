//! Authoring polygons. Positions are shared, UVs are per corner. GPU indices are derived.
mod tools;
use crate::{MeshData, Topology, Vertex3D};
use anyhow::{Context, Result, ensure};
use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap, HashSet};

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Cage {
    pub positions: Vec<Vec3>,
    pub faces: Vec<Vec<usize>>,
    #[serde(default)]
    pub uv: Vec<Vec<Vec2>>,
    #[serde(default)]
    pub creases: Vec<[usize; 2]>,
}
pub fn key(a: usize, b: usize) -> [usize; 2] {
    [a.min(b), a.max(b)]
}
pub(crate) fn pairs(f: &[usize]) -> impl Iterator<Item = (usize, usize)> + '_ {
    f.iter().copied().zip(f.iter().copied().cycle().skip(1))
}

impl Cage {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            !self.positions.is_empty()
                && self.positions.len() <= 500000
                && !self.faces.is_empty()
                && self.faces.len() <= 125000,
            "多边形网格为空或过大"
        );
        ensure!(
            self.positions
                .iter()
                .all(|p| p.is_finite() && p.abs().max_element() <= 1e6),
            "顶点坐标无效"
        );
        ensure!(
            self.uv.is_empty() || self.uv.len() == self.faces.len(),
            "UV 面数不匹配"
        );
        ensure!(
            self.faces.iter().map(Vec::len).sum::<usize>() <= 500000,
            "多边形角点超限"
        );
        let mut directions = HashSet::new();
        let mut seen = vec![usize::MAX; self.positions.len()];
        for (id, f) in self.faces.iter().enumerate() {
            ensure!((3..=512).contains(&f.len()), "每个面要求 3–512 个角点");
            if let Some(uv) = self.uv.get(id) {
                ensure!(
                    uv.len() == f.len() && uv.iter().all(|v| v.is_finite()),
                    "UV 无效"
                );
            }
            for (a, b) in pairs(f) {
                ensure!(
                    a < seen.len() && b < seen.len() && seen[a] != id,
                    "多边形角点越界或重复"
                );
                seen[a] = id;
                ensure!(directions.insert([a, b]), "重复有向边或非流形网格");
            }
        }
        ensure!(
            self.creases.len() <= directions.len()
                && self.creases.iter().all(|&[a, b]| a < b
                    && (directions.contains(&[a, b]) || directions.contains(&[b, a]))),
            "折痕不在真实边上"
        );
        Ok(())
    }
    pub fn angle_edges(&self, min: f32) -> Vec<[usize; 2]> {
        let mut normals = HashMap::<_, Vec3>::new();
        let mut edges = vec![];
        for (i, f) in self.faces.iter().enumerate() {
            let n = self.normal(i);
            for (a, b) in pairs(f) {
                let e = key(a, b);
                if let Some(v) = normals.insert(e, n)
                    && n.dot(v) <= min.to_radians().cos()
                {
                    edges.push(e);
                }
            }
        }
        edges
    }
    pub fn edges(&self) -> Vec<[usize; 2]> {
        self.faces
            .iter()
            .flat_map(|f| pairs(f).map(|(a, b)| key(a, b)))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }
    pub fn normal(&self, i: usize) -> Vec3 {
        let f = &self.faces[i];
        let origin = self.positions[f[0]];
        pairs(f)
            .map(|(a, b)| (self.positions[a] - origin).cross(self.positions[b] - origin))
            .sum::<Vec3>()
            .normalize_or_zero()
    }
    /// Ear clipping in the local plane, returning indices of corners (not vertex IDs).
    pub(crate) fn triangulate(&self, id: usize) -> Result<Vec<[usize; 3]>> {
        let f = &self.faces[id];
        let n = self.normal(id);
        ensure!(n != Vec3::ZERO, "第 {} 面退化", id + 1);
        let p = |i: usize| self.positions[f[i]];
        let side = |i, j, k| (p(j) - p(i)).cross(p(k) - p(i)).dot(n);
        if f.len() == 3 {
            return Ok(vec![[0, 1, 2]]);
        }
        if f.len() == 4 && side(0, 1, 2) > 0. && side(0, 2, 3) > 0. {
            return Ok(vec![[0, 1, 2], [0, 2, 3]]);
        }
        let mut ring: Vec<_> = (0..f.len()).collect();
        let mut result = Vec::with_capacity(f.len() - 2);
        while ring.len() > 3 {
            let len = ring.len();
            let mut ear = None;
            for (i, &b) in ring.iter().enumerate() {
                let a = ring[(i + len - 1) % len];
                let c = ring[(i + 1) % len];
                if side(a, b, c) <= 0. {
                    continue;
                }
                if ring.iter().any(|&v| {
                    v != a
                        && v != b
                        && v != c
                        && side(a, b, v) >= 0.
                        && side(b, c, v) >= 0.
                        && side(c, a, v) >= 0.
                }) {
                    continue;
                }
                result.push([a, b, c]);
                ear = Some(i);
                break;
            }
            ring.remove(ear.context("多边形自交或无法三角化")?);
        }
        ensure!(side(ring[0], ring[1], ring[2]) > 0., "多边形退化或翻转");
        result.push([ring[0], ring[1], ring[2]]);
        Ok(result)
    }
    pub fn mesh(&self, smooth: bool) -> Result<MeshData> {
        self.validate()?;
        let mut vertices = Vec::new();
        let mut indices = Vec::new();
        let mut split = HashSet::new();
        split.extend(self.creases.iter().flatten().copied());
        let mut normals = vec![Vec3::ZERO; self.positions.len()];
        if smooth {
            for (i, f) in self.faces.iter().enumerate() {
                let n = self.normal(i);
                for &v in f {
                    normals[v] += n;
                }
            }
        }
        for (i, f) in self.faces.iter().enumerate() {
            let base = vertices.len() as u32;
            let n = self.normal(i);
            ensure!(n.is_normalized(), "多边形法线退化");
            let u = n.any_orthonormal_vector();
            let v = n.cross(u);
            for (j, &id) in f.iter().enumerate() {
                let p = self.positions[id];
                let normal = if smooth && !split.contains(&id) {
                    normals[id].try_normalize().unwrap_or(n)
                } else {
                    n
                };
                let uv = self
                    .uv
                    .get(i)
                    .map(|a| a[j])
                    .unwrap_or(Vec2::new(p.dot(u), p.dot(v)));
                vertices.push(Vertex3D::new(
                    p.to_array(),
                    normal.to_array(),
                    uv.to_array(),
                ));
            }
            for tri in self.triangulate(i)? {
                indices.extend(tri.map(|j| base + j as u32));
            }
        }
        Ok(MeshData::from_parts(vertices, indices))
    }
    /// Join maximal planar regions only across continuous UV charts. Holes, pinches
    /// and overlarge faces stay triangulated instead of losing their interior.
    pub fn from_mesh(m: &MeshData, dissolve: bool) -> Result<Self> {
        let t = Topology::build(m)?;
        let uv = |h: usize| {
            Vec2::from_array(m.vertices[m.indices[3 * t.render_faces[h / 3] + h % 3] as usize].uv)
        };
        let mut result = Self {
            positions: t.positions.clone(),
            ..Default::default()
        };
        let mut seen = vec![false; t.faces.len()];
        let mut region = vec![usize::MAX; t.faces.len()];
        for seed in 0..t.faces.len() {
            if seen[seed] {
                continue;
            }
            let mut todo = vec![seed];
            let mut group = Vec::new();
            let n = t.normal(seed);
            while let Some(i) = todo.pop() {
                if std::mem::replace(&mut seen[i], true) {
                    continue;
                }
                group.push(i);
                region[i] = seed;
                if !dissolve {
                    continue;
                }
                for j in 3 * i..3 * i + 3 {
                    let h = &t.halves[j];
                    if let Some(k) = h.twin {
                        let b = &t.halves[k];
                        if !seen[b.face]
                            && t.normal(b.face).dot(n) > 0.999999
                            && uv(j) == uv(b.next)
                            && uv(h.next) == uv(k)
                        {
                            todo.push(b.face);
                        }
                    }
                }
            }
            let mut boundary = HashMap::new();
            let mut simple = true;
            for &i in &group {
                for j in 3 * i..3 * i + 3 {
                    let h = &t.halves[j];
                    if h.twin.is_none_or(|k| region[t.halves[k].face] != seed) {
                        simple &= boundary
                            .insert(h.origin, (t.halves[h.next].origin, uv(j)))
                            .is_none();
                    }
                }
            }
            let mut ring = Vec::new();
            let mut chart = Vec::new();
            if simple && (3..=512).contains(&boundary.len()) {
                let mut v = *boundary.keys().min().unwrap();
                while let Some((next, tex)) = boundary.remove(&v) {
                    ring.push(v);
                    chart.push(tex);
                    v = next;
                }
                simple = boundary.is_empty() && v == ring[0];
            } else {
                simple = false;
            }
            if simple {
                result.faces.push(ring);
                result.uv.push(chart);
            } else {
                for i in group {
                    result.faces.push(t.faces[i].to_vec());
                    result.uv.push((3 * i..3 * i + 3).map(uv).collect());
                }
            }
        }
        result.compact();
        result.validate()?;
        Ok(result)
    }
    pub(crate) fn compact(&mut self) {
        let used: BTreeSet<_> = self.faces.iter().flatten().copied().collect();
        let mut ids = vec![usize::MAX; self.positions.len()];
        self.positions = used
            .into_iter()
            .enumerate()
            .map(|(j, i)| {
                ids[i] = j;
                self.positions[i]
            })
            .collect();
        for i in self.faces.iter_mut().flatten() {
            *i = ids[*i];
        }
        self.creases.retain_mut(|edge| {
            *edge = edge.map(|i| ids[i]);
            !edge.contains(&usize::MAX)
        });
    }
}
