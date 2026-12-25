//! Offset bevel for closed polygon surfaces with convex trihedral corners.
//! Each oriented edge owns a row at its origin, starting on its left face.
//! All incident faces reuse those indices; there is no positional welding.

use crate::polygon::{Cage, key};
use anyhow::{Result, ensure};
use glam::{DVec3, Vec2, Vec3};
use std::collections::{BTreeMap, BTreeSet};

type Edge = [usize; 2];

/// Width is the perpendicular face offset. Profile 0.5 gives a circular
/// section at right angles. Clamp shortens the entire bevel uniformly.
pub fn bevel(
    c: &Cage,
    edges: &[[usize; 2]],
    width: f32,
    segments: u32,
    profile: f32,
    clamp: bool,
) -> Result<Cage> {
    ensure!(width.is_finite() && width > 0.0, "倒角宽度无效");
    ensure!((1..=12).contains(&segments), "倒角段数无效");
    ensure!((0.0..=1.0).contains(&profile), "倒角轮廓无效");
    ensure!(!edges.is_empty(), "未选择倒角边");
    ensure!(
        c.positions.len() <= 100_000
            && c.faces.len() <= 50_000
            && c.uv.len() <= c.faces.len()
            && c.creases.len() <= 100_000
            && edges.len() <= 100_000,
        "倒角数据过大"
    );
    let corners = c.faces.iter().map(Vec::len).sum::<usize>();
    ensure!(
        corners <= 200_000 && c.uv.iter().map(Vec::len).sum::<usize>() <= corners,
        "倒角数据过大"
    );
    c.validate()?;
    ensure!(
        c.uv.is_empty()
            || (c.uv.len() == c.faces.len()
                && c.uv.iter().zip(&c.faces).all(|(uv, f)| uv.len() == f.len())),
        "倒角纹理坐标不完整"
    );
    let selected: BTreeSet<_> = edges.iter().map(|&[a, b]| key(a, b)).collect();
    let mut fans = vec![Vec::new(); c.positions.len()];
    let mut halves = BTreeSet::new();
    for face in &c.faces {
        let n = face.len();
        ensure!(
            n >= 3 && face.iter().all(|&v| v < fans.len()),
            "倒角面索引错误"
        );
        for (i, &v) in face.iter().enumerate() {
            let next = face[(i + 1) % n];
            ensure!(halves.insert([v, next]), "边重复或面朝向错误");
            fans[v].push((next, face[(i + n - 1) % n]));
        }
    }
    ensure!(
        halves.iter().all(|&[a, b]| halves.contains(&[b, a])),
        "倒角需要封闭网格"
    );
    ensure!(selected.is_subset(&halves), "倒角边不存在");
    let mut degree = vec![0usize; fans.len()];
    for &[a, b] in &selected {
        degree[a] += 1;
        degree[b] += 1;
    }
    let n = segments as usize;
    let caps = degree.iter().filter(|&&d| d == 3).count();
    ensure!(
        corners + selected.len() * n * 8 + caps * n * n * 3 <= 400_000,
        "倒角结果过大"
    );

    // Lp sections: keep both extremes strictly curved, even for 12 samples.
    let power = 2.0_f64.powf(1.0 + (profile as f64 - 0.5) * 1.6);
    let mut net = Net::default();
    for (v, fan) in fans.iter().enumerate() {
        let d = degree[v];
        if d == 0 {
            let id = net.point(v, DVec3::ZERO);
            for &(to, _) in fan {
                net.rows.insert([v, to], vec![id]);
            }
            continue;
        }
        if fan.len() == 4 && d == 2 {
            let next = |a| fan.iter().find(|p| p.0 == a).map(|p| p.1);
            let mut ordered = None;
            for &(r0, r1) in fan {
                if let (Some(r2), Some(r3)) = (next(r1), next(r1).and_then(next)) {
                    let rays = [r0, r1, r2, r3];
                    if next(r3) == Some(r0)
                        && (0..4).all(|i| (i + 1..4).all(|j| rays[i] != rays[j]))
                        && selected.contains(&key(v, r0))
                        && selected.contains(&key(v, r2))
                    {
                        ordered = Some(rays);
                        break;
                    }
                }
            }
            let rays = ordered.ok_or_else(|| anyhow::anyhow!("四邻接顶点仅支持对穿边倒角"))?;
            let origin = c.positions[v].as_dvec3();
            let dirs = rays.map(|i| (c.positions[i].as_dvec3() - origin).normalize_or_zero());
            let n01 = dirs[0].cross(dirs[1]);
            let n12 = dirs[1].cross(dirs[2]);
            let n23 = dirs[2].cross(dirs[3]);
            let n30 = dirs[3].cross(dirs[0]);
            ensure!(
                [n01, n12, n23, n30].iter().all(|n| n.length() > 1e-6),
                "四邻接倒角面退化"
            );
            ensure!(
                n01.normalize().dot(dirs[3]) < -1e-6
                    && n12.normalize().dot(dirs[3]) < -1e-6
                    && n23.normalize().dot(dirs[1]) < -1e-6
                    && n30.normalize().dot(dirs[1]) < -1e-6,
                "倒角需要外向凸角"
            );
            net.pass_through_4(v, rays, dirs, n, power);
            continue;
        }
        ensure!(fan.len() == 3 && d <= 3, "倒角端点需连接三条边");
        // Start immediately after the unselected sector, so rays 0..d
        // are selected. Each (outgoing, incoming) pair is one face sector.
        let next = |a| fan.iter().find(|p| p.0 == a).map(|p| p.1);
        let mut ordered = None;
        for &(a, b) in fan {
            if let Some(z) = next(b) {
                let rays = [a, b, z];
                if next(z) == Some(a)
                    && a != b
                    && b != z
                    && a != z
                    && rays[..d].iter().all(|&r| selected.contains(&key(v, r)))
                {
                    ordered = Some(rays);
                    break;
                }
            }
        }
        let rays = ordered.ok_or_else(|| anyhow::anyhow!("顶点邻接错误"))?;
        let origin = c.positions[v].as_dvec3();
        let dirs = rays.map(|i| (c.positions[i].as_dvec3() - origin).normalize_or_zero());
        ensure!(
            dirs[0].cross(dirs[1]).dot(dirs[2]) < -1e-6,
            "倒角需要外向凸角"
        );
        net.corner(v, rays, dirs, d, n, power);
    }
    let limit = net.limit(c);
    ensure!(clamp || (width as f64) < limit, "倒角宽度过大");
    let w = if clamp {
        (width as f64).min(0.98 * limit)
    } else {
        width as f64
    };
    let mut out = Cage::default();
    out.positions = net
        .points
        .iter()
        .map(|&(v, delta)| (c.positions[v].as_dvec3() + delta * w).as_vec3())
        .collect();
    ensure!(out.positions.iter().all(|p| p.is_finite()), "倒角坐标溢出");
    net.trim_faces(c, &mut out, &degree)?;
    let textured = !c.uv.is_empty();
    for &[a, b] in &selected {
        net.strip(&mut out, a, b, textured)?;
    }
    for tri in net.caps {
        let [a, b, c] = tri.map(|p| out.positions[p.0].as_dvec3());
        ensure!((b - a).cross(c - a).length_squared() > 0.0, "倒角端面退化");
        out.faces.push(tri.map(|p| p.0).to_vec());
        if textured {
            out.uv.push(tri.map(|p| p.1).to_vec());
        }
    }
    for &[a, b] in &c.creases {
        if !selected.contains(&key(a, b)) {
            ensure!(halves.contains(&[a, b]), "折痕边不存在");
            out.creases
                .push(key(net.rows[&[a, b]][0], net.rows[&[b, a]][0]));
        }
    }
    out.validate()?;
    Ok(out)
}

