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

/// Lightweight evaluated frame overrides for zero-copy 60 FPS interactive playback.
/// Stores only animated node transforms + optional camera/lighting overrides without cloning
/// any mesh geometry, textures, or keyframe tables.
#[derive(Debug, Clone, Default)]
pub struct FrameEval {
    pub frame: f32,
    pub node_transforms: HashMap<u64, Transform3D>,
    pub camera: Option<CameraKeyframe>,
    pub lighting: Option<LightingKeyframe>,
}

impl FrameEval {
    pub fn apply_camera(&self, base: &Camera3D) -> Camera3D {
        let mut cam = *base;
        if let Some(ck) = &self.camera {
            cam.target = ck.target;
            cam.yaw_deg = ck.yaw_deg;
            cam.pitch_deg = ck.pitch_deg;
            cam.distance = ck.distance;
            cam.set_focal_length_mm(ck.focal_length_mm);
            cam.focus_distance = ck.focus_distance;
            cam.f_stop = ck.f_stop;
        }
        cam
    }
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
                    ensure!(
                        !self.camera_track.iter().any(|k| k.frame == to_frame),
                        "相机轨道第 {to_frame} 帧已存在关键帧，已阻止覆盖（请先删除目标帧或移至空帧）"
                    );
                    let mut kf = self.camera_track.remove(idx);
                    kf.frame = to_frame;
                    upsert_keyframe(&mut self.camera_track, kf);
                    return Ok(true);
                }
                Ok(false)
            }
            "lighting" => {
                if let Some(idx) = self.lighting_track.iter().position(|k| k.frame == from_frame) {
                    ensure!(
                        !self.lighting_track.iter().any(|k| k.frame == to_frame),
                        "灯光轨道第 {to_frame} 帧已存在关键帧，已阻止覆盖（请先删除目标帧或移至空帧）"
                    );
                    let mut kf = self.lighting_track.remove(idx);
                    kf.frame = to_frame;
                    upsert_keyframe(&mut self.lighting_track, kf);
                    return Ok(true);
                }
                Ok(false)
            }
            "node" => {
                // Only ever move the explicitly selected node's own track; never fall back to
                // mutating unrelated objects on the summary track, and never silently overwrite
                // an existing keyframe at `to_frame`.
                let Some(nid) = node_id else {
                    anyhow::bail!("拖动对象关键帧前请先选中目标物体（汇总轨道为只读，不支持连带拖动）");
                };
                let has_on_selected = self
                    .node_tracks
                    .get(&nid)
                    .is_some_and(|t| t.iter().any(|k| k.frame == from_frame));
                if !has_on_selected {
                    let any_other = self
                        .node_tracks
                        .iter()
                        .any(|(&id, t)| id != nid && t.iter().any(|k| k.frame == from_frame));
                    ensure!(
                        !any_other,
                        "当前选中物体在第 {from_frame} 帧没有关键帧，已阻止连带拖动其他物体"
                    );
                    return Ok(false);
                }
                let track = self.node_tracks.get_mut(&nid).expect("selected node track exists");
                ensure!(
                    !track.iter().any(|k| k.frame == to_frame),
                    "当前选中物体在第 {to_frame} 帧已存在关键帧，已阻止覆盖（请先删除目标帧或移至空帧）"
                );
                let idx = track
                    .iter()
                    .position(|k| k.frame == from_frame)
                    .expect("source keyframe exists");
                let mut kf = track.remove(idx);
                kf.frame = to_frame;
                upsert_keyframe(track, kf);
                Ok(true)
            }
            _ => anyhow::bail!("不支持的关键帧轨道：{target}"),
        }
    }

    /// Evaluate only animated transforms, camera, and lighting at continuous frame `frame`
    /// without cloning `rest_scene`, meshes, or textures (for silky 60 FPS playback).
    pub fn evaluate_pose_at(&self, rest_scene: &Scene3D, frame: f32) -> FrameEval {
        let mut eval = FrameEval {
            frame,
            node_transforms: HashMap::new(),
            camera: sample_track_f32(&self.camera_track, frame, CameraKeyframe::lerp),
            lighting: sample_track_f32(&self.lighting_track, frame, LightingKeyframe::lerp),
        };

        if !self.node_tracks.is_empty() {
            let mut keyed_delta: HashMap<u64, (Transform3D, Transform3D)> =
                HashMap::with_capacity(self.node_tracks.len());
            for node in &rest_scene.nodes {
                if let Some(track) = self.node_tracks.get(&node.id)
                    && let Some(anim_t) = sample_track_f32(track, frame, lerp_transform)
                {
                    keyed_delta.insert(node.id, (node.transform, anim_t));
                    eval.node_transforms.insert(node.id, anim_t);
                }
            }
            if !keyed_delta.is_empty() {
                let mut parent_map: Option<HashMap<u64, Option<u64>>> = None;
                for node in &rest_scene.nodes {
                    if keyed_delta.contains_key(&node.id) || node.parent_id.is_none() {
                        continue;
                    }
                    let pm = parent_map.get_or_insert_with(|| {
                        rest_scene
                            .nodes
                            .iter()
                            .map(|n| (n.id, n.parent_id))
                            .collect()
                    });
                    let mut cur = node.parent_id;
                    while let Some(pid) = cur {
                        if let Some(&(from, to)) = keyed_delta.get(&pid) {
                            eval.node_transforms
                                .insert(node.id, inherit_transform(node.transform, from, to));
                            break;
                        }
                        cur = pm.get(&pid).copied().flatten();
                    }
                }
            }
        }

        eval
    }

    /// Evaluate the scene at integer `frame` non-destructively (never mutates `rest_scene`),
    /// applying transform tracks (with full parent->child subtree propagation),
    /// camera tracks, lighting tracks, and any bound skeletons.
    pub fn evaluate_scene(&self, rest_scene: &Scene3D, frame: u32) -> Scene3D {
        self.evaluate_scene_at(rest_scene, frame as f32)
    }

    /// Evaluate the scene at continuous floating-point `frame` (supports 60 FPS sub-frame interpolation).
    pub fn evaluate_scene_at(&self, rest_scene: &Scene3D, frame: f32) -> Scene3D {
        let mut out = rest_scene.clone();
        out.timeline.current_frame = frame.round().clamp(1.0, 10_000.0) as u32;
        let pose = self.evaluate_pose_at(rest_scene, frame);

        // 1. Node transform tracks
        for node in &mut out.nodes {
            if let Some(&t) = pose.node_transforms.get(&node.id) {
                node.transform = t;
            }
        }

        // 2. Camera track
        if pose.camera.is_some() {
            out.camera = pose.apply_camera(&out.camera);
        }

        // 3. Lighting track
        if let Some(lk) = pose.lighting {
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

fn sample_track_f32<T: Clone>(
    track: &[Keyframe<T>],
    frame: f32,
    lerp: impl Fn(&T, &T, f32) -> T,
) -> Option<T> {
    if track.is_empty() {
        return None;
    }
    if frame <= track[0].frame as f32 {
        return Some(track[0].value.clone());
    }
    let last = track.last().unwrap();
    if frame >= last.frame as f32 {
        return Some(last.value.clone());
    }
    // O(log N) binary search for the first keyframe strictly after `frame`
    let idx = track.partition_point(|k| (k.frame as f32) <= frame);
    if idx == 0 {
        return Some(track[0].value.clone());
    }
    let a = &track[idx - 1];
    let b = &track[idx];
    let span = ((b.frame - a.frame) as f32).max(1e-6);
    let raw_t = ((frame - a.frame as f32) / span).clamp(0.0, 1.0);
    let t = a.interpolation.eval(raw_t);
    Some(lerp(&a.value, &b.value, t))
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

fn interpolate_rotation(a: &Transform3D, b: &Transform3D, t: f32) -> [f32; 3] {
    if t == 0.0 {
        return a.rotation_deg;
    }
    if t == 1.0 {
        return b.rotation_deg;
    }

    // Preserve single-axis motion and explicit long turns. The GLB importer
    // already unwraps each channel to within a half-turn of the previous key.
    let delta = Vec3::from_array(b.rotation_deg) - Vec3::from_array(a.rotation_deg);
    if delta.abs().max_element() > 180.0
        || delta.to_array().iter().filter(|&&d| d != 0.0).count() < 2
    {
        return lerp3(a.rotation_deg, b.rotation_deg, t);
    }

    // Yaw and roll can both jump by 180° when pitch crosses ±90° even
    // though the actual orientation barely changes. Follow the short arc.
    let q = quat_of(*a).slerp(quat_of(*b), t);
    // Recover YXZ via half-angle sums rather than snapping roll to zero
    // near the poles. At a pole only one of yaw ± roll matters.
    let sum = (q.y + q.z).atan2(q.w - q.x);
    let diff = (q.y - q.z).atan2(q.w + q.x);
    let plus = (q.w + q.x).hypot(q.y - q.z);
    let minus = (q.w - q.x).hypot(q.y + q.z);
    let pitch = 2.0 * (plus - minus).atan2(plus + minus);
    [pitch, sum + diff, sum - diff].map(f32::to_degrees)
}

fn lerp_transform(a: &Transform3D, b: &Transform3D, t: f32) -> Transform3D {
    Transform3D {
        position: lerp3(a.position, b.position, t),
        rotation_deg: interpolate_rotation(a, b, t),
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

    #[test]
    fn subframes_follow_the_vehicle_across_yxz_branch_changes() {
        // Imported body and wheel keys at both pitch poles. Compare orientations,
        // not the Euler numbers: the same pose has multiple YXZ representations.
        let cases = [
            (
                [-89.80416, -1531.0974, 1440.0],
                [-89.693535, -1351.1687, 1619.9996],
            ),
            (
                [-89.805176, 178.6861, 0.0],
                [-89.693535, -1.186737, -179.99997],
            ),
            (
                [81.7416, -1169.057, -90.20138],
                [87.29173, -989.09766, -270.00012],
            ),
            ([-79.99, -82.785, -87.394], [-88.98, -233.652, 66.764]),
        ];
        for (start, end) in cases {
            let a = Transform3D {
                rotation_deg: start,
                ..Default::default()
            };
            let b = Transform3D {
                rotation_deg: end,
                ..Default::default()
            };
            let qa = quat_of(a);
            let qb = quat_of(b);
            for i in 1..10 {
                let t = i as f32 / 10.0;
                let actual = quat_of(lerp_transform(&a, &b, t));
                let expected = qa.slerp(qb, t);
                assert!(
                    actual.dot(expected).abs() > 0.99999,
                    "{start:?} -> {end:?} at {t}"
                );
            }
        }
    }

    #[test]
    fn rotation_interpolation_keeps_key_values_and_authored_turns() {
        let a = Transform3D::default().with_rot_deg(-89.0, 10.0, 0.0);
        let b = Transform3D::default().with_rot_deg(-89.0, 190.0, 180.0);
        assert_eq!(lerp_transform(&a, &b, 0.0), a);
        assert_eq!(lerp_transform(&a, &b, 1.0), b);
        let spin = Transform3D::default().with_rot_deg(-89.0, 730.0, 180.0);
        assert_eq!(
            lerp_transform(&a, &spin, 0.25).rotation_deg,
            [-89.0, 190.0, 45.0]
        );
    }

    #[test]
    fn fractional_frame_pose_eval_interpolates_smoothly_for_60fps() {
        let mut s = Scene3D::new("subframe_test");
        let id = s.add_primitive(PrimitiveKind::Cube);
        let t0 = s.nodes[0].transform;
        let mut t1 = t0;
        t1.position[0] = 10.0;
        s.timeline
            .set_node_keyframe(id, 1, t0, Interpolation::Linear)
            .unwrap();
        s.timeline
            .set_node_keyframe(id, 2, t1, Interpolation::Linear)
            .unwrap();
        let mid = s.timeline.evaluate_pose_at(&s, 1.5);
        let pos = mid.node_transforms.get(&id).expect("evaluated transform");
        assert!((pos.position[0] - 5.0).abs() < 1e-4, "expected x=5.0 at frame 1.5, got {}", pos.position[0]);
    }

    #[test]
    fn move_keyframe_only_moves_selected_node_and_blocks_target_frame_conflicts() {
        let mut s = Scene3D::new("move_kf_guard");
        let a = s.add_primitive(PrimitiveKind::Cube);
        let b = s.add_primitive(PrimitiveKind::Sphere);

        let mut ta10 = s.nodes[0].transform;
        ta10.position[0] = 1.0;
        let mut ta30 = s.nodes[0].transform;
        ta30.position[0] = 3.0;
        let mut tb10 = s.nodes[1].transform;
        tb10.position[1] = 2.0;

        s.timeline.set_node_keyframe(a, 10, ta10, Interpolation::Linear).unwrap();
        s.timeline.set_node_keyframe(a, 30, ta30, Interpolation::Step).unwrap();
        s.timeline.set_node_keyframe(b, 10, tb10, Interpolation::EaseInOut).unwrap();

        // 1. No selected node: must refuse instead of moving all objects on summary track
        assert!(s.timeline.move_keyframe("node", None, 10, 20).is_err());
        assert_eq!(s.timeline.node_tracks[&a][0].frame, 10);
        assert_eq!(s.timeline.node_tracks[&b][0].frame, 10);

        // 2. Selected node B does NOT have a keyframe at frame 30 (only A does): must refuse & leave A untouched
        assert!(s.timeline.move_keyframe("node", Some(b), 30, 40).is_err());
        assert_eq!(s.timeline.node_tracks[&a][1].frame, 30);

        // 3. Target frame conflict on A (10 -> 30): must refuse and preserve both keys intact
        assert!(s.timeline.move_keyframe("node", Some(a), 10, 30).is_err());
        assert_eq!(s.timeline.node_tracks[&a].len(), 2);
        assert_eq!(s.timeline.node_tracks[&a][0].frame, 10);
        assert_eq!(s.timeline.node_tracks[&a][1].frame, 30);

        // 4. Valid move on A (10 -> 20): moves ONLY A, leaving B untouched at 10
        assert!(s.timeline.move_keyframe("node", Some(a), 10, 20).unwrap());
        assert_eq!(s.timeline.node_tracks[&a][0].frame, 20);
        assert_eq!(s.timeline.node_tracks[&b][0].frame, 10);

        // 5. Camera & lighting target frame conflicts are also blocked
        let cam1 = CameraKeyframe::from_camera(&s.camera);
        let mut cam2 = cam1;
        cam2.yaw_deg += 30.0;
        s.timeline.set_camera_keyframe(5, cam1, Interpolation::Linear).unwrap();
        s.timeline.set_camera_keyframe(15, cam2, Interpolation::Linear).unwrap();
        assert!(s.timeline.move_keyframe("camera", None, 5, 15).is_err());
        assert_eq!(s.timeline.camera_track.len(), 2);

        let lk1 = LightingKeyframe::from_scene(&s);
        let mut lk2 = lk1;
        lk2.sun_intensity = 4.0;
        s.timeline.set_lighting_keyframe(5, lk1, Interpolation::Linear).unwrap();
        s.timeline.set_lighting_keyframe(15, lk2, Interpolation::Linear).unwrap();
        assert!(s.timeline.move_keyframe("lighting", None, 5, 15).is_err());
        assert_eq!(s.timeline.lighting_track.len(), 2);
    }
}
