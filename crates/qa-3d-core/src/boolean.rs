//! Closed-solid CSG. Positions are welded independently of render corners (UV seams).
use crate::{MeshData, Vertex3D};
use anyhow::{Context, Result, ensure};
use glam::{DVec2, DVec3, Vec2, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BooleanOp {
    Union,
    Difference,
    Intersection,
}

/// Operands must already be in the same space. Empty results aren't editable solids.
pub fn boolean(a: &MeshData, b: &MeshData, op: BooleanOp) -> Result<MeshData> {
    let scale = extent(a)?.max(extent(b)?);
    let mut last_err = None;
    for factor in [2e-7, 1e-6, 5e-6] {
        crate::eval_guard::check_cancelled()?;
        match boolean_with_eps(a, b, op, scale * factor) {
            Ok(mesh) => return Ok(mesh),
            Err(err) => {
                let msg = err.to_string();
                let retryable =
                    msg.contains("精度") || msg.contains("退化") || msg.contains("绕序");
                if !retryable {
                    return Err(err);
                }
                last_err = Some(err);
            }
        }
    }
    Err(last_err.unwrap())
}

fn boolean_with_eps(a: &MeshData, b: &MeshData, op: BooleanOp, eps: f64) -> Result<MeshData> {
    let mut work = Work {
        eps,
        left: 40_000_000,
        splits: 24_000,
    };
    let a = input(a, &mut work)?;
    let b = input(b, &mut work)?;
    let bounds = |polys: &[Poly]| {
        let (mut lo, mut hi) = (DVec3::splat(f64::INFINITY), DVec3::splat(f64::NEG_INFINITY));
        for v in polys.iter().flat_map(|poly| &poly.v) {
            lo = lo.min(v.p);
            hi = hi.max(v.p);
        }
        (lo, hi)
    };
    let (al, ah) = bounds(&a);
    let (bl, bh) = bounds(&b);
    if (al.max(bl) - ah.min(bh)).max_element() > work.eps {
        ensure!(op != BooleanOp::Intersection, "布尔实体为空");
        let mut out = a;
        if op == BooleanOp::Union {
            out.extend(b);
        }
        return stitch(out, &mut work);
    }
    let ta = tree(a.clone(), &mut work)?;
    let tb = tree(b.clone(), &mut work)?;

    // Evaluate A just outside for union and just inside otherwise. This gives
    // A ownership of coincident boundary patches. B must pass on BOTH sides:
    // even oppositely oriented coplanars then disappear at a shared interface.
    let offset = if op == BooleanOp::Union { 1.0 } else { -1.0 };
    let mut out = clip(a, &tb, op == BooleanOp::Intersection, offset, &mut work)?;
    let inside = op != BooleanOp::Union;
    let b = clip(b, &ta, inside, 1.0, &mut work)?;
    let mut b = clip(b, &ta, inside, -1.0, &mut work)?;
    if op == BooleanOp::Difference {
        for p in &mut b {
            p.v.reverse();
            p.normal = -p.normal;
        }
    }
    out.extend(b);
    stitch(out, &mut work)
}

struct Work {
    eps: f64,
    left: usize,
    splits: usize,
}

impl Work {
    fn spend(&mut self, n: usize) -> Result<()> {
        ensure!(n <= self.left, "布尔运算量超限");
        self.left -= n;
        Ok(())
    }
}

fn extent(m: &MeshData) -> Result<f64> {
    ensure!(
        m.vertices.len() <= 60_000 && m.indices.len() <= 60_000,
        "布尔网格过大"
    );
    ensure!(
        !m.indices.is_empty() && m.indices.len() % 3 == 0,
        "无效三角网格"
    );
    let mut lo = DVec3::splat(f64::INFINITY);
    let mut hi = -lo;
    for v in &m.vertices {
        let p = Vec3::from_array(v.pos).as_dvec3();
        ensure!(
            p.is_finite()
                && Vec2::from_array(v.uv).is_finite()
                && Vec3::from_array(v.normal).is_finite(),
            "无效顶点"
        );
        lo = lo.min(p);
        hi = hi.max(p);
    }
    let scale = (hi - lo).max_element();
    ensure!(
        scale > 0.0 && hi.abs().max(lo.abs()).max_element() < scale * 1e8,
        "坐标精度不足"
    );
    Ok(scale)
}

#[derive(Default)]
struct Weld {
    points: Vec<DVec3>,
    cells: HashMap<[i64; 3], Vec<usize>>,
}

impl Weld {
    fn id(&mut self, p: DVec3, eps: f64) -> usize {
        let [x, y, z] = (p / eps).floor().to_array().map(|x| x as i64);
        for i in x - 1..=x + 1 {
            for j in y - 1..=y + 1 {
                for k in z - 1..=z + 1 {
                    if let Some(ids) = self.cells.get(&[i, j, k]) {
                        for &id in ids {
                            if p.distance_squared(self.points[id]) <= eps * eps {
                                return id;
                            }
                        }
                    }
                }
            }
        }
        let id = self.points.len();
        self.points.push(p);
        self.cells.entry([x, y, z]).or_default().push(id);
        id
    }
}

#[derive(Clone, Copy)]
struct Corner {
    p: DVec3,
    uv: DVec2,
}

#[derive(Clone)]
struct Poly {
    v: Vec<Corner>,
    normal: DVec3,
}

fn input(m: &MeshData, work: &mut Work) -> Result<Vec<Poly>> {
    let mut weld = Weld::default();
    let ids: Vec<_> = m
        .vertices
        .iter()
        .map(|v| weld.id(Vec3::from_array(v.pos).as_dvec3(), work.eps))
        .collect();
    let mut faces = Vec::new();
    let mut polys = Vec::new();
    for tri in m.indices.chunks_exact(3) {
        let raw = [0, 1, 2].map(|i| tri[i] as usize);
        ensure!(raw.iter().all(|&i| i < ids.len()), "网格索引越界");
        let [i, j, k] = raw;
        ensure!(i != j && j != k && k != i, "重复顶点索引");
        let f = raw.map(|i| ids[i]);
        if f[0] == f[1] || f[1] == f[2] || f[2] == f[0] {
            continue; // e.g. coincident pole vertices of a UV sphere
        }
        let [a, b, c] = f.map(|i| weld.points[i]);
        let n = (b - a).cross(c - a);
        ensure!(n.length() > work.eps.powi(2), "退化三角面");
        let v = raw.map(|i| Corner {
            p: weld.points[ids[i]],
            uv: Vec2::from_array(m.vertices[i].uv).as_dvec2(),
        });
        polys.push(Poly {
            v: v.to_vec(),
            normal: n.normalize(),
        });
        faces.push(f);
    }
    let flips = orientation(&weld.points, &faces, work)?;
    for (p, flip) in polys.iter_mut().zip(flips) {
        if flip {
            p.v.reverse();
            p.normal = -p.normal;
        }
    }
    Ok(polys)
}

// Pair edges, propagate winding, then account for nested shells (cavities).
fn orientation(p: &[DVec3], faces: &[[usize; 3]], work: &mut Work) -> Result<Vec<bool>> {
    ensure!(!faces.is_empty(), "布尔实体为空");
    let mut edges = HashMap::new();
    let mut adj = vec![[(usize::MAX, false); 3]; faces.len()];
    let mut degree = vec![0; p.len()];
    for (i, f) in faces.iter().enumerate() {
        for j in 0..3 {
            let (a, b) = (f[j], f[(j + 1) % 3]);
            degree[a] += 1;
            let old = edges.insert((a.min(b), a.max(b)), (i, j, a));
            if let Some((k, l, start)) = old {
                ensure!(adj[k][l].0 == usize::MAX, "非流形边");
                adj[k][l] = (i, start == a);
                adj[i][j] = (k, start == a);
            }
        }
    }
    ensure!(edges.len() * 2 == faces.len() * 3, "布尔网格未封闭");
    // Each vertex must have just one circular fan, not two solids touching at a point.
    for (i, f) in faces.iter().enumerate() {
        for &a in f {
            if degree[a] == 0 {
                continue;
            }
            let (mut prev, mut cur) = (usize::MAX, i);
            loop {
                let j = faces[cur]
                    .iter()
                    .position(|&v| v == a)
                    .context("无效顶点环")?;
                let next = adj[cur][j].0;
                let next = if next == prev {
                    adj[cur][(j + 2) % 3].0
                } else {
                    next
                };
                (prev, cur) = (cur, next);
                ensure!(degree[a] > 0, "无效顶点环");
                degree[a] -= 1;
                if cur == i {
                    break;
                }
            }
            ensure!(degree[a] == 0, "非流形顶点");
        }
    }
    check_crossings(p, faces, work)?;
    let mut seen = vec![false; faces.len()];
    let mut flip = vec![false; faces.len()];
    let mut shells = Vec::new();
    for root in 0..faces.len() {
        if seen[root] {
            continue;
        }
        let mut shell = vec![root];
        seen[root] = true;
        let mut cursor = 0;
        while cursor < shell.len() {
            let i = shell[cursor];
            cursor += 1;
            for (j, same) in adj[i] {
                let reverse = flip[i] ^ same;
                if !seen[j] {
                    flip[j] = reverse;
                    seen[j] = true;
                    shell.push(j);
                }
                ensure!(flip[j] == reverse, "网格不可定向");
            }
        }
        shells.push(shell);
    }
    for shell in &shells {
        let origin = p[faces[shell[0]][0]];
        let mut volume = 0.0;
        let mut cavity = false;
        work.spend(faces.len())?;
        for other in &shells {
            let mut angle = 0.0;
            for &i in other {
                let [a, b, c] = faces[i].map(|id| p[id] - origin);
                let sign = if flip[i] { -1.0 } else { 1.0 };
                if shell[0] == other[0] {
                    volume += sign * a.dot(b.cross(c));
                } else {
                    let (a, b, c) = (a.normalize(), b.normalize(), c.normalize());
                    let d = 1.0 + a.dot(b) + b.dot(c) + c.dot(a);
                    angle += sign * a.dot(b.cross(c)).atan2(d);
                }
            }
            cavity ^= angle.abs() > std::f64::consts::PI;
        }
        ensure!(volume.abs() > work.eps.powi(3), "实体体积过小");
        if (volume < 0.0) != cavity {
            for &i in shell {
                flip[i] = !flip[i];
            }
        }
    }
    Ok(flip)
}

// Sweep triangle bounds before a separating-axis test. Include in-plane
// edge normals for coplanar triangles. Neighbours may touch but not overlap.
fn check_crossings(p: &[DVec3], faces: &[[usize; 3]], work: &mut Work) -> Result<()> {
    let mut boxes = Vec::with_capacity(faces.len());
    for &f in faces {
        let [a, b, c] = f.map(|i| p[i]);
        boxes.push((a.min(b).min(c), a.max(b).max(c), f));
    }
    boxes.sort_unstable_by(|a, b| a.0.x.total_cmp(&b.0.x));
    for (i, &(lo, hi, a)) in boxes.iter().enumerate() {
        for &(min, max, b) in &boxes[i + 1..] {
            if min.x > hi.x {
                break;
            }
            work.spend(1)?;
            if lo.y <= max.y && min.y <= hi.y && lo.z <= max.z && min.z <= hi.z {
                work.spend(12)?;
                let shared = a.iter().any(|v| b.contains(v));
                let local = |v: usize| p[v] - p[a[0]];
                ensure!(
                    separated(a.map(local), b.map(local), shared, work.eps),
                    "网格自交"
                );
            }
        }
    }
    Ok(())
}

fn separated(a: [DVec3; 3], b: [DVec3; 3], shared: bool, eps: f64) -> bool {
    let edges = |t: [DVec3; 3]| [t[1] - t[0], t[2] - t[1], t[0] - t[2]];
    let (u, v) = (edges(a), edges(b));
    let (n, m) = (u[0].cross(u[1]), v[0].cross(v[1]));
    let gap = |axis: DVec3| {
        let range = |tri: [DVec3; 3]| {
            let [x, y, z] = tri.map(|p| p.dot(axis));
            (x.min(y).min(z), x.max(y).max(z))
        };
        let ((l, h), (s, t)) = (range(a), range(b));
        let tol = axis.length() * eps * 1e-5;
        if shared {
            (h - l).max(t - s) > tol && (h <= s + tol || t <= l + tol)
        } else {
            h < s - tol || t < l - tol
        }
    };
    gap(n)
        || gap(m)
        || u.iter().any(|&e| gap(n.cross(e)))
        || v.iter().any(|&e| gap(m.cross(e)))
        || u.iter().any(|&e| v.iter().any(|&f| gap(e.cross(f))))
}

// Child 0 is front (outside at a leaf); child 1 is back (inside).
// Flat storage and explicit jobs also handle long chains of convex facets.
struct Node {
    base: DVec3,
    n: DVec3,
    child: [Option<usize>; 2],
}

impl Node {
    fn split(&self, poly: Poly, offset: f64, work: &mut Work) -> Result<[Option<Poly>; 2]> {
        work.spend(poly.v.len())?;
        let distance = |v: Corner| self.n.dot(v.p - self.base);
        let mut front = false;
        let mut back = false;
        for &v in &poly.v {
            let d = distance(v);
            front |= d > work.eps;
            back |= d < -work.eps;
        }
        if !front && !back {
            if offset == 0.0 {
                return Ok([None, None]);
            }
            front = self.n.dot(poly.normal) * offset > 0.0;
        }
        if !front {
            return Ok([None, Some(poly)]);
        }
        if !back {
            return Ok([Some(poly), None]);
        }
        ensure!(work.splits > 0, "布尔切分过多");
        work.splits -= 1;
        let mut halves = [Vec::new(), Vec::new()];
        for (i, &a) in poly.v.iter().enumerate() {
            let b = poly.v[(i + 1) % poly.v.len()];
            let (da, db) = (distance(a), distance(b));
            if da >= -work.eps {
                halves[0].push(a);
            }
            if da <= work.eps {
                halves[1].push(a);
            }
            if (da > work.eps && db < -work.eps) || (da < -work.eps && db > work.eps) {
                let t = da / (da - db);
                let cut = Corner {
                    p: a.p.lerp(b.p, t),
                    uv: a.uv.lerp(b.uv, t),
                };
                halves[0].push(cut);
                halves[1].push(cut);
            }
        }
        let size = halves[0].len() + halves[1].len();
        ensure!(size <= poly.v.len() + 4 && size <= 2048, "切面过于复杂");
        Ok(halves.map(|v| {
            Some(Poly {
                v,
                normal: poly.normal,
            })
        }))
    }
}

fn tree(polys: Vec<Poly>, work: &mut Work) -> Result<Vec<Node>> {
    let mut nodes: Vec<Node> = Vec::new();
    let mut todo = vec![(None::<(usize, usize)>, polys)];
    while let Some((parent, mut batch)) = todo.pop() {
        let id = nodes.len();
        if let Some((i, side)) = parent {
            nodes[i].child[side] = Some(id);
        }
        let splitter = batch.pop().context("空分割面")?;
        let node = Node {
            base: splitter.v[0].p,
            n: splitter.normal,
            child: [None; 2],
        };
        let mut bins = [Vec::new(), Vec::new()];
        for poly in batch {
            for (s, part) in node.split(poly, 0.0, work)?.into_iter().enumerate() {
                if let Some(p) = part {
                    bins[s].push(p);
                }
            }
        }
        for (s, bin) in bins.into_iter().enumerate() {
            if !bin.is_empty() {
                todo.push((Some((id, s)), bin));
            }
        }
        nodes.push(node);
    }
    Ok(nodes)
}

fn clip(
    polys: Vec<Poly>,
    tree: &[Node],
    inside: bool,
    offset: f64,
    work: &mut Work,
) -> Result<Vec<Poly>> {
    let mut kept = Vec::new();
    let mut todo = Vec::new();
    for p in polys {
        todo.push((0, p));
        while let Some((i, poly)) = todo.pop() {
            let node = &tree[i];
            for (s, part) in node.split(poly, offset, work)?.into_iter().enumerate() {
                if let Some(p) = part {
                    if let Some(j) = node.child[s] {
                        todo.push((j, p));
                    } else if (s == 1) == inside {
                        kept.push(p);
                    }
                }
            }
        }
    }
    Ok(kept)
}

// Reconcile independent BSP cuts before triangulation. Every edge gets ALL
// on-segment endpoints, but UVs still come from the edge's own source face.
fn stitch(polys: Vec<Poly>, work: &mut Work) -> Result<MeshData> {
    let eps = work.eps;
    let mut weld = Weld::default();
    let mut loops = Vec::new();
    for poly in polys {
        let mut ids = Vec::new();
        for v in poly.v {
            ids.push((weld.id(v.p, eps), v.uv));
        }
        ids.dedup_by_key(|v| v.0);
        if ids.len() > 1 && ids[0].0 == ids[ids.len() - 1].0 {
            ids.pop();
        }
        if ids.len() >= 3 {
            loops.push((ids, poly.normal));
        }
    }
    let p = weld.points;
    let sorted = [0, 1, 2].map(|axis| {
        let mut ids: Vec<_> = (0..p.len()).collect();
        ids.sort_unstable_by(|&i, &j| p[i][axis].total_cmp(&p[j][axis]));
        ids
    });
    let mut triangles = Vec::new();
    let mut points = p.clone();
    for (ids, n) in loops {
        let mut ring = Vec::new();
        for (i, &(a, u)) in ids.iter().enumerate() {
            let (b, v) = ids[(i + 1) % ids.len()];
            let d = p[b] - p[a];
            let mut candidates = &sorted[0][..];
            for (axis, order) in sorted.iter().enumerate() {
                let lo = p[a][axis].min(p[b][axis]) - eps;
                let hi = p[a][axis].max(p[b][axis]) + eps;
                let start = order.partition_point(|&k| p[k][axis] < lo);
                let end = order.partition_point(|&k| p[k][axis] <= hi);
                if end - start < candidates.len() {
                    candidates = &order[start..end];
                }
            }
            work.spend(candidates.len())?;
            let mut cuts = Vec::new();
            for &k in candidates {
                if k != a && k != b {
                    let t = (p[k] - p[a]).dot(d) / d.length_squared();
                    if t > 0.0 && t < 1.0 && p[k].distance_squared(p[a] + d * t) <= eps * eps {
                        cuts.push((t, k));
                    }
                }
            }
            cuts.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
            ring.push((a, u));
            ring.extend(cuts.into_iter().map(|(t, k)| (k, u.lerp(v, t))));
            ensure!(ring.len() + triangles.len() <= 40_000, "布尔结果过大");
        }
        if ring.len() == 3 {
            triangles.push(([ring[0], ring[1], ring[2]], n));
        } else {
            // A boundary fan could skip collinear T-junctions. A centroid fan
            // preserves each segment and the original affine UV interpolation.
            let count = ring.len() as f64;
            let center = ring.iter().map(|&(id, _)| p[id]).sum::<DVec3>() / count;
            let uv = ring.iter().map(|&(_, uv)| uv).sum::<DVec2>() / count;
            let mid = (points.len(), uv);
            points.push(center);
            for i in 0..ring.len() {
                triangles.push(([mid, ring[i], ring[(i + 1) % ring.len()]], n));
            }
        }
    }
    // Validate the actual f32 geometry, not just the double-precision construction.
    let mut unique = HashMap::new();
    for (i, v) in points.iter_mut().enumerate() {
        let pos = v.as_vec3();
        let key = pos
            .to_array()
            .map(|x| if x == 0.0 { 0 } else { x.to_bits() });
        ensure!(
            pos.is_finite() && unique.insert(key, i).is_none(),
            "结果坐标精度不足"
        );
        *v = pos.as_dvec3();
    }
    let mut faces = Vec::new();
    let mut vertices = Vec::new();
    for (tri, normal) in triangles {
        let ids = tri.map(|c| c.0);
        let [a, b, c] = ids.map(|id| points[id]);
        let cross = (b - a).cross(c - a);
        ensure!(cross.dot(normal) > eps * eps, "布尔结果面退化");
        let n = cross.normalize().as_vec3().to_array();
        for (id, uv) in tri {
            ensure!(uv.as_vec2().is_finite(), "无效纹理坐标");
            let pos = points[id].as_vec3().to_array();
            vertices.push(Vertex3D::new(pos, n, uv.as_vec2().to_array()));
        }
        faces.push(ids);
    }
    let flips = orientation(&points, &faces, work)?;
    ensure!(!flips.contains(&true), "布尔结果绕序错误");
    let indices = (0..vertices.len() as u32).collect();
    Ok(MeshData::from_parts(vertices, indices))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::{box_mesh, cylinder_mesh, plane_mesh};
    use BooleanOp::*;

    fn moved(mut m: MeshData, offset: [f32; 3]) -> MeshData {
        for v in &mut m.vertices {
            v.pos = (Vec3::from_array(v.pos) + Vec3::from_array(offset)).to_array();
        }
        m.recompute_aabb();
        m
    }

    fn check(m: &MeshData, expected: f64) {
        let mut edges = HashMap::new();
        let mut volume = 0.0;
        for tri in m.indices.chunks_exact(3) {
            let v = [0, 1, 2].map(|i| m.vertices[tri[i] as usize]);
            let [a, b, c] = v.map(|v| Vec3::from_array(v.pos).as_dvec3());
            volume += a.dot(b.cross(c)) / 6.0;
            let normal = (b - a).cross(c - a).normalize();
            for i in 0..3 {
                assert!(normal.dot(Vec3::from_array(v[i].normal).as_dvec3()) > 0.999);
                let x = v[i].pos.map(f32::to_bits);
                let y = v[(i + 1) % 3].pos.map(f32::to_bits);
                assert!(edges.insert((x, y), ()).is_none());
            }
        }
        assert!(edges.keys().all(|&(x, y)| edges.contains_key(&(y, x))));
        assert!(
            (expected - volume).abs() < 2e-6 * expected,
            "{volume} != {expected}"
        );
    }

    #[test]
    fn flush_and_offset_boxes() -> Result<()> {
        let a = box_mesh(2.0, 2.0, 2.0);
        for (offset, overlap) in [([1.0, 0.0, 0.0], 4.0), ([0.5, 0.5, 1.0], 2.25)] {
            let mut b = moved(a.clone(), offset);
            b.indices.swap(0, 1); // a single incorrectly wound triangle
            check(&boolean(&a, &b, Union)?, 16.0 - overlap);
            check(&boolean(&a, &b, Difference)?, 8.0 - overlap);
            check(&boolean(&a, &b, Intersection)?, overlap);
        }
        let touching = moved(a.clone(), [2.0, 0.0, 0.0]);
        check(&boolean(&a, &touching, Union)?, 16.0);
        check(&boolean(&a, &touching, Difference)?, 8.0);
        check(&boolean(&a, &a, Intersection)?, 8.0);
        assert!(boolean(&a, &a, Difference).is_err());
        Ok(())
    }

    #[test]
    fn rotated_box_with_flush_caps() -> Result<()> {
        let a = box_mesh(2.0, 2.0, 2.0);
        let mut b = a.clone();
        let rotation = glam::Quat::from_rotation_y(std::f32::consts::FRAC_PI_4);
        for v in &mut b.vertices {
            v.pos = (rotation * Vec3::from_array(v.pos)).to_array();
        }
        let octagon = 8.0 * (2.0_f64.sqrt() - 1.0);
        check(&boolean(&a, &b, Intersection)?, octagon * 2.0);
        Ok(())
    }

    #[test]
    fn disjoint_and_enclosed_solids() -> Result<()> {
        let a = box_mesh(2.0, 2.0, 2.0);
        let mut b = box_mesh(1.0, 1.0, 1.0);
        b.indices.reverse();
        let hollow = boolean(&a, &b, Difference)?;
        check(&hollow, 7.0);
        let far = moved(b, [5.0, 0.0, 0.0]);
        check(&boolean(&hollow, &far, Union)?, 8.0);
        check(&boolean(&a, &far, Difference)?, 8.0);
        assert!(boolean(&a, &far, Intersection).is_err());
        Ok(())
    }

    #[test]
    fn drill_through_desk() -> Result<()> {
        let desk = box_mesh(1.6, 0.04, 0.8);
        let drill = moved(cylinder_mesh(0.05, 0.05, 0.2, 32), [0.48, 0.0, -0.24]);
        let result = boolean(&desk, &drill, Difference)?;
        let area = 16.0 * 0.05_f64.powi(2) * (std::f64::consts::TAU / 32.0).sin();
        check(&result, (1.6 * 0.8 - area) * 0.04);
        // The cylinder spans y = ±0.1, so both rims interpolate the wall's V.
        for expected in [0.4, 0.6] {
            assert!(result.vertices.iter().any(|v| {
                v.normal[1].abs() < 1e-4
                    && (v.uv[1] - expected).abs() < 1e-5
                    && (v.pos[0] - 0.53).abs() < 1e-5
            }));
        }
        Ok(())
    }

    #[test]
    fn reject_open_invalid_or_excessive_input() {
        let a = box_mesh(2.0, 2.0, 2.0);
        assert!(boolean(&a, &plane_mesh(4.0, 4.0, 1.0), Difference).is_err());
        let mut b = a.clone();
        b.indices[0] = u32::MAX;
        assert!(boolean(&a, &b, Union).is_err());
        b.indices = vec![0; 60_003];
        assert!(boolean(&b, &a, Intersection).is_err());
        b = a.clone();
        b.vertices[0].pos[0] = f32::NAN;
        assert!(boolean(&a, &b, Union).is_err());
    }

    #[test]
    fn near_coplanar_tolerance_recovers_cleanly() -> Result<()> {
        let a = box_mesh(2.0, 2.0, 2.0);
        // Almost-flush top & side face offset by 1e-6 (below coarser epsilon)
        let b = moved(box_mesh(1.0, 2.0, 1.0), [0.5, 1e-6, 0.5]);
        let diff = boolean(&a, &b, Difference)?;
        check(&diff, 6.0);
        Ok(())
    }
}
