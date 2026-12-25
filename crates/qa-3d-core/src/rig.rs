//! Batch 5.3: Hierarchical Skeletal Rigging & Non-Destructive Linear Blend Skinning (LBS).
//! Rest vertices remain untouched; posing bones deforms evaluated geometry cleanly and resets back to rest pose.

use anyhow::{Result, ensure};
use glam::{EulerRot, Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};

use crate::mesh::{MeshData, Vertex3D};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bone {
    pub name: String,
    #[serde(default)]
    pub parent: Option<usize>,
    pub rest_head: [f32; 3],
    pub rest_tail: [f32; 3],
    #[serde(default)]
    pub pose_rotation_deg: [f32; 3],
    #[serde(default)]
    pub pose_translation: [f32; 3],
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Skeleton {
    pub bones: Vec<Bone>,
    /// Per-vertex normalized `(bone_index, weight)` influences (max 4 per vertex).
    pub weights: Vec<Vec<(usize, f32)>>,
}

fn dist_point_to_segment(p: Vec3, a: Vec3, b: Vec3) -> f32 {
    let ab = b - a;
    let len2 = ab.length_squared();
    if len2 < 1e-8 {
        return p.distance(a);
    }
    let t = ((p - a).dot(ab) / len2).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

impl Skeleton {
    pub fn validate_bones(bones: &[Bone]) -> Result<()> {
        ensure!(!bones.is_empty() && bones.len() <= 64, "骨骼数量需在 1..=64 之间");
        for (i, b) in bones.iter().enumerate() {
            ensure!(!b.name.trim().is_empty(), "骨骼名称不能为空");
            ensure!(
                b.rest_head
                    .iter()
                    .chain(&b.rest_tail)
                    .chain(&b.pose_rotation_deg)
                    .chain(&b.pose_translation)
                    .all(|v| v.is_finite()),
                "骨骼参数包含非有限值"
            );
            if let Some(p) = b.parent {
                ensure!(p < i, "骨骼父级索引 {p} 必须指向前置骨骼 (< {i})，禁止循环依赖");
            }
        }
        Ok(())
    }

    /// Automatically bind a mesh to a bone hierarchy using smooth inverse-distance falloff weights.
    pub fn bind_auto(mesh: &MeshData, bones: Vec<Bone>) -> Result<Self> {
        Self::validate_bones(&bones)?;
        let mut weights = Vec::with_capacity(mesh.vertices.len());
        for v in &mesh.vertices {
            let p = Vec3::from_array(v.pos);
            let mut influences: Vec<(usize, f32)> = bones
                .iter()
                .enumerate()
                .map(|(bi, bone)| {
                    let d = dist_point_to_segment(
                        p,
                        Vec3::from_array(bone.rest_head),
                        Vec3::from_array(bone.rest_tail),
                    );
                    let w = 1.0 / (d * d + 0.004).powf(2.0);
                    (bi, w)
                })
                .collect();
            influences.sort_by(|a, b| b.1.total_cmp(&a.1));
            influences.truncate(4);
            let sum: f32 = influences.iter().map(|x| x.1).sum();
            if sum > 1e-8 {
                for x in &mut influences {
                    x.1 /= sum;
                }
            } else {
                influences = vec![(0, 1.0)];
            }
            weights.push(influences);
        }
        Ok(Self { bones, weights })
    }

    pub fn is_rest_pose(&self) -> bool {
        self.bones.iter().all(|b| {
            b.pose_rotation_deg.iter().all(|&v| v.abs() < 1e-5)
                && b.pose_translation.iter().all(|&v| v.abs() < 1e-5)
        })
    }

    pub fn reset_pose(&mut self) {
        for b in &mut self.bones {
            b.pose_rotation_deg = [0.0, 0.0, 0.0];
            b.pose_translation = [0.0, 0.0, 0.0];
        }
    }

    /// Compute hierarchical skinning matrices (`skin_i`) mapping rest-space points to posed-space.
    pub fn skin_matrices(&self) -> Vec<Mat4> {
        let mut out = vec![Mat4::IDENTITY; self.bones.len()];
        for (i, b) in self.bones.iter().enumerate() {
            let parent_m = b.parent.and_then(|p| out.get(p).copied()).unwrap_or(Mat4::IDENTITY);
            let pivot = Vec3::from_array(b.rest_head);
            let rot = Quat::from_euler(
                EulerRot::YXZ,
                b.pose_rotation_deg[1].to_radians(),
                b.pose_rotation_deg[0].to_radians(),
                b.pose_rotation_deg[2].to_radians(),
            );
            let tr = Vec3::from_array(b.pose_translation);
            let local = Mat4::from_translation(pivot + tr)
                * Mat4::from_quat(rot)
                * Mat4::from_translation(-pivot);
            out[i] = parent_m * local;
        }
        out
    }

    /// Evaluate Linear Blend Skinning non-destructively, returning a deformed mesh while keeping `rest_mesh` untouched.
    pub fn evaluate_mesh(&self, rest_mesh: &MeshData) -> MeshData {
        if self.bones.is_empty() || self.is_rest_pose() || self.weights.len() != rest_mesh.vertices.len() {
            return rest_mesh.clone();
        }
        let mats = self.skin_matrices();
        let mut vertices = Vec::with_capacity(rest_mesh.vertices.len());
        for (v, infs) in rest_mesh.vertices.iter().zip(&self.weights) {
            let rp = Vec3::from_array(v.pos);
            let rn = Vec3::from_array(v.normal);
            let mut p = Vec3::ZERO;
            let mut n = Vec3::ZERO;
            for &(bi, w) in infs {
                if let Some(&m) = mats.get(bi) {
                    p += m.transform_point3(rp) * w;
                    n += m.transform_vector3(rn) * w;
                }
            }
            let n = n.normalize_or_zero();
            let n = if n.length_squared() > 1e-6 { n } else { Vec3::Y };
            vertices.push(Vertex3D {
                pos: p.to_array(),
                normal: n.to_array(),
                uv: v.uv,
            });
        }
        MeshData::from_parts(vertices, rest_mesh.indices.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::cylinder_mesh;

    #[test]
    fn skeletal_skinning_deforms_mesh_hierarchically_and_resets_to_exact_rest_pose() {
        let rest = cylinder_mesh(0.08, 0.08, 1.0, 16);
        let bones = vec![
            Bone {
                name: "spine_lower".into(),
                parent: None,
                rest_head: [0.0, -0.5, 0.0],
                rest_tail: [0.0, 0.0, 0.0],
                pose_rotation_deg: [0.0, 0.0, 0.0],
                pose_translation: [0.0, 0.0, 0.0],
            },
            Bone {
                name: "spine_upper".into(),
                parent: Some(0),
                rest_head: [0.0, 0.0, 0.0],
                rest_tail: [0.0, 0.5, 0.0],
                pose_rotation_deg: [0.0, 0.0, 0.0],
                pose_translation: [0.0, 0.0, 0.0],
            },
        ];
        let mut skel = Skeleton::bind_auto(&rest, bones).unwrap();
        assert_eq!(skel.evaluate_mesh(&rest).vertices, rest.vertices);

        // Bend upper bone 45 deg around Z -> top vertices shift strongly along -X while bottom stays anchored
        skel.bones[1].pose_rotation_deg = [0.0, 0.0, 45.0];
        let bent = skel.evaluate_mesh(&rest);
        let top_before = rest.aabb.max;
        let top_after = bent.aabb.min; // bent toward -X
        assert!(top_after.x < -0.25, "expected significant lateral bend, got min.x={}", top_after.x);
        assert!((bent.aabb.min.y - rest.aabb.min.y).abs() < 0.05, "base remains anchored");
        let _ = top_before;

        // Reset pose -> 100% identical to rest mesh!
        skel.reset_pose();
        assert_eq!(skel.evaluate_mesh(&rest).vertices, rest.vertices);
    }
}
