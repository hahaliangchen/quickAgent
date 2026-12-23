//! Viewport PNG rendering, series thumbnails, unified Axial MIP/Crosshair annotation overlays,
//! and multi-viewport / multi-window / multi-slice AI inspection montages.

use anyhow::{Result, anyhow};
use image::RgbaImage;

use super::{MedicalWorkspace, WorkspaceInner};
use crate::dicom_io::LoadedSeries;
use crate::model::*;
use crate::render;

impl MedicalWorkspace {
    /// Render a single viewport directly to raw RGBA bytes (zero PNG encode/decode overhead for 60 FPS UI).
    /// When `draft` is true, 3D volume raymarching uses fast interactive resolution & step size.
    pub fn render_viewport_rgba(
        &self,
        viewport_index: usize,
        width: u32,
        height: u32,
        burn_hud: bool,
        draft: bool,
    ) -> Result<(u32, u32, u64, Vec<u8>)> {
        let g = self.inner.read().expect("lock");
        let vp = g
            .viewports
            .get(viewport_index)
            .ok_or_else(|| anyhow!("invalid viewport index {viewport_index}"))?;
        let sid = vp
            .series_id
            .as_deref()
            .ok_or_else(|| anyhow!("viewport {viewport_index} has no loaded series"))?;
        let series = g
            .series_map
            .get(sid)
            .ok_or_else(|| anyhow!("series `{sid}` not found"))?;
        let img = self.render_viewport_rgba_locked_ex(
            &g, series, vp, width, height, burn_hud, draft,
        )?;
        let (w, h) = img.dimensions();
        Ok((w, h, g.revision, img.into_raw()))
    }

    /// Render a single viewport to PNG bytes.
    pub fn render_viewport_png(
        &self,
        viewport_index: usize,
        width: u32,
        height: u32,
        burn_hud: bool,
    ) -> Result<Vec<u8>> {
        let g = self.inner.read().expect("lock");
        self.render_viewport_png_locked(&g, viewport_index, width, height, burn_hud)
    }

    pub(super) fn render_viewport_png_locked(
        &self,
        g: &WorkspaceInner,
        viewport_index: usize,
        width: u32,
        height: u32,
        burn_hud: bool,
    ) -> Result<Vec<u8>> {
        let vp = g
            .viewports
            .get(viewport_index)
            .ok_or_else(|| anyhow!("invalid viewport index {viewport_index}"))?;
        let sid = vp
            .series_id
            .as_deref()
            .ok_or_else(|| anyhow!("viewport {viewport_index} has no loaded series"))?;
        let series = g
            .series_map
            .get(sid)
            .ok_or_else(|| anyhow!("series `{sid}` not found"))?;
        let img = self.render_viewport_rgba_locked(g, series, vp, width, height, burn_hud)?;
        render::encode_png(&img)
    }

    pub(super) fn render_viewport_rgba_locked(
        &self,
        g: &WorkspaceInner,
        series: &LoadedSeries,
        vp: &ViewportState,
        width: u32,
        height: u32,
        burn_hud: bool,
    ) -> Result<RgbaImage> {
        self.render_viewport_rgba_locked_ex(g, series, vp, width, height, burn_hud, false)
    }