#[derive(Default)]
struct Net {
    // Displacements are linear in width until two opposing rows collide.
    points: Vec<(usize, DVec3)>,
    rows: BTreeMap<Edge, Vec<usize>>,
    cuts: BTreeMap<Edge, Vec<usize>>,
    caps: Vec<[(usize, Vec2); 3]>,
}

impl Net {
    fn point(&mut self, v: usize, delta: DVec3) -> usize {
        self.points.push((v, delta));
        self.points.len() - 1
    }

    fn corner(&mut self, v: usize, rays: [usize; 3], r: [DVec3; 3], d: usize, n: usize, p: f64) {
        // Face i lies opposite ray i. Intersecting the two unit offset
        // lines on it advances by csc(angle) along each incident ray.
        let s = [0usize, 1, 2].map(|i| 1.0 / r[(i + 1) % 3].cross(r[(i + 2) % 3]).length());
        let keys = rays.map(|to| [v, to]);
        if d < 3 {
            let (a, b) = if d == 1 {
                (r[1] * s[2], r[2] * s[1])
            } else {
                // Two strips share one complete miter. If the offsets on
                // the remaining ray differ, use the nearer intersection.
                ((r[0] + r[1]) * s[2], r[2] * s[0].min(s[1]))
            };
            let mut row = Vec::with_capacity(n + 1);
            for i in 0..=n {
                let u = section([n - i, i, 0], p);
                row.push(self.point(v, a * (1.0 - u[1]) + b * (1.0 - u[0])));
            }
            let rev = row.iter().rev().copied().collect();
            if d == 1 {
                // The opposite uncut face must follow the entire end arc,
                // rather than leaving a straight edge across the strip.
                self.cuts.insert(keys[1], rev);
                self.rows.insert(keys[1], vec![row[0]]);
            } else {
                self.rows.insert(keys[1], rev);
            }
            self.rows.insert(keys[2], vec![row[n]]);
            self.rows.insert(keys[0], row);
            return;
        }

        // Triangular lattice on a rounded octant in the local ray basis.
        // Each boundary is exactly the corresponding strip's section.
        let mut grid = vec![vec![(0, Vec2::ZERO); n + 1]; n + 1];
        for i in 0..=n {
            for j in 0..=n - i {
                let t = [n - i - j, i, j];
                let u = section(t, p);
                let mut delta = DVec3::ZERO;
                for k in 0..3 {
                    let (a, b) = ((k + 1) % 3, (k + 2) % 3);
                    if t[k] < n {
                        let scale = (s[a] * t[a] as f64 + s[b] * t[b] as f64) / (n - t[k]) as f64;
                        delta += r[k] * ((1.0 - u[k]) * scale);
                    }
                }
                grid[i][j] = (
                    self.point(v, delta),
                    Vec2::new(i as f32, j as f32) / n as f32,
                );
            }
        }
        for i in 0..n {
            for j in 0..n - i {
                let (b, c) = (grid[i + 1][j], grid[i][j + 1]);
                self.caps.push([grid[i][j], b, c]);
                if i + j + 1 < n {
                    self.caps.push([b, grid[i + 1][j + 1], c]);
                }
            }
        }
        self.rows
            .insert(keys[0], (0..=n).map(|i| grid[i][n - i].0).collect());
        self.rows
            .insert(keys[1], (0..=n).map(|i| grid[0][i].0).collect());
        self.rows
            .insert(keys[2], (0..=n).map(|i| grid[n - i][0].0).collect());
    }

