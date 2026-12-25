//! Catmull-Clark on indexed polygon cages. UVs are face-varying, not vertex data.

use std::collections::BTreeMap;

use anyhow::{Result, ensure};
use glam::{DVec2, DVec3, Vec3};

use crate::polygon::{Cage, key};

const MAX_QUADS: usize = 125_000;

/// Refine once per level, retaining old vertex indices. Zero levels is a validated copy.
/// `simple` splits faces without smoothing. Boundaries are implicitly sharp; explicitly
/// marked creases additionally produce two marked children per level.
pub fn subdivide(c: &Cage, levels: u32, simple: bool) -> Result<Cage> {
    preflight(c, levels)?;
    c.validate()?;
    if levels == 0 {
        return Ok(c.clone());
    }
    let mut result = step(c, simple)?;
    for _ in 1..levels {
        crate::eval_guard::check_cancelled()?;
        result = step(&result, simple)?;
    }
    result.validate()?;
    Ok(result)
}

// First pass: one quad per corner. Later passes: four quads per parent.
// Limit even unused vertices and zero-level copies before validation or allocation.
fn preflight(c: &Cage, levels: u32) -> Result<()> {
    let limit = if levels == 0 {
        4 * MAX_QUADS
    } else {
        MAX_QUADS
    };
    ensure!(!c.faces.is_empty(), "缺少细分面");
    ensure!(
        c.positions.len() <= limit && c.faces.len() <= MAX_QUADS && c.creases.len() <= limit,
        "细分输入过大"
    );
    ensure!(
        c.uv.is_empty() || c.uv.len() == c.faces.len(),
        "UV 面数不符"
    );
    let mut count = 0;
    for (i, face) in c.faces.iter().enumerate() {
        ensure!(face.len() >= 3, "面顶点不足");
        ensure!(face.len() <= limit - count, "细分面数超限");
        count += face.len();
        ensure!(face.iter().all(|&v| v < c.positions.len()), "顶点索引越界");
        if let Some(uv) = c.uv.get(i) {
            ensure!(uv.len() == face.len(), "UV 角数不符");
        }
    }
    for _ in 1..levels {
        ensure!(count <= MAX_QUADS / 4, "细分面数超限");
        count *= 4;
    }
    Ok(())
}

#[derive(Default)]
struct Edge {
    // Flat corner indices at the two endpoints in key order. Taken on pairing.
    unpaired: Option<[usize; 2]>,
    face_sum: DVec3,
    crease: bool,
    point: usize,
}

#[derive(Clone, Default)]
struct Ring {
    face_sum: DVec3,
    mid_sum: DVec3,
    degree: usize,
    sharp_sum: DVec3,
    sharp_count: usize,
}

impl Ring {
    fn smooth(&self, p: Vec3) -> Vec3 {
        let p = p.as_dvec3();
        let n = self.degree as f64;
        match self.sharp_count {
            // A single sharp edge ends in a dart: use the ordinary smooth mask.
            0 | 1 if self.degree > 0 => {
                let f = self.face_sum / n;
                let r = self.mid_sum / n;
                ((f + 2.0 * r + (n - 3.0) * p) / n).as_vec3()
            }
            2 => ((6.0 * p + self.sharp_sum) / 8.0).as_vec3(),
            _ => p.as_vec3(), // Crease junction or unused vertex.
        }
    }
}

// Corners meeting across an edge belong to the same fan. Path compression
// keeps the check iterative even for large valences and arbitrary face order.
fn root(parents: &mut [usize], mut i: usize) -> usize {
    while parents[i] != i {
        parents[i] = parents[parents[i]];
        i = parents[i];
    }
    i
}

fn collect_edges(c: &Cage, centers: &[DVec3]) -> Result<BTreeMap<[usize; 2], Edge>> {
    use std::collections::btree_map::Entry;

    let corners: usize = c.faces.iter().map(Vec::len).sum();
    let mut parents: Vec<_> = (0..corners).collect();
    let mut edges = BTreeMap::new();
    let mut base = 0;
    for (face, &center) in c.faces.iter().zip(centers) {
        for (i, &a) in face.iter().enumerate() {
            let j = (i + 1) % face.len();
            let b = face[j];
            let mut ends = [base + i, base + j];
            if a > b {
                ends.swap(0, 1);
            }
            match edges.entry(key(a, b)) {
                Entry::Vacant(slot) => {
                    slot.insert(Edge {
                        unpaired: Some(ends),
                        face_sum: center,
                        ..Edge::default()
                    });
                }
                Entry::Occupied(mut slot) => {
                    let edge = slot.get_mut();
                    let Some(other) = edge.unpaired.take() else {
                        anyhow::bail!("非流形边");
                    };
                    for (x, y) in ends.into_iter().zip(other) {
                        let left = root(&mut parents, x);
                        let right = root(&mut parents, y);
                        parents[left] = right;
                    }
                    edge.face_sum += center;
                }
            }
        }
        base += face.len();
    }
    let mut fans = vec![None; c.positions.len()];
    for (corner, &v) in c.faces.iter().flatten().enumerate() {
        let id = root(&mut parents, corner);
        ensure!(*fans[v].get_or_insert(id) == id, "非流形顶点");
    }
    for &[a, b] in &c.creases {
        let Some(edge) = edges.get_mut(&key(a, b)) else {
            anyhow::bail!("折痕边不存在");
        };
        edge.crease = true;
    }
    Ok(edges)
}