    pub(super) fn render_viewport_rgba_locked_ex(
        &self,
        g: &WorkspaceInner,
        series: &LoadedSeries,
        vp: &ViewportState,
        width: u32,
        height: u32,
        burn_hud: bool,
        draft: bool,
    ) -> Result<RgbaImage> {
        let sid = series.series_id.as_str();
        if vp.view_mode == ViewMode::Volume3d {
            let vol = series
                .volume()
                .ok_or_else(|| anyhow!("failed to build 3D volume for `{sid}`"))?;
            let (rw, rh) = if draft {
                (width.min(224), height.min(224))
            } else {
                (width, height)
            };
            return Ok(vol.render_volume_3d_rgba_quality(vp, rw, rh, draft));
        }

        let anns: Vec<Annotation> = if vp.show_annotations {
            g.annotations
                .iter()
                .filter(|a| {
                    a.series_id == sid
                        && a.slice_index == vp.slice_index
                        && a.view_mode == vp.view_mode
                })
                .cloned()
                .collect()
        } else {
            Vec::new()
        };

        if vp.view_mode != ViewMode::Axial || vp.slab_mode != SlabMode::Off || vp.show_crosshair {
            let vol = series
                .volume()
                .ok_or_else(|| anyhow!("failed to build MPR volume for `{sid}`"))?;
            let mut img = vol.render_mpr_rgba(vp, g.crosshair_norm, width, height);
            // Unified overlay: render annotations on Axial, Coronal, AND Sagittal planes!
            if !anns.is_empty() {
                render::draw_annotations_overlay(
                    &mut img,
                    &anns,
                    vol.nx as u32,
                    vol.ny as u32,
                    vp,
                );
            }
            if burn_hud && vp.show_overlay {
                render::draw_hud_overlay(&mut img, vp, vol.nx as u32, vol.ny as u32);
            }
            return Ok(img);
        }

        let slice = series
            .slices
            .get(vp.slice_index)
            .ok_or_else(|| anyhow!("slice index out of range"))?;
        Ok(render::render_slice_rgba(
            slice, vp, &anns, width, height, burn_hud,
        ))
    }

    /// Render a thumbnail for a series (middle slice).
    pub fn render_series_thumbnail_png(&self, series_id: &str, size: u32) -> Result<Vec<u8>> {
        let g = self.inner.read().expect("lock");
        let series = g
            .series_map
            .get(series_id)
            .ok_or_else(|| anyhow!("series `{series_id}` not found"))?;
        let mid = series.slices.len() / 2;
        let slice = series
            .slices
            .get(mid)
            .ok_or_else(|| anyhow!("series `{series_id}` is empty"))?;
        let mut vp = ViewportState::empty(0);
        vp.window_center = slice.default_wc;
        vp.window_width = slice.default_ww;
        vp.show_overlay = false;
        vp.show_annotations = false;
        let img = render::render_slice_rgba(slice, &vp, &[], size, size, false);
        render::encode_png(&img)
    }

