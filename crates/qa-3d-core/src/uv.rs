//! Procedural UV unwrapping (Box triplanar, Planar-Y, Cylindrical) for both polygon cages and triangle meshes.

use crate::{MeshData, SceneNode, polygon::Cage};
use anyhow::{Result, ensure};
use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};
use std::f32::consts::TAU;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UvProjection {
    Box,
    PlanarY,
    Cylindrical,
}

impl UvProjection {
    pub fn label(self) -> &'static str {
        match self {
            Self::Box => "盒投影展开",
            Self::PlanarY => "顶面平面展开",
            Self::Cylindrical => "圆柱展开",
        }
    }
}

fn project_point(p: Vec3, n: Vec3, center: Vec3, mode: UvProjection, scale: f32) -> Vec2 {
    let q = p - center;
    let raw = match mode {
        UvProjection::Box => {
            let a = n.abs();
            if a.y >= a.x && a.y >= a.z {
                Vec2::new(q.x, q.z)
            } else if a.x >= a.z {
                Vec2::new(q.z, q.y)
            } else {
                Vec2::new(q.x, q.y)
            }
        }
        UvProjection::PlanarY => Vec2::new(q.x, q.z),
        UvProjection::Cylindrical => {
            let u = (q.z.atan2(q.x) / TAU + 0.5).rem_euclid(1.0);
            Vec2::new(u, q.y)
        }
    };
    raw * scale
}

pub fn unwrap_cage(cage: &mut Cage, mode: UvProjection, scale: f32) -> Result<()> {
    ensure!(
        scale.is_finite() && (0.01..=1000.0).contains(&scale),
        "UV 展开比例需在 0.01 到 1000 之间"
    );
    ensure!(!cage.positions.is_empty() && !cage.faces.is_empty(), "网格为空，无法展开 UV");
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    for &p in &cage.positions {
        min = min.min(p);
        max = max.max(p);
    }
    let center = (min + max) * 0.5;
    let mut uvs = Vec::with_capacity(cage.faces.len());
    for (fi, face) in cage.faces.iter().enumerate() {
        let n = cage.normal(fi);
        let mut f_uv: Vec<Vec2> = face
            .iter()
            .map(|&vi| project_point(cage.positions[vi], n, center, mode, scale))
            .collect();
        // Fix cylindrical seam wrap within a single face
        if mode == UvProjection::Cylindrical && f_uv.len() >= 2 {
            let max_u = f_uv.iter().map(|v| v.x).fold(f32::NEG_INFINITY, f32::max);
            let min_u = f_uv.iter().map(|v| v.x).fold(f32::INFINITY, f32::min);
            if max_u - min_u > 0.5 * scale {
                for uv in &mut f_uv {
                    if uv.x < 0.5 * scale {
                        uv.x += scale;
                    }
                }
            }
        }
        uvs.push(f_uv);
    }
    cage.uv = uvs;
    Ok(())
}

pub fn unwrap_mesh(mesh: &mut MeshData, mode: UvProjection, scale: f32) -> Result<()> {
    ensure!(
        scale.is_finite() && (0.01..=1000.0).contains(&scale),
        "UV 展开比例需在 0.01 到 1000 之间"
    );
    ensure!(!mesh.vertices.is_empty() && !mesh.indices.is_empty(), "网格为空，无法展开 UV");
    let center = mesh.aabb.center();
    // Split per-triangle vertices so UV seams (e.g. box faces or cylinder seam) never smear across edges.
    let keep_uv1 = mesh.uv1.len() == mesh.vertices.len();
    let had_tangents = !mesh.tangents.is_empty();
    let mut next_verts = Vec::with_capacity(mesh.indices.len());
    let mut next_idx = Vec::with_capacity(mesh.indices.len());
    let mut next_uv1 = if keep_uv1 {
        Vec::with_capacity(mesh.indices.len())
    } else {
        Vec::new()
    };
    for tri in mesh.indices.chunks_exact(3) {
        let [i0, i1, i2] = [tri[0] as usize, tri[1] as usize, tri[2] as usize];
        let p0 = Vec3::from_array(mesh.vertices[i0].pos);
        let p1 = Vec3::from_array(mesh.vertices[i1].pos);
        let p2 = Vec3::from_array(mesh.vertices[i2].pos);
        let fn_vec = (p1 - p0).cross(p2 - p0).normalize_or_zero();
        let mut uvs = [
            project_point(p0, fn_vec, center, mode, scale),
            project_point(p1, fn_vec, center, mode, scale),
            project_point(p2, fn_vec, center, mode, scale),
        ];
        if mode == UvProjection::Cylindrical {
            let max_u = uvs[0].x.max(uvs[1].x).max(uvs[2].x);
            let min_u = uvs[0].x.min(uvs[1].x).min(uvs[2].x);
            if max_u - min_u > 0.5 * scale {
                for uv in &mut uvs {
                    if uv.x < 0.5 * scale {
                        uv.x += scale;
                    }
                }
            }
        }
        let base = next_verts.len() as u32;
        for (k, &vi) in [i0, i1, i2].iter().enumerate() {
            let mut v = mesh.vertices[vi];
            v.uv = uvs[k].to_array();
            next_verts.push(v);
            if keep_uv1 {
                next_uv1.push(mesh.uv1[vi]);
            }
            next_idx.push(base + k as u32);
        }
    }
    let mut rebuilt = MeshData::from_parts(next_verts, next_idx);
    if keep_uv1 {
        rebuilt.uv1 = next_uv1;
    }
    if had_tangents {
        rebuilt.ensure_tangents();
    }
    *mesh = rebuilt;
    Ok(())
}

