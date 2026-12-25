//! One directional shadow map. Fit casters in XY, but include receivers in Z:
//! a large non-casting floor should neither steal texels nor clip its shadows.
use crate::sampling::Sample;
use glam::{Mat4, Vec3};
use qa_3d_core::{Aabb3, LightKind, Scene3D};

pub(super) fn projection(
    scene: &Scene3D, resolution: u32, sample: Sample,
) -> Option<(Mat4, [f32; 4])> {
    let (slot, toward) = scene.lights.iter().take(8).enumerate().find_map(|(i, l)| {
        if l.kind != LightKind::Directional || !l.cast_shadows || l.intensity <= 0.0 {
            return None;
        }
        sample.sun(Vec3::from_array(l.position_or_dir), scene.sun_diameter_deg)
            .try_normalize()
            .map(|d| (i, d))
    })?;
    let up = if toward.y.abs() > 0.99 { Vec3::Z } else { Vec3::Y };
    let view = Mat4::look_to_rh(Vec3::ZERO, -toward, up);
    let mut casters = Aabb3::empty();
    let mut receivers = Aabb3::empty();
    for node in scene.visible_meshes().filter(|n| !n.mesh.indices.is_empty()) {
        let bounds = node.mesh.aabb.transformed(view * node.transform.matrix());
        receivers.merge(&bounds);
        if node.cast_shadow && node.material.transmission <= 0.55 {
            casters.merge(&bounds);
        }
    }
    if !casters.is_valid() {
        return None;
    }
    // When the analytical shadow-catcher ground plane is active, extend the
    // orthographic depth span (Z only; projection along -toward preserves XY)
    // so cast shadows reach the ground plane without being clipped by far.
    if scene.shadow_catcher && !scene.transparent_background && toward.y > 0.02 {
        let sb = scene.scene_aabb();
        if sb.is_valid() {
            let ground_y = sb.min.y - 0.002;
            let max_reach = ((sb.max - sb.min).length() * 3.0).max(2.0);
            for ix in 0..2 {
                for iy in 0..2 {
                    for iz in 0..2 {
                        let c = Vec3::new(
                            if ix == 0 { sb.min.x } else { sb.max.x },
                            if iy == 0 { sb.min.y } else { sb.max.y },
                            if iz == 0 { sb.min.z } else { sb.max.z },
                        );
                        let t = ((c.y - ground_y) / toward.y).clamp(0.0, max_reach);
                        let hit_v = view.transform_point3(c - toward * t);
                        receivers.merge(&Aabb3 { min: hit_v, max: hit_v });
                    }
                }
            }
        }
    }
    // Reserve a border for the widest penumbra. Snap the light-space center
    // rather than the world-space camera to keep stationary edges stable.
    let size = casters.max - casters.min;
    let texel = size.x.max(size.y).max(0.05) / (resolution - 24) as f32;
    let half = texel * resolution as f32 * 0.5;
    let center = (casters.center() / texel).round() * texel;
    let pad = (texel * 12.0).max(0.01);
    let near = -receivers.max.z - pad;
    let far = -receivers.min.z + pad;
    let proj = Mat4::orthographic_rh(
        center.x - half, center.x + half, center.y - half, center.y + half, near, far,
    );
    let span = far - near;
    Some((proj * view, [(slot + 1) as f32, texel, span, texel / span]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use qa_3d_core::workstation_lab_scene;

    #[test]
    fn fits_translated_casters_and_handles_overhead_sun() {
        let mut s = workstation_lab_scene();
        s.lights[0].cast_shadows = false;
        assert!(projection(&s, 2048, Sample::default()).is_none());
        s.lights[1].cast_shadows = true;
        for n in &mut s.nodes {
            n.transform.position[0] += 23.0;
        }
        for direction in [Vec3::Y, Vec3::new(-0.74, 0.56, 0.37)] {
            s.lights[1].position_or_dir = direction.to_array();
            let (matrix, params) = projection(&s, 2048, Sample::default()).unwrap();
            assert_eq!(params[0], 2.0);
            assert!(matrix.is_finite());
            let ray = matrix.transform_vector3(direction);
            assert!(ray.truncate().length() < 1e-5 && ray.z < 0.0);
            for n in &s.nodes {
                let b = n.mesh.aabb.transformed(matrix * n.transform.matrix());
                assert!(b.min.z >= 0.0 && b.max.z <= 1.0);
                if n.cast_shadow {
                    assert!(b.min.truncate().min_element() >= -1.0);
                    assert!(b.max.truncate().max_element() <= 1.0);
                }
            }
        }
    }

    #[test]
    fn shadow_catcher_extends_depth_to_ground_plane() {
        let mut s = workstation_lab_scene();
        s.lights.truncate(1);
        s.lights[0].kind = LightKind::Directional;
        s.lights[0].position_or_dir = [0.6, 0.35, 0.5];
        s.lights[0].intensity = 2.0;
        s.lights[0].cast_shadows = true;
        s.shadow_catcher = true;
        // Keep a single floating mesh so no existing floor masks the catcher bounds.
        s.nodes.truncate(1);
        s.nodes[0].cast_shadow = true;
        s.nodes[0].transform.position = [0.0, 0.8, 0.0];
        let (matrix, _) = projection(&s, 1024, Sample::default()).unwrap();
        let sb = s.scene_aabb();
        let ground_y = sb.min.y - 0.002;
        let toward = Vec3::from_array(s.lights[0].position_or_dir).normalize();
        let top = Vec3::new(sb.max.x, sb.max.y, sb.max.z);
        let t = (top.y - ground_y) / toward.y;
        let ground_hit = top - toward * t;
        let ndc = matrix.project_point3(ground_hit);
        assert!(ndc.z >= 0.0 && ndc.z <= 1.0, "ground hit clipped in depth: {ndc:?}");
        assert!(ndc.x.abs() <= 1.0 && ndc.y.abs() <= 1.0, "ground hit clipped in xy: {ndc:?}");
    }
}
