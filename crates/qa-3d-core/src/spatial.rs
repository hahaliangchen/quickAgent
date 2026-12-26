//! World-space measurement, exact surface clearance/penetration, and precision snapping
//! shared by the inspector and the agent.
pub(crate) mod surface;
pub use surface::Relation;

use crate::{Aabb3, Axis, Scene3D, Transform3D};
use anyhow::{Context, Result, ensure};
use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use surface::{
    TriBvh, WorldTri, closest_point_on_segment, closest_points_between_segments, query_pair_surface,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SnapTarget {
    #[default]
    Grid,
    Vertex,
    Edge,
    Face,
}

impl SnapTarget {
    pub fn label(self) -> &'static str {
        match self {
            Self::Grid => "网格",
            Self::Vertex => "顶点",
            Self::Edge => "边",
            Self::Face => "面",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Anchor {
    Min,
    Center,
    Max,
}

impl Anchor {
    fn point(self, b: Aabb3) -> Vec3 {
        match self {
            Self::Min => b.min,
            Self::Center => b.center(),
            Self::Max => b.max,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct PairDistance {
    pub center_distance: f32,
    pub center_delta: Vec3,
    /// Positive values mean separation, negative values mean interval overlap.
    pub axis_gap: Vec3,
    pub box_clearance: f32,
    pub aabb_overlap: bool,
    /// Exact Euclidean distance between triangle surfaces (0 when touching or intersecting).
    pub surface_distance: f32,
    /// True when real triangle surfaces strictly cross or one solid encloses the other.
    pub intersecting: bool,
    pub relation: Relation,
    pub closest_a: Vec3,
    pub closest_b: Vec3,
}

#[derive(Debug, Serialize)]
pub struct Measurement {
    pub ids: Vec<u64>,
    pub bounds: Aabb3,
    pub size: Vec3,
    pub center: Vec3,
    pub pair: Option<PairDistance>,
}

fn valid_step(step: f32) -> Result<()> {
    ensure!(
        (0.001..=100.).contains(&step),
        "吸附步长应在 0.001 到 100 米之间"
    );
    Ok(())
}

impl Scene3D {
    /// Include hidden children too: placement moves the complete selected subtree.
    /// Transform vertices for rotated meshes, not the corners of a loose local box.
    fn measured_bounds(&self, ids: &[u64]) -> Result<HashMap<u64, Aabb3>> {
        ensure!(!ids.is_empty(), "请先选择物体");
        let mut included: HashSet<_> = ids.iter().copied().collect();
        ensure!(ids.len() == included.len(), "重复的对象 ID");
        let rows = self.tree_rows();
        for r in &rows {
            if r.node.parent_id.is_some_and(|p| included.contains(&p)) {
                included.insert(r.node.id);
            }
        }
        let mut bounds = HashMap::new();
        for r in rows.into_iter().rev() {
            let n = r.node;
            if !included.contains(&n.id) {
                continue;
            }
            let b = bounds.entry(n.id).or_insert_with(Aabb3::empty);
            if !n.is_group {
                let matrix = n.transform.matrix();
                if n.transform.rotation_deg == [0.; 3] {
                    b.merge(&n.mesh.aabb.transformed(matrix));
                } else {
                    for v in &n.mesh.vertices {
                        b.include(matrix.transform_point3(Vec3::from(v.pos)));
                    }
                }
            }
            let child = *b;
            if let Some(parent) = n.parent_id.filter(|id| included.contains(id)) {
                bounds
                    .entry(parent)
                    .or_insert_with(Aabb3::empty)
                    .merge(&child);
            }
        }
        for id in ids {
            let b = bounds.get(id).with_context(|| format!("未知对象 {id}"))?;
            ensure!(
                b.is_valid() && b.min.is_finite() && b.max.is_finite(),
                "对象 {id} 没有可测量的几何体"
            );
        }
        Ok(bounds)
    }

    fn subtree_members(&self, roots: &[u64]) -> HashSet<u64> {
        let mut included: HashSet<u64> = roots.iter().copied().collect();
        for r in self.tree_rows() {
            if r.node.parent_id.is_some_and(|p| included.contains(&p)) {
                included.insert(r.node.id);
            }
        }
        included
    }

    fn collect_world_tris(&self, members: &HashSet<u64>) -> Vec<WorldTri> {
        let mut out = Vec::new();
        for n in &self.nodes {
            if !members.contains(&n.id) || n.is_group || n.mesh.indices.len() < 3 {
                continue;
            }
            let m = n.transform.matrix();
            let world: Vec<Vec3> = n
                .mesh
                .vertices
                .iter()
                .map(|v| m.transform_point3(Vec3::from(v.pos)))
                .collect();
            for tri in n.mesh.indices.chunks_exact(3) {
                let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
                if i0 < world.len() && i1 < world.len() && i2 < world.len() {
                    out.push(WorldTri::new(world[i0], world[i1], world[i2]));
                }
            }
        }
        out
    }

    fn collect_world_vertices(&self, members: &HashSet<u64>) -> Vec<Vec3> {
        let mut out = Vec::new();
        for n in &self.nodes {
            if !members.contains(&n.id) || n.is_group {
                continue;
            }
            let m = n.transform.matrix();
            for v in &n.mesh.vertices {
                out.push(m.transform_point3(Vec3::from(v.pos)));
            }
        }
        out
    }

    fn collect_world_edges(&self, members: &HashSet<u64>) -> Vec<(Vec3, Vec3)> {
        let mut out = Vec::new();
        for n in &self.nodes {
            if !members.contains(&n.id) || n.is_group {
                continue;
            }
            let m = n.transform.matrix();
            // Prefer real polygon cage edges when present so snapping targets real CAD edges.
            if let Some(cage) = &n.model.cage
                && !cage.faces.is_empty()
            {
                let mut seen = HashSet::new();
                for face in &cage.faces {
                    for (&a, &b) in face.iter().zip(face.iter().cycle().skip(1)) {
                        let key = (a.min(b), a.max(b));
                        if seen.insert(key)
                            && a < cage.positions.len()
                            && b < cage.positions.len()
                        {
                            out.push((
                                m.transform_point3(cage.positions[a]),
                                m.transform_point3(cage.positions[b]),
                            ));
                        }
                    }
                }
                continue;
            }
            let world: Vec<Vec3> = n
                .mesh
                .vertices
                .iter()
                .map(|v| m.transform_point3(Vec3::from(v.pos)))
                .collect();
            let mut seen = HashSet::new();
            for tri in n.mesh.indices.chunks_exact(3) {
                for (i, j) in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
                    let key = (i.min(j), i.max(j));
                    if seen.insert(key)
                        && (i as usize) < world.len()
                        && (j as usize) < world.len()
                    {
                        out.push((world[i as usize], world[j as usize]));
                    }
                }
            }
        }
        out
    }

    pub fn measure(&self, ids: Option<&[u64]>) -> Result<Measurement> {
        let ids = match ids {
            None => self.selection_roots(),
            Some(ids) => {
                ensure!((1..=2).contains(&ids.len()), "请提供一个或两个对象 ID");
                ids.to_vec()
            }
        };
        let boxes = self.measured_bounds(&ids)?;
        let mut bounds = Aabb3::empty();
        for id in &ids {
            bounds.merge(&boxes[id]);
        }
        let pair = if let [id_a, id_b] = ids.as_slice() {
            let (a, b) = (boxes[id_a], boxes[id_b]);
            let center_delta = b.center() - a.center();
            let axis_gap = a.min.max(b.min) - a.max.min(b.max);
            let box_clearance = axis_gap.max(Vec3::ZERO).length();
            let aabb_overlap = box_clearance <= 1e-4;
            let bvh_a = TriBvh::build(self.collect_world_tris(&self.subtree_members(&[*id_a])));
            let bvh_b = TriBvh::build(self.collect_world_tris(&self.subtree_members(&[*id_b])));
            ensure!(
                !bvh_a.is_empty() && !bvh_b.is_empty(),
                "精确表面测距需要有效的三角网格"
            );
            let surf = query_pair_surface(&bvh_a, &bvh_b, aabb_overlap);
            Some(PairDistance {
                center_delta,
                center_distance: center_delta.length(),
                axis_gap,
                box_clearance,
                aabb_overlap,
                surface_distance: surf.distance,
                intersecting: surf.intersecting,
                relation: surf.relation,
                closest_a: surf.closest_a,
                closest_b: surf.closest_b,
            })
        } else {
            None
        };
        Ok(Measurement {
            ids,
            bounds,
            center: bounds.center(),
            size: bounds.max - bounds.min,
            pair,
        })
    }

    // Gather all deltas before mutating, so a selected parent carries each child exactly once.
    fn move_roots(&mut self, offsets: &HashMap<u64, Vec3>) -> Result<()> {
        let mut moved = HashMap::new();
        for r in self.tree_rows() {
            let Some(delta) = r.selected_root.and_then(|id| offsets.get(&id)) else {
                continue;
            };
            let p = Vec3::from(r.node.transform.position) + *delta;
            ensure!(
                p.is_finite() && p.abs().max_element() <= 1e6,
                "目标位置超出范围"
            );
            moved.insert(r.node.id, p.to_array());
        }
        for n in &mut self.nodes {
            if let Some(p) = moved.get(&n.id) {
                n.transform.position = *p;
            }
        }
        Ok(())
    }

    pub(crate) fn place(&mut self, align: Option<(Axis, Anchor)>) -> Result<()> {
        let roots = self.selection_roots();
        let boxes = self.measured_bounds(&roots)?;
        let (i, anchor, target) = if let Some((axis, anchor)) = align {
            ensure!(roots.len() >= 2, "对齐至少需要两个独立对象");
            let active = self.transform_target().context("没有参考物体")?;
            let i = axis as usize;
            (i, anchor, anchor.point(boxes[&active.id])[i])
        } else {
            (1, Anchor::Min, 0.)
        };
        let mut offsets = HashMap::new();
        for root in roots {
            let mut offset = Vec3::ZERO;
            offset[i] = target - anchor.point(boxes[&root])[i];
            offsets.insert(root, offset);
        }
        self.move_roots(&offsets)
    }

    pub(crate) fn snap_grid(&mut self, step: f32, axis: Option<Axis>) -> Result<()> {
        valid_step(step)?;
        let p = self
            .transform_target()
            .context("请先选择物体")?
            .transform
            .position;
        let mut delta = Vec3::ZERO;
        for i in 0..3 {
            if axis.is_none_or(|a| a as usize == i) {
                delta[i] = (p[i] / step).round() * step - p[i];
            }
        }
        let offsets = self
            .selection_roots()
            .into_iter()
            .map(|id| (id, delta))
            .collect();
        self.move_roots(&offsets)
    }

    pub(crate) fn set_snap(&mut self, step: f32) -> Result<()> {
        if step != 0. {
            valid_step(step)?;
        }
        self.snap_step = step;
        Ok(())
    }

    pub(crate) fn set_snap_target(&mut self, target: SnapTarget) {
        self.snap_target = target;
    }

    /// Snap selected root subtree(s) onto the nearest vertex, edge, or face of `target_id`.
    pub(crate) fn snap_to(
        &mut self,
        target_id: u64,
        mode: SnapTarget,
        align_normal: bool,
    ) -> Result<()> {
        ensure!(
            mode != SnapTarget::Grid,
            "网格吸附请使用 snap_grid，顶点/边/面吸附请选择 vertex、edge 或 face"
        );
        ensure!(
            self.nodes.iter().any(|n| n.id == target_id),
            "未知的目标对象 {target_id}"
        );
        let roots = self.selection_roots();
        ensure!(!roots.is_empty(), "请先选择要吸附的物体");
        let target_members = self.subtree_members(&[target_id]);
        let move_roots: Vec<u64> = roots
            .into_iter()
            .filter(|id| !target_members.contains(id))
            .collect();
        ensure!(
            !move_roots.is_empty(),
            "目标对象不能是当前选中物体本身或其父级"
        );
        let src_members = self.subtree_members(&move_roots);
        ensure!(
            src_members.is_disjoint(&target_members),
            "不能将父级吸附到自己的子级"
        );

        let compute_snap = |scene: &Scene3D| -> Result<(Vec3, Vec3)> {
            match mode {
                SnapTarget::Vertex => {
                    let src_v = scene.collect_world_vertices(&src_members);
                    let tgt_v = scene.collect_world_vertices(&target_members);
                    ensure!(!src_v.is_empty() && !tgt_v.is_empty(), "缺少可吸附的顶点");
                    let mut best_sq = f32::INFINITY;
                    let mut best_delta = Vec3::ZERO;
                    for &s in &src_v {
                        for &t in &tgt_v {
                            let d2 = s.distance_squared(t);
                            if d2 < best_sq {
                                best_sq = d2;
                                best_delta = t - s;
                            }
                        }
                    }
                    Ok((best_delta, Vec3::Y))
                }
                SnapTarget::Edge => {
                    let src_e = scene.collect_world_edges(&src_members);
                    let tgt_e = scene.collect_world_edges(&target_members);
                    ensure!(!src_e.is_empty() && !tgt_e.is_empty(), "缺少可吸附的边");
                    let mut best_sq = f32::INFINITY;
                    let mut best_delta = Vec3::ZERO;
                    for &(sa, sb) in &src_e {
                        for &(ta, tb) in &tgt_e {
                            let (pa, pb) = closest_points_between_segments(sa, sb, ta, tb);
                            let d2 = pa.distance_squared(pb);
                            if d2 < best_sq {
                                best_sq = d2;
                                best_delta = pb - pa;
                            }
                        }
                    }
                    Ok((best_delta, Vec3::Y))
                }
                SnapTarget::Face => {
                    let bvh_s = TriBvh::build(scene.collect_world_tris(&src_members));
                    let bvh_t = TriBvh::build(scene.collect_world_tris(&target_members));
                    ensure!(!bvh_s.is_empty() && !bvh_t.is_empty(), "缺少可吸附的表面");
                    let q = query_pair_surface(&bvh_s, &bvh_t, false);
                    Ok((q.closest_b - q.closest_a, q.normal_b))
                }
                SnapTarget::Grid => unreachable!(),
            }
        };

        let (mut delta, face_normal) = compute_snap(self)?;
        if align_normal
            && mode == SnapTarget::Face
            && face_normal.length_squared() > 1e-6
            && move_roots.len() == 1
        {
            let root_id = move_roots[0];
            if let Some(node) = self.nodes.iter_mut().find(|n| n.id == root_id) {
                let q = Quat::from_rotation_arc(Vec3::Y, face_normal.normalize());
                let (rx, ry, rz) = q.to_euler(glam::EulerRot::XYZ);
                node.transform.rotation_deg = [
                    rx.to_degrees(),
                    ry.to_degrees(),
                    rz.to_degrees(),
                ];
            }
            delta = compute_snap(self)?.0;
        }
        let offsets = move_roots.into_iter().map(|id| (id, delta)).collect();
        self.move_roots(&offsets)
    }

    pub(crate) fn snapped_delta(&self, t: Transform3D, mut delta: [f32; 3]) -> [f32; 3] {
        if self.snap_target == SnapTarget::Grid {
            let step = self.snap_step;
            if step <= 0.0 {
                return delta;
            }
            for (v, p) in delta.iter_mut().zip(t.position) {
                if *v != 0. {
                    *v = ((p + *v) / step).round() * step - p;
                }
            }
            return delta;
        }
        // Magnetic Vertex / Edge / Face snap during relative moves and drag previews.
        let radius = if self.snap_step > 0.0 {
            self.snap_step
        } else {
            0.08
        };
        let src_roots = self.selection_roots();
        let src_members = self.subtree_members(&src_roots);
        let other_members: HashSet<u64> = self
            .visible_meshes()
            .map(|n| n.id)
            .filter(|id| !src_members.contains(id))
            .collect();
        if other_members.is_empty() {
            return delta;
        }
        let probe = Vec3::from(t.position) + Vec3::from(delta);
        let snap_pt = match self.snap_target {
            SnapTarget::Vertex => {
                let mut best_sq = radius * radius;
                let mut hit = None;
                for v in self.collect_world_vertices(&other_members) {
                    let d2 = probe.distance_squared(v);
                    if d2 < best_sq {
                        best_sq = d2;
                        hit = Some(v);
                    }
                }
                hit
            }
            SnapTarget::Edge => {
                let mut best_sq = radius * radius;
                let mut hit = None;
                for (a, b) in self.collect_world_edges(&other_members) {
                    let q = closest_point_on_segment(probe, a, b);
                    let d2 = probe.distance_squared(q);
                    if d2 < best_sq {
                        best_sq = d2;
                        hit = Some(q);
                    }
                }
                hit
            }
            SnapTarget::Face => {
                let bvh = TriBvh::build(self.collect_world_tris(&other_members));
                bvh.closest_point(probe)
                    .filter(|(d2, _, _)| *d2 < radius * radius)
                    .map(|(_, q, _)| q)
            }
            SnapTarget::Grid => None,
        };
        if let Some(target_pos) = snap_pt {
            return (target_pos - Vec3::from(t.position)).to_array();
        }
        delta
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Edit, PrimitiveKind};
    fn pair() -> Scene3D {
        let mut s = Scene3D::new("pair");
        for x in [0., 2.] {
            s.add_primitive(PrimitiveKind::Cube);
            s.selected_node_mut().unwrap().transform = Transform3D::from_pos(x, 1., 0.);
        }
        s.toggle_selection(1);
        s
    }
    #[test]
    fn distances_separate_overlap_from_clearance_and_preserve_selection() {
        let mut s = pair();
        let d = s.measure(Some(&[1, 2])).unwrap().pair.unwrap();
        assert_eq!(d.center_distance, 2.);
        assert!((d.box_clearance - 1.4).abs() < 1e-5);
        assert!(d.axis_gap.y < 0.);
        assert_eq!(s.selected_id, Some(1));
        assert!(s.measure(Some(&[1, 1])).is_err());
        assert!(s.measure(Some(&[1, 99])).is_err());
        s.nodes[1].transform.position[0] = 0.2;
        assert_eq!(s.measure(None).unwrap().pair.unwrap().box_clearance, 0.);
    }
    #[test]
    fn align_and_ground_keep_active_reference_and_subtree_offsets() {
        let mut s = pair();
        s.group_selection().unwrap();
        let id = s.add_primitive(PrimitiveKind::Sphere);
        s.toggle_selection(3);
        let reference = s.measure(Some(&[3])).unwrap().bounds.max.x;
        s.place(Some((Axis::X, Anchor::Max))).unwrap();
        assert!((s.measure(Some(&[id])).unwrap().bounds.max.x - reference).abs() < 1e-5);
        s.toggle_selection(1);
        s.place(None).unwrap();
        assert!(s.measure(None).unwrap().bounds.min.y.abs() < 1e-5);
        assert_eq!(
            s.nodes[0].transform.position[1],
            s.nodes[1].transform.position[1]
        );
    }
    #[test]
    fn grid_keeps_offsets_and_drag_uses_same_result_as_commit() {
        let mut s = pair();
        s.nodes[0].transform.position = [-0.16, 1.02, 0.];
        s.snap_grid(0.1, Some(Axis::X)).unwrap();
        assert_eq!(s.nodes[0].transform.position, [-0.2, 1.02, 0.]);
        assert!((s.nodes[1].transform.position[0] - 1.96).abs() < 1e-5);
        s.set_snap(0.1).unwrap();
        let cmd = Edit::Translate {
            delta: [0.063, 0., 0.],
        };
        let preview = s.transform_selection(&cmd).unwrap();
        cmd.apply_to_draft(&mut s, false).unwrap();
        assert_eq!(preview[&1], s.nodes[0].transform);
        assert_eq!(preview[&1].position, [-0.1, 1.02, 0.]);
        assert!(s.snap_grid(0., None).is_err());
        assert!(s.set_snap(f32::NAN).is_err());
    }

    #[test]
    fn rotated_boxes_separate_aabb_overlap_from_true_surface_distance_and_penetration() {
        // Two thin 1.0 x 0.1 x 0.1 bars rotated 45 degrees around Z and separated by a known
        // exact perpendicular distance of 0.05 m: their world AABBs overlap strongly, yet
        // true triangle surfaces are strictly separated by 0.05 m!
        let mut s = Scene3D::new("rotated-clearance");
        let a = s.add_node(
            "BarA",
            "",
            Transform3D {
                position: [0.0, 0.0, 0.0],
                rotation_deg: [0.0, 0.0, 45.0],
                scale: [1.0, 1.0, 1.0],
            },
            Default::default(),
            crate::mesh::box_mesh(1.0, 0.10, 0.10),
        );
        // Perpendicular to 45 deg bar axis (+1, +1, 0)/sqrt(2) is (-1, +1, 0)/sqrt(2).
        // Each half-thickness is 0.05 m -> center offset = (0.05 + 0.05 + 0.05) = 0.15 m -> 0.05 m gap!
        let offset = 0.15 / 2.0_f32.sqrt();
        let b = s.add_node(
            "BarB",
            "",
            Transform3D {
                position: [-offset, offset, 0.0],
                rotation_deg: [0.0, 0.0, 45.0],
                scale: [1.0, 1.0, 1.0],
            },
            Default::default(),
            crate::mesh::box_mesh(1.0, 0.10, 0.10),
        );

        let d = s.measure(Some(&[a, b])).unwrap().pair.unwrap();
        assert_eq!(d.box_clearance, 0.0, "world AABBs must overlap");
        assert!(d.aabb_overlap);
        assert!(!d.intersecting, "rotated bars are geometrically separated");
        assert_eq!(d.relation, Relation::AabbOverlapOnly);
        assert!(
            (d.surface_distance - 0.05).abs() < 1e-4,
            "expected exact 0.05 m surface distance, got {}",
            d.surface_distance
        );
        assert!(((d.closest_b - d.closest_a).length() - 0.05).abs() < 1e-4);

        // Move BarB flush against BarA (center offset = 0.10 m) -> Touching, not Intersecting
        let flush = 0.10 / 2.0_f32.sqrt();
        s.nodes[1].transform.position = [-flush, flush, 0.0];
        let t = s.measure(Some(&[a, b])).unwrap().pair.unwrap();
        assert_eq!(t.surface_distance, 0.0);
        assert!(!t.intersecting);
        assert_eq!(t.relation, Relation::Touching);

        // Move BarB to penetrate BarA by 0.02 m -> Intersecting!
        let pen = 0.08 / 2.0_f32.sqrt();
        s.nodes[1].transform.position = [-pen, pen, 0.0];
        let p = s.measure(Some(&[a, b])).unwrap().pair.unwrap();
        assert_eq!(p.surface_distance, 0.0);
        assert!(p.intersecting);
        assert_eq!(p.relation, Relation::Intersecting);

        // Strict enclosure (tiny box completely inside large box, no crossing edges) -> Intersecting!
        let outer = s.add_node("Outer", "", Default::default(), Default::default(), crate::mesh::box_mesh(1.0, 1.0, 1.0));
        let inner = s.add_node("Inner", "", Default::default(), Default::default(), crate::mesh::box_mesh(0.2, 0.2, 0.2));
        let enc = s.measure(Some(&[outer, inner])).unwrap().pair.unwrap();
        assert!(enc.intersecting);
        assert_eq!(enc.relation, Relation::Intersecting);
    }

    #[test]
    fn vertex_edge_face_snap_places_objects_precisely_and_rejects_self() {
        let mut s = Scene3D::new("snap");
        let a = s.add_node("Base", "", Transform3D::from_pos(0.0, 0.0, 0.0), Default::default(), crate::mesh::box_mesh(1.0, 0.2, 1.0));
        let b = s.add_node("Part", "", Transform3D::from_pos(0.85, 0.45, 0.0), Default::default(), crate::mesh::box_mesh(0.2, 0.2, 0.2));
        s.select_one(Some(b));

        // Self-snap rejected
        assert!(s.snap_to(b, SnapTarget::Vertex, false).is_err());

        // Vertex snap: nearest vertex of Part lands exactly on nearest vertex of Base
        s.snap_to(a, SnapTarget::Vertex, false).unwrap();
        let mv = s.measure(Some(&[a, b])).unwrap().pair.unwrap();
        assert!(mv.surface_distance < 1e-4);

        // Face snap from above: Part drops flush onto top face of Base (Y = 0.10 -> Part min Y = 0.10)
        s.nodes[1].transform.position = [0.0, 0.50, 0.0];
        s.snap_to(a, SnapTarget::Face, false).unwrap();
        let mf = s.measure(Some(&[a, b])).unwrap().pair.unwrap();
        assert_eq!(mf.relation, Relation::Touching);
        assert!(!mf.intersecting);
        assert!((s.measure(Some(&[b])).unwrap().bounds.min.y - 0.10).abs() < 1e-4);

        // Edge snap from offset
        s.nodes[1].transform.position = [0.75, 0.35, 0.0];
        s.snap_to(a, SnapTarget::Edge, false).unwrap();
        let me = s.measure(Some(&[a, b])).unwrap().pair.unwrap();
        assert!(me.surface_distance < 1e-4);
    }
}