pub fn unwrap_node(node: &mut SceneNode, mode: UvProjection, scale: f32) -> Result<()> {
    ensure!(!node.is_group, "组合容器没有可展开的网格");
    if let Some(cage) = node.model.cage.as_mut() {
        unwrap_cage(cage, mode, scale)?;
        node.rebuild_model()?;
    } else {
        // Detach parametric primitive since custom UV layout was applied.
        node.model.primitive = None;
        let mut base = node.base_mesh().clone();
        unwrap_mesh(&mut base, mode, scale)?;
        if node.modifiers.is_empty() {
            node.source_mesh = None;
            node.mesh = base;
        } else {
            node.source_mesh = Some(base.into());
            let stack = node.modifiers.clone();
            node.set_modifiers(stack)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Edit, default_cube_scene};

    #[test]
    fn box_and_cylindrical_unwrap_produce_finite_proportional_uvs() {
        let mut s = default_cube_scene();
        Edit::RemoveModifier { index: 0 }
            .apply_to_draft(&mut s, false)
            .unwrap();
        Edit::Polygonize {}.apply_to_draft(&mut s, false).unwrap();
        let node = s.selected_node_mut().unwrap();
        unwrap_node(node, UvProjection::Box, 2.0).unwrap();
        let cage = node.model.cage.as_ref().unwrap();
        assert_eq!(cage.uv.len(), cage.faces.len());
        for f in &cage.uv {
            for uv in f {
                assert!(uv.x.is_finite() && uv.y.is_finite());
            }
        }
        let mut cyl = crate::mesh::cylinder_mesh(0.2, 0.2, 0.5, 16);
        unwrap_mesh(&mut cyl, UvProjection::Cylindrical, 1.0).unwrap();
        assert!(cyl.vertices.iter().all(|v| v.uv[0].is_finite() && v.uv[1].is_finite()));
    }

    #[test]
    fn shared_material_instance_override_and_photography_edits_work() {
        use crate::{LightingPreset, PrimitiveKind, ToneMapping};
        let mut s = default_cube_scene();
        let a = s.selected_id.unwrap();
        Edit::UpdateMaterial {
            uv_scale: Some(2.5),
            uv_offset: Some([0.1, 0.2]),
            uv_rotation_deg: Some(45.0),
            transmission: Some(0.92),
            ior: Some(1.52),
            anisotropy: Some(0.75),
            anisotropy_rotation_deg: Some(90.0),
            sheen: Some(0.6),
            sheen_tint: Some([0.9, 0.92, 1.0]),
            emissive: None,
        }
        .apply_to_draft(&mut s, false)
        .unwrap();
        Edit::SaveSharedMaterial {
            name: "清透玻璃".into(),
        }
        .apply_to_draft(&mut s, false)
        .unwrap();
        Edit::Add {
            kind: PrimitiveKind::Sphere,
            position: None,
        }
        .apply_to_draft(&mut s, false)
        .unwrap();
        let b = s.selected_id.unwrap();
        Edit::AssignSharedMaterial {
            name: "清透玻璃".into(),
        }
        .apply_to_draft(&mut s, false)
        .unwrap();
        assert_eq!(s.nodes.iter().find(|n| n.id == b).unwrap().material.transmission, 0.92);
        // Instance override on B does not mutate A until SyncSharedMaterial is called
        Edit::SetRoughness { value: 0.2 }
            .apply_to_draft(&mut s, false)
            .unwrap();
        assert_ne!(
            s.nodes.iter().find(|n| n.id == a).unwrap().material.roughness,
            s.nodes.iter().find(|n| n.id == b).unwrap().material.roughness
        );
        Edit::SyncSharedMaterial {
            name: "清透玻璃".into(),
        }
        .apply_to_draft(&mut s, false)
        .unwrap();
        assert_eq!(
            s.nodes.iter().find(|n| n.id == a).unwrap().material.roughness,
            0.2
        );
        // Photography lens, exposure, tone mapping, lighting presets
        Edit::SetCameraLens {
            focal_length_mm: Some(50.0),
            focus_distance: Some(2.4),
            f_stop: Some(2.8),
        }
        .apply_to_draft(&mut s, false)
        .unwrap();
        assert!((s.camera.fov_y_deg - 26.99).abs() < 0.2);
        assert_eq!(s.camera.focus_distance, 2.4);
        assert_eq!(s.camera.f_stop, 2.8);
        Edit::SetExposure { ev: 0.5 }.apply_to_draft(&mut s, false).unwrap();
        Edit::SetToneMapping {
            mode: ToneMapping::Agx,
        }
        .apply_to_draft(&mut s, false)
        .unwrap();
        Edit::SetLightingPreset {
            preset: LightingPreset::Studio,
        }
        .apply_to_draft(&mut s, false)
        .unwrap();
        assert!(s.rect_light.is_some());
        assert_eq!(s.tone_mapping, ToneMapping::Agx);
    }

    #[test]
    fn unwrap_mesh_preserves_uv1_and_rebuilds_tangents() {
        let mut mesh = crate::mesh::box_mesh(1.0, 1.0, 1.0);
        mesh.ensure_tangents();
        mesh.uv1 = mesh.vertices.iter().map(|v| [v.uv[0] * 0.5, v.uv[1] * 0.5]).collect();
        unwrap_mesh(&mut mesh, UvProjection::Box, 1.0).unwrap();
        assert_eq!(mesh.uv1.len(), mesh.vertices.len());
        assert_eq!(mesh.tangents.len(), mesh.vertices.len());
    }
}
