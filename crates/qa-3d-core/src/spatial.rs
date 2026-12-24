//! World-space measurement and placement shared by the inspector and the agent.
use crate::{Aabb3, Axis, Scene3D, Transform3D};
use anyhow::{Context, Result, ensure};
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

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
        let pair = if let [a, b] = ids.as_slice() {
            let (a, b) = (boxes[a], boxes[b]);
            let center_delta = b.center() - a.center();
            let axis_gap = a.min.max(b.min) - a.max.min(b.max);
            Some(PairDistance {
                center_delta,
                center_distance: center_delta.length(),
                axis_gap,
                box_clearance: axis_gap.max(Vec3::ZERO).length(),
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

    pub(crate) fn snapped_delta(&self, t: Transform3D, mut delta: [f32; 3]) -> [f32; 3] {
        let step = self.snap_step;
        for (v, p) in delta.iter_mut().zip(t.position) {
            if *v != 0. {
                *v = ((p + *v) / step).round() * step - p;
            }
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
}
