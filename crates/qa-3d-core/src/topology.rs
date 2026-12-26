//! Triangle or polygon cage. Use face_halves for variable face degrees; UV/hard-normal
//! splits share a position ID but remain distinct vertices in the render buffer.
mod cut;
mod ops;
mod patch;
mod reshape;
mod semantic;
pub use semantic::SemanticSelector;
#[cfg(test)]
mod reshape_tests;
#[cfg(test)]
mod tests;
use crate::{Axis, MeshData, Scene3D, Transform3D, modifier::surface::Weld};
use anyhow::{Context, Result, ensure};
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeSet, HashMap},
    sync::Arc,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Element {
    Vertex,
    Edge,
    Face,
}

#[derive(Debug)]
pub struct Topology {
    pub positions: Vec<Vec3>,
    pub edges: Vec<[usize; 2]>,
    pub faces: Vec<[usize; 3]>,
    pub halves: Vec<HalfEdge>,
    polygons: Vec<Vec<usize>>,
    starts: Vec<usize>,
    owners: Vec<usize>,
    // Some procedural shapes include zero-area triangles at a pole. Keep their
    // render data but never expose them as editable faces.
    pub(crate) render_faces: Vec<usize>,
    render_ids: Vec<usize>,
}
#[derive(Debug)]
pub struct HalfEdge {
    pub origin: usize,
    pub next: usize,
    pub twin: Option<usize>,
    pub edge: usize,
    pub face: usize,
}

impl Topology {
    pub fn build(mesh: &MeshData) -> Result<Self> {
        ensure!(
            mesh.vertices.len() <= 100_000 && mesh.triangle_count() <= 50_000,
            "基础网格编辑上限为 10 万顶点、5 万三角面"
        );
        ensure!(
            !mesh.indices.is_empty()
                && mesh.indices.len() % 3 == 0
                && mesh
                    .indices
                    .iter()
                    .all(|&i| (i as usize) < mesh.vertices.len()),
            "无效网格索引"
        );
        let Weld { ids, positions } = Weld::new(mesh);
        let mut t = Self {
            polygons: vec![],
            starts: vec![],
            owners: vec![],
            positions,
            render_ids: ids,
            edges: vec![],
            faces: vec![],
            halves: vec![],
            render_faces: vec![],
        };
        let mut first = HashMap::<_, usize>::new();
        for (raw, tri) in mesh.indices.chunks_exact(3).enumerate() {
            let points = [0, 1, 2].map(|i| t.render_ids[tri[i] as usize]);
            let [a, b, c] = points.map(|id| t.positions[id]);
            if (b - a).cross(c - a).try_normalize().is_none() {
                continue;
            }
            let face = t.faces.len();
            t.faces.push(points);
            t.render_faces.push(raw);
            for i in 0..3 {
                let origin = points[i];
                let to = points[(i + 1) % 3];
                let key = [origin.min(to), origin.max(to)];
                let index = t.halves.len();
                let twin = first.get(&key).copied();
                let edge = if let Some(h) = twin {
                    let other = &mut t.halves[h];
                    ensure!(
                        other.twin.is_none() && other.origin == to,
                        "边存在重叠、非流形或绕序不一致，无法编辑"
                    );
                    other.twin = Some(index);
                    other.edge
                } else {
                    first.insert(key, index);
                    t.edges.push(key);
                    t.edges.len() - 1
                };
                t.halves.push(HalfEdge {
                    origin,
                    next: 3 * face + (i + 1) % 3,
                    twin,
                    edge,
                    face,
                });
            }
        }
        ensure!(!t.faces.is_empty(), "没有可编辑的三角面");
        Ok(t)
    }
    pub fn from_cage(c: &crate::polygon::Cage) -> Result<Self> {
        c.validate()?;
        ensure!(
            c.positions.len() <= 100000
                && c.faces.iter().map(|f| f.len() - 2).sum::<usize>() <= 50000,
            "编辑上限为 10 万顶点、5 万渲染三角面"
        );
        let edges = c.edges();
        let mut first = HashMap::new();
        let mut halves: Vec<HalfEdge> = vec![];
        let mut starts = vec![0];
        let mut triangles = vec![];
        let mut owners = vec![];
        for (face, f) in c.faces.iter().enumerate() {
            for tri in c.triangulate(face)? {
                triangles.push(tri.map(|i| f[i]));
                owners.push(face);
            }
            let start = halves.len();
            for (j, (a, b)) in crate::polygon::pairs(f).enumerate() {
                let key = crate::polygon::key(a, b);
                let edge = edges.binary_search(&key).unwrap();
                let index = halves.len();
                let twin = first.insert(edge, index);
                if let Some(k) = twin {
                    halves[k].twin = Some(index);
                }
                halves.push(HalfEdge {
                    origin: a,
                    next: start + (j + 1) % f.len(),
                    face,
                    twin,
                    edge,
                });
            }
            starts.push(halves.len());
        }
        Ok(Self {
            positions: c.positions.clone(),
            edges,
            faces: triangles,
            halves,
            render_faces: vec![],
            render_ids: vec![],
            polygons: c.faces.clone(),
            starts,
            owners,
        })
    }
    pub fn polygonal(&self) -> bool {
        !self.polygons.is_empty()
    }
    pub fn face(&self, id: usize) -> &[usize] {
        if self.polygonal() {
            &self.polygons[id]
        } else {
            &self.faces[id]
        }
    }
    pub fn face_halves(&self, id: usize) -> &[HalfEdge] {
        if self.polygonal() {
            &self.halves[self.starts[id]..self.starts[id + 1]]
        } else {
            &self.halves[3 * id..3 * id + 3]
        }
    }
    pub fn owner(&self, triangle: usize) -> usize {
        self.owners.get(triangle).copied().unwrap_or(triangle)
    }
    pub fn count(&self, mode: Element) -> usize {
        match mode {
            Element::Vertex => self.positions.len(),
            Element::Edge => self.edges.len(),
            Element::Face if self.polygonal() => self.polygons.len(),
            Element::Face => self.faces.len(),
        }
    }
    pub fn normal(&self, id: usize) -> Vec3 {
        if self.polygonal() {
            let f = self.face(id);
            let p = self.positions[f[0]];
            return crate::polygon::pairs(f)
                .map(|(a, b)| (self.positions[a] - p).cross(self.positions[b] - p))
                .sum::<Vec3>()
                .normalize_or_zero();
        }
        let [a, b, c] = self.faces[id].map(|i| self.positions[i]);
        (b - a).cross(c - a).normalize_or_zero()
    }
}