    fn pass_through_4(&mut self, v: usize, rays: [usize; 4], r: [DVec3; 4], n: usize, p: f64) {
        let s01 = 1.0 / r[0].cross(r[1]).length();
        let s12 = 1.0 / r[1].cross(r[2]).length();
        let s23 = 1.0 / r[2].cross(r[3]).length();
        let s30 = 1.0 / r[3].cross(r[0]).length();
        let a = r[1] * s01.min(s12);
        let b = r[3] * s23.min(s30);
        let mut row = Vec::with_capacity(n + 1);
        for i in 0..=n {
            let u = section([n - i, i, 0], p);
            row.push(self.point(v, a * (1.0 - u[1]) + b * (1.0 - u[0])));
        }
        let rev = row.iter().rev().copied().collect();
        self.rows.insert([v, rays[1]], vec![row[0]]);
        self.rows.insert([v, rays[3]], vec![row[n]]);
        self.rows.insert([v, rays[0]], row);
        self.rows.insert([v, rays[2]], rev);
    }

    fn limit(&self, c: &Cage) -> f64 {
        let mut limit = f64::INFINITY;
        for (&[a, b], row) in &self.rows {
            if a >= b {
                continue;
            }
            let axis = c.positions[b].as_dvec3() - c.positions[a].as_dvec3();
            for (&i, &j) in row.iter().zip(self.rows[&[b, a]].iter().rev()) {
                let shrink = (self.points[i].1 - self.points[j].1).dot(axis);
                if shrink > 0.0 {
                    limit = limit.min(axis.length_squared() / shrink);
                }
            }
        }
        limit
    }

