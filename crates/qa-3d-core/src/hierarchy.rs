//! Transform hierarchy. Nodes store world TRS so attaching/detaching never moves geometry.
//! Evaluate the edit delta once per selected subtree, including hidden descendants.
use crate::{Aabb3, Edit, MeshData, PbrMaterial, Scene3D, SceneNode, Transform3D};
use anyhow::{Context, Result, ensure};
use glam::{EulerRot, Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pivot {
    #[default]
    Individual,
    Common,
}

pub struct TreeRow<'a> {
    pub node: &'a SceneNode,
    pub depth: usize,
    pub has_children: bool,
    pub visible: bool,
    /// Topmost selected ancestor, including the node itself.
    pub selected_root: Option<u64>,
}

impl Scene3D {
    /// Stable sibling order even when the parent was created after its children.
    pub fn tree_rows(&self) -> Vec<TreeRow<'_>> {
        let mut children = HashMap::<_, Vec<_>>::new();
        for node in &self.nodes {
            children.entry(node.parent_id).or_default().push(node);
        }
        let selected: HashSet<_> = self.selected_ids().collect();
        let mut rows = Vec::with_capacity(self.nodes.len());
        let mut stack = Vec::new();
        for node in children.remove(&None).unwrap_or_default().into_iter().rev() {
            stack.push((node, 0, true, None));
        }
        while let Some((node, depth, parent_visible, ancestor)) = stack.pop() {
            let visible = parent_visible && node.visible;
            let selected_root = ancestor.or_else(|| selected.contains(&node.id).then_some(node.id));
            let kids = children.remove(&Some(node.id)).unwrap_or_default();
            rows.push(TreeRow {
                node,
                depth,
                visible,
                selected_root,
                has_children: !kids.is_empty(),
            });
            for child in kids.into_iter().rev() {
                stack.push((child, depth + 1, visible, selected_root));
            }
        }
        rows
    }

    pub fn visible_meshes(&self) -> impl Iterator<Item = &SceneNode> {
        self.tree_rows()
            .into_iter()
            .filter(|r| r.visible && !r.node.is_group)
            .map(|r| r.node)
    }

    pub fn selected_subtrees(&self) -> HashSet<u64> {
        self.tree_rows()
            .into_iter()
            .filter(|r| r.selected_root.is_some())
            .map(|r| r.node.id)
            .collect()
    }

    pub(crate) fn selection_roots(&self) -> Vec<u64> {
        let roots: HashSet<_> = self
            .tree_rows()
            .into_iter()
            .filter(|r| r.selected_root == Some(r.node.id))
            .map(|r| r.node.id)
            .collect();
        self.selected_ids()
            .filter(|id| roots.contains(id))
            .collect()
    }

    pub fn group_selection(&mut self) -> Result<()> {
        let roots = self.selection_roots();
        ensure!(!roots.is_empty(), "请先选择要成组的对象");
        ensure!(self.nodes.len() < 100_000, "too many objects");
        let roots: HashSet<_> = roots.into_iter().collect();
        let mut parents = self
            .nodes
            .iter()
            .filter(|n| roots.contains(&n.id))
            .map(|n| n.parent_id);
        let first = parents.next().unwrap();
        let parent = if parents.all(|p| p == first) {
            first
        } else {
            None
        };
        let center = self
            .edit_bounds()
            .context("所选对象没有可用的中心")?
            .center();
        let mut mesh = MeshData::from_parts(vec![], vec![]);
        mesh.aabb.include(Vec3::ZERO);
        let id = self.add_node(
            format!("组合 #{}", self.next_id),
            "组合",
            Transform3D::from_pos(center.x, center.y, center.z),
            PbrMaterial::solid(0.8, 0.8, 0.8, 0., 0.5),
            mesh,
        );
        let group = self.nodes.last_mut().unwrap();
        group.is_group = true;
        group.parent_id = parent;
        group.selectable = false;
        group.cast_shadow = false;
        for n in &mut self.nodes {
            if roots.contains(&n.id) {
                n.parent_id = Some(id);
            }
        }
        self.select_one(Some(id));
        Ok(())
    }

    pub(crate) fn ungroup(&mut self) -> Result<()> {
        let selected: HashSet<_> = self.selected_ids().collect();
        let groups: HashMap<_, _> = self
            .nodes
            .iter()
            .filter(|n| n.is_group && selected.contains(&n.id))
            .map(|n| (n.id, n.parent_id))
            .collect();
        ensure!(
            !groups.is_empty() && groups.len() == selected.len(),
            "请只选中要解组的组合"
        );
        let mut promoted = Vec::new();
        self.nodes.retain(|n| !groups.contains_key(&n.id));
        self.timeline.node_tracks.retain(|id, _| !groups.contains_key(id));
        for n in &mut self.nodes {
            let old = n.parent_id;
            while let Some(parent) = n.parent_id.and_then(|id| groups.get(&id)) {
                n.parent_id = *parent;
            }
            if n.parent_id != old {
                promoted.push(n.id);
            }
        }
        self.selected_id = promoted.pop();
        self.secondary_ids = promoted;
        self.bump_revision();
        Ok(())
    }

    pub(crate) fn reparent(&mut self, parent: Option<u64>) -> Result<()> {
        let mut targets: HashSet<_> = self.selected_ids().collect();
        if let Some(id) = parent {
            targets.remove(&id);
            let parents: HashMap<_, _> = self.nodes.iter().map(|n| (n.id, n.parent_id)).collect();
            let mut current = Some(id);
            while let Some(next) = current {
                ensure!(!targets.contains(&next), "不能将父级移到自己的子级下");
                current = *parents.get(&next).context("父级不存在")?;
            }
        }
        ensure!(!targets.is_empty(), "请先选子对象，再追加选择父级");
        for n in &mut self.nodes {
            if targets.contains(&n.id) {
                n.parent_id = parent;
            }
        }
        self.bump_revision();
        Ok(())
    }

    pub fn duplicate_selected(&mut self) -> Option<u64> {
        self.selected_id?;
        let targets = self.selected_subtrees();
        let mut copies: Vec<_> = self
            .nodes
            .iter()
            .filter(|n| targets.contains(&n.id))
            .cloned()
            .collect();
        let mut remap = HashMap::new();
        for n in &mut copies {
            remap.insert(n.id, self.next_id);
            n.id = self.next_id;
            self.next_id += 1;
            n.name.push_str(" 副本");
            n.transform.position[0] += 0.35;
        }
        for n in &mut copies {
            if let Some(link) = &mut n.model.boolean
                && let Some(&operand) = remap.get(&link.operand)
            {
                link.operand = operand;
            }
            if let Some(&new_id) = n.parent_id.and_then(|id| remap.get(&id)) {
                n.parent_id = Some(new_id);
            }
        }
        let mut cloned_tracks = Vec::new();
        for (&old_id, &new_id) in &remap {
            if let Some(track) = self.timeline.node_tracks.get(&old_id) {
                let mut new_track = track.clone();
                for kf in &mut new_track {
                    kf.value.position[0] += 0.35;
                }
                cloned_tracks.push((new_id, new_track));
            }
        }
        for (new_id, track) in cloned_tracks {
            self.timeline.node_tracks.insert(new_id, track);
        }
        let mut selection: Vec<_> = self.selected_ids().map(|id| remap[&id]).collect();
        self.selected_id = selection.pop();
        self.secondary_ids = selection;
        self.nodes.extend(copies);
        self.bump_revision();
        self.selected_id
    }

    pub fn delete_selected(&mut self) -> bool {
        let targets = self.selected_subtrees();
        if targets.is_empty() {
            return false;
        }
        self.nodes.retain(|n| !targets.contains(&n.id));
        self.timeline.node_tracks.retain(|id, _| !targets.contains(id));
        self.select_one(None);
        self.bump_revision();
        true
    }

    fn edit_bounds(&self) -> Option<Aabb3> {
        let mut bounds = Aabb3::empty();
        let mut origins = Aabb3::empty();
        for row in self
            .tree_rows()
            .into_iter()
            .filter(|r| r.selected_root.is_some())
        {
            let n = row.node;
            origins.include(Vec3::from(n.transform.position));
            if !n.is_group {
                bounds.merge(&n.mesh.aabb.transformed(n.transform.matrix()));
            }
        }
        if !bounds.is_valid() {
            bounds = origins;
        }
        bounds.is_valid().then_some(bounds)
    }

    /// A selected child of a selected parent cannot serve as a second pivot.
    pub fn transform_target(&self) -> Option<&SceneNode> {
        let id = self.selected_id?;
        let root = self
            .tree_rows()
            .iter()
            .find(|r| r.node.id == id)?
            .selected_root?;
        self.nodes.iter().find(|n| n.id == root)
    }

    pub fn common_center(&self) -> Option<[f32; 3]> {
        if self.pivot != Pivot::Common
            || self.secondary_ids.is_empty()
            || self.selection_roots().len() < 2
        {
            return None;
        }
        Some(self.edit_bounds()?.center().to_array())
    }

    /// The same map is used by gizmo preview, numeric input and API commit.
    pub fn transform_selection(&self, command: &Edit) -> Result<BTreeMap<u64, Transform3D>> {
        let active = self.transform_target().context("请先选中对象")?.transform;
        let snapped;
        let command = if let Edit::Translate { delta } = command
            && (self.snap_step > 0.0 || self.snap_target != crate::SnapTarget::Grid)
        {
            snapped = Edit::Translate {
                delta: self.snapped_delta(active, *delta),
            };
            &snapped
        } else {
            command
        };
        let mut result = BTreeMap::new();
        let common = self
            .common_center()
            .filter(|_| !matches!(command, Edit::ResetTransform {}));
        let mut frames = HashMap::new();
        for row in self.tree_rows() {
            let Some(root) = row.selected_root else {
                continue;
            };
            let n = row.node;
            if root == n.id {
                let mut from = n.transform;
                let mut to = command.transformed(from, active)?;
                if let Some(center) = common {
                    from = active;
                    to = command.transformed(active, active)?;
                    to.position = (Vec3::from(center)
                        + (Vec3::from(to.position) - Vec3::from(active.position)))
                    .to_array();
                    from.position = center;
                }
                frames.insert(root, (from, to));
            }
            let (from, to) = frames[&root];
            let t = if root == n.id && common.is_none() {
                to
            } else {
                inherit(n.transform, from, to)?
            };
            ensure!(
                t.position.iter().all(|v| v.abs() <= 1e6),
                "position outside supported range"
            );
            result.insert(n.id, t);
        }
        Ok(result)
    }
}

