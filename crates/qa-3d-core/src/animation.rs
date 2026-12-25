//! Batch 5.3: Shared Timeline, Keyframes (Transform / Camera / Lighting), Interpolation,
//! and Non-Destructive Frame Evaluation. AI choreography & manual keyframes share this exact model.

use std::collections::{BTreeMap, HashMap};

use anyhow::{Result, ensure};
use glam::{EulerRot, Quat, Vec3};
use serde::{Deserialize, Serialize};

use crate::math::Transform3D;
use crate::RectLight;
use crate::scene::{Camera3D, Scene3D};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Interpolation {
    Linear,
    #[default]
    EaseInOut,
    Step,
}

impl Interpolation {
    #[inline]
    pub fn eval(self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        match self {
            Self::Linear => t,
            Self::EaseInOut => t * t * (3.0 - 2.0 * t),
            Self::Step => 0.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CameraKeyframe {
    pub target: [f32; 3],
    pub yaw_deg: f32,
    pub pitch_deg: f32,
    pub distance: f32,
    pub focal_length_mm: f32,
    pub focus_distance: f32,
    pub f_stop: f32,
}

impl Default for CameraKeyframe {
    fn default() -> Self {
        Self::from_camera(&Camera3D::default())
    }
}

impl CameraKeyframe {
    pub fn from_camera(cam: &Camera3D) -> Self {
        Self {
            target: cam.target,
            yaw_deg: cam.yaw_deg,
            pitch_deg: cam.pitch_deg,
            distance: cam.distance,
            focal_length_mm: cam.focal_length_mm,
            focus_distance: cam.focus_distance,
            f_stop: cam.f_stop,
        }
    }

    pub fn lerp(a: &Self, b: &Self, t: f32) -> Self {
        let mut dyaw = (b.yaw_deg - a.yaw_deg) % 360.0;
        if dyaw > 180.0 {
            dyaw -= 360.0;
        } else if dyaw < -180.0 {
            dyaw += 360.0;
        }
        Self {
            target: lerp3(a.target, b.target, t),
            yaw_deg: a.yaw_deg + dyaw * t,
            pitch_deg: lerp1(a.pitch_deg, b.pitch_deg, t),
            distance: lerp1(a.distance, b.distance, t).max(0.15),
            focal_length_mm: lerp1(a.focal_length_mm, b.focal_length_mm, t).clamp(12.0, 200.0),
            focus_distance: lerp1(a.focus_distance, b.focus_distance, t).max(0.05),
            f_stop: lerp1(a.f_stop, b.f_stop, t).max(0.0),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LightingKeyframe {
    pub sun_intensity: f32,
    pub sun_dir: [f32; 3],
    pub ambient_intensity: f32,
    pub exposure_ev: f32,
    /// 0.0 hides/disables rect softbox; >0 enables/scales studio rect light radiance.
    pub rect_light_radiance: f32,
    pub sky_top: [f32; 3],
    pub sky_horizon: [f32; 3],
}

impl Default for LightingKeyframe {
    fn default() -> Self {
        Self {
            sun_intensity: 2.35,
            sun_dir: [-0.72, 0.58, 0.38],
            ambient_intensity: 0.42,
            exposure_ev: 0.0,
            rect_light_radiance: 0.0,
            sky_top: [0.85, 0.90, 0.96],
            sky_horizon: [0.95, 0.95, 0.93],
        }
    }
}

impl LightingKeyframe {
    pub fn from_scene(scene: &Scene3D) -> Self {
        let (sun_intensity, sun_dir) = scene
            .lights
            .first()
            .map(|l| (l.intensity, l.position_or_dir))
            .unwrap_or((2.35, [-0.72, 0.58, 0.38]));
        Self {
            sun_intensity,
            sun_dir,
            ambient_intensity: scene.ambient_intensity,
            exposure_ev: scene.exposure_ev,
            rect_light_radiance: scene.rect_light.map(|r| r.radiance).unwrap_or(0.0),
            sky_top: scene.sky_top,
            sky_horizon: scene.sky_horizon,
        }
    }

    pub fn lerp(a: &Self, b: &Self, t: f32) -> Self {
        let dir = Vec3::from_array(lerp3(a.sun_dir, b.sun_dir, t)).normalize_or_zero();
        let sun_dir = if dir.length_squared() > 1e-5 {
            dir.to_array()
        } else {
            a.sun_dir
        };
        Self {
            sun_intensity: lerp1(a.sun_intensity, b.sun_intensity, t).clamp(0.0, 5.0),
            sun_dir,
            ambient_intensity: lerp1(a.ambient_intensity, b.ambient_intensity, t).clamp(0.0, 1.5),
            exposure_ev: lerp1(a.exposure_ev, b.exposure_ev, t).clamp(-6.0, 6.0),
            rect_light_radiance: lerp1(a.rect_light_radiance, b.rect_light_radiance, t)
                .clamp(0.0, 50.0),
            sky_top: lerp3(a.sky_top, b.sky_top, t),
            sky_horizon: lerp3(a.sky_horizon, b.sky_horizon, t),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Keyframe<T> {
    pub frame: u32,
    pub value: T,
    #[serde(default)]
    pub interpolation: Interpolation,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Timeline {
    pub fps: u32,
    pub frame_start: u32,
    pub frame_end: u32,
    pub current_frame: u32,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub node_tracks: BTreeMap<u64, Vec<Keyframe<Transform3D>>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub camera_track: Vec<Keyframe<CameraKeyframe>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lighting_track: Vec<Keyframe<LightingKeyframe>>,
}

impl Default for Timeline {
    fn default() -> Self {
        Self {
            fps: 24,
            frame_start: 1,
            frame_end: 120,
            current_frame: 1,
            node_tracks: BTreeMap::new(),
            camera_track: Vec::new(),
            lighting_track: Vec::new(),
        }
    }
}

impl Timeline {
    pub fn is_default_empty(&self) -> bool {
        self.fps == 24
            && self.frame_start == 1
            && self.frame_end == 120
            && self.current_frame == 1
            && self.node_tracks.is_empty()
            && self.camera_track.is_empty()
            && self.lighting_track.is_empty()
    }

    pub fn has_keyframes(&self) -> bool {
        !self.node_tracks.is_empty()
            || !self.camera_track.is_empty()
            || !self.lighting_track.is_empty()
    }

    pub fn set_range(&mut self, fps: Option<u32>, frame_start: Option<u32>, frame_end: Option<u32>) -> Result<()> {
        if let Some(f) = fps {
            ensure!((1..=120).contains(&f), "帧率 fps 需在 1..=120 之间");
            self.fps = f;
        }
        let start = frame_start.unwrap_or(self.frame_start);
        let end = frame_end.unwrap_or(self.frame_end);
        ensure!(start >= 1 && end >= start && end <= 10_000, "时间轴帧范围无效");
        self.frame_start = start;
        self.frame_end = end;
        self.current_frame = self.current_frame.clamp(start, end);
        Ok(())
    }

    pub fn set_current_frame(&mut self, frame: u32) -> Result<()> {
        ensure!(
            frame >= self.frame_start && frame <= self.frame_end,
            "帧号 {frame} 超出时间轴范围 {}..={}",
            self.frame_start,
            self.frame_end
        );
        self.current_frame = frame;
        Ok(())
    }

    pub fn set_node_keyframe(
        &mut self,
        node_id: u64,
        frame: u32,
        value: Transform3D,
        interpolation: Interpolation,
    ) -> Result<()> {
        ensure!(frame >= 1 && frame <= 10_000, "关键帧帧号需在 1..=10000 之间");
        upsert_keyframe(
            self.node_tracks.entry(node_id).or_default(),
            Keyframe {
                frame,
                value,
                interpolation,
            },
        );
        Ok(())
    }

    pub fn remove_node_keyframe(&mut self, node_id: u64, frame: u32) -> bool {
        let Some(track) = self.node_tracks.get_mut(&node_id) else {
            return false;
        };
        let before = track.len();
        track.retain(|k| k.frame != frame);
        let removed = track.len() != before;
        if track.is_empty() {
            self.node_tracks.remove(&node_id);
        }
        removed
    }

    pub fn set_camera_keyframe(
        &mut self,
        frame: u32,
        value: CameraKeyframe,
        interpolation: Interpolation,
    ) -> Result<()> {
        ensure!(frame >= 1 && frame <= 10_000, "关键帧帧号需在 1..=10000 之间");
        upsert_keyframe(
            &mut self.camera_track,
            Keyframe {
                frame,
                value,
                interpolation,
            },
        );
        Ok(())
    }

    pub fn remove_camera_keyframe(&mut self, frame: u32) -> bool {
        let before = self.camera_track.len();
        self.camera_track.retain(|k| k.frame != frame);
        self.camera_track.len() != before
    }

    pub fn set_lighting_keyframe(
        &mut self,
        frame: u32,
        value: LightingKeyframe,
        interpolation: Interpolation,
    ) -> Result<()> {
        ensure!(frame >= 1 && frame <= 10_000, "关键帧帧号需在 1..=10000 之间");
        upsert_keyframe(
            &mut self.lighting_track,
            Keyframe {
                frame,
                value,
                interpolation,
            },
        );
        Ok(())
    }

    pub fn remove_lighting_keyframe(&mut self, frame: u32) -> bool {
        let before = self.lighting_track.len();
        self.lighting_track.retain(|k| k.frame != frame);
        self.lighting_track.len() != before
    }

    /// Move an existing keyframe on `"node"`, `"camera"`, or `"lighting"` from `from_frame` to `to_frame`,
    /// preserving its value and interpolation curve. Returns `true` if at least one keyframe moved.
    pub fn move_keyframe(
        &mut self,
        target: &str,
        node_id: Option<u64>,
        from_frame: u32,
        to_frame: u32,
    ) -> Result<bool> {
        ensure!(
            to_frame >= self.frame_start && to_frame <= self.frame_end,
            "目标帧号 {to_frame} 超出时间轴范围 {}..={}",
            self.frame_start,
            self.frame_end
        );
        if from_frame == to_frame {
            return Ok(false);
        }
        match target {
            "camera" => {
                if let Some(idx) = self.camera_track.iter().position(|k| k.frame == from_frame) {
                    let mut kf = self.camera_track.remove(idx);
                    kf.frame = to_frame;
                    upsert_keyframe(&mut self.camera_track, kf);
                    return Ok(true);
                }
                Ok(false)
            }
            "lighting" => {
                if let Some(idx) = self.lighting_track.iter().position(|k| k.frame == from_frame) {
                    let mut kf = self.lighting_track.remove(idx);
                    kf.frame = to_frame;
                    upsert_keyframe(&mut self.lighting_track, kf);
                    return Ok(true);
                }
                Ok(false)
            }
            "node" => {
                // Prefer moving the selected node's keyframe if it exists at `from_frame`;
                // otherwise move all node tracks that share a keyframe at `from_frame`.
                if let Some(nid) = node_id
                    && let Some(track) = self.node_tracks.get_mut(&nid)
                    && let Some(idx) = track.iter().position(|k| k.frame == from_frame)
                {
                    let mut kf = track.remove(idx);
                    kf.frame = to_frame;
                    upsert_keyframe(track, kf);
                    return Ok(true);
                }
                let mut moved = false;
                for track in self.node_tracks.values_mut() {
                    if let Some(idx) = track.iter().position(|k| k.frame == from_frame) {
                        let mut kf = track.remove(idx);
                        kf.frame = to_frame;
                        upsert_keyframe(track, kf);
                        moved = true;
                    }
                }
                Ok(moved)
            }
            _ => anyhow::bail!("不支持的关键帧轨道：{target}"),
        }
    }

    /// Evaluate the scene at `frame` non-destructively (never mutates `rest_scene`),
    /// applying transform tracks (with full parent->child subtree propagation),
    /// camera tracks, lighting tracks, and any bound skeletons.
    pub fn evaluate_scene(&self, rest_scene: &Scene3D, frame: u32) -> Scene3D {
        let mut out = rest_scene.clone();
        out.timeline.current_frame = frame;

        // 1. Node transform tracks (in tree order so parent animations propagate to descendants)
        if !self.node_tracks.is_empty() {
            let parent_map: HashMap<u64, Option<u64>> =
                out.nodes.iter().map(|n| (n.id, n.parent_id)).collect();
            let rest_map: HashMap<u64, Transform3D> =
                rest_scene.nodes.iter().map(|n| (n.id, n.transform)).collect();

            // Compute animated transforms for keyed nodes
            let mut keyed_delta: HashMap<u64, (Transform3D, Transform3D)> = HashMap::new();
            for (&nid, track) in &self.node_tracks {
                if let (Some(&rest_t), Some(anim_t)) = (
                    rest_map.get(&nid),
                    sample_track(track, frame, lerp_transform),
                ) {
                    keyed_delta.insert(nid, (rest_t, anim_t));
                }
            }

            for node in &mut out.nodes {
                if let Some(&(_from, to)) = keyed_delta.get(&node.id) {
                    node.transform = to;
                } else {
                    // Check nearest animated ancestor and inherit its delta from rest pose
                    let mut cur = node.parent_id;
                    while let Some(pid) = cur {
                        if let Some(&(from, to)) = keyed_delta.get(&pid) {
                            node.transform = inherit_transform(node.transform, from, to);
                            break;
                        }
                        cur = parent_map.get(&pid).copied().flatten();
                    }
                }
            }
        }

        // 2. Camera track
        if let Some(ck) = sample_track(&self.camera_track, frame, CameraKeyframe::lerp) {
            out.camera.target = ck.target;
            out.camera.yaw_deg = ck.yaw_deg;
            out.camera.pitch_deg = ck.pitch_deg;
            out.camera.distance = ck.distance;
            out.camera.set_focal_length_mm(ck.focal_length_mm);
            out.camera.focus_distance = ck.focus_distance;
            out.camera.f_stop = ck.f_stop;
        }

        // 3. Lighting track
        if let Some(lk) = sample_track(&self.lighting_track, frame, LightingKeyframe::lerp) {
            if let Some(sun) = out.lights.first_mut() {
                sun.intensity = lk.sun_intensity;
                sun.position_or_dir = lk.sun_dir;
            }
            out.ambient_intensity = lk.ambient_intensity;
            out.exposure_ev = lk.exposure_ev;
            out.sky_top = lk.sky_top;
            out.sky_horizon = lk.sky_horizon;
            if lk.rect_light_radiance > 0.05 {
                let mut rect = out.rect_light.unwrap_or_else(|| RectLight {
                    position: [-1.15, 2.05, 1.35],
                    target: [0.0, 0.72, 0.0],
                    size: [1.35, 0.95],
                    color: [1.0, 0.98, 0.95],
                    radiance: lk.rect_light_radiance,
                    shadows: true,
                });
                rect.radiance = lk.rect_light_radiance;
                out.rect_light = Some(rect);
            } else {
                out.rect_light = None;
            }
        }

        // 4. Skeletal skinning (non-destructive evaluation over rest meshes)
        for node in &mut out.nodes {
            if let Some(skel) = &node.skeleton {
                node.mesh = skel.evaluate_mesh(&node.mesh);
            }
        }

        out
    }
}

fn upsert_keyframe<T>(track: &mut Vec<Keyframe<T>>, kf: Keyframe<T>) {
    if let Some(slot) = track.iter_mut().find(|k| k.frame == kf.frame) {
        *slot = kf;
    } else {
        track.push(kf);
        track.sort_by_key(|k| k.frame);
    }
}

fn sample_track<T: Clone>(
    track: &[Keyframe<T>],
    frame: u32,
    lerp: impl Fn(&T, &T, f32) -> T,
) -> Option<T> {
    if track.is_empty() {
        return None;
    }
    if frame <= track[0].frame {
        return Some(track[0].value.clone());
    }
    let last = track.last().unwrap();
    if frame >= last.frame {
        return Some(last.value.clone());
    }
    for win in track.windows(2) {
        let (a, b) = (&win[0], &win[1]);
        if frame >= a.frame && frame <= b.frame {
            let span = (b.frame - a.frame).max(1) as f32;
            let raw_t = (frame - a.frame) as f32 / span;
            let t = a.interpolation.eval(raw_t);
            return Some(lerp(&a.value, &b.value, t));
        }
    }
    Some(last.value.clone())
}

#[inline]
fn lerp1(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[inline]
fn lerp3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        lerp1(a[0], b[0], t),
        lerp1(a[1], b[1], t),
        lerp1(a[2], b[2], t),
    ]
}

fn lerp_transform(a: &Transform3D, b: &Transform3D, t: f32) -> Transform3D {
    Transform3D {
        position: lerp3(a.position, b.position, t),
        rotation_deg: lerp3(a.rotation_deg, b.rotation_deg, t),
        scale: lerp3(a.scale, b.scale, t),
    }
}

fn quat_of(t: Transform3D) -> Quat {
    let [x, y, z] = t.rotation_deg.map(f32::to_radians);
    Quat::from_euler(EulerRot::YXZ, y, x, z)
}

fn inherit_transform(mut child: Transform3D, from: Transform3D, to: Transform3D) -> Transform3D {
    let before = Vec3::from_array(from.position);
    let after = Vec3::from_array(to.position);
    let pos = Vec3::from_array(child.position);
    if from.rotation_deg == to.rotation_deg && from.scale == to.scale {
        child.position = (pos + (after - before)).to_array();
        return child;
    }
    let qa = quat_of(from);
    let qb = quat_of(to);
    let dq = qb * qa.inverse();
    let offset = dq * (pos - before);
    child.position = (after + offset).to_array();
    let qc = dq * quat_of(child);
    let (ry, rx, rz) = qc.to_euler(EulerRot::YXZ);
    child.rotation_deg = [rx.to_degrees(), ry.to_degrees(), rz.to_degrees()];
    child
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PrimitiveKind;

    #[test]
    fn timeline_interpolates_parent_subtree_camera_and_lighting_non_destructively() {
        let mut s = Scene3D::new("anim_test");
        let drawer = s.add_primitive(PrimitiveKind::Cube);
        let handle = s.add_primitive(PrimitiveKind::Cube);
        s.nodes[1].transform.position = [0.0, 0.3, 0.35];
        s.nodes[1].parent_id = Some(drawer);

        let rest_drawer_pos = s.nodes[0].transform.position;
        let rest_handle_pos = s.nodes[1].transform.position;

        let mut end_t = s.nodes[0].transform;
        end_t.position[2] += 0.30;
        s.timeline
            .set_node_keyframe(drawer, 1, s.nodes[0].transform, Interpolation::EaseInOut)
            .unwrap();
        s.timeline
            .set_node_keyframe(drawer, 120, end_t, Interpolation::EaseInOut)
            .unwrap();

        let mut cam_start = CameraKeyframe::from_camera(&s.camera);
        cam_start.distance = 4.0;
        let mut cam_end = cam_start;
        cam_end.distance = 2.0;
        s.timeline
            .set_camera_keyframe(1, cam_start, Interpolation::Linear)
            .unwrap();
        s.timeline
            .set_camera_keyframe(120, cam_end, Interpolation::Linear)
            .unwrap();

        let mut light_start = LightingKeyframe::from_scene(&s);
        light_start.rect_light_radiance = 0.0;
        let mut light_end = light_start;
        light_end.rect_light_radiance = 14.0;
        light_end.exposure_ev = 0.65;
        s.timeline
            .set_lighting_keyframe(1, light_start, Interpolation::Linear)
            .unwrap();
        s.timeline
            .set_lighting_keyframe(120, light_end, Interpolation::Linear)
            .unwrap();

        let f1 = s.timeline.evaluate_scene(&s, 1);
        let f60 = s.timeline.evaluate_scene(&s, 60);
        let f120 = s.timeline.evaluate_scene(&s, 120);

        assert!((f1.nodes[0].transform.position[2] - rest_drawer_pos[2]).abs() < 1e-5);
        assert!((f60.nodes[0].transform.position[2] - (rest_drawer_pos[2] + 0.15)).abs() < 0.01);
        assert!((f120.nodes[0].transform.position[2] - (rest_drawer_pos[2] + 0.30)).abs() < 1e-5);
        // Handle child followed drawer parent exactly!
        assert!((f120.nodes[1].transform.position[2] - (rest_handle_pos[2] + 0.30)).abs() < 1e-5);
        assert!((f60.camera.distance - 3.0).abs() < 0.05);
        assert!(f1.rect_light.is_none());
        assert!(f120.rect_light.as_ref().unwrap().radiance > 13.5);

        // Original rest scene is completely untouched!
        assert_eq!(s.nodes[0].transform.position, rest_drawer_pos);
        assert_eq!(s.nodes[1].transform.position, rest_handle_pos);
        let _ = handle;
    }
}