fn step(c: &Cage, simple: bool) -> Result<Cage> {
    let pos = |v: usize| c.positions[v].as_dvec3();
    let corners: usize = c.faces.iter().map(Vec::len).sum();
    let mut rings = vec![Ring::default(); c.positions.len()];
    let mut centers = Vec::with_capacity(c.faces.len());
    for face in &c.faces {
        let center = face.iter().map(|&v| pos(v)).sum::<DVec3>() / face.len() as f64;
        centers.push(center);
        for &v in face {
            rings[v].face_sum += center;
        }
    }
    let mut edges = collect_edges(c, &centers)?;
    let mut out = Cage {
        positions: Vec::with_capacity(c.positions.len() + edges.len() + centers.len()),
        faces: Vec::with_capacity(corners),
        uv: Vec::with_capacity(if c.uv.is_empty() { 0 } else { corners }),
        creases: Vec::with_capacity(c.creases.len() * 2),
    };
    out.positions.extend_from_slice(&c.positions);
    for (&[a, b], edge) in &mut edges {
        let mid = (pos(a) + pos(b)) * 0.5;
        let sharp = edge.crease || edge.unpaired.is_some();
        let point = if simple || sharp {
            mid
        } else {
            (2.0 * mid + edge.face_sum) * 0.25
        };
        edge.point = out.positions.len();
        out.positions.push(point.as_vec3());
        if edge.crease {
            out.creases.extend([[a, edge.point], [b, edge.point]]);
        }
        for (v, neighbor) in [(a, b), (b, a)] {
            let ring = &mut rings[v];
            ring.degree += 1;
            ring.mid_sum += mid;
            if sharp {
                ring.sharp_count += 1;
                ring.sharp_sum += pos(neighbor);
            }
        }
    }
    out.creases.sort_unstable();
    if !simple {
        for (p, ring) in out.positions.iter_mut().zip(rings) {
            *p = ring.smooth(*p);
        }
    }
    let face_start = out.positions.len();
    out.positions
        .extend(centers.into_iter().map(|p| p.as_vec3()));
    for (f, face) in c.faces.iter().enumerate() {
        let n = face.len();
        let chart = c.uv.get(f).map(|uv| {
            let center = uv.iter().map(|p| p.as_dvec2()).sum::<DVec2>() / n as f64;
            (uv, center.as_vec2())
        });
        for (i, &v) in face.iter().enumerate() {
            let prev = (i + n - 1) % n;
            let next = (i + 1) % n;
            out.faces.push(vec![
                v,
                edges[&key(v, face[next])].point,
                face_start + f,
                edges[&key(v, face[prev])].point,
            ]);
            if let Some((uv, center)) = chart {
                let mid = |j: usize| ((uv[i].as_dvec2() + uv[j].as_dvec2()) * 0.5).as_vec2();
                out.uv.push(vec![uv[i], mid(next), center, mid(prev)]);
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec2;

    fn cube() -> Cage {
        Cage {
            positions: vec![
                Vec3::new(-1., -1., -1.),
                Vec3::new(1., -1., -1.),
                Vec3::new(1., 1., -1.),
                Vec3::new(-1., 1., -1.),
                Vec3::new(-1., -1., 1.),
                Vec3::new(1., -1., 1.),
                Vec3::new(1., 1., 1.),
                Vec3::new(-1., 1., 1.),
            ],
            faces: vec![
                vec![0, 3, 2, 1],
                vec![4, 5, 6, 7],
                vec![0, 1, 5, 4],
                vec![1, 2, 6, 5],
                vec![2, 3, 7, 6],
                vec![3, 0, 4, 7],
            ],
            ..Cage::default()
        }
    }

    #[test]
    fn exact_cube_masks() {
        let c = cube();
        let s = subdivide(&c, 1, false).unwrap();
        assert_eq!((s.positions.len(), s.faces.len()), (26, 24));
        for (i, p) in c.positions.iter().enumerate() {
            assert_eq!(s.positions[i], *p * (5.0 / 9.0));
        }
        let q = &s.faces[0];
        assert_eq!(s.positions[q[1]], Vec3::new(-0.75, 0., -0.75));
        assert_eq!(s.positions[q[2]], Vec3::NEG_Z);
        assert_eq!(s.positions[q[3]], Vec3::new(0., -0.75, -0.75));
        assert!(s.uv.is_empty());
    }

    #[test]
    fn regular_interior_uses_the_old_vertex_weight() {
        let mut c = Cage {
            positions: (0..9)
                .map(|i| Vec3::new((i % 3) as f32, (i / 3) as f32, 0.))
                .collect(),
            faces: [0, 1, 3, 4].map(|i| vec![i, i + 1, i + 4, i + 3]).to_vec(),
            ..Cage::default()
        };
        c.positions[4].z = 1.;
        let s = subdivide(&c, 1, false).unwrap();
        assert_eq!(s.positions[4], Vec3::new(1., 1., 9.0 / 16.0));
    }

    #[test]
    fn boundary_is_a_cubic_curve() {
        let c = Cage {
            positions: vec![Vec3::ZERO, Vec3::X, Vec3::X + Vec3::Y, Vec3::Y],
            faces: vec![vec![0, 1, 2, 3]],
            ..Cage::default()
        };
        let s = subdivide(&c, 1, false).unwrap();
        assert_eq!(s.positions[0], Vec3::new(0.125, 0.125, 0.));
        assert_eq!(s.positions[s.faces[0][1]], Vec3::X * 0.5);
        assert!(s.creases.is_empty());
        let t = subdivide(&c, 2, false).unwrap();
        assert_eq!(t.positions[0], Vec3::new(0.15625, 0.15625, 0.));
        assert_eq!(t.positions[s.faces[0][1]], Vec3::new(0.5, 0.03125, 0.));
    }

    #[test]
    fn simple_splits_without_relaxation() {
        let c = cube();
        let s = subdivide(&c, 2, true).unwrap();
        assert_eq!(s.faces.len(), 96);
        assert_eq!(&s.positions[..8], &c.positions[..]);
        assert_eq!(s.positions[s.faces[0][1]], Vec3::new(-1., -0.5, -1.));
        assert_eq!(s.positions[s.faces[0][2]], Vec3::new(-0.5, -0.5, -1.));
        assert_eq!(subdivide(&c, 0, false).unwrap().faces, c.faces);
    }

    #[test]
    fn sharp_chain_dart_and_junction() {
        let mut c = cube();
        c.creases = vec![[0, 1], [0, 3]];
        let s = subdivide(&c, 1, false).unwrap();
        assert_eq!(s.positions[0], Vec3::new(-0.75, -0.75, -1.));
        assert_eq!(s.positions[1], c.positions[1] * (5.0 / 9.0));
        let m = s.faces[0][3];
        assert_eq!(s.positions[m], Vec3::new(0., -1., -1.));
        assert_eq!(s.creases.len(), 4);
        assert!(s.creases.contains(&[0, m]) && s.creases.contains(&[1, m]));
        let t = subdivide(&c, 2, false).unwrap();
        assert_eq!(t.creases.len(), 8);
        assert_eq!(t.positions[0], Vec3::new(-0.6875, -0.6875, -1.));
        c.creases.push([0, 4]);
        assert_eq!(
            subdivide(&c, 1, false).unwrap().positions[0],
            c.positions[0]
        );
    }

    #[test]
    fn mixed_faces_share_geometry_but_not_uvs() {
        let mut c = Cage {
            positions: vec![
                Vec3::ZERO,
                Vec3::X,
                Vec3::X + Vec3::Y,
                Vec3::Y,
                Vec3::new(-1., 0.5, 0.),
                Vec3::new(2., 0., 0.),
                Vec3::new(2.5, 0.5, 0.),
                Vec3::new(2., 1., 0.),
            ],
            faces: vec![vec![0, 1, 2, 3], vec![0, 3, 4], vec![1, 5, 6, 7, 2]],
            ..Cage::default()
        };
        c.uv = c
            .faces
            .iter()
            .map(|face| face.iter().map(|&v| c.positions[v].truncate()).collect())
            .collect();
        for p in &mut c.uv[1] {
            p.x += 10.0;
        }
        let s = subdivide(&c, 1, false).unwrap();
        assert_eq!((s.positions.len(), s.faces.len(), s.uv.len()), (21, 12, 12));
        assert!(s.faces.iter().all(|q| q.len() == 4));
        let shared = s.faces[0][3];
        assert_eq!(s.faces[4][1], shared);
        assert_eq!(s.positions[shared], Vec3::new(1.0 / 24.0, 0.5, 0.));
        assert_eq!(s.uv[0][3], Vec2::new(0., 0.5));
        assert_eq!(s.uv[4][1], Vec2::new(10., 0.5));
        assert_eq!(s.uv[4][0], c.uv[1][0]);
        assert_eq!(s.uv[7][2], Vec2::new(1.7, 0.5));
    }

    #[test]
    fn bounded_and_validated_before_refinement() {
        let mut c = cube();
        assert!(preflight(&c, 7).is_ok()); // 98,304 quads
        assert!(subdivide(&c, 8, true).is_err());
        assert!(subdivide(&c, u32::MAX, false).is_err());
        c.uv = vec![vec![Vec2::ZERO; 3]; 6];
        assert!(subdivide(&c, 1, true).is_err());
        c.uv.clear();
        c.creases.push([0, 6]);
        assert!(subdivide(&c, 1, false).is_err());
        c.creases.clear();
        c.faces.push(vec![0, 1, 6]);
        assert!(subdivide(&c, 1, true).is_err());
        c.faces = vec![vec![0, 1, 2], vec![0, 4, 7]];
        assert!(subdivide(&c, 1, false).is_err());
    }
}
