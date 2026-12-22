//! Quantitative measurement, HU probing, annotation history, DICOM tag inspection, and PHI anonymization actions.

use std::fs;
use std::path::PathBuf;

use anyhow::{Result, anyhow, bail};
use serde_json::{Value, json};
use uuid::Uuid;

use super::{MedicalWorkspace, resolve_vp};
use crate::dicom_io::{self, clean_path_display};
use crate::measure;
use crate::model::*;

impl MedicalWorkspace {
    pub(super) fn apply_measure_action(&self, action: &str, args: Value) -> Result<Value> {
        match action {
            "probe_hu" => {
                let mut g = self.inner.write().expect("lock");
                let vp_idx = resolve_vp(&g, &args)?;
                let x = args["x"]
                    .as_f64()
                    .ok_or_else(|| anyhow!("missing `x` pixel coordinate"))?;
                let y = args["y"]
                    .as_f64()
                    .ok_or_else(|| anyhow!("missing `y` pixel coordinate"))?;
                let sid = g.viewports[vp_idx]
                    .series_id
                    .clone()
                    .ok_or_else(|| anyhow!("viewport {vp_idx} has no loaded series"))?;
                let sidx = g.viewports[vp_idx].slice_index;
                let slice = g
                    .current_slice(vp_idx)
                    .ok_or_else(|| anyhow!("slice not available"))?;
                let res = measure::probe_slice(
                    slice,
                    &sid,
                    sidx,
                    x.max(0.0).round() as u32,
                    y.max(0.0).round() as u32,
                );
                g.last_probe = Some(res.clone());
                g.bump();
                Ok(serde_json::to_value(res)?)
            }
            "measure" | "annotate" => {
                let mut g = self.inner.write().expect("lock");
                let vp_idx = resolve_vp(&g, &args)?;
                let kind_raw = args["kind"].as_str().ok_or_else(|| {
                    anyhow!(
                        "missing `kind` (ruler|recist|angle|cobb|roi_ellipse|roi_rect|roi_polygon|arrow|text|probe)"
                    )
                })?;
                let kind = AnnotationKind::parse(kind_raw)
                    .ok_or_else(|| anyhow!("unsupported annotation kind `{kind_raw}`"))?;
                let pts = parse_points(&args["points"])?;
                let label = args["label"].as_str().unwrap_or("").trim().to_string();
                let color = args["color"]
                    .as_str()
                    .unwrap_or_else(|| default_color_for_kind(kind))
                    .to_string();
                let created_by = args["created_by"].as_str().unwrap_or("ai").to_string();

                let sid = g.viewports[vp_idx]
                    .series_id
                    .clone()
                    .ok_or_else(|| anyhow!("viewport {vp_idx} has no loaded series"))?;
                let sidx = g.viewports[vp_idx].slice_index;
                let view_mode = g.viewports[vp_idx].view_mode;
                let normalized = args["normalized"].as_bool().unwrap_or(false);
                let is_markup_only = matches!(
                    kind,
                    AnnotationKind::Freehand
                        | AnnotationKind::FreehandLoop
                        | AnnotationKind::Arrow
                        | AnnotationKind::Text
                );
                let slice_opt = g.current_slice(vp_idx).cloned();
                if !is_markup_only && slice_opt.is_none() {
                    bail!("slice not available");
                }
                let slice_ref = slice_opt.as_ref();

                let mut length_mm = None;
                let mut secondary_length_mm = None;
                let mut angle_deg = None;
                let mut roi_stats = None;
                let mut hu_value = None;

                match kind {
                    AnnotationKind::Ruler => {
                        let slice = slice_ref.ok_or_else(|| anyhow!("slice not available"))?;
                        if pts.len() < 2 {
                            bail!("ruler requires 2 points [[x1,y1],[x2,y2]]");
                        }
                        length_mm = Some(measure::round2(measure::distance_mm(
                            pts[0],
                            pts[1],
                            slice.pixel_spacing,
                        )));
                    }
                    AnnotationKind::Recist => {
                        let slice = slice_ref.ok_or_else(|| anyhow!("slice not available"))?;
                        if pts.len() < 2 {
                            bail!("recist requires 2 or 4 points");
                        }
                        length_mm = Some(measure::round2(measure::distance_mm(
                            pts[0],
                            pts[1],
                            slice.pixel_spacing,
                        )));
                        if pts.len() >= 4 {
                            secondary_length_mm = Some(measure::round2(measure::distance_mm(
                                pts[2],
                                pts[3],
                                slice.pixel_spacing,
                            )));
                        }
                    }
                    AnnotationKind::Angle => {
                        let slice = slice_ref.ok_or_else(|| anyhow!("slice not available"))?;
                        if pts.len() < 3 {
                            bail!("angle requires 3 points [p1, vertex, p2]");
                        }
                        angle_deg = Some(measure::round2(measure::angle_deg(
                            pts[0],
                            pts[1],
                            pts[2],
                            slice.pixel_spacing,
                        )));
                    }
                    AnnotationKind::Cobb => {
                        let slice = slice_ref.ok_or_else(|| anyhow!("slice not available"))?;
                        if pts.len() < 4 {
                            bail!("cobb angle requires 4 points [a1, a2, b1, b2]");
                        }
                        angle_deg = Some(measure::round2(measure::cobb_angle_deg(
                            pts[0],
                            pts[1],
                            pts[2],
                            pts[3],
                            slice.pixel_spacing,
                        )));
                    }
                    AnnotationKind::RoiEllipse => {
                        let slice = slice_ref.ok_or_else(|| anyhow!("slice not available"))?;
                        if pts.len() < 2 {
                            bail!("roi_ellipse requires 2 bounding corners [[x1,y1],[x2,y2]]");
                        }
                        roi_stats = Some(measure::roi_ellipse_stats(slice, pts[0], pts[1]));
                    }
                    AnnotationKind::RoiRect => {
                        let slice = slice_ref.ok_or_else(|| anyhow!("slice not available"))?;
                        if pts.len() < 2 {
                            bail!("roi_rect requires 2 bounding corners [[x1,y1],[x2,y2]]");
                        }
                        roi_stats = Some(measure::roi_rect_stats(slice, pts[0], pts[1]));
                    }
                    AnnotationKind::RoiPolygon => {
                        let slice = slice_ref.ok_or_else(|| anyhow!("slice not available"))?;
                        if pts.len() < 3 {
                            bail!("roi_polygon requires at least 3 points");
                        }
                        roi_stats = Some(measure::roi_polygon_stats(slice, &pts));
                    }
                    AnnotationKind::Probe => {
                        let slice = slice_ref.ok_or_else(|| anyhow!("slice not available"))?;
                        if pts.is_empty() {
                            bail!("probe requires 1 point [[x,y]]");
                        }
                        let pr = measure::probe_slice(
                            slice,
                            &sid,
                            sidx,
                            pts[0][0].max(0.0).round() as u32,
                            pts[0][1].max(0.0).round() as u32,
                        );
                        hu_value = Some(pr.hu);
                        g.last_probe = Some(pr);
                    }
                    AnnotationKind::Arrow => {
                        if pts.len() < 2 {
                            bail!("arrow requires 2 points [tail, tip]");
                        }
                    }
                    AnnotationKind::Text => {
                        if pts.is_empty() {
                            bail!("text annotation requires 1 point [[x,y]]");
                        }
                    }
                    AnnotationKind::Freehand => {
                        if pts.len() < 2 {
                            bail!("freehand stroke requires at least 2 points");
                        }
                    }
                    AnnotationKind::FreehandLoop => {
                        if pts.len() < 3 {
                            bail!("freehand_loop requires at least 3 points");
                        }
                    }
                }

                let ann = Annotation {
                    id: format!("ann-{}", &Uuid::new_v4().to_string()[..8]),
                    series_id: sid,
                    slice_index: sidx,
                    view_mode,
                    normalized,
                    kind,
                    label,
                    points: pts,
                    color,
                    length_mm,
                    secondary_length_mm,
                    angle_deg,
                    roi_stats,
                    hu_value,
                    created_by,
                };
                g.push_undo();
                g.annotations.push(ann.clone());
                g.bump();
                Ok(json!({
                    "annotation": ann,
                    "revision": g.revision,
                    "total_annotations": g.annotations.len(),
                }))
            }
            "remove_annotation" => {
                let mut g = self.inner.write().expect("lock");
                if args["clear_all"].as_bool().unwrap_or(false) {
                    g.push_undo();
                    g.annotations.clear();
                    g.bump();
                    return Ok(serde_json::to_value(g.snapshot())?);
                }
                let id = args["id"]
                    .as_str()
                    .ok_or_else(|| anyhow!("missing annotation `id`"))?;
                let before = g.annotations.len();
                g.push_undo();
                g.annotations.retain(|a| a.id != id);
                if g.annotations.len() == before {
                    g.undo_stack.pop();
                    bail!("annotation `{id}` not found");
                }
                g.bump();
                Ok(serde_json::to_value(g.snapshot())?)
            }
            "undo" => {
                let mut g = self.inner.write().expect("lock");
                if let Some(prev) = g.undo_stack.pop() {
                    let curr = g.capture_undo_frame();
                    g.redo_stack.push(curr);
                    g.annotations = prev.annotations;
                    g.viewports = prev.viewports;
                    g.layout = prev.layout;
                    g.active_viewport = prev.active_viewport;
                    g.bump();
                }
                Ok(serde_json::to_value(g.snapshot())?)
            }
            "redo" => {
                let mut g = self.inner.write().expect("lock");
                if let Some(next) = g.redo_stack.pop() {
                    let curr = g.capture_undo_frame();
                    g.undo_stack.push(curr);
                    g.annotations = next.annotations;
                    g.viewports = next.viewports;
                    g.layout = next.layout;
                    g.active_viewport = next.active_viewport;
                    g.bump();
                }
                Ok(serde_json::to_value(g.snapshot())?)
            }
            "inspect_tags" => {
                let g = self.inner.read().expect("lock");
                let vp_idx = resolve_vp(&g, &args)?;
                let filter = args["filter"].as_str();
                let slice = g
                    .current_slice(vp_idx)
                    .ok_or_else(|| anyhow!("viewport {vp_idx} has no loaded slice"))?;
                let tags = dicom_io::inspect_tags(&slice.file_path, filter, g.mask_identity)?;
                Ok(json!({
                    "viewport": vp_idx,
                    "file": clean_path_display(&slice.file_path),
                    "masked": g.mask_identity,
                    "count": tags.len(),
                    "tags": tags,
                }))
            }
            "anonymize_export" => {
                let out_raw = args["output_dir"]
                    .as_str()
                    .ok_or_else(|| anyhow!("missing `output_dir`"))?;
                let alias = args["patient_alias"].as_str().unwrap_or("ANON-PATIENT");
                let format = args["format"].as_str().unwrap_or("dicom");
                let out_dir = PathBuf::from(out_raw);
                fs::create_dir_all(&out_dir)?;

                let g = self.inner.read().expect("lock");
                if format.eq_ignore_ascii_case("png") {
                    let vp_idx = resolve_vp(&g, &args)?;
                    let png = self.render_viewport_png_locked(&g, vp_idx, 768, 768, false)?;
                    let out_file = out_dir.join(format!("{alias}_vp{vp_idx}_redacted.png"));
                    fs::write(&out_file, png)?;
                    return Ok(json!({
                        "format": "png",
                        "exported_files": [clean_path_display(&out_file)],
                        "patient_alias": alias,
                    }));
                }

                let series_id = args["series_id"]
                    .as_str()
                    .map(String::from)
                    .or_else(|| g.viewports[g.active_viewport].series_id.clone())
                    .ok_or_else(|| anyhow!("no series selected to export"))?;
                let series = g
                    .series_map
                    .get(&series_id)
                    .ok_or_else(|| anyhow!("series `{series_id}` not found"))?;
                let mut exported = Vec::new();
                for (i, slice) in series.slices.iter().enumerate() {
                    let dst = out_dir.join(format!("{alias}_{series_id}_{:04}.dcm", i + 1));
                    dicom_io::anonymize_dicom_file(&slice.file_path, &dst, alias)?;
                    exported.push(clean_path_display(&dst));
                }
                Ok(json!({
                    "format": "dicom",
                    "series_id": series_id,
                    "patient_alias": alias,
                    "count": exported.len(),
                    "exported_files": exported,
                }))
            }
            other => bail!("unknown medical measurement action `{other}`"),
        }
    }
}