fn rotation(t: Transform3D) -> Quat {
    let [x, y, z] = t.rotation_deg.map(f32::to_radians);
    Quat::from_euler(EulerRot::YXZ, y, x, z)
}

fn inherit(mut t: Transform3D, from: Transform3D, to: Transform3D) -> Result<Transform3D> {
    let before = Vec3::from(from.position);
    let after = Vec3::from(to.position);
    let pos = Vec3::from(t.position);
    if from.rotation_deg == to.rotation_deg && from.scale == to.scale {
        t.position = (pos + (after - before)).to_array();
        return Ok(t);
    }
    let a = rotation(from);
    let b = rotation(to);
    let ratio = Vec3::from(to.scale) / Vec3::from(from.scale);
    let local = a.inverse() * (pos - before);
    t.position = (after + b * (local * ratio)).to_array();
    if from.scale != to.scale {
        // A general affine shear cannot be represented by the editor's TRS fields.
        // Reject it atomically rather than silently distorting a rotated child.
        let basis = a.inverse() * rotation(t);
        let mut scale = Vec3::ONE;
        for (i, axis) in [Vec3::X, Vec3::Y, Vec3::Z].into_iter().enumerate() {
            let dir = basis * axis;
            let scaled = dir * ratio;
            scale[i] = scaled.length();
            ensure!(
                scaled.normalize().abs_diff_eq(dir, 1e-4),
                "非等比缩放会使旋转的子对象发生剪切，请使用等比缩放"
            );
        }
        t.scale = (Vec3::from(t.scale) * scale).to_array();
        ensure!(
            t.scale
                .iter()
                .all(|v| v.is_finite() && *v >= 0.049999 && *v <= 20.00001),
            "子对象缩放超出范围"
        );
    }
    if from.rotation_deg != to.rotation_deg {
        let (y, x, z) = (b * a.inverse() * rotation(t))
            .normalize()
            .to_euler(EulerRot::YXZ);
        t.rotation_deg = [x, y, z].map(f32::to_degrees);
    }
    Ok(t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Axis, PrimitiveKind};

    fn pair() -> Scene3D {
        let mut s = Scene3D::new("pair");
        for x in [-1., 1.] {
            s.add_primitive(PrimitiveKind::Cube);
            s.selected_node_mut().unwrap().transform = Transform3D::from_pos(x, 0., 0.);
        }
        s.toggle_selection(1);
        s
    }
    fn apply(s: &mut Scene3D, cmd: Edit) {
        cmd.apply_to_draft(s, false).unwrap();
    }
    fn near(a: [f32; 3], b: [f32; 3]) {
        assert!(
            Vec3::from(a).abs_diff_eq(Vec3::from(b), 1e-5),
            "{a:?} != {b:?}"
        );
    }

    #[test]
    fn common_pivot_rotates_and_scales_offsets_without_changing_individual_default() {
        let mut s = pair();
        let turn = Edit::Rotate {
            degrees: [0., 90., 0.],
        };
        let mut individual = s.clone();
        apply(&mut individual, turn.clone());
        near(individual.nodes[0].transform.position, [-1., 0., 0.]);
        apply(
            &mut s,
            Edit::SetPivot {
                pivot: Pivot::Common,
            },
        );
        apply(&mut s, turn);
        near(s.nodes[0].transform.position, [0., 0., 1.]);
        near(s.nodes[1].transform.position, [0., 0., -1.]);
        apply(&mut s, Edit::Scale { factor: 2. });
        near(s.nodes[0].transform.position, [0., 0., 2.]);
        near(s.nodes[1].transform.scale, [2.; 3]);
    }

    #[test]
    fn hierarchy_preserves_world_pose_and_prevents_cycles_and_double_transforms() {
        let mut s = pair();
        let before = s.nodes[1].transform;
        apply(&mut s, Edit::SetParent { parent_id: 1 });
        assert_eq!(s.nodes[1].transform, before);
        assert!(
            Edit::SetParent { parent_id: 2 }
                .apply_to_draft(&mut s, false)
                .is_err()
        );
        s.toggle_selection(2);
        apply(
            &mut s,
            Edit::Translate {
                delta: [2., 0., 0.],
            },
        );
        near(s.nodes[1].transform.position, [3., 0., 0.]);
        apply(
            &mut s,
            Edit::Rotate {
                degrees: [0., 0., 90.],
            },
        );
        near(s.nodes[1].transform.position, [1., 2., 0.]);
        s.select_one(Some(2));
        apply(&mut s, Edit::ClearParent {});
        s.select_one(Some(1));
        apply(&mut s, Edit::Scale { factor: 2. });
        near(s.nodes[1].transform.position, [1., 2., 0.]);
    }

    #[test]
    fn nested_groups_remap_ids_and_inherit_visibility_without_overwriting_leaf_flags() {
        let mut s = pair();
        let stats = s.total_stats();
        apply(&mut s, Edit::Group {});
        apply(&mut s, Edit::Group {});
        assert_eq!(s.total_stats(), stats);
        assert_eq!(
            s.tree_rows().iter().map(|r| r.depth).collect::<Vec<_>>(),
            [0, 1, 2, 2]
        );
        assert!(s.selection_bounds().is_some());
        apply(
            &mut s,
            Edit::SetVisible {
                id: 1,
                visible: false,
            },
        );
        apply(
            &mut s,
            Edit::SetVisible {
                id: 4,
                visible: false,
            },
        );
        assert_eq!(s.total_stats().0, 0);
        assert!(s.selection_bounds().is_none());
        apply(
            &mut s,
            Edit::SetVisible {
                id: 4,
                visible: true,
            },
        );
        assert_eq!(s.total_stats().0, 1);
        apply(&mut s, Edit::Duplicate {});
        assert_eq!(s.selected_subtrees(), HashSet::from([5, 6, 7, 8]));
        assert_eq!(s.nodes[4].parent_id, Some(7));
        assert_eq!(s.nodes[6].parent_id, Some(8));
        apply(&mut s, Edit::Delete {});
        assert_eq!(s.nodes.len(), 4);
        s.select_one(Some(3));
        apply(&mut s, Edit::Ungroup {});
        assert_eq!(s.nodes[0].parent_id, Some(4));
        assert_eq!(s.selected_ids().collect::<Vec<_>>(), [1, 2]);
    }

    #[test]
    fn rotated_children_reject_shear_but_allow_uniform_scale() {
        let mut s = pair();
        s.nodes[0].transform.rotation_deg = [0., 45., 0.];
        apply(&mut s, Edit::Group {});
        assert!(
            s.transform_selection(&Edit::ScaleAxis {
                axis: Axis::X,
                factor: 2.
            })
            .is_err()
        );
        apply(&mut s, Edit::Scale { factor: 2. });
        near(s.nodes[0].transform.scale, [2.; 3]);
    }

    #[test]
    fn delete_and_duplicate_sync_timeline_node_tracks() {
        let mut s = pair();
        // Group nodes 1 and 2 under group 3
        apply(&mut s, Edit::Group {});
        let group_id = s.selected_id.unwrap();
        let child_id = 1u64;

        let mut g_end = s.nodes.iter().find(|n| n.id == group_id).unwrap().transform;
        g_end.position[1] += 1.0;
        let c_start = s.nodes.iter().find(|n| n.id == child_id).unwrap().transform;
        let mut c_end = c_start;
        c_end.position[2] += 2.0;

        s.timeline
            .set_node_keyframe(group_id, 1, s.nodes.iter().find(|n| n.id == group_id).unwrap().transform, crate::Interpolation::Linear)
            .unwrap();
        s.timeline
            .set_node_keyframe(group_id, 20, g_end, crate::Interpolation::Linear)
            .unwrap();
        s.timeline
            .set_node_keyframe(child_id, 1, c_start, crate::Interpolation::Linear)
            .unwrap();
        s.timeline
            .set_node_keyframe(child_id, 20, c_end, crate::Interpolation::Linear)
            .unwrap();

        // Duplicate group subtree -> cloned nodes must receive cloned tracks offset by +0.35 on X
        let dup_group_id = s.duplicate_selected().expect("duplicate group");
        assert_ne!(dup_group_id, group_id);
        assert!(s.timeline.node_tracks.contains_key(&dup_group_id));
        assert_eq!(s.timeline.node_tracks[&dup_group_id].len(), 2);
        let orig_x = s.timeline.node_tracks[&group_id][0].value.position[0];
        let dup_x = s.timeline.node_tracks[&dup_group_id][0].value.position[0];
        assert!((dup_x - (orig_x + 0.35)).abs() < 1e-4);

        let dup_child_ids: Vec<u64> = s
            .nodes
            .iter()
            .filter(|n| n.parent_id == Some(dup_group_id))
            .map(|n| n.id)
            .collect();
        assert_eq!(dup_child_ids.len(), 2);
        let cloned_child_tracks: Vec<u64> = dup_child_ids
            .iter()
            .copied()
            .filter(|id| s.timeline.node_tracks.contains_key(id))
            .collect();
        assert_eq!(cloned_child_tracks.len(), 1);
        assert_eq!(s.timeline.node_tracks[&cloned_child_tracks[0]].len(), 2);

        // Delete original group subtree -> original group + child tracks removed, duplicated tracks preserved
        s.select_one(Some(group_id));
        assert!(s.delete_selected());
        assert!(!s.timeline.node_tracks.contains_key(&group_id));
        assert!(!s.timeline.node_tracks.contains_key(&child_id));
        assert!(s.timeline.node_tracks.contains_key(&dup_group_id));
        assert!(s.timeline.node_tracks.contains_key(&cloned_child_tracks[0]));
    }

    #[test]
    fn set_keyframe_records_evaluated_pose_and_remove_keyframe_validates_existence() {
        let mut s = pair();
        s.select_one(Some(1));
        let start = s.nodes[0].transform;
        let mut end = start;
        end.position = [10.0, 4.0, 0.0];
        s.timeline
            .set_node_keyframe(1, 1, start, crate::Interpolation::Linear)
            .unwrap();
        s.timeline
            .set_node_keyframe(1, 21, end, crate::Interpolation::Linear)
            .unwrap();

        let mut cam1 = crate::CameraKeyframe::from_camera(&s.camera);
        let mut cam2 = cam1;
        cam1.yaw_deg = 0.0;
        cam2.yaw_deg = 100.0;
        s.timeline
            .set_camera_keyframe(1, cam1, crate::Interpolation::Linear)
            .unwrap();
        s.timeline
            .set_camera_keyframe(21, cam2, crate::Interpolation::Linear)
            .unwrap();

        let mut lk1 = crate::LightingKeyframe::from_scene(&s);
        let mut lk2 = lk1;
        lk1.sun_intensity = 1.0;
        lk2.sun_intensity = 5.0;
        s.timeline
            .set_lighting_keyframe(1, lk1, crate::Interpolation::Linear)
            .unwrap();
        s.timeline
            .set_lighting_keyframe(21, lk2, crate::Interpolation::Linear)
            .unwrap();

        // Inserting with None at midpoint frame 11 records evaluated pose, NOT rest pose
        apply(&mut s, Edit::SetKeyframe { frame: 11, interpolation: Some(crate::Interpolation::Linear), target: "node".into(), transform: None, camera: None, lighting: None });
        apply(&mut s, Edit::SetKeyframe { frame: 11, interpolation: Some(crate::Interpolation::Linear), target: "camera".into(), transform: None, camera: None, lighting: None });
        apply(&mut s, Edit::SetKeyframe { frame: 11, interpolation: Some(crate::Interpolation::Linear), target: "lighting".into(), transform: None, camera: None, lighting: None });

        let kf_node = s.timeline.node_tracks[&1].iter().find(|k| k.frame == 11).unwrap();
        let expected_mid_x = (start.position[0] + end.position[0]) * 0.5;
        assert!((kf_node.value.position[0] - expected_mid_x).abs() < 1e-3, "expected midpoint x={expected_mid_x}, got {:?}", kf_node.value.position);
        let kf_cam = s.timeline.camera_track.iter().find(|k| k.frame == 11).unwrap();
        assert!((kf_cam.value.yaw_deg - 50.0).abs() < 1e-3, "expected midpoint yaw=50, got {}", kf_cam.value.yaw_deg);
        let kf_lk = s.timeline.lighting_track.iter().find(|k| k.frame == 11).unwrap();
        assert!((kf_lk.value.sun_intensity - 3.0).abs() < 1e-3, "expected midpoint intensity=3, got {}", kf_lk.value.sun_intensity);

        // Removing existing keyframe succeeds; removing nonexistent keyframe returns Err without bumping revision
        let rev_before_ok = s.revision;
        Edit::RemoveKeyframe { frame: 11, target: "node".into(), node_id: Some(1) }.apply_to_draft(&mut s, false).unwrap();
        assert!(s.revision > rev_before_ok);
        let rev_before_err = s.revision;
        assert!(Edit::RemoveKeyframe { frame: 11, target: "node".into(), node_id: Some(1) }.apply_to_draft(&mut s, false).is_err());
        assert_eq!(s.revision, rev_before_err, "failed RemoveKeyframe must not bump revision");
        // Camera and lighting keyframes at frame 11 were NOT touched
        assert!(s.timeline.camera_track.iter().any(|k| k.frame == 11));
        assert!(s.timeline.lighting_track.iter().any(|k| k.frame == 11));
    }
}
