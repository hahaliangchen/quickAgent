//! Offline path-tracing job (WGPU compute GPU/iGPU with CPU fallback), isolated from preview & undo history.
use crate::state::{Studio3DExportInput, Studio3DState};
use anyhow::{Result, ensure};
use qa_3d_core::{ExportBackground, PathTraceOptions};
use qa_3d_renderer::render_scene_pathtraced_gpu_or_cpu;
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Options {
    expected_revision: Option<u64>,
    width: Option<u32>,
    height: Option<u32>,
    samples: Option<u32>,
    max_bounces: Option<u32>,
    seed: Option<u64>,
    denoise: Option<bool>,
    background: Option<ExportBackground>,
    exr_path: Option<String>,
    overwrite: Option<bool>,
}

pub(super) struct OfflineJob {
    export_input: Studio3DExportInput,
    revision: u64,
    aspect: f32,
    options: Options,
}

impl OfflineJob {
    pub(super) fn new(st: &Studio3DState, args: Value) -> Result<Self> {
        let options: Options = serde_json::from_value(args)?;
        ensure!(
            options
                .expected_revision
                .is_none_or(|r| r == st.edit_revision),
            "scene changed; read studio3d.get_scene again"
        );
        ensure!(!st.dragging(), "finish the current drag before offline rendering");
        let export_input = st.export_render_input();
        Ok(Self {
            export_input,
            revision: st.edit_revision,
            aspect: st.viewport_aspect,
            options,
        })
    }

    pub(super) fn render_with_cancel(self, cancel: Option<&AtomicBool>) -> Result<(Value, Vec<u8>)> {
        let (w, h) = match (self.options.width, self.options.height) {
            (Some(rw), Some(rh)) => {
                ensure!(
                    (64..=3840).contains(&rw) && (64..=2160).contains(&rh),
                    "width 需在 64–3840，height 需在 64–2160"
                );
                (rw, rh)
            }
            (Some(_), None) | (None, Some(_)) => anyhow::bail!("width 和 height 需同时提供"),
            (None, None) => {
                let w = 640u32;
                let h = ((w as f32 / self.aspect.max(0.25)).round() as u32).clamp(64, 2160);
                (w, h)
            }
        };
        let samples = self.options.samples.unwrap_or(16);
        ensure!((1..=256).contains(&samples), "samples 需在 1–256 之间");
        let max_bounces = self.options.max_bounces.unwrap_or(5);
        ensure!((1..=12).contains(&max_bounces), "max_bounces 需在 1–12 之间");
        let seed = self.options.seed.unwrap_or(42);
        let denoise = self.options.denoise.unwrap_or(true);
        let background = self.options.background.unwrap_or(ExportBackground::Sky);

        let evaluated = self.export_input.evaluate()?;
        let opts = PathTraceOptions {
            width: w,
            height: h,
            samples,
            max_bounces,
            seed,
            denoise,
            background,
        };
        let exec = render_scene_pathtraced_gpu_or_cpu(&evaluated, opts, cancel)?;
        let output = exec.output;
        let png = output.encode_png()?;

        let mut exr_saved: Option<String> = None;
        let mut exr_bytes: Option<u64> = None;
        if let Some(exr_str) = self.options.exr_path.as_deref() {
            let exr_path = PathBuf::from(exr_str);
            if let Some(parent) = exr_path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            output.write_exr(&exr_path)?;
            exr_bytes = std::fs::metadata(&exr_path).ok().map(|m| m.len());
            exr_saved = Some(
                crate::kernel::strip_verbatim_prefix(&exr_path.to_string_lossy()).replace('\\', "/"),
            );
        }

        let meta = json!({
            "revision": self.revision,
            "engine": exec.engine,
            "device": exec.device_name,
            "width": output.width,
            "height": output.height,
            "samples": output.samples,
            "max_bounces": output.max_bounces,
            "seed": output.seed,
            "denoised": output.denoised,
            "background": background,
            "exposure_ev": evaluated.exposure_ev,
            "tone_mapping": evaluated.tone_mapping,
            "triangles": output.triangles,
            "rays_traced": output.rays_traced,
            "exr_path": exr_saved,
            "exr_bytes": exr_bytes,
            "timings_ms": {
                "bvh_build_ms": (output.bvh_build_ms * 100.0).round() / 100.0,
                "trace_ms": (output.trace_ms * 100.0).round() / 100.0,
                "denoise_ms": (output.denoise_ms * 100.0).round() / 100.0,
                "total_ms": (output.total_ms * 100.0).round() / 100.0,
            }
        });
        Ok((meta, png))
    }

    #[cfg(test)]
    pub(super) fn render(self) -> Result<(Value, Vec<u8>)> {
        self.render_with_cancel(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::Ordering;

    #[test]
    fn offline_job_is_read_only_deterministic_and_cancellable() {
        let mut st = Studio3DState::default();
        st.scene = qa_3d_core::default_cube_scene();
        let sig = st.visual_signature();
        let rev = st.edit_revision;

        let job_a = OfflineJob::new(
            &st,
            json!({"width": 96, "height": 64, "samples": 2, "seed": 77, "denoise": true}),
        )
        .unwrap();
        let (meta_a, png_a) = job_a.render().unwrap();
        let job_b = OfflineJob::new(
            &st,
            json!({"width": 96, "height": 64, "samples": 2, "seed": 77, "denoise": true}),
        )
        .unwrap();
        let (_meta_b, png_b) = job_b.render().unwrap();

        assert_eq!(png_a, png_b, "fixed seed offline renders must be byte-identical");
        assert!(
            matches!(
                meta_a["engine"].as_str(),
                Some("wgpu_compute_pathtracer_v1" | "cpu_pathtracer_v1")
            ),
            "unexpected offline engine: {}",
            meta_a["engine"]
        );
        assert!(meta_a["device"].is_string());
        assert_eq!(meta_a["denoised"], true);
        assert_eq!(st.visual_signature(), sig);
        assert_eq!(st.edit_revision, rev);
        assert!(st.undo_stack.is_empty());

        let cancel = AtomicBool::new(true);
        let job_c = OfflineJob::new(
            &st,
            json!({"width": 96, "height": 64, "samples": 4, "seed": 77}),
        )
        .unwrap();
        let err = job_c.render_with_cancel(Some(&cancel)).unwrap_err();
        assert!(err.to_string().contains("取消"));
        assert!(cancel.load(Ordering::Relaxed));
    }
}
