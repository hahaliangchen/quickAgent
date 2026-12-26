//! Mesh topology diagnostics and previewable, undoable local repairs.
//! Preserves UV seams, creases/sharp edges, and outward winding.

pub mod scene_lint;
pub use scene_lint::{
    ContactEdge, NodeLintItem, SceneLintReport, count_connected_shells, lint_scene,
};

use crate::{MeshData, SceneNode, Vertex3D, polygon::Cage};
use anyhow::{Context, Result, ensure};
use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RepairOp {
    AutoSafe {},
    RemoveDegenerate {},
    RecalculateNormals {},
    FlattenNonPlanar {},
    FillBoundaryHoles {},
    MergeByDistance {
        #[serde(default = "default_merge_threshold")]
        threshold: f32,
    },
}

fn default_merge_threshold() -> f32 {
    1e-4
}

impl RepairOp {
    pub fn label(self) -> &'static str {
        match self {
            Self::AutoSafe {} => "自动安全修复",
            Self::RemoveDegenerate {} => "清理退化面",
            Self::RecalculateNormals {} => "统一法线与绕序",
            Self::FlattenNonPlanar {} => "整平非平面多边形",
            Self::FillBoundaryHoles {} => "封补边界孔洞",
            Self::MergeByDistance { .. } => "按距离合并顶点",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeshDiagnostics {
    pub vertices: usize,
    pub triangles: usize,
    pub polygonal: bool,
    pub polygons: usize,
    pub open_edges: usize,
    pub non_manifold_edges: usize,
    pub degenerate_triangles: usize,
    pub duplicate_vertices: usize,
    pub non_planar_faces: usize,
    pub inverted_winding: bool,
    pub uv_seams: usize,
    pub sharp_edges: usize,
    pub watertight: bool,
    pub issues: Vec<String>,
    pub suggested_repairs: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepairPreview {
    pub op: String,
    pub changed: bool,
    pub summary: String,
    pub before: MeshDiagnostics,
    pub after: MeshDiagnostics,
}

fn quantize_pos(p: [f32; 3], scale: f32) -> [i64; 3] {
    p.map(|v| (v as f64 / scale as f64).round() as i64)
}

fn face_non_planarity(cage: &Cage, face_idx: usize) -> f32 {
    let f = &cage.faces[face_idx];
    if f.len() <= 3 {
        return 0.0;
    }
    let n = cage.normal(face_idx);
    if n.length_squared() < 1e-10 {
        return 1.0;
    }
    let center = f.iter().map(|&i| cage.positions[i]).sum::<Vec3>() / f.len() as f32;
    let span = f
        .iter()
        .map(|&i| cage.positions[i].distance(center))
        .fold(0.0f32, f32::max)
        .max(1e-5);
    let max_dev = f
        .iter()
        .map(|&i| (cage.positions[i] - center).dot(n).abs())
        .fold(0.0f32, f32::max);
    max_dev / span
}

pub fn diagnose_mesh(mesh: &MeshData, cage: Option<&Cage>) -> MeshDiagnostics {
    let verts = &mesh.vertices;
    let mut pos_map: HashMap<[i64; 3], usize> = HashMap::new();
    let mut welded_id = Vec::with_capacity(verts.len());
    let mut welded_pos = Vec::new();
    let mut exact_dup_count = 0usize;
    let mut seen_full = HashMap::<([i64; 3], [i32; 2]), usize>::new();

    for v in verts {
        let q = quantize_pos(v.pos, 1e-5);
        let id = *pos_map.entry(q).or_insert_with(|| {
            let next = welded_pos.len();
            welded_pos.push(Vec3::from_array(v.pos));
            next
        });
        welded_id.push(id);
        let quv = v.uv.map(|x| (x * 1e4).round() as i32);
        let c = seen_full.entry((q, quv)).or_insert(0);
        *c += 1;
        if *c > 1 {
            exact_dup_count += 1;
        }
    }

    let mut directed: HashMap<(usize, usize), usize> = HashMap::new();
    let mut undirected: HashMap<(usize, usize), usize> = HashMap::new();
    let mut edge_uvs: HashMap<(usize, usize), Vec<([i32; 2], [i32; 2])>> = HashMap::new();
    let mut degenerate_triangles = 0usize;
    let mut signed_vol = 0.0f64;

    for tri in mesh.indices.chunks_exact(3) {
        let raw = [tri[0] as usize, tri[1] as usize, tri[2] as usize];
        if raw.iter().any(|&i| i >= verts.len()) {
            degenerate_triangles += 1;
            continue;
        }
        let w = raw.map(|i| welded_id[i]);
        if w[0] == w[1] || w[1] == w[2] || w[2] == w[0] {
            degenerate_triangles += 1;
            continue;
        }
        let [a, b, c] = raw.map(|i| Vec3::from_array(verts[i].pos));
        let area2 = (b - a).cross(c - a).length();
        if !area2.is_finite() || area2 < 1e-10 {
            degenerate_triangles += 1;
            continue;
        }
        signed_vol += a.as_dvec3().dot(b.as_dvec3().cross(c.as_dvec3())) / 6.0;
        for (i, j) in [(0, 1), (1, 2), (2, 0)] {
            let (u, v) = (w[i], w[j]);
            *directed.entry((u, v)).or_insert(0) += 1;
            let key = (u.min(v), u.max(v));
            *undirected.entry(key).or_insert(0) += 1;
            let uv_u = verts[raw[i]].uv.map(|x| (x * 1e3).round() as i32);
            let uv_v = verts[raw[j]].uv.map(|x| (x * 1e3).round() as i32);
            let pair_uv = if u < v { (uv_u, uv_v) } else { (uv_v, uv_u) };
            edge_uvs.entry(key).or_default().push(pair_uv);
        }
    }

    let mut open_edges = 0usize;
    let mut non_manifold_edges = 0usize;
    for (&(u, v), &count) in &undirected {
        if count == 1 {
            open_edges += 1;
        } else if count > 2 {
            non_manifold_edges += 1;
        } else {
            let fwd = directed.get(&(u, v)).copied().unwrap_or(0);
            let rev = directed.get(&(v, u)).copied().unwrap_or(0);
            if fwd != 1 || rev != 1 {
                non_manifold_edges += 1;
            }
        }
    }

    let uv_seams = edge_uvs
        .values()
        .filter(|list| list.len() >= 2 && list.windows(2).any(|w| w[0] != w[1]))
        .count();

    let (polygonal, polygons, non_planar_faces, sharp_edges) = if let Some(c) = cage {
        let non_planar = (0..c.faces.len())
            .filter(|&i| face_non_planarity(c, i) > 1e-3)
            .count();
        (true, c.faces.len(), non_planar, c.creases.len())
    } else {
        (false, 0, 0, 0)
    };

    let inverted_winding = open_edges == 0 && non_manifold_edges == 0 && signed_vol < -1e-7;
    let watertight = open_edges == 0 && non_manifold_edges == 0 && !inverted_winding;

    let mut issues = Vec::new();
    let mut suggested = Vec::new();
    if open_edges > 0 {
        issues.push(format!("存在 {open_edges} 条开放边界边（非封闭实体）"));
        suggested.push("fill_boundary_holes".into());
    }
    if non_manifold_edges > 0 {
        issues.push(format!("存在 {non_manifold_edges} 条非流形或绕序冲突边"));
        suggested.push("recalculate_normals".into());
    }
    if degenerate_triangles > 0 {
        issues.push(format!("存在 {degenerate_triangles} 个退化/零面积三角面"));
        suggested.push("remove_degenerate".into());
    }
    if non_planar_faces > 0 {
        issues.push(format!("存在 {non_planar_faces} 个非平面多边形（可能阻碍选边倒角）"));
        suggested.push("flatten_non_planar".into());
    }
    if inverted_winding {
        issues.push("封闭网格法线/绕序翻转（负体积）".into());
        suggested.push("recalculate_normals".into());
    }
    if exact_dup_count > 0 && cage.is_none() {
        issues.push(format!("存在 {exact_dup_count} 个未合并的重合渲染顶点"));
        suggested.push("merge_by_distance".into());
    }

    MeshDiagnostics {
        vertices: welded_pos.len(),
        triangles: mesh.triangle_count(),
        polygonal,
        polygons,
        open_edges,
        non_manifold_edges,
        degenerate_triangles,
        duplicate_vertices: exact_dup_count,
        non_planar_faces,
        inverted_winding,
        uv_seams,
        sharp_edges,
        watertight,
        issues,
        suggested_repairs: suggested,
    }
}

pub fn diagnose_node(node: &SceneNode) -> Result<MeshDiagnostics> {
    ensure!(!node.is_group, "组合容器没有网格几何，请选择具体网格");
    Ok(diagnose_mesh(&node.mesh, node.model.cage.as_ref()))
}

fn repair_cage(cage: &mut Cage, op: RepairOp) -> Result<bool> {
    match op {
        RepairOp::FlattenNonPlanar {} => {
            if !(0..cage.faces.len()).any(|fi| face_non_planarity(cage, fi) > 1e-4) {
                return Ok(false);
            }
            let mut changed = false;
            // Iteratively project polygon vertices onto all incident face Newell planes
            // so planar neighbors stay planar while warped faces converge cleanly.
            for _ in 0..64 {
                let mut accum = vec![Vec3::ZERO; cage.positions.len()];
                let mut counts = vec![0u32; cage.positions.len()];
                let mut max_dev = 0.0f32;
                for fi in 0..cage.faces.len() {
                    let dev = face_non_planarity(cage, fi);
                    max_dev = max_dev.max(dev);
                    let f = &cage.faces[fi];
                    if f.len() < 4 {
                        continue;
                    }
                    let n = cage.normal(fi);
                    if n.length_squared() < 1e-10 {
                        continue;
                    }
                    let center = f.iter().map(|&i| cage.positions[i]).sum::<Vec3>() / f.len() as f32;
                    for &vi in f {
                        let p = cage.positions[vi];
                        let proj = p - n * (p - center).dot(n);
                        accum[vi] += proj;
                        counts[vi] += 1;
                    }
                }
                if max_dev <= 1e-5 {
                    break;
                }
                for (i, c) in counts.into_iter().enumerate() {
                    if c > 0 {
                        let next = accum[i] / c as f32;
                        if next.distance(cage.positions[i]) > 1e-7 {
                            cage.positions[i] = next;
                            changed = true;
                        }
                    }
                }
            }
            Ok(changed)
        }
        RepairOp::RecalculateNormals {} => {
            let diag = diagnose_mesh(&cage.mesh(false)?, Some(cage));
            if diag.inverted_winding {
                for f in &mut cage.faces {
                    f.reverse();
                }
                for uv in &mut cage.uv {
                    uv.reverse();
                }
                Ok(true)
            } else {
                Ok(false)
            }
        }
        RepairOp::FillBoundaryHoles {} => {
            let mut directed = BTreeSet::new();
            for f in &cage.faces {
                for (a, b) in crate::polygon::pairs(f) {
                    directed.insert((a, b));
                }
            }
            let mut boundary_next: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
            for &(a, b) in &directed {
                if !directed.contains(&(b, a)) {
                    // Fill face must run in opposite direction (b -> a) to maintain consistent winding.
                    boundary_next.entry(b).or_default().push(a);
                }
            }
            if boundary_next.is_empty() {
                return Ok(false);
            }
            let mut visited = BTreeSet::new();
            let mut added = false;
            let starts: Vec<usize> = boundary_next.keys().copied().collect();
            for start in starts {
                if visited.contains(&start) {
                    continue;
                }
                let mut ring = Vec::new();
                let mut cur = start;
                let mut ok = true;
                while ring.len() <= 512 {
                    if !visited.insert(cur) {
                        if cur == start && ring.len() >= 3 {
                            break;
                        }
                        ok = false;
                        break;
                    }
                    ring.push(cur);
                    let Some(nexts) = boundary_next.get(&cur) else {
                        ok = false;
                        break;
                    };
                    if nexts.len() != 1 {
                        ok = false;
                        break;
                    }
                    cur = nexts[0];
                }
                if ok && cur == start && ring.len() >= 3 {
                    let uv_len = ring.len();
                    cage.faces.push(ring);
                    if !cage.uv.is_empty() {
                        cage.uv.push(vec![Vec2::ZERO; uv_len]);
                    }
                    added = true;
                }
            }
            if added {
                cage.validate()?;
            }
            Ok(added)
        }
        RepairOp::RemoveDegenerate {} => {
            let before = cage.faces.len();
            let mut keep_faces = Vec::with_capacity(cage.faces.len());
            let mut keep_uv = Vec::with_capacity(cage.uv.len());
            for (i, f) in cage.faces.iter().enumerate() {
                if f.len() >= 3 && cage.normal(i).length_squared() > 1e-10 {
                    keep_faces.push(f.clone());
                    if let Some(uv) = cage.uv.get(i) {
                        keep_uv.push(uv.clone());
                    }
                }
            }
            if keep_faces.len() != before {
                ensure!(!keep_faces.is_empty(), "所有多边形均退化，无法自动清理");
                cage.faces = keep_faces;
                if !cage.uv.is_empty() {
                    cage.uv = keep_uv;
                }
                cage.validate()?;
                return Ok(true);
            }
            Ok(false)
        }
        RepairOp::MergeByDistance { threshold } => {
            ensure!(
                threshold.is_finite() && (1e-6..=0.5).contains(&threshold),
                "合并距离阈值需在 1e-6 到 0.5 m 之间"
            );
            let mut map = vec![0usize; cage.positions.len()];
            let mut next_pos: Vec<Vec3> = Vec::new();
            let t2 = threshold * threshold;
            for (i, &p) in cage.positions.iter().enumerate() {
                if let Some(j) = next_pos.iter().position(|q| q.distance_squared(p) <= t2) {
                    map[i] = j;
                } else {
                    map[i] = next_pos.len();
                    next_pos.push(p);
                }
            }
            if next_pos.len() == cage.positions.len() {
                return Ok(false);
            }
            let mut next_faces = Vec::new();
            let mut next_uv = Vec::new();
            for (fi, f) in cage.faces.iter().enumerate() {
                let mut nf = Vec::new();
                let mut nuv = Vec::new();
                for (ci, &v) in f.iter().enumerate() {
                    let nv = map[v];
                    if nf.last().copied() != Some(nv) {
                        nf.push(nv);
                        if let Some(uv) = cage.uv.get(fi) {
                            nuv.push(uv[ci]);
                        }
                    }
                }
                if nf.len() > 1 && nf.first() == nf.last() {
                    nf.pop();
                    if !nuv.is_empty() {
                        nuv.pop();
                    }
                }
                if nf.len() >= 3 {
                    next_faces.push(nf);
                    if !cage.uv.is_empty() {
                        next_uv.push(nuv);
                    }
                }
            }
            ensure!(!next_faces.is_empty(), "合并阈值过大，网格退化为空");
            let mut next_creases = BTreeSet::new();
            for &[a, b] in &cage.creases {
                let (na, nb) = (map[a], map[b]);
                if na != nb {
                    next_creases.insert(crate::polygon::key(na, nb));
                }
            }
            let candidate = Cage {
                positions: next_pos,
                faces: next_faces,
                uv: next_uv,
                creases: next_creases.into_iter().collect(),
            };
            candidate.validate()?;
            *cage = candidate;
            Ok(true)
        }
        RepairOp::AutoSafe {} => {
            let mut changed = false;
            changed |= repair_cage(cage, RepairOp::RemoveDegenerate {})?;
            changed |= repair_cage(cage, RepairOp::RecalculateNormals {})?;
            changed |= repair_cage(cage, RepairOp::FlattenNonPlanar {})?;
            changed |= repair_cage(cage, RepairOp::FillBoundaryHoles {})?;
            Ok(changed)
        }
    }
}

fn repair_triangle_mesh(mesh: &mut MeshData, op: RepairOp) -> Result<bool> {
    match op {
        RepairOp::RemoveDegenerate {} => {
            let mut next_idx = Vec::with_capacity(mesh.indices.len());
            for tri in mesh.indices.chunks_exact(3) {
                let [i0, i1, i2] = [tri[0] as usize, tri[1] as usize, tri[2] as usize];
                if i0 == i1 || i1 == i2 || i2 == i0 || i0 >= mesh.vertices.len() || i1 >= mesh.vertices.len() || i2 >= mesh.vertices.len() {
                    continue;
                }
                let a = Vec3::from_array(mesh.vertices[i0].pos);
                let b = Vec3::from_array(mesh.vertices[i1].pos);
                let c = Vec3::from_array(mesh.vertices[i2].pos);
                if (b - a).cross(c - a).length() >= 1e-10 {
                    next_idx.extend_from_slice(tri);
                }
            }
            if next_idx.len() == mesh.indices.len() {
                return Ok(false);
            }
            ensure!(!next_idx.is_empty(), "所有三角面均退化，无法清理");
            mesh.indices = next_idx;
            mesh.recompute_aabb();
            Ok(true)
        }
        RepairOp::RecalculateNormals {} => {
            let diag = diagnose_mesh(mesh, None);
            if diag.inverted_winding {
                for tri in mesh.indices.chunks_exact_mut(3) {
                    tri.swap(1, 2);
                }
            }
            // Recompute per-face/vertex normals while preserving UV seams (only average identical vertex slots)
            let mut accum = vec![Vec3::ZERO; mesh.vertices.len()];
            for tri in mesh.indices.chunks_exact(3) {
                let [i0, i1, i2] = [tri[0] as usize, tri[1] as usize, tri[2] as usize];
                let a = Vec3::from_array(mesh.vertices[i0].pos);
                let b = Vec3::from_array(mesh.vertices[i1].pos);
                let c = Vec3::from_array(mesh.vertices[i2].pos);
                let n = (b - a).cross(c - a);
                accum[i0] += n;
                accum[i1] += n;
                accum[i2] += n;
            }
            let mut changed = diag.inverted_winding;
            for (v, n) in mesh.vertices.iter_mut().zip(accum) {
                let next = n.try_normalize().unwrap_or(Vec3::Y).to_array();
                if (Vec3::from_array(v.normal) - Vec3::from_array(next)).length() > 1e-4 {
                    v.normal = next;
                    changed = true;
                }
            }
            Ok(changed)
        }
        RepairOp::MergeByDistance { threshold } => {
            ensure!(
                threshold.is_finite() && (1e-6..=0.5).contains(&threshold),
                "合并距离阈值需在 1e-6 到 0.5 m 之间"
            );
            // Preserve UV seams & sharp normals by only merging vertices within threshold
            // whose UV and normal also agree.
            let mut map = vec![0u32; mesh.vertices.len()];
            let mut next_verts: Vec<Vertex3D> = Vec::new();
            let t2 = threshold * threshold;
            for (i, v) in mesh.vertices.iter().enumerate() {
                let p = Vec3::from_array(v.pos);
                let uv = Vec2::from_array(v.uv);
                let n = Vec3::from_array(v.normal);
                let found = next_verts.iter().position(|q| {
                    Vec3::from_array(q.pos).distance_squared(p) <= t2
                        && Vec2::from_array(q.uv).distance_squared(uv) <= 1e-8
                        && Vec3::from_array(q.normal).dot(n) >= 0.999
                });
                if let Some(j) = found {
                    map[i] = j as u32;
                } else {
                    map[i] = next_verts.len() as u32;
                    next_verts.push(*v);
                }
            }
            if next_verts.len() == mesh.vertices.len() {
                return Ok(false);
            }
            let mut next_idx = Vec::with_capacity(mesh.indices.len());
            for tri in mesh.indices.chunks_exact(3) {
                let [a, b, c] = [map[tri[0] as usize], map[tri[1] as usize], map[tri[2] as usize]];
                if a != b && b != c && c != a {
                    next_idx.extend_from_slice(&[a, b, c]);
                }
            }
            ensure!(!next_idx.is_empty(), "合并阈值过大，网格退化为空");
            *mesh = MeshData::from_parts(next_verts, next_idx);
            Ok(true)
        }
        RepairOp::FillBoundaryHoles {} => {
            // Convert boundary loop to fan triangles using welded positions.
            let mut pos_map: HashMap<[i64; 3], usize> = HashMap::new();
            let mut w_to_v = Vec::new();
            let mut v_to_w = Vec::with_capacity(mesh.vertices.len());
            for (vi, v) in mesh.vertices.iter().enumerate() {
                let q = quantize_pos(v.pos, 1e-5);
                let wid = *pos_map.entry(q).or_insert_with(|| {
                    w_to_v.push(vi);
                    w_to_v.len() - 1
                });
                v_to_w.push(wid);
            }
            let mut directed = BTreeSet::new();
            for tri in mesh.indices.chunks_exact(3) {
                let w = [v_to_w[tri[0] as usize], v_to_w[tri[1] as usize], v_to_w[tri[2] as usize]];
                for (a, b) in [(w[0], w[1]), (w[1], w[2]), (w[2], w[0])] {
                    directed.insert((a, b));
                }
            }
            let mut bnext: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
            for &(a, b) in &directed {
                if !directed.contains(&(b, a)) {
                    bnext.entry(b).or_default().push(a);
                }
            }
            if bnext.is_empty() {
                return Ok(false);
            }
            let mut visited = BTreeSet::new();
            let mut added = false;
            for start in bnext.keys().copied().collect::<Vec<_>>() {
                if visited.contains(&start) {
                    continue;
                }
                let mut ring = Vec::new();
                let mut cur = start;
                let mut ok = true;
                while ring.len() <= 512 {
                    if !visited.insert(cur) {
                        if cur == start && ring.len() >= 3 {
                            break;
                        }
                        ok = false;
                        break;
                    }
                    ring.push(cur);
                    let Some(nexts) = bnext.get(&cur) else {
                        ok = false;
                        break;
                    };
                    if nexts.len() != 1 {
                        ok = false;
                        break;
                    }
                    cur = nexts[0];
                }
                if ok && cur == start && ring.len() >= 3 {
                    let pts: Vec<Vec3> = ring
                        .iter()
                        .map(|&w| Vec3::from_array(mesh.vertices[w_to_v[w]].pos))
                        .collect();
                    let center = pts.iter().copied().sum::<Vec3>() / pts.len() as f32;
                    let n = pts
                        .iter()
                        .zip(pts.iter().cycle().skip(1))
                        .map(|(&a, &b)| (a - center).cross(b - center))
                        .sum::<Vec3>()
                        .try_normalize()
                        .unwrap_or(Vec3::Y);
                    let base = mesh.vertices.len() as u32;
                    mesh.vertices.push(Vertex3D::new(center.to_array(), n.to_array(), [0.5, 0.5]));
                    for &p in &pts {
                        mesh.vertices.push(Vertex3D::new(p.to_array(), n.to_array(), [0.0, 0.0]));
                    }
                    for i in 0..pts.len() {
                        let a = base + 1 + i as u32;
                        let b = base + 1 + ((i + 1) % pts.len()) as u32;
                        mesh.indices.extend_from_slice(&[base, a, b]);
                    }
                    added = true;
                }
            }
            if added {
                mesh.recompute_aabb();
            }
            Ok(added)
        }
        RepairOp::FlattenNonPlanar {} => Ok(false),
        RepairOp::AutoSafe {} => {
            let mut changed = false;
            changed |= repair_triangle_mesh(mesh, RepairOp::RemoveDegenerate {})?;
            changed |= repair_triangle_mesh(mesh, RepairOp::RecalculateNormals {})?;
            changed |= repair_triangle_mesh(mesh, RepairOp::FillBoundaryHoles {})?;
            Ok(changed)
        }
    }
}

pub fn preview_repair(node: &SceneNode, op: RepairOp) -> Result<RepairPreview> {
    let mut draft = node.clone();
    apply_repair(&mut draft, op)
}

pub fn apply_repair(node: &mut SceneNode, op: RepairOp) -> Result<RepairPreview> {
    ensure!(!node.is_group, "组合容器不支持网格修复");
    ensure!(node.model.curve.is_none(), "曲线对象请先转为多边形再执行网格修复");
    let before = diagnose_node(node)?;
    let changed = if let Some(cage) = node.model.cage.as_mut() {
        let changed = repair_cage(cage, op)?;
        if changed {
            node.rebuild_model().context("修复后重建多边形模型失败")?;
        }
        changed
    } else {
        let mut base = node.base_mesh().clone();
        let changed = repair_triangle_mesh(&mut base, op)?;
        if changed {
            if node.modifiers.is_empty() {
                node.mesh = base;
            } else {
                node.source_mesh = Some(base.into());
                let stack = node.modifiers.clone();
                node.set_modifiers(stack).context("修复后重算修改器失败")?;
            }
        }
        changed
    };
    let after = diagnose_node(node)?;
    let summary = if !changed {
        format!("{}：当前网格未发现需修复的问题", op.label())
    } else {
        format!(
            "{}：开放边 {}→{}，非流形 {}→{}，退化面 {}→{}，非平面 {}→{}，反转绕序 {}→{}",
            op.label(),
            before.open_edges,
            after.open_edges,
            before.non_manifold_edges,
            after.non_manifold_edges,
            before.degenerate_triangles,
            after.degenerate_triangles,
            before.non_planar_faces,
            after.non_planar_faces,
            before.inverted_winding,
            after.inverted_winding,
        )
    };
    Ok(RepairPreview {
        op: op.label().into(),
        changed,
        summary,
        before,
        after,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Scene3D, Transform3D, mesh::box_mesh};

    #[test]
    fn diagnostics_and_repairs_fix_open_holes_inverted_winding_and_non_planar_quads() -> Result<()> {
        let mut s = Scene3D::new("diag");
        let id = s.add_node("Box", "", Transform3D::default(), Default::default(), box_mesh(1.0, 1.0, 1.0));
        let node = &mut s.nodes[0];

        // Healthy closed box is watertight
        let d0 = diagnose_node(node)?;
        assert!(d0.watertight && d0.open_edges == 0 && d0.degenerate_triangles == 0);

        // Invert winding -> detected and repaired cleanly
        for tri in node.mesh.indices.chunks_exact_mut(3) {
            tri.swap(1, 2);
        }
        let d_inv = diagnose_node(node)?;
        assert!(d_inv.inverted_winding && !d_inv.watertight);
        let prev = preview_repair(node, RepairOp::RecalculateNormals {})?;
        assert!(prev.changed && prev.after.watertight);
        assert!(diagnose_node(node)?.inverted_winding, "preview must not mutate node");
        apply_repair(node, RepairOp::RecalculateNormals {})?;
        assert!(diagnose_node(node)?.watertight);

        // Open hole in polygon cage -> FillBoundaryHoles restores watertightness
        let mut cage = Cage::from_mesh(&box_mesh(1.0, 1.0, 1.0), true)?;
        cage.faces.pop();
        if !cage.uv.is_empty() {
            cage.uv.pop();
        }
        node.model.cage = Some(cage);
        node.rebuild_model()?;
        assert_eq!(diagnose_node(node)?.open_edges, 4);
        apply_repair(node, RepairOp::FillBoundaryHoles {})?;
        assert!(diagnose_node(node)?.watertight);

        // Non-planar polygon quad -> detected & flattened so bevel_edges succeeds!
        node.model.cage.as_mut().unwrap().positions[0].y += 0.08;
        node.rebuild_model()?;
        assert!(diagnose_node(node)?.non_planar_faces > 0);
        apply_repair(node, RepairOp::FlattenNonPlanar {})?;
        assert_eq!(diagnose_node(node)?.non_planar_faces, 0);
        let _ = id;
        Ok(())
    }
}