#[derive(Debug, Clone)]
pub struct MeshSelection {
    pub object: u64,
    pub mode: Element,
    pub ids: BTreeSet<usize>,
    pub topology: Arc<Topology>,
    /// Populated when a topology-changing operation cannot uniquely remap the prior selection.
    pub notice: Option<String>,
}
impl MeshSelection {
    pub fn vertices(&self) -> BTreeSet<usize> {
        if self.mode == Element::Vertex {
            return self.ids.clone();
        }
        self.ids
            .iter()
            .flat_map(|&i| {
                let points: &[usize] = if self.mode == Element::Edge {
                    &self.topology.edges[i]
                } else {
                    self.topology.face(i)
                };
                points.iter().copied()
            })
            .collect()
    }
    pub fn center(&self) -> Option<Vec3> {
        let ids = self.vertices();
        if ids.is_empty() {
            return None;
        }
        Some(
            ids.iter()
                .map(|&i| self.topology.positions[i])
                .sum::<Vec3>()
                / ids.len() as f32,
        )
    }
    pub fn world_center(&self, transform: Transform3D) -> Option<[f32; 3]> {
        Some(
            transform
                .matrix()
                .transform_point3(self.center()?)
                .to_array(),
        )
    }
    pub(crate) fn select(&mut self, ids: Vec<usize>, extend: bool) -> Result<()> {
        ensure!(
            ids.iter().all(|&i| i < self.topology.count(self.mode)),
            "元素编号越界，请刷新网格"
        );
        if !extend {
            self.ids = ids.into_iter().collect();
        } else {
            for i in ids.into_iter().collect::<BTreeSet<_>>() {
                if !self.ids.insert(i) {
                    self.ids.remove(&i);
                }
            }
        }
        self.notice = None;
        Ok(())
    }
    pub(crate) fn select_semantic_ids(&mut self, ids: Vec<usize>, extend: bool) -> Result<()> {
        ensure!(
            ids.iter().all(|&i| i < self.topology.count(self.mode)),
            "元素编号越界，请刷新网格"
        );
        if extend {
            self.ids.extend(ids);
        } else {
            self.ids = ids.into_iter().collect();
        }
        self.notice = None;
        Ok(())
    }
    /// Traceably remap the current element selection onto a new topology by geometric match.
    /// If any selected element disappears, splits, or matches ambiguously, clears the selection
    /// and records an explicit reason in `self.notice` instead of selecting the wrong index.
    pub(crate) fn remap_to_topology(&mut self, next: Arc<Topology>, reason: &str) {
        let old = self.topology.clone();
        if self.ids.is_empty() {
            self.topology = next;
            self.notice = None;
            return;
        }
        let close = |a: Vec3, b: Vec3| {
            let tol = 1e-5 * (1.0 + a.length().max(b.length()));
            (a - b).length() <= tol
        };
        let mut mapped = BTreeSet::new();
        let mut unique = true;
        match self.mode {
            Element::Vertex => {
                for &id in &self.ids {
                    let Some(&p) = old.positions.get(id) else {
                        unique = false;
                        break;
                    };
                    let hits: Vec<usize> = next
                        .positions
                        .iter()
                        .enumerate()
                        .filter_map(|(i, &q)| close(p, q).then_some(i))
                        .collect();
                    if hits.len() != 1 || !mapped.insert(hits[0]) {
                        unique = false;
                        break;
                    }
                }
            }
            Element::Edge => {
                for &id in &self.ids {
                    let Some(&[a, b]) = old.edges.get(id) else {
                        unique = false;
                        break;
                    };
                    let (pa, pb) = (old.positions[a], old.positions[b]);
                    let hits: Vec<usize> = next
                        .edges
                        .iter()
                        .enumerate()
                        .filter_map(|(i, &[na, nb])| {
                            let (qa, qb) = (next.positions[na], next.positions[nb]);
                            ((close(pa, qa) && close(pb, qb)) || (close(pa, qb) && close(pb, qa)))
                                .then_some(i)
                        })
                        .collect();
                    if hits.len() != 1 || !mapped.insert(hits[0]) {
                        unique = false;
                        break;
                    }
                }
            }
            Element::Face => {
                let next_count = next.count(Element::Face);
                for &id in &self.ids {
                    if id >= old.count(Element::Face) {
                        unique = false;
                        break;
                    }
                    let old_pts: Vec<Vec3> = old.face(id).iter().map(|&v| old.positions[v]).collect();
                    let hits: Vec<usize> = (0..next_count)
                        .filter(|&nf| {
                            let nface = next.face(nf);
                            if nface.len() != old_pts.len() {
                                return false;
                            }
                            let mut used = vec![false; nface.len()];
                            old_pts.iter().all(|&op| {
                                if let Some(pos) = nface
                                    .iter()
                                    .enumerate()
                                    .find(|&(j, &nv)| !used[j] && close(op, next.positions[nv]))
                                    .map(|(j, _)| j)
                                {
                                    used[pos] = true;
                                    true
                                } else {
                                    false
                                }
                            })
                        })
                        .collect();
                    if hits.len() != 1 || !mapped.insert(hits[0]) {
                        unique = false;
                        break;
                    }
                }
            }
        }
        self.topology = next;
        if unique && mapped.len() == self.ids.len() {
            self.ids = mapped;
            self.notice = None;
        } else {
            self.ids.clear();
            self.notice = Some(format!(
                "{reason}后原选区无法唯一映射，已清空选区，请重新选择"
            ));
        }
    }
    pub(crate) fn expand(&mut self, axis: Option<Axis>) -> Result<()> {
        let t = &self.topology;
        let seed = *self.ids.first().context("请先点选一个元素")?;
        ensure!(self.ids.len() == 1, "请只选择一个起始元素");
        let mut todo = vec![seed];
        let mut found = self.ids.clone();
        match self.mode {
            Element::Face => {
                let normal = t.normal(seed);
                while let Some(f) = todo.pop() {
                    for h in t.face_halves(f) {
                        if let Some(twin) = h.twin {
                            let next = t.halves[twin].face;
                            if t.normal(next).dot(normal) > 0.999999 && found.insert(next) {
                                todo.push(next);
                            }
                        }
                    }
                }
            }
            Element::Edge => {
                // Follow the section perpendicular to the chosen local axis. Reject
                // branches (e.g. triangulated caps) instead of guessing a route.
                let a = axis.unwrap_or(Axis::Y) as usize;
                let level = t.positions[t.edges[seed][0]][a];
                let eps = (1.0 + level.abs()) * 1e-6;
                let mut adjacent = vec![Vec::new(); t.positions.len()];
                for (i, ends) in t.edges.iter().enumerate() {
                    if ends
                        .iter()
                        .all(|&v| (t.positions[v][a] - level).abs() <= eps)
                    {
                        for &v in ends {
                            adjacent[v].push(i);
                        }
                    }
                }
                ensure!(
                    adjacent[t.edges[seed][0]].contains(&seed),
                    "请选择与指定轴垂直的边"
                );
                while let Some(e) = todo.pop() {
                    for v in t.edges[e] {
                        ensure!(adjacent[v].len() == 2, "截面不闭合或有分叉，请改用多选");
                        for &next in &adjacent[v] {
                            if found.insert(next) {
                                todo.push(next);
                            }
                        }
                    }
                }
            }
            Element::Vertex => anyhow::bail!("请选择边或面"),
        }
        self.ids = found;
        self.notice = None;
        Ok(())
    }
}
impl Scene3D {
    pub(crate) fn set_mesh_mode(&mut self, mode: Option<Element>) -> Result<()> {
        let Some(mode) = mode else {
            self.mesh_edit = None;
            return Ok(());
        };
        let node = self.selected_node().context("请先选中一个网格")?;
        ensure!(
            !node.is_group
                && self.secondary_ids.is_empty()
                && self.visible_meshes().any(|n| n.id == node.id),
            "请选择单个可见网格"
        );
        let topology = match &self.mesh_edit {
            Some(m) if m.object == node.id => m.topology.clone(),
            _ if node.model.curve.is_some() => anyhow::bail!("请先将曲线转为多边形"),
            _ if node.model.cage.is_some() => {
                Arc::new(Topology::from_cage(node.model.cage.as_ref().unwrap())?)
            }
            _ => Arc::new(Topology::build(node.base_mesh())?),
        };
        self.mesh_edit = Some(MeshSelection {
            object: node.id,
            mode,
            ids: Default::default(),
            topology,
            notice: None,
        });
        Ok(())
    }
    pub(crate) fn elements_mut(&mut self) -> Result<&mut MeshSelection> {
        self.mesh_edit
            .as_mut()
            .context("请先进入点、边或面编辑模式")
    }
}