fn parse_points(val: &Value) -> Result<Vec<[f64; 2]>> {
    let arr = val
        .as_array()
        .ok_or_else(|| anyhow!("missing `points` array of [x, y] pairs"))?;
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        if let Some(pair) = item.as_array()
            && pair.len() >= 2
            && let (Some(x), Some(y)) = (pair[0].as_f64(), pair[1].as_f64())
        {
            out.push([x, y]);
            continue;
        }
        if let (Some(x), Some(y)) = (item["x"].as_f64(), item["y"].as_f64()) {
            out.push([x, y]);
            continue;
        }
        bail!("invalid point entry in `points`; expected [x, y] or {{x, y}}");
    }
    Ok(out)
}

fn default_color_for_kind(kind: AnnotationKind) -> &'static str {
    match kind {
        AnnotationKind::Ruler | AnnotationKind::Recist => "#34d399",
        AnnotationKind::Angle | AnnotationKind::Cobb => "#38bdf8",
        AnnotationKind::RoiEllipse | AnnotationKind::RoiRect | AnnotationKind::RoiPolygon => {
            "#facc15"
        }
        AnnotationKind::Arrow | AnnotationKind::Text => "#fb923c",
        AnnotationKind::Freehand | AnnotationKind::FreehandLoop => "#f43f5e",
        AnnotationKind::Probe => "#a78bfa",
    }
}