    fn trim_faces(&self, c: &Cage, out: &mut Cage, degree: &[usize]) -> Result<()> {
        for (f, face) in c.faces.iter().enumerate() {
            let mut ids = Vec::with_capacity(face.len());
            let mut uv = Vec::new();
            let n = face.len();
            for (i, &v) in face.iter().enumerate() {
                let edge = [v, face[(i + 1) % n]];
                let run = self
                    .cuts
                    .get(&edge)
                    .map(Vec::as_slice)
                    .unwrap_or_else(|| &self.rows[&edge][..1]);
                for &id in run {
                    ids.push(id);
                    if !c.uv.is_empty() {
                        let old = &c.uv[f];
                        let tex = if degree[v] == 0 {
                            old[i]
                        } else {
                            // Transport UV by the two face tangents at this
                            // corner, independently on either side of a seam.
                            let (j, k) = ((i + 1) % n, (i + n - 1) % n);
                            let origin = c.positions[v].as_dvec3();
                            let x = c.positions[face[j]].as_dvec3() - origin;
                            let y = c.positions[face[k]].as_dvec3() - origin;
                            let z = x.cross(y);
                            let delta = out.positions[id].as_dvec3() - origin;
                            let a = delta.cross(y).dot(z) / z.length_squared();
                            let b = x.cross(delta).dot(z) / z.length_squared();
                            old[i] + (old[j] - old[i]) * a as f32 + (old[k] - old[i]) * b as f32
                        };
                        ensure!(tex.is_finite(), "倒角纹理坐标无效");
                        uv.push(tex);
                    }
                }
            }
            if face.iter().any(|&v| degree[v] != 0) {
                let normal = check_face(&c.positions, face)?;
                ensure!(
                    check_face(&out.positions, &ids)?.dot(normal) > 0.99,
                    "倒角面翻转"
                );
            }
            out.faces.push(ids);
            if !c.uv.is_empty() {
                out.uv.push(uv);
            }
        }
        Ok(())
    }

    fn strip(&self, out: &mut Cage, a: usize, b: usize, textured: bool) -> Result<()> {
        let (left, right) = (&self.rows[&[a, b]], &self.rows[&[b, a]]);
        let n = left.len() - 1;
        for i in 0..n {
            let ids = [left[i], left[i + 1], right[n - i - 1], right[n - i]];
            let [p, q, r, s] = ids.map(|id| out.positions[id].as_dvec3());
            let u = (q - p).cross(r - p).normalize_or_zero();
            let v = (r - p).cross(s - p).normalize_or_zero();
            ensure!(u.dot(v) > 0.0, "倒角带翻转");
            let (lo, hi) = (i as f32 / n as f32, (i + 1) as f32 / n as f32);
            let tex = [
                Vec2::new(0.0, lo),
                Vec2::new(0.0, hi),
                Vec2::new(1.0, hi),
                Vec2::new(1.0, lo),
            ];
            if u.dot(v) < 0.999999 || check_face(&out.positions, &ids).is_err() {
                // Unequal miter widths can produce a twisted quad.
                for tri in [[0usize, 1, 2], [0, 2, 3]] {
                    out.faces.push(tri.map(|k| ids[k]).to_vec());
                    if textured {
                        out.uv.push(tri.map(|k| tex[k]).to_vec());
                    }
                }
            } else {
                out.faces.push(ids.to_vec());
                if textured {
                    out.uv.push(tex.to_vec());
                }
            }
        }
        Ok(())
    }
}

fn section(t: [usize; 3], power: f64) -> [f64; 3] {
    if t.iter().filter(|&&k| k != 0).count() == 1 {
        return t.map(|k| if k == 0 { 0.0 } else { 1.0 });
    }
    let x = t.map(|k| k as f64);
    let sum: f64 = x.iter().map(|v| v.powf(power)).sum();
    let length = sum.powf(1.0 / power);
    x.map(|v| (v / length).min(1.0))
}