#[cfg(test)]
mod remap_tests {
    use super::*;
    use crate::{Edit, RepairOp, default_cube_scene};

    #[test]
    fn non_unique_or_modified_selection_clears_and_sets_notice() {
        let mut s = default_cube_scene();
        Edit::RemoveModifier { index: 0 }
            .apply_to_draft(&mut s, false)
            .unwrap();
        Edit::Polygonize {}.apply_to_draft(&mut s, false).unwrap();
        Edit::MeshMode {
            mode: Some(Element::Vertex),
        }
        .apply_to_draft(&mut s, false)
        .unwrap();
        // Move vertex 0 upward to warp its incident quads into non-planar faces.
        Edit::SelectElements {
            ids: vec![0],
            extend: false,
        }
        .apply_to_draft(&mut s, false)
        .unwrap();
        Edit::MoveElements {
            delta: [0.0, 0.25, 0.0],
        }
        .apply_to_draft(&mut s, false)
        .unwrap();
        // Selection survives MoveElements cleanly.
        assert_eq!(s.mesh_edit.as_ref().unwrap().ids, BTreeSet::from([0]));
        assert!(s.mesh_edit.as_ref().unwrap().notice.is_none());

        // Flattening non-planar faces moves vertex 0 so its old coordinate no longer matches.
        // Traceable remap must clear selection and report an explicit notice instead of wrong index.
        Edit::RepairMesh {
            repair: RepairOp::FlattenNonPlanar {},
        }
        .apply_to_draft(&mut s, false)
        .unwrap();
        let m = s.mesh_edit.as_ref().unwrap();
        assert!(
            m.ids.is_empty(),
            "modified vertex should clear selection instead of selecting a stale index"
        );
        assert!(
            m.notice
                .as_deref()
                .is_some_and(|n| n.contains("无法唯一映射")),
            "expected explicit notice, got {:?}",
            m.notice
        );

        // Selecting an unmoved vertex and running RecalculateNormals preserves selection uniquely.
        Edit::SelectElements {
            ids: vec![1],
            extend: false,
        }
        .apply_to_draft(&mut s, false)
        .unwrap();
        assert!(s.mesh_edit.as_ref().unwrap().notice.is_none());
        Edit::RepairMesh {
            repair: RepairOp::RecalculateNormals {},
        }
        .apply_to_draft(&mut s, false)
        .unwrap();
        let m = s.mesh_edit.as_ref().unwrap();
        assert_eq!(m.ids, BTreeSet::from([1]));
        assert!(m.notice.is_none());
    }
}
