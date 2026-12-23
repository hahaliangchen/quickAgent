//! Viewport navigation, layout, WL/WW, LUT, transforms, MPR, Thick-Slab, and 3D Volume Rendering actions.

use anyhow::{Result, anyhow, bail};
use serde_json::Value;

use super::{MedicalWorkspace, nearest_slice_for_z, resolve_vp};
use crate::measure;
use crate::model::*;

impl MedicalWorkspace {
    pub(super) fn apply_view_action(&self, action: &str, args: Value) -> Result<Value> {
        match action {
            "set_layout" => {
                let raw = args["layout"]
                    .as_str()
                    .ok_or_else(|| anyhow!("missing `layout` (1x1 | 1x2 | 2x1 | 2x2)"))?;
                let mode = LayoutMode::parse(raw).ok_or_else(|| {
                    anyhow!("unsupported layout `{raw}`; use 1x1, 1x2, 2x1, or 2x2")
                })?;
                let mut g = self.inner.write().expect("lock");
                g.push_undo();
                g.layout = mode;
                let max_vp = mode.viewport_count();
                if g.active_viewport >= max_vp {
                    g.active_viewport = 0;
                }
                for i in 0..max_vp {
                    if g.viewports[i].series_id.is_none()
                        && let Some(sid) =
                            g.series_order.get(i).or_else(|| g.series_order.first()).cloned()
                    {
                        g.bind_series_to_viewport(i, &sid);
                    }
                }
                g.bump();
                Ok(serde_json::to_value(g.snapshot())?)
            }
            "select_viewport" => {
                let idx = args["viewport"]
                    .as_u64()
                    .ok_or_else(|| anyhow!("missing `viewport` index (0..3)"))?
                    as usize;
                let mut g = self.inner.write().expect("lock");
                if idx >= g.layout.viewport_count() {
                    bail!("viewport {idx} out of range for layout {}", g.layout.label());
                }
                if g.active_viewport != idx {
                    g.active_viewport = idx;
                }
                Ok(serde_json::to_value(g.snapshot())?)
            }
            "load_series" => {
                let sid = args["series_id"]
                    .as_str()
                    .ok_or_else(|| anyhow!("missing `series_id`"))?;
                let mut g = self.inner.write().expect("lock");
                let vp_idx = resolve_vp(&g, &args)?;
                if !g.series_map.contains_key(sid) {
                    bail!("series `{sid}` not found");
                }
                g.push_undo();
                g.bind_series_to_viewport(vp_idx, sid);
                g.active_viewport = vp_idx;
                g.bump();
                Ok(serde_json::to_value(g.snapshot())?)
            }
            "goto_slice" => {
                let mut g = self.inner.write().expect("lock");
                let vp_idx = resolve_vp(&g, &args)?;
                let target_idx = {
                    let vp = &g.viewports[vp_idx];
                    if vp.slice_count == 0 {
                        bail!("viewport {vp_idx} has no loaded series");
                    }
                    if let Some(delta) = args["delta"].as_i64() {
                        (vp.slice_index as i64 + delta).clamp(0, (vp.slice_count - 1) as i64)
                            as usize
                    } else if let Some(one_based) = args["slice"].as_u64() {
                        (one_based.saturating_sub(1) as usize).min(vp.slice_count - 1)
                    } else if let Some(z_mm) = args["z_mm"].as_f64() {
                        let sid = vp.series_id.clone().unwrap_or_default();
                        g.series_map
                            .get(&sid)
                            .map(|s| nearest_slice_for_z(s, z_mm))
                            .unwrap_or(vp.slice_index)
                    } else {
                        bail!("provide `slice` (1-based), `delta` (+/-), or `z_mm`");
                    }
                };
                g.set_viewport_slice(vp_idx, target_idx);
                let moved_mode = g.viewports[vp_idx].view_mode;
                let moved_cnt = g.viewports[vp_idx].slice_count;
                if moved_cnt > 1 {
                    let frac = g.viewports[vp_idx].slice_index as f64 / (moved_cnt - 1) as f64;
                    match moved_mode {
                        ViewMode::Axial => g.crosshair_norm[2] = frac,
                        ViewMode::Coronal => g.crosshair_norm[1] = frac,
                        ViewMode::Sagittal => g.crosshair_norm[0] = frac,
                        ViewMode::Volume3d => {}
                    }
                }
                if g.sync_scroll && !args["no_sync"].as_bool().unwrap_or(false) {
                    let ref_z = g.viewports[vp_idx].current_slice_z_mm;
                    let ref_ratio = {
                        let vp = &g.viewports[vp_idx];
                        if vp.slice_count > 1 {
                            vp.slice_index as f64 / (vp.slice_count - 1) as f64
                        } else {
                            0.0
                        }
                    };
                    let visible = g.layout.viewport_count();
                    for other in 0..visible {
                        if other == vp_idx || g.viewports[other].view_mode != moved_mode {
                            continue;
                        }
                        if let Some(osid) = g.viewports[other].series_id.clone()
                            && let Some(series) = g.series_map.get(&osid)
                        {
                            let synced = if moved_mode == ViewMode::Axial {
                                if let Some(z) = ref_z {
                                    nearest_slice_for_z(series, z)
                                } else if series.slices.len() > 1 {
                                    ((series.slices.len() - 1) as f64 * ref_ratio).round() as usize
                                } else {
                                    0
                                }
                            } else {
                                let ocnt = g.viewports[other].slice_count;
                                if ocnt > 1 {
                                    ((ocnt - 1) as f64 * ref_ratio).round() as usize
                                } else {
                                    0
                                }
                            };
                            g.set_viewport_slice(other, synced);
                        }
                    }
                }
                g.bump();
                Ok(serde_json::to_value(g.snapshot())?)
            }
            "set_window" => {
                let mut g = self.inner.write().expect("lock");
                let apply_all = args["apply_all"].as_bool().unwrap_or(false);
                let indices: Vec<usize> = if apply_all {
                    (0..g.layout.viewport_count()).collect()
                } else {
                    vec![resolve_vp(&g, &args)?]
                };
                for vp_idx in indices {
                    if let Some(preset_name) = args["preset"].as_str() {
                        let lower = preset_name.trim().to_ascii_lowercase();
                        if lower == "default" || lower == "reset" {
                            if let Some(slice) = g.current_slice(vp_idx).cloned() {
                                let vp = &mut g.viewports[vp_idx];
                                vp.window_center = slice.default_wc;
                                vp.window_width = slice.default_ww;
                                vp.window_preset = "default".into();
                            }
                        } else if lower == "auto" {
                            if let Some(slice) = g.current_slice(vp_idx).cloned() {
                                let (wc, ww) = measure::auto_window(&slice);
                                let vp = &mut g.viewports[vp_idx];
                                vp.window_center = wc;
                                vp.window_width = ww;
                                vp.window_preset = "auto".into();
                            }
                        } else if let Some(spec) = lookup_window_preset(preset_name) {
                            let vp = &mut g.viewports[vp_idx];
                            vp.window_center = spec.center;
                            vp.window_width = spec.width;
                            vp.window_preset = spec.id.to_string();
                        } else {
                            bail!("unknown window preset `{preset_name}`");
                        }
                    } else {
                        let vp = &mut g.viewports[vp_idx];
                        if let Some(wc) = args["window_center"].as_f64() {
                            vp.window_center = wc;
                        }
                        if let Some(ww) = args["window_width"].as_f64() {
                            vp.window_width = ww.max(1.0);
                        }
                        if let Some(dwc) = args["delta_center"].as_f64() {
                            vp.window_center += dwc;
                        }
                        if let Some(dww) = args["delta_width"].as_f64() {
                            vp.window_width = (vp.window_width + dww).max(1.0);
                        }
                        vp.window_preset = "custom".into();
                    }
                }
                g.bump();
                Ok(serde_json::to_value(g.snapshot())?)
            }
            "set_lut" => {
                let raw = args["lut"].as_str().ok_or_else(|| {
                    anyhow!("missing `lut` (grayscale|hot_iron|pet|rainbow|cool_blue|bone_warm)")
                })?;
                let lut = LutKind::parse(raw).ok_or_else(|| anyhow!("unknown LUT `{raw}`"))?;
                let mut g = self.inner.write().expect("lock");
                let vp_idx = resolve_vp(&g, &args)?;
                g.viewports[vp_idx].lut = lut;
                g.bump();
                Ok(serde_json::to_value(g.snapshot())?)
            }
            "set_transform" => {
                let mut g = self.inner.write().expect("lock");
                let vp_idx = resolve_vp(&g, &args)?;
                let vp = &mut g.viewports[vp_idx];
                if args["reset"].as_bool().unwrap_or(false) {
                    vp.zoom = 1.0;
                    vp.pan_x = 0.0;
                    vp.pan_y = 0.0;
                    vp.rotate_deg = 0;
                    vp.flip_h = false;
                    vp.flip_v = false;
                    vp.invert = false;
                    vp.contrast = 1.0;
                    vp.gamma = 1.0;
                    vp.sharpen = 0.0;
                    vp.black_bg_lock = true;
                }
                if let Some(c) = args["contrast"].as_f64() {
                    vp.contrast = c.clamp(0.5, 2.5);
                }
                if let Some(dc) = args["delta_contrast"].as_f64() {
                    vp.contrast = (vp.contrast + dc).clamp(0.5, 2.5);
                }
                if let Some(gm) = args["gamma"].as_f64() {
                    vp.gamma = gm.clamp(0.4, 2.2);
                }
                if let Some(dg) = args["delta_gamma"].as_f64() {
                    vp.gamma = (vp.gamma + dg).clamp(0.4, 2.2);
                }
                if let Some(sh) = args["sharpen"].as_f64() {
                    vp.sharpen = sh.clamp(0.0, 1.5);
                }
                if let Some(dsh) = args["delta_sharpen"].as_f64() {
                    vp.sharpen = (vp.sharpen + dsh).clamp(0.0, 1.5);
                }
                if let Some(lock) = args["black_bg_lock"].as_bool() {
                    vp.black_bg_lock = lock;
                }
                if args["toggle_black_bg_lock"].as_bool().unwrap_or(false) {
                    vp.black_bg_lock = !vp.black_bg_lock;
                }
                if args["toggle_lesion_enhance"].as_bool().unwrap_or(false) {
                    let active = vp.contrast > 1.05 || vp.gamma > 1.05 || vp.sharpen > 0.1;
                    if active {
                        vp.contrast = 1.0;
                        vp.gamma = 1.0;
                        vp.sharpen = 0.0;
                    } else {
                        vp.contrast = 1.38;
                        vp.gamma = 1.25;
                        vp.sharpen = 0.70;
                    }
                }
                if let Some(z) = args["zoom"].as_f64() {
                    vp.zoom = z.clamp(0.25, 16.0);
                }
                if let Some(zf) = args["zoom_factor"].as_f64() {
                    vp.zoom = (vp.zoom * zf).clamp(0.25, 16.0);
                }
                if let Some(px) = args["pan_x"].as_f64() {
                    vp.pan_x = px.clamp(-2.0, 2.0);
                }
                if let Some(py) = args["pan_y"].as_f64() {
                    vp.pan_y = py.clamp(-2.0, 2.0);
                }
                if let Some(dpx) = args["delta_pan_x"].as_f64() {
                    vp.pan_x = (vp.pan_x + dpx).clamp(-2.0, 2.0);
                }
                if let Some(dpy) = args["delta_pan_y"].as_f64() {
                    vp.pan_y = (vp.pan_y + dpy).clamp(-2.0, 2.0);
                }
                if let Some(deg) = args["rotate_deg"].as_i64() {
                    vp.rotate_deg = ((deg as i32 % 360) + 360) % 360;
                }
                if let Some(ddeg) = args["rotate_delta"].as_i64() {
                    vp.rotate_deg = (((vp.rotate_deg + ddeg as i32) % 360) + 360) % 360;
                }
                if let Some(fh) = args["flip_h"].as_bool() {
                    vp.flip_h = fh;
                }
                if args["toggle_flip_h"].as_bool().unwrap_or(false) {
                    vp.flip_h = !vp.flip_h;
                }
                if let Some(fv) = args["flip_v"].as_bool() {
                    vp.flip_v = fv;
                }
                if args["toggle_flip_v"].as_bool().unwrap_or(false) {
                    vp.flip_v = !vp.flip_v;
                }
                if let Some(inv) = args["invert"].as_bool() {
                    vp.invert = inv;
                }
                if args["toggle_invert"].as_bool().unwrap_or(false) {
                    vp.invert = !vp.invert;
                }
                if let Some(ov) = args["show_overlay"].as_bool() {
                    vp.show_overlay = ov;
                }
                if let Some(ann) = args["show_annotations"].as_bool() {
                    vp.show_annotations = ann;
                }
                g.bump();
                Ok(serde_json::to_value(g.snapshot())?)
            }
            "set_options" => {
                let mut g = self.inner.write().expect("lock");
                if let Some(sync) = args["sync_scroll"].as_bool() {
                    g.sync_scroll = sync;
                }
                if let Some(mask) = args["mask_identity"].as_bool() {
                    g.mask_identity = mask;
                    g.refresh_patient_labels();
                }
                if let Some(ov) = args["show_overlay"].as_bool() {
                    for vp in &mut g.viewports {
                        vp.show_overlay = ov;
                    }
                }
                if let Some(sa) = args["show_annotations"].as_bool() {
                    for vp in &mut g.viewports {
                        vp.show_annotations = sa;
                    }
                }
                g.bump();
                Ok(serde_json::to_value(g.snapshot())?)
            }
            "set_mpr" => {
                let mut g = self.inner.write().expect("lock");
                if args["quad_mpr_3d"].as_bool().unwrap_or(false) {
                    let sid = args["series_id"]
                        .as_str()
                        .map(String::from)
                        .or_else(|| g.viewports[g.active_viewport].series_id.clone())
                        .or_else(|| g.series_order.first().cloned())
                        .ok_or_else(|| anyhow!("no loaded series for Quad MPR+3D"))?;
                    if !g.series_map.contains_key(&sid) {
                        bail!("series `{sid}` not found");
                    }
                    g.push_undo();
                    g.layout = LayoutMode::Grid2x2;
                    let modes = [
                        ViewMode::Axial,
                        ViewMode::Coronal,
                        ViewMode::Sagittal,
                        ViewMode::Volume3d,
                    ];
                    let active_wc = g.viewports[g.active_viewport].window_center;
                    let active_ww = g.viewports[g.active_viewport].window_width;
                    let active_preset = g.viewports[g.active_viewport].window_preset.clone();
                    for (i, mode) in modes.into_iter().enumerate() {
                        g.bind_series_to_viewport(i, &sid);
                        g.set_viewport_mode(i, mode);
                        g.viewports[i].window_center = active_wc;
                        g.viewports[i].window_width = active_ww;
                        g.viewports[i].window_preset = active_preset.clone();
                        g.viewports[i].show_crosshair = mode != ViewMode::Volume3d;
                    }
                    g.sync_crosshair_slices();
                    g.active_viewport = 3;
                    g.bump();
                    return Ok(serde_json::to_value(g.snapshot())?);
                }

                let vp_idx = resolve_vp(&g, &args)?;
                if let Some(raw_mode) = args["view_mode"].as_str() {
                    let mode = ViewMode::parse(raw_mode).ok_or_else(|| {
                        anyhow!(
                            "unsupported view_mode `{raw_mode}` (axial|coronal|sagittal|volume3d)"
                        )
                    })?;
                    g.push_undo();
                    g.set_viewport_mode(vp_idx, mode);
                }
                if let Some(ch) = args["show_crosshair"].as_bool() {
                    let apply_all = args["apply_all"].as_bool().unwrap_or(true);
                    if apply_all {
                        for vp in &mut g.viewports {
                            vp.show_crosshair = ch && vp.view_mode != ViewMode::Volume3d;
                        }
                    } else {
                        g.viewports[vp_idx].show_crosshair = ch;
                    }
                }
                if let Some(arr) = args["crosshair_norm"].as_array()
                    && arr.len() >= 3
                    && let (Some(nx), Some(ny), Some(nz)) =
                        (arr[0].as_f64(), arr[1].as_f64(), arr[2].as_f64())
                {
                    g.crosshair_norm = [
                        nx.clamp(0.0, 1.0),
                        ny.clamp(0.0, 1.0),
                        nz.clamp(0.0, 1.0),
                    ];
                    g.sync_crosshair_slices();
                }
                if let (Some(nx), Some(ny)) =
                    (args["click_norm_x"].as_f64(), args["click_norm_y"].as_f64())
                {
                    let nx = nx.clamp(0.0, 1.0);
                    let ny = ny.clamp(0.0, 1.0);
                    match g.viewports[vp_idx].view_mode {
                        ViewMode::Axial => {
                            g.crosshair_norm[0] = nx;
                            g.crosshair_norm[1] = ny;
                        }
                        ViewMode::Coronal => {
                            g.crosshair_norm[0] = nx;
                            g.crosshair_norm[2] = (1.0 - ny).clamp(0.0, 1.0);
                        }
                        ViewMode::Sagittal => {
                            g.crosshair_norm[1] = nx;
                            g.crosshair_norm[2] = (1.0 - ny).clamp(0.0, 1.0);
                        }
                        ViewMode::Volume3d => {}
                    }
                    g.sync_crosshair_slices();
                }
                g.bump();
                Ok(serde_json::to_value(g.snapshot())?)
            }
            "set_slab" => {
                let mut g = self.inner.write().expect("lock");
                let apply_all = args["apply_all"].as_bool().unwrap_or(false);
                let indices: Vec<usize> = if apply_all {
                    (0..g.layout.viewport_count()).collect()
                } else {
                    vec![resolve_vp(&g, &args)?]
                };
                for vp_idx in indices {
                    if let Some(raw) = args["slab_mode"].as_str() {
                        let mode = SlabMode::parse(raw).ok_or_else(|| {
                            anyhow!("unsupported slab_mode `{raw}` (off|mip|minip|average)")
                        })?;
                        g.viewports[vp_idx].slab_mode = mode;
                    }
                    if let Some(th) = args["slab_thickness_mm"].as_f64() {
                        g.viewports[vp_idx].slab_thickness_mm = th.clamp(1.0, 100.0);
                    }
                }
                g.bump();
                Ok(serde_json::to_value(g.snapshot())?)
            }
            "set_3d" => {
                let mut g = self.inner.write().expect("lock");
                let vp_idx = resolve_vp(&g, &args)?;
                if g.viewports[vp_idx].view_mode != ViewMode::Volume3d
                    && args["enable_3d"].as_bool().unwrap_or(true)
                {
                    g.set_viewport_mode(vp_idx, ViewMode::Volume3d);
                }
                let vp = &mut g.viewports[vp_idx];
                if args["reset"].as_bool().unwrap_or(false) {
                    vp.vr_yaw_deg = 25.0;
                    vp.vr_pitch_deg = -12.0;
                    vp.vr_clip = 0.0;
                    vp.vr_clip_axis = "y".into();
                    vp.zoom = 1.0;
                    vp.pan_x = 0.0;
                    vp.pan_y = 0.0;
                }
                if let Some(raw) = args["preset"].as_str() {
                    let preset = Volume3dPreset::parse(raw).ok_or_else(|| {
                        anyhow!(
                            "unsupported 3D preset `{raw}` (bone|thorax|vessels|airways|soft_tissue|skin)"
                        )
                    })?;
                    vp.vr_preset = preset;
                }
                if let Some(yaw) = args["yaw_deg"].as_f64() {
                    vp.vr_yaw_deg = yaw.rem_euclid(360.0);
                }
                if let Some(dyaw) = args["delta_yaw"].as_f64() {
                    vp.vr_yaw_deg = (vp.vr_yaw_deg + dyaw).rem_euclid(360.0);
                }
                if let Some(pitch) = args["pitch_deg"].as_f64() {
                    vp.vr_pitch_deg = pitch.clamp(-85.0, 85.0);
                }
                if let Some(dpitch) = args["delta_pitch"].as_f64() {
                    vp.vr_pitch_deg = (vp.vr_pitch_deg + dpitch).clamp(-85.0, 85.0);
                }
                if let Some(clip) = args["clip"].as_f64() {
                    vp.vr_clip = clip.clamp(0.0, 0.90);
                }
                if let Some(dclip) = args["delta_clip"].as_f64() {
                    vp.vr_clip = (vp.vr_clip + dclip).clamp(0.0, 0.90);
                }
                if let Some(axis) = args["clip_axis"].as_str() {
                    let a = axis.trim().to_ascii_lowercase();
                    if matches!(a.as_str(), "x" | "y" | "z") {
                        vp.vr_clip_axis = a;
                    }
                }
                if let Some(z) = args["zoom"].as_f64() {
                    vp.zoom = z.clamp(0.35, 8.0);
                }
                g.bump();
                Ok(serde_json::to_value(g.snapshot())?)
            }
            other => bail!("unknown medical view action `{other}`"),
        }
    }
}