// Positive local turns alone don't exclude a self-crossing star. A simple
// convex face turns through exactly one revolution in its support plane.
fn check_face(pos: &[Vec3], ids: &[usize]) -> Result<DVec3> {
    let n = ids.len();
    let at = |i: usize| pos[ids[i % n]].as_dvec3();
    let origin = at(0);
    let mut area = DVec3::ZERO;
    let mut scale = 0.0_f64;
    for i in 0..n {
        let a = at(i) - origin;
        area += a.cross(at(i + 1) - origin);
        scale = scale.max(a.length());
    }
    let normal = area.normalize_or_zero();
    let mut turn = 0.0;
    for i in 0..n {
        ensure!(
            (at(i) - origin).dot(normal).abs() <= 1e-5 * scale,
            "倒角需要平面多边形"
        );
        let x = at(i + 1) - at(i);
        let y = at(i + 2) - at(i + 1);
        let sin = x.cross(y).dot(normal);
        ensure!(sin > 0.0, "倒角面非凸或退化");
        turn += sin.atan2(x.dot(y));
    }
    ensure!((turn - std::f64::consts::TAU).abs() < 1e-3, "倒角面自交");
    Ok(normal)
}

#[cfg(test)]
mod tests {
    use super::*;

    // CCW footprint extruded along +Z; vertex i+n is directly above i.
    fn prism(base: &[[f32; 2]]) -> Cage {
        let mut c = Cage::default();
        let n = base.len();
        for z in [-1.0, 1.0] {
            for &[x, y] in base {
                c.positions.push(Vec3::new(x, y, z));
            }
        }
        c.faces.push((0..n).rev().collect());
        c.faces.push((n..2 * n).collect());
        for i in 0..n {
            let j = (i + 1) % n;
            c.faces.push(vec![i, j, j + n, i + n]);
        }
        c
    }

    fn cube() -> Cage {
        prism(&[[-1., -1.], [1., -1.], [1., 1.], [-1., 1.]])
    }

    fn watertight(c: &Cage) {
        let mut halves = BTreeSet::new();
        let mut used = BTreeSet::new();
        for face in &c.faces {
            check_face(&c.positions, face).unwrap();
            for (i, &a) in face.iter().enumerate() {
                let b = face[(i + 1) % face.len()];
                assert!(halves.insert([a, b]));
                assert_ne!(c.positions[a], c.positions[b]);
                used.insert(a);
            }
        }
        for &[a, b] in &halves {
            assert!(halves.contains(&[b, a]));
        }
        assert_eq!(used.len(), c.positions.len());
        assert_eq!(used.len() + c.faces.len(), halves.len() / 2 + 2);
    }

    #[test]
    fn one_edge_inserts_both_end_arcs_and_transports_uv() {
        let mut c = cube();
        c.uv = c
            .faces
            .iter()
            .map(|f| f.iter().map(|&i| c.positions[i].truncate()).collect())
            .collect();
        c.creases = vec![[0, 1], [0, 4]];
        let b = bevel(&c, &[[4, 0]], 0.2, 4, 0.5, false).unwrap();
        watertight(&b);
        assert_eq!(b.faces.len(), 10);
        assert_eq!(b.positions.len(), 16);
        assert_eq!(b.creases.len(), 1);
        assert!(b.edges().contains(&b.creases[0]));
        assert_eq!(b.uv.len(), b.faces.len());
        for f in 0..2 {
            assert_eq!(b.faces[f].len(), 8);
            for (&id, &uv) in b.faces[f].iter().zip(&b.uv[f]) {
                assert!(uv.distance(b.positions[id].truncate()) < 1e-6);
            }
        }
        assert!(b.positions.iter().any(|p| {
            let mid = -0.8 - 0.2 * std::f32::consts::FRAC_1_SQRT_2;
            p.distance(Vec3::new(mid, mid, 1.0)) < 1e-6
        }));
    }