    /// Render a diagnostic capture for AI inspection (`viewport` | `layout` | `windows` | `slices`).
    pub fn render_ai_capture_png(
        &self,
        mode: &str,
        viewport_index: Option<usize>,
        slices_arg: Option<&[usize]>,
        tile_size: u32,
    ) -> Result<(Vec<u8>, u32, u32, String)> {
        let g = self.inner.read().expect("lock");
        let vp_idx = viewport_index.unwrap_or(g.active_viewport).min(3);
        let tile_size = tile_size.clamp(192, 768);

        let (img, summary) = match mode.trim().to_ascii_lowercase().as_str() {
            "layout" => {
                let count = g.layout.viewport_count();
                let mut tiles = Vec::new();
                for i in 0..count {
                    let vp = &g.viewports[i];
                    if let Some(sid) = vp.series_id.as_deref()
                        && let Some(series) = g.series_map.get(sid)
                        && let Ok(tile) = self.render_viewport_rgba_locked(
                            &g, series, vp, tile_size, tile_size, true,
                        )
                    {
                        tiles.push((format!("VP{} {}", i + 1, vp.view_mode.label()), tile));
                    }
                }
                let cols_grid = match g.layout {
                    LayoutMode::Single | LayoutMode::Stacked => 1,
                    LayoutMode::SideBySide | LayoutMode::Grid2x2 => 2,
                };
                let composed = render::compose_montage(&tiles, cols_grid);
                (
                    composed,
                    format!("layout {} ({} viewports)", g.layout.label(), tiles.len()),
                )
            }
            "windows" => {
                let vp = &g.viewports[vp_idx];
                let slice = g
                    .current_slice(vp_idx)
                    .ok_or_else(|| anyhow!("viewport {vp_idx} has no loaded slice"))?;
                let presets = [
                    ("LUNG (-600/1500)", -600.0, 1500.0),
                    ("MEDIASTINUM (50/350)", 50.0, 350.0),
                    ("BONE (300/2000)", 300.0, 2000.0),
                    ("CURRENT", vp.window_center, vp.window_width),
                ];
                let mut tiles = Vec::new();
                for (name, wc, ww) in presets {
                    let mut tmp_vp = vp.clone();
                    tmp_vp.window_center = wc;
                    tmp_vp.window_width = ww;
                    tmp_vp.show_overlay = false;
                    let tile = render::render_slice_rgba(
                        slice, &tmp_vp, &[], tile_size, tile_size, false,
                    );
                    tiles.push((name.to_string(), tile));
                }
                let composed = render::compose_montage(&tiles, 2);
                (
                    composed,
                    format!("4-window comparison on slice {}", vp.slice_index + 1),
                )
            }
            "slices" => {
                let vp = &g.viewports[vp_idx];
                let sid = vp
                    .series_id
                    .as_deref()
                    .ok_or_else(|| anyhow!("viewport {vp_idx} has no loaded series"))?;
                let series = g
                    .series_map
                    .get(sid)
                    .ok_or_else(|| anyhow!("series `{sid}` not found"))?;
                let total = series.slices.len();
                let picked: Vec<usize> =
                    if let Some(explicit) = slices_arg.filter(|s| !s.is_empty()) {
                        explicit
                            .iter()
                            .map(|&s| s.saturating_sub(1).min(total.saturating_sub(1)))
                            .take(9)
                            .collect()
                    } else {
                        let n = total.min(6);
                        (0..n)
                            .map(|i| {
                                if n <= 1 {
                                    0
                                } else {
                                    (i * (total - 1)) / (n - 1)
                                }
                            })
                            .collect()
                    };
                let mut tiles = Vec::new();
                for sidx in &picked {
                    let slice = &series.slices[*sidx];
                    let mut tmp_vp = vp.clone();
                    tmp_vp.slice_index = *sidx;
                    tmp_vp.show_overlay = false;
                    let anns: Vec<Annotation> = g
                        .annotations
                        .iter()
                        .filter(|a| a.series_id == sid && a.slice_index == *sidx)
                        .cloned()
                        .collect();
                    let tile = render::render_slice_rgba(
                        slice, &tmp_vp, &anns, tile_size, tile_size, false,
                    );
                    let z_label = slice
                        .z_position()
                        .map(|z| format!("S{} Z:{z:.0}", sidx + 1))
                        .unwrap_or_else(|| format!("S{}", sidx + 1));
                    tiles.push((z_label, tile));
                }
                let cols_grid = if tiles.len() <= 4 { 2 } else { 3 };
                let composed = render::compose_montage(&tiles, cols_grid);
                (
                    composed,
                    format!("slice montage ({} slices from {sid})", tiles.len()),
                )
            }
            _ => {
                let vp = &g.viewports[vp_idx];
                let sid = vp
                    .series_id
                    .as_deref()
                    .ok_or_else(|| anyhow!("viewport {vp_idx} has no loaded series"))?;
                let series = g
                    .series_map
                    .get(sid)
                    .ok_or_else(|| anyhow!("series `{sid}` not found"))?;
                let dim = tile_size.max(512);
                let rendered = self.render_viewport_rgba_locked(&g, series, vp, dim, dim, true)?;
                (
                    rendered,
                    format!(
                        "viewport {} ({} {} slice {}/{} W:{:.0} L:{:.0})",
                        vp_idx,
                        sid,
                        vp.view_mode.label(),
                        vp.slice_index + 1,
                        vp.slice_count,
                        vp.window_width,
                        vp.window_center
                    ),
                )
            }
        };

        let w = img.width();
        let h = img.height();
        let png = render::encode_png(&img)?;
        Ok((png, w, h, summary))
    }
}
