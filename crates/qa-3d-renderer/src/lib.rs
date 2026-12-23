//! Native WGPU PBR 3D renderer + headless offscreen exporter for QuickAgent 3D Studio.

pub mod offscreen;
pub mod pipeline;

pub use offscreen::{Offscreen3DRenderer, render_scene_offscreen_rgba};
pub use pipeline::Studio3DPipeline;
