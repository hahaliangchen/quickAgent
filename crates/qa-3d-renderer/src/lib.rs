//! Native WGPU PBR 3D renderer + headless offscreen exporter for QuickAgent 3D Studio.

pub mod offscreen;
pub mod pipeline;
mod sampling;
mod lighting;
mod mips;
mod material;
mod shadow;

pub use sampling::{EXPORT_SAMPLES, PREVIEW_SAMPLES};

pub use offscreen::{
    ExportRenderOptions, ExportRenderReport, Offscreen3DRenderer, render_scene_offscreen_rgba,
};
pub use pipeline::Studio3DPipeline;
