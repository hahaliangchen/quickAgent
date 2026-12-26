//! One directional shadow map. Fit casters in XY, but include receivers in Z:
//! a large non-casting floor should neither steal texels nor clip its shadows.
use crate::sampling::Sample;
use glam::{Mat4, Vec3};
use qa_3d_core::{Aabb3, FrameEval, LightKind, Scene3D};

pub(super) fn posed_scene_aabb(scene: &Scene3D, pose: Option<&FrameEval>) -> Aabb3 {
    let mut out = Aabb3::empty();
    for node in scene.visible_meshes() {
        let transform = pose
            .and_then(|p| p.node_transforms.get(&node.id))
            .copied()
            .unwrap_or(node.transform);
        out.merge(&node.mesh.aabb.transformed(transform.matrix()));
    }
    out
}

pub(super) fn projection(
    scene: &Scene3D,
    resolution: u32,
    sample: Sample,
    pose: Option<&FrameEval>,
) -> Option<(Mat4, [f32; 4])> {
    let lighting_ov = pose.and_then(|p| p.lighting.as_ref());
    let (slot, toward) = scene.lights.iter().take(8).enumerate().find_map(|(i, l)| {
        let (raw_dir, raw_int) = if i == 0
            && let Some(lk) = lighting_ov
        {
            (lk.sun_dir, lk.sun_intensity)
        } else {
            (l.position_or_dir, l.intensity)
        };
        if l.kind != LightKind::Directional || !l.cast_shadows || raw_int <= 0.0 {
            return None;
        }
        sample.sun(Vec3::from_array(raw_dir), scene.sun_diameter_deg)
            .try_normalize()
            .map(|d| (i, d))
    })?;
    let up = if toward.y.abs() > 0.99 { Vec3::Z } else { Vec3::Y };
    let view = Mat4::look_to_rh(Vec3::ZERO, -toward, up);
    let mut casters = Aabb3::empty();
    let mut receivers = Aabb3::empty();
    for node in scene.visible_meshes().filter(|n| !n.mesh.indices.is_empty()) {
        let transform = pose
            .and_then(|p| p.node_transforms.get(&node.id))
            .copied()
            .unwrap_or(node.transform);
        let bounds = node.mesh.aabb.transformed(view * transform.matrix());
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
        let sb = posed_scene_aabb(scene, pose);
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
        assert!(projection(&s, 2048, Sample::default(), None).is_none());
        s.lights[1].cast_shadows = true;
        for n in &mut s.nodes {
            n.transform.position[0] += 23.0;
        }
        for direction in [Vec3::Y, Vec3::new(-0.74, 0.56, 0.37)] {
            s.lights[1].position_or_dir = direction.to_array();
            let (matrix, params) = projection(&s, 2048, Sample::default(), None).unwrap();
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
        let (matrix, _) = projection(&s, 1024, Sample::default(), None).unwrap();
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

    #[test]
    fn pose_override_tracks_animated_caster_bounds_and_sun_direction() {
        let mut s = workstation_lab_scene();
        s.lights.truncate(1);
        s.lights[0].kind = LightKind::Directional;
        s.lights[0].cast_shadows = true;
        s.lights[0].intensity = 2.0;
        s.lights[0].position_or_dir = [0.6, 0.8, 0.2];
        s.nodes.truncate(1);
        s.nodes[0].cast_shadow = true;
        s.nodes[0].transform.position = [0.0, 0.5, 0.0];

        let mut moved = s.nodes[0].transform;
        moved.position = [35.0, 2.0, -18.0];
        let anim_dir = Vec3::new(-0.7, 0.65, -0.3).normalize();
        let mut pose = FrameEval {
            frame: 12.0,
            ..Default::default()
        };
        pose.node_transforms.insert(s.nodes[0].id, moved);
        pose.lighting = Some(qa_3d_core::LightingKeyframe {
            sun_intensity: 3.0,
            sun_dir: anim_dir.to_array(),
            ambient_intensity: s.ambient_intensity,
            exposure_ev: s.exposure_ev,
            rect_light_radiance: 0.0,
            sky_top: s.sky_top,
            sky_horizon: s.sky_horizon,
        });

        let (rest_mat, _) = projection(&s, 1024, Sample::default(), None).unwrap();
        let (posed_mat, params) = projection(&s, 1024, Sample::default(), Some(&pose)).unwrap();
        assert_eq!(params[0], 1.0);
        let ray = posed_mat.transform_vector3(anim_dir);
        assert!(ray.truncate().length() < 1e-4 && ray.z < 0.0, "shadow projection must follow animated sun dir: {ray:?}");

        let animated_ndc_in_posed = s.nodes[0].mesh.aabb.transformed(posed_mat * moved.matrix());
        assert!(animated_ndc_in_posed.min.x >= -1.0 && animated_ndc_in_posed.max.x <= 1.0);
        assert!(animated_ndc_in_posed.min.y >= -1.0 && animated_ndc_in_posed.max.y <= 1.0);
        assert!(animated_ndc_in_posed.min.z >= 0.0 && animated_ndc_in_posed.max.z <= 1.0);

        let animated_ndc_in_rest = s.nodes[0].mesh.aabb.transformed(rest_mat * moved.matrix());
        assert!(
            animated_ndc_in_rest.max.x.abs() > 1.0 || animated_ndc_in_rest.max.y.abs() > 1.0,
            "rest shadow frustum should not cover the far-moved animated caster"
        );

        let posed_aabb = posed_scene_aabb(&s, Some(&pose));
        assert!((posed_aabb.center().x - 35.0).abs() < 2.0);
        assert!((posed_aabb.center().z + 18.0).abs() < 2.0);

        // Animated sun intensity dropping to 0 disables directional shadow slot 0
        pose.lighting.as_mut().unwrap().sun_intensity = 0.0;
        assert!(projection(&s, 1024, Sample::default(), Some(&pose)).is_none());
    }

    #[test]
    fn timeline_multiframe_interpolation_keeps_shadow_projection_synced() {
        let mut s = workstation_lab_scene();
        s.lights.truncate(1);
        s.lights[0].kind = LightKind::Directional;
        s.lights[0].cast_shadows = true;
        s.lights[0].intensity = 2.0;
        s.lights[0].position_or_dir = [0.8, 0.5, 0.2];
        s.nodes.truncate(1);
        s.nodes[0].cast_shadow = true;
        let node_id = s.nodes[0].id;

        let mut t_start = s.nodes[0].transform;
        t_start.position = [-10.0, 0.5, -5.0];
        let mut t_end = s.nodes[0].transform;
        t_end.position = [22.0, 3.0, 14.0];
        s.timeline
            .set_node_keyframe(node_id, 1, t_start, qa_3d_core::Interpolation::Linear)
            .unwrap();
        s.timeline
            .set_node_keyframe(node_id, 25, t_end, qa_3d_core::Interpolation::Linear)
            .unwrap();

        let lk_start = qa_3d_core::LightingKeyframe {
            sun_intensity: 2.0,
            sun_dir: [0.8, 0.5, 0.2],
            ambient_intensity: s.ambient_intensity,
            exposure_ev: s.exposure_ev,
            rect_light_radiance: 0.0,
            sky_top: s.sky_top,
            sky_horizon: s.sky_horizon,
        };
        let lk_end = qa_3d_core::LightingKeyframe {
            sun_intensity: 2.8,
            sun_dir: [-0.6, 0.7, -0.4],
            ambient_intensity: s.ambient_intensity,
            exposure_ev: s.exposure_ev,
            rect_light_radiance: 0.0,
            sky_top: s.sky_top,
            sky_horizon: s.sky_horizon,
        };
        s.timeline
            .set_lighting_keyframe(1, lk_start, qa_3d_core::Interpolation::Linear)
            .unwrap();
        s.timeline
            .set_lighting_keyframe(25, lk_end, qa_3d_core::Interpolation::Linear)
            .unwrap();

        let sample_frames = [1.0f32, 4.5, 9.0, 13.0, 17.5, 21.0, 25.0];
        let mut matrices = Vec::with_capacity(sample_frames.len());
        let mut sun_dirs = Vec::with_capacity(sample_frames.len());

        for &frame in &sample_frames {
            let pose = s.timeline.evaluate_pose_at(&s, frame);
            let node_t = pose
                .node_transforms
                .get(&node_id)
                .copied()
                .expect("timeline must produce animated transform");
            let lk = pose
                .lighting
                .expect("timeline must produce animated lighting");
            let expected_dir = Vec3::from_array(lk.sun_dir).normalize();

            let (mat, params) = projection(&s, 1024, Sample::default(), Some(&pose)).unwrap();
            assert_eq!(params[0], 1.0);
            assert!(mat.is_finite(), "frame {frame}: shadow matrix must be finite");

            // Light direction alignment at this frame (including sub-frame interpolation)
            let ray = mat.transform_vector3(expected_dir);
            assert!(
                ray.truncate().length() < 1e-4 && ray.z < 0.0,
                "frame {frame}: shadow view misaligned with interpolated sun_dir {expected_dir:?}, got ray={ray:?}"
            );

            // Animated caster bounds stay strictly inside shadow frustum NDC at every frame
            let ndc = s.nodes[0].mesh.aabb.transformed(mat * node_t.matrix());
            assert!(
                ndc.min.x >= -1.0 && ndc.max.x <= 1.0 && ndc.min.y >= -1.0 && ndc.max.y <= 1.0,
                "frame {frame}: animated caster clipped in XY NDC: {ndc:?}"
            );
            assert!(
                ndc.min.z >= 0.0 && ndc.max.z <= 1.0,
                "frame {frame}: animated caster clipped in Z NDC: {ndc:?}"
            );

            matrices.push(mat);
            sun_dirs.push(expected_dir);
        }

        // Verify sun direction genuinely rotated across frames and frame 1 frustum doesn't cover frame 25 caster
        assert!(sun_dirs.first().unwrap().dot(*sun_dirs.last().unwrap()) < 0.5);
        let stale_ndc = s.nodes[0].mesh.aabb.transformed(matrices[0] * t_end.matrix());
        assert!(
            stale_ndc.max.x.abs() > 1.0 || stale_ndc.max.y.abs() > 1.0,
            "frame 1 frustum should not cover frame 25 position"
        );
    }
}
