//! A single immutable viewport snapshot per capture, shared by the toolbar and AI.
use crate::state::Studio3DState;
use anyhow::{Context, Result, ensure};
use image::{ImageEncoder, RgbaImage};
use qa_3d_core::{ExportBackground, Scene3D};
use qa_3d_renderer::{ExportRenderOptions, Offscreen3DRenderer};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Default, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
enum Mode {
    #[default]
    Current,
    Multiview,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Options {
    mode: Mode,
    selection_only: bool,
    expected_revision: Option<u64>,
    width: Option<u32>,
    height: Option<u32>,
    samples: Option<u32>,
    background: Option<ExportBackground>,
}

pub(super) struct Snapshot {
    scene: Scene3D,
    revision: u64,
    aspect: f32,
    options: Options,
}

impl Snapshot {
    pub(super) fn new(st: &Studio3DState, args: Value) -> Result<Self> {
        let options: Options = serde_json::from_value(args)?;
        ensure!(
            options
                .expected_revision
                .is_none_or(|r| r == st.edit_revision),
            "scene changed; read studio3d.get_scene again"
        );
        ensure!(
            !st.dragging(),
            "finish the current drag before capturing"
        );
        let mut scene = st.viewport_scene();
        if options.selection_only {
            let selected = scene.selected_subtrees();
            // Compute effective visibility before detaching the isolated geometry.
            let visible: std::collections::HashSet<_> =
                scene.visible_meshes().map(|n| n.id).collect();
            scene
                .nodes
                .retain(|n| selected.contains(&n.id) && visible.contains(&n.id));
            ensure!(!scene.nodes.is_empty(), "请先选中可见物体");
            for node in &mut scene.nodes {
                node.parent_id = None;
            }
            scene.select_one(None);
            scene.show_grid = false;
        }
        Ok(Self {
            scene,
            revision: st.edit_revision,
            aspect: st.viewport_aspect,
            options,
        })
    }

