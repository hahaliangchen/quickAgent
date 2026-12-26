//! Batch 5.3: Off-thread animation sequence renderer (`studio3d__render_sequence`)
//! and non-destructive deterministic rigid-body preview/reset (`studio3d__simulate_physics`).

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use anyhow::{Context, Result, ensure};
use image::{ImageEncoder, RgbaImage};
use qa_3d_core::{ExportBackground, Scene3D, simulate_rigid_bodies, simulate_rigid_bodies_frames};
use qa_3d_renderer::{ExportRenderOptions, Offscreen3DRenderer};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::kernel::strip_verbatim_prefix;
use crate::state::Studio3DState;

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum PhysicsRequest {
    Preview {
        frame: u32,
        #[serde(default)]
        expected_revision: Option<u64>,
    },
    Reset {
        #[serde(default)]
        expected_revision: Option<u64>,
    },
}

pub(super) fn handle_simulate_physics(st: &mut Studio3DState, args: Value) -> Result<Value> {
    let req: PhysicsRequest = serde_json::from_value(args)?;
    match req {
        PhysicsRequest::Preview {
            frame,
            expected_revision,
        } => {
            ensure!(
                expected_revision.is_none_or(|r| r == st.edit_revision),
                "scene changed; read studio3d.get_scene again"
            );
            ensure!((1..=10_000).contains(&frame), "模拟帧号需在 1..=10000 之间");
            let snap = simulate_rigid_bodies(&st.scene, frame, st.scene.timeline.fps);
            let rest_poses: BTreeMap<u64, qa_3d_core::Transform3D> = st
                .scene
                .nodes
                .iter()
                .filter(|n| snap.poses.contains_key(&n.id))
                .map(|n| (n.id, n.transform))
                .collect();
            st.physics_preview = Some(snap.clone());
            st.notice = Some(format!(
                "已预览刚体模拟第 {frame} 帧（种子 {}，原始姿态未修改）",
                snap.seed
            ));
            Ok(json!({
                "revision": st.edit_revision,
                "preview_active": true,
                "frame": snap.frame,
                "seed": snap.seed,
                "rest_preserved": true,
                "simulated_poses": snap.poses,
                "rest_poses": rest_poses,
                "velocities": snap.velocities,
            }))
        }
        PhysicsRequest::Reset { expected_revision } => {
            ensure!(
                expected_revision.is_none_or(|r| r == st.edit_revision),
                "scene changed; read studio3d.get_scene again"
            );
            st.physics_preview = None;
            st.notice = Some("已复位刚体模拟预览，恢复原始姿态".into());
            let rest_poses: BTreeMap<u64, qa_3d_core::Transform3D> = st
                .scene
                .nodes
                .iter()
                .filter(|n| n.rigid_body.is_some())
                .map(|n| (n.id, n.transform))
                .collect();
            Ok(json!({
                "revision": st.edit_revision,
                "preview_active": false,
                "rest_poses": rest_poses,
            }))
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct SequenceOptions {
    expected_revision: Option<u64>,
    start_frame: Option<u32>,
    end_frame: Option<u32>,
    step: Option<u32>,
    width: Option<u32>,
    height: Option<u32>,
    samples: Option<u32>,
    background: Option<ExportBackground>,
    include_physics: Option<bool>,
    output_dir: Option<String>,
    overwrite: Option<bool>,
    track_node_ids: Option<Vec<u64>>,
}

pub(super) struct SequenceJob {
    rest_scene: Scene3D,
    revision: u64,
    options: SequenceOptions,
}

impl SequenceJob {
    pub(super) fn new(st: &Studio3DState, args: Value) -> Result<Self> {
        let options: SequenceOptions = serde_json::from_value(args)?;
        ensure!(
            options
                .expected_revision
                .is_none_or(|r| r == st.edit_revision),
            "scene changed; read studio3d.get_scene again"
        );
        ensure!(!st.dragging(), "finish the current drag before rendering a sequence");
        let mut rest_scene = st.scene.clone();
        rest_scene.show_gizmo = false;
        rest_scene.show_grid = false;
        rest_scene.select_one(None);
        Ok(Self {
            rest_scene,
            revision: st.edit_revision,
            options,
        })
    }

    pub(super) fn render_with_cancel(self, cancel: Option<&AtomicBool>) -> Result<(Value, Vec<u8>)> {
        let t_total = Instant::now();
        let tl = &self.rest_scene.timeline;
        let start = self.options.start_frame.unwrap_or(tl.frame_start);
        let end = self.options.end_frame.unwrap_or(tl.frame_end);
        let step = self.options.step.unwrap_or(1).max(1);
        ensure!(start >= 1 && end >= start, "帧范围无效：{start}..={end}");
        let frames: Vec<u32> = (start..=end).step_by(step as usize).collect();
        ensure!(
            !frames.is_empty() && frames.len() <= 600,
            "单次序列输出最多支持 600 帧（当前请求 {} 帧）",
            frames.len()
        );

        let w = self.options.width.unwrap_or(640);
        let h = self.options.height.unwrap_or(360);
        ensure!(
            (64..=1920).contains(&w) && (64..=1080).contains(&h),
            "序列输出分辨率需在 64×64 到 1920×1080 之间"
        );
        let samples = self.options.samples.unwrap_or(2);
        ensure!((1..=16).contains(&samples), "序列输出采样需在 1..=16 之间");
        let background = self.options.background.unwrap_or(ExportBackground::Sky);
        let include_physics = self.options.include_physics.unwrap_or(false);
        let overwrite = self.options.overwrite.unwrap_or(false);
        let out_dir = self.options.output_dir.as_deref().map(PathBuf::from);
        if let Some(dir) = &out_dir {
            if !overwrite {
                for &frame in &frames {
                    let fp = dir.join(format!("frame_{frame:04}.png"));
                    ensure!(
                        !fp.exists(),
                        "序列输出目录已存在 frame_{frame:04}.png；覆盖需要传 overwrite: true"
                    );
                }
            }
            std::fs::create_dir_all(dir)?;
        }

        let tracked_ids: Vec<u64> = self
            .options
            .track_node_ids
            .unwrap_or_else(|| self.rest_scene.timeline.node_tracks.keys().copied().collect());

        // Pre-simulate physics once from frame 1 on `self.rest_scene` (rest scene + timeline)
        // so every frame is O(N) and matches desktop/AI single-frame `simulate_rigid_bodies` bit-for-bit.
        let physics_frames = if include_physics {
            Some(simulate_rigid_bodies_frames(
                &self.rest_scene,
                &frames,
                self.rest_scene.timeline.fps,
            ))
        } else {
            None
        };
        let mut renderer = Offscreen3DRenderer::new()?;
        let mut first_img: Option<RgbaImage> = None;
        let mut mid_img: Option<RgbaImage> = None;
        let mut last_img: Option<RgbaImage> = None;
        let mid_idx = frames.len() / 2;

        let mut prev_cam_dist: Option<f32> = None;
        let mut prev_cam_yaw: Option<f32> = None;
        let mut max_cam_dist_step = 0.0f32;
        let mut max_cam_yaw_step = 0.0f32;
        let mut prev_node_pos: BTreeMap<u64, [f32; 3]> = BTreeMap::new();
        let mut max_node_step: BTreeMap<u64, f32> = BTreeMap::new();
        let mut key_samples = Vec::new();
        let mut saved_files = Vec::new();

        for (i, &frame) in frames.iter().enumerate() {
            if cancel.is_some_and(|c| c.load(Ordering::Acquire)) {
                anyhow::bail!("序列渲染已取消（已完成 {i}/{} 帧）", frames.len());
            }
            let phys_snap = physics_frames.as_ref().and_then(|m| m.get(&frame));
            // Uses the exact same canonical evaluation order as single-frame export:
            // pose + physics -> modifiers (render_levels) -> fallible LBS skinning -> booleans.
            let eval_scene = self.rest_scene.evaluate_frame_for_export(frame, phys_snap)?;

            // Motion continuity metrics
            if let Some(pd) = prev_cam_dist {
                max_cam_dist_step = max_cam_dist_step.max((eval_scene.camera.distance - pd).abs());
            }
            if let Some(py) = prev_cam_yaw {
                max_cam_yaw_step = max_cam_yaw_step.max((eval_scene.camera.yaw_deg - py).abs());
            }
            prev_cam_dist = Some(eval_scene.camera.distance);
            prev_cam_yaw = Some(eval_scene.camera.yaw_deg);

            let mut frame_nodes = BTreeMap::new();
            for &nid in &tracked_ids {
                if let Some(n) = eval_scene.nodes.iter().find(|x| x.id == nid) {
                    let pos = n.transform.position;
                    if let Some(&pp) = prev_node_pos.get(&nid) {
                        let d = ((pos[0] - pp[0]).powi(2)
                            + (pos[1] - pp[1]).powi(2)
                            + (pos[2] - pp[2]).powi(2))
                        .sqrt();
                        let e = max_node_step.entry(nid).or_insert(0.0);
                        *e = e.max(d);
                    }
                    prev_node_pos.insert(nid, pos);
                    frame_nodes.insert(nid, pos);
                }
            }

            let report = renderer.render_export(
                &eval_scene,
                ExportRenderOptions {
                    width: w,
                    height: h,
                    samples,
                    background,
                },
                cancel,
            )?;
            let img = RgbaImage::from_raw(report.width, report.height, report.rgba)
                .context("unexpected sequence frame size")?;

            if let Some(dir) = &out_dir {
                let fp = dir.join(format!("frame_{frame:04}.png"));
                img.save(&fp)?;
                if i == 0 || i == mid_idx || i + 1 == frames.len() {
                    saved_files.push(
                        strip_verbatim_prefix(&fp.to_string_lossy()).replace('\\', "/"),
                    );
                }
            }

            if i == 0 {
                first_img = Some(img.clone());
            }
            if i == mid_idx {
                mid_img = Some(img.clone());
            }
            if i + 1 == frames.len() {
                last_img = Some(img.clone());
            }
            if i == 0 || i == mid_idx || i + 1 == frames.len() {
                key_samples.push(json!({
                    "frame": frame,
                    "camera": eval_scene.camera,
                    "exposure_ev": eval_scene.exposure_ev,
                    "sun_intensity": eval_scene.lights.first().map(|l| l.intensity),
                    "rect_light_radiance": eval_scene.rect_light.map(|r| r.radiance).unwrap_or(0.0),
                    "tracked_positions": frame_nodes,
                }));
            }
        }

        // Compose 3-panel contact sheet (first | mid | last)
        let first = first_img.context("no frames rendered")?;
        let mid = mid_img.unwrap_or_else(|| first.clone());
        let last = last_img.unwrap_or_else(|| first.clone());
        let (fw, fh) = first.dimensions();
        let mut sheet = RgbaImage::new(fw * 3, fh);
        image::imageops::replace(&mut sheet, &first, 0, 0);
        image::imageops::replace(&mut sheet, &mid, fw as i64, 0);
        image::imageops::replace(&mut sheet, &last, (fw * 2) as i64, 0);
        let mut png = Vec::new();
        image::codecs::png::PngEncoder::new(&mut png).write_image(
            &sheet,
            fw * 3,
            fh,
            image::ExtendedColorType::Rgba8,
        )?;

        let total_ms = t_total.elapsed().as_secs_f64() * 1000.0;
        let out_dir_str = out_dir
            .as_ref()
            .map(|d| strip_verbatim_prefix(&d.to_string_lossy()).replace('\\', "/"));
        Ok((
            json!({
                "revision": self.revision,
                "fps": self.rest_scene.timeline.fps,
                "start_frame": start,
                "end_frame": end,
                "step": step,
                "frames_rendered": frames.len(),
                "frame_width": fw,
                "frame_height": fh,
                "samples": samples,
                "include_physics": include_physics,
                "output_dir": out_dir_str,
                "key_frame_files": saved_files,
                "key_samples": key_samples,
                "continuity": {
                    "max_camera_distance_step": (max_cam_dist_step * 10_000.0).round() / 10_000.0,
                    "max_camera_yaw_step_deg": (max_cam_yaw_step * 1000.0).round() / 1000.0,
                    "max_node_position_steps": max_node_step,
                },
                "total_ms": (total_ms * 100.0).round() / 100.0,
                "avg_ms_per_frame": ((total_ms / frames.len() as f64) * 100.0).round() / 100.0,
            }),
            png,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use qa_3d_core::{Interpolation, PrimitiveKind, RigidBody, RigidBodyKind};

    #[test]
    fn physics_preview_never_overwrites_rest_pose_and_sequence_cancels_cleanly() {
        let mut st = Studio3DState::default();
        st.scene = qa_3d_core::Scene3D::new("seq_test");
        let id = st.scene.add_primitive(PrimitiveKind::Cube);
        st.scene.nodes[0].transform.position = [0.0, 1.5, 0.0];
        st.scene.nodes[0].rigid_body = Some(RigidBody {
            kind: RigidBodyKind::Dynamic,
            ..Default::default()
        });
        let rest_y = st.scene.nodes[0].transform.position[1];

        let preview = handle_simulate_physics(&mut st, json!({"action": "preview", "frame": 24})).unwrap();
        assert_eq!(preview["preview_active"], true);
        assert_eq!(st.scene.nodes[0].transform.position[1], rest_y, "rest pose must not be mutated");
        assert!(st.viewport_scene().nodes[0].transform.position[1] < rest_y, "viewport shows simulated drop");

        let reset = handle_simulate_physics(&mut st, json!({"action": "reset"})).unwrap();
        assert_eq!(reset["preview_active"], false);
        assert_eq!(st.viewport_scene().nodes[0].transform.position[1], rest_y, "reset restores exact rest pose");

        // Sequence cancellation test
        let mut end_t = st.scene.nodes[0].transform;
        end_t.position[0] = 0.5;
        st.scene.timeline.set_node_keyframe(id, 1, st.scene.nodes[0].transform, Interpolation::Linear).unwrap();
        st.scene.timeline.set_node_keyframe(id, 10, end_t, Interpolation::Linear).unwrap();
        let job = SequenceJob::new(
            &st,
            json!({"start_frame": 1, "end_frame": 10, "width": 64, "height": 64, "samples": 1}),
        )
        .unwrap();
        let cancel = AtomicBool::new(true);
        let err = job.render_with_cancel(Some(&cancel)).unwrap_err();
        assert!(err.to_string().contains("取消"));

        // P0-12: Existing frame_NNNN.png in output_dir must be protected unless overwrite: true
        let tmp = tempfile::tempdir().unwrap();
        let sentinel = tmp.path().join("frame_0001.png");
        std::fs::write(&sentinel, b"sentinel").unwrap();
        let blocked = SequenceJob::new(
            &st,
            json!({
                "start_frame": 1,
                "end_frame": 2,
                "width": 64,
                "height": 64,
                "samples": 1,
                "output_dir": tmp.path().to_string_lossy()
            }),
        )
        .unwrap();
        let overwrite_err = blocked.render_with_cancel(None).unwrap_err();
        assert!(overwrite_err.to_string().contains("overwrite: true"));
        assert_eq!(std::fs::read(&sentinel).unwrap(), b"sentinel");
    }
}