    #[test]
    fn loop_shares_miter_rows_without_extra_caps() {
        let ring = [[0, 1], [1, 2], [2, 3], [3, 0]];
        let b = bevel(&cube(), &ring, 0.25, 3, 0.5, true).unwrap();
        watertight(&b);
        assert_eq!(b.positions.len(), 4 + 4 * 4);
        assert_eq!(b.faces.len(), 6 + 4 * 3);
        assert!(b.uv.is_empty());
    }

    #[test]
    fn all_edges_round_the_octants() {
        let c = cube();
        for n in [1, 4, 12] {
            let b = bevel(&c, &c.edges(), 0.2, n, 0.5, false).unwrap();
            watertight(&b);
            assert_eq!(b.faces.len(), (6 + 12 * n + 8 * n * n) as usize);
            for p in b.positions {
                let offset = p.abs() - Vec3::splat(0.8);
                assert!((offset.length() - 0.2).abs() < 1e-5);
            }
        }
    }

    #[test]
    fn triangular_prism_mixed_and_full_selection() {
        let c = prism(&[[-1.0, 0.0], [1.0, 0.0], [0.25, 1.5]]);
        let mixed = [[0, 1], [0, 2], [0, 3], [1, 4]];
        for profile in [0.0, 0.5, 1.0] {
            for edges in [mixed.to_vec(), c.edges()] {
                let b = bevel(&c, &edges, 0.1, 4, profile, true).unwrap();
                watertight(&b);
            }
        }
    }

    #[test]
    fn invalid_selection_width_and_open_input() {
        let mut c = cube();
        let all = c.edges();
        assert!(bevel(&c, &all, 5.0, 3, 0.5, false).is_err());
        watertight(&bevel(&c, &all, 5.0, 3, 0.5, true).unwrap());
        assert!(bevel(&c, &[[0, 2]], 0.1, 1, 0.5, false).is_err());
        assert!(bevel(&c, &all, f32::NAN, 3, 0.5, true).is_err());
        assert!(bevel(&c, &all, 0.1, 13, 0.5, true).is_err());
        assert!(bevel(&c, &all, 0.1, 1, 1.1, true).is_err());
        c.faces.pop();
        assert!(bevel(&c, &all, 0.1, 3, 0.5, true).is_err());
    }

    #[test]
    fn bevel_across_four_valence_loop_cut_preserves_uv_and_creases() {
        let mut c = cube();
        c.uv = c
            .faces
            .iter()
            .map(|f| {
                f.iter()
                    .map(|&i| Vec2::new(c.positions[i].x + c.positions[i].z, c.positions[i].y))
                    .collect()
            })
            .collect();
        // Loop cut across X=0 splits top/bottom/front/back faces, creating 4-valence junctions.
        let top_edge = c
            .edges()
            .into_iter()
            .find(|&[a, b]| {
                c.positions[a].y > 0.5
                    && c.positions[b].y > 0.5
                    && c.positions[a].z > 0.5
                    && c.positions[b].z > 0.5
            })
            .unwrap();
        let mut cut = c;
        cut.cut_strip(top_edge, 0.5).unwrap();
        // Pick a cross edge on the cut ring as a sharp crease, and bevel the split top-front edge.
        let cross_crease = cut
            .edges()
            .into_iter()
            .find(|&[a, b]| {
                cut.positions[a].x.abs() < 1e-4
                    && cut.positions[b].x.abs() < 1e-4
                    && cut.positions[a].y > 0.5
                    && cut.positions[b].y > 0.5
            })
            .unwrap();
        cut.creases.push(cross_crease);
        let split_edges: Vec<[usize; 2]> = cut
            .edges()
            .into_iter()
            .filter(|&[a, b]| {
                cut.positions[a].y > 0.5
                    && cut.positions[b].y > 0.5
                    && cut.positions[a].z > 0.5
                    && cut.positions[b].z > 0.5
            })
            .collect();
        assert_eq!(split_edges.len(), 2);
        let beveled = bevel(&cut, &split_edges, 0.15, 3, 0.5, true).unwrap();
        watertight(&beveled);
        assert_eq!(beveled.uv.len(), beveled.faces.len());
        assert_eq!(beveled.creases.len(), 1);
        assert!(beveled.edges().contains(&beveled.creases[0]));
    }
}