    pub(super) fn render_with_cancel(
        mut self,
        cancel: Option<&std::sync::atomic::AtomicBool>,
    ) -> Result<(Value, Vec<u8>)> {
        let multi = self.options.mode == Mode::Multiview;
        let (w, h) = match (self.options.width, self.options.height) {
            (Some(rw), Some(rh)) => {
                ensure!((64..=3840).contains(&rw) && (64..=2160).contains(&rh), "width 需在 64–3840，height 需在 64–2160");
                if multi {
                    ((rw / 2).max(64), (rh / 2).max(64))
                } else {
                    (rw, rh)
                }
            }
            (Some(_), None) | (None, Some(_)) => anyhow::bail!("width 和 height 需同时提供"),
            (None, None) => {
                let edge: f32 = if multi { 640. } else { 1280. };
                let w = (edge * self.aspect.min(1.)).round().max(64.) as u32;
                let h = (edge / self.aspect.max(1.)).round().max(64.) as u32;
                (w, h)
            }
        };
        let samples = self.options.samples.unwrap_or(4);
        ensure!((1..=64).contains(&samples), "samples 需在 1–64 之间");
        let background = self.options.background.unwrap_or(ExportBackground::Sky);
        let aspect = w as f32 / h as f32;
        let bounds = self.scene.scene_aabb();
        if self.options.selection_only {
            self.scene.camera.frame_bounds(bounds, aspect);
        }
        let original = self.scene.camera;
        let mut renderer = Offscreen3DRenderer::new()?;
        let cols = if multi { 2 } else { 1 };
        let mut sheet = RgbaImage::new(w * cols, h * cols);
        let mut views = Vec::new();
        let mut total_prepare_ms = 0.0;
        let mut total_render_ms = 0.0;
        let mut total_readback_ms = 0.0;
        let mut degraded_reason: Option<String> = None;
        for (i, (label, yaw, pitch)) in [
            ("current", 0., 0.),
            ("front", 0., 0.),
            ("right", 90., 0.),
            ("top", 0., 90.),
        ]
        .into_iter()
        .enumerate()
        {
            if i != 0 {
                if !multi {
                    break;
                }
                let cam = &mut self.scene.camera;
                cam.orthographic = true;
                cam.yaw_deg = yaw;
                cam.pitch_deg = pitch;
                cam.frame_bounds(bounds, aspect);
            }
            let report = renderer.render_export(
                &self.scene,
                ExportRenderOptions {
                    width: w,
                    height: h,
                    samples,
                    background,
                },
                cancel,
            )?;
            total_prepare_ms += report.prepare_ms;
            total_render_ms += report.render_ms;
            total_readback_ms += report.readback_ms;
            if degraded_reason.is_none() {
                degraded_reason = report.degraded_reason;
            }
            let tile = RgbaImage::from_raw(report.width, report.height, report.rgba)
                .context("unexpected 3D image size")?;
            if i == 0 && (report.width != w || report.height != h) {
                sheet = RgbaImage::new(report.width * cols, report.height * cols);
            }
            let tw = report.width;
            let th = report.height;
            let x = i as u32 % 2 * tw;
            let y = i as u32 / 2 * th;
            image::imageops::replace(&mut sheet, &tile, x.into(), y.into());
            views.push(json!({"view":label,"camera":self.scene.camera,"rect":[x,y,tw,th]}));
        }
        let (width, height) = sheet.dimensions();
        let mut png = Vec::new();
        image::codecs::png::PngEncoder::new(&mut png).write_image(
            &sheet,
            width,
            height,
            image::ExtendedColorType::Rgba8,
        )?;
        Ok((
            json!({
                "revision": self.revision,
                "camera": original,
                "views": views,
                "width": width,
                "height": height,
                "samples": samples,
                "background": background,
                "exposure_ev": self.scene.exposure_ev,
                "tone_mapping": self.scene.tone_mapping,
                "degraded_reason": degraded_reason,
                "timings_ms": {
                    "prepare_ms": (total_prepare_ms * 100.0).round() / 100.0,
                    "render_ms": (total_render_ms * 100.0).round() / 100.0,
                    "readback_ms": (total_readback_ms * 100.0).round() / 100.0,
                    "total_ms": ((total_prepare_ms + total_render_ms + total_readback_ms) * 100.0).round() / 100.0,
                },
                "selection_only": self.options.selection_only,
                "shading": self.scene.shading
            }),
            png,
        ))
    }

    pub(super) fn render(self) -> Result<(Value, Vec<u8>)> {
        self.render_with_cancel(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn studio3d_capture_multiview_is_read_only_and_contains_four_rendered_tiles() {
        let mut st = Studio3DState::default();
        st.viewport_aspect = 1.6;
        let original = st.scene.camera;
        let sig = st.visual_signature();
        let snapshot =
            Snapshot::new(&st, json!({"mode":"multiview","selection_only":true})).unwrap();
        let (meta, png) = snapshot.render().unwrap();
        let pixels = image::load_from_memory(&png).unwrap().to_rgba8();
        assert_eq!(pixels.dimensions(), (1280, 800));
        assert_eq!(meta["views"][3]["view"], "top");
        let mut tiles = Vec::new();
        for i in 0..4 {
            let tile =
                image::imageops::crop_imm(&pixels, i % 2 * 640, i / 2 * 400, 640, 400).to_image();
            assert!(tile.pixels().any(|p| p != tile.get_pixel(0, 0)));
            assert!(!tiles.contains(&tile));
            tiles.push(tile);
        }
        assert_eq!(st.scene.camera, original);
        assert_eq!(st.visual_signature(), sig);
        assert!(st.undo_stack.is_empty());
        assert!(Snapshot::new(&st, json!({"expected_revision":0})).is_err());
        assert!(Snapshot::new(&st, json!({"mode":"wrong"})).is_err());
        st.scene.select_one(None);
        assert!(Snapshot::new(&st, json!({"selection_only":true})).is_err());
        let (meta, _) = Snapshot::new(&st, json!({})).unwrap().render().unwrap();
        assert_eq!(meta["camera"], json!(original));
        assert_eq!(meta["views"].as_array().unwrap().len(), 1);
    }
}
