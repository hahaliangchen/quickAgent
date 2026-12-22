//! Thread-safe Medical Workbench state machine, decomposed cleanly by concern:
//! - `mod.rs`: workspace container, study/demo loading, thin action router, viewport helpers
//! - `actions_view.rs`: layout, slice navigation, WL/WW, LUT, transforms, MPR, Thick-Slab & 3D VR
//! - `actions_measure.rs`: HU probe, quantitative measurements/annotations, undo/redo, tags & PHI anonymize
//! - `capture.rs`: single-viewport PNG, series thumbnails, unified Axial MIP/Crosshair overlays & AI montages

mod actions_measure;
mod actions_view;
mod capture;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{OnceLock, RwLock};

use anyhow::{Result, anyhow, bail};
use serde_json::{Value, json};

use crate::dicom_io::{self, DecodedSlice, LoadedSeries, clean_path_display};
use crate::model::*;
use crate::phantom;

const DISCLAIMER: &str =
    "辅助阅片模式 · AI 仅辅助调窗、定位、测量与结构化记录，临床诊断请由专业医生最终把关";

#[derive(Debug, Clone)]
pub(super) struct UndoFrame {
    pub annotations: Vec<Annotation>,
    pub viewports: Vec<ViewportState>,
    pub layout: LayoutMode,
    pub active_viewport: usize,
}

pub(super) struct WorkspaceInner {
    pub revision: u64,
    pub loaded_root: Option<String>,
    pub studies: Vec<StudySummary>,
    pub series_map: HashMap<String, LoadedSeries>,
    pub series_order: Vec<String>,
    pub layout: LayoutMode,
    pub active_viewport: usize,
    pub sync_scroll: bool,
    pub mask_identity: bool,
    pub crosshair_norm: [f64; 3],
    pub viewports: Vec<ViewportState>,
    pub annotations: Vec<Annotation>,
    pub last_probe: Option<ProbeResult>,
    pub undo_stack: Vec<UndoFrame>,
    pub redo_stack: Vec<UndoFrame>,
}

impl Default for WorkspaceInner {
    fn default() -> Self {
        Self {
            revision: 1,
            loaded_root: None,
            studies: Vec::new(),
            series_map: HashMap::new(),
            series_order: Vec::new(),
            layout: LayoutMode::Single,
            active_viewport: 0,
            sync_scroll: true,
            mask_identity: false,
            crosshair_norm: [0.5, 0.5, 0.5],
            viewports: (0..4).map(ViewportState::empty).collect(),
            annotations: Vec::new(),
            last_probe: None,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
        }
    }
}

pub struct MedicalWorkspace {
    pub(super) inner: RwLock<WorkspaceInner>,
}

static GLOBAL: OnceLock<MedicalWorkspace> = OnceLock::new();

pub fn global_workspace() -> &'static MedicalWorkspace {
    GLOBAL.get_or_init(MedicalWorkspace::new)
}

impl MedicalWorkspace {
    pub fn new() -> Self {
        Self {
            inner: RwLock::new(WorkspaceInner::default()),
        }
    }

    pub fn snapshot(&self) -> WorkspaceSnapshot {
        let g = self.inner.read().expect("medical workspace lock poisoned");
        g.snapshot()
    }

    pub fn open_path(&self, path: &Path) -> Result<WorkspaceSnapshot> {
        let collection = dicom_io::load_path(path)?;
        let mut g = self.inner.write().expect("medical workspace lock poisoned");
        g.loaded_root = Some(clean_path_display(path));
        g.studies = collection.studies;
        g.series_map = collection.series_map;
        g.series_order = collection.series_order;
        g.annotations.clear();
        g.last_probe = None;
        g.undo_stack.clear();
        g.redo_stack.clear();
        g.active_viewport = 0;
        g.crosshair_norm = [0.5, 0.5, 0.5];

        g.layout = if g.series_order.len() >= 2 {
            LayoutMode::SideBySide
        } else {
            LayoutMode::Single
        };

        for idx in 0..4 {
            g.viewports[idx] = ViewportState::empty(idx);
            if let Some(sid) = g.series_order.get(idx).cloned() {
                g.bind_series_to_viewport(idx, &sid);
            }
        }
        g.bump();
        Ok(g.snapshot())
    }

    pub fn load_demo_phantom(&self, base_dir: &Path) -> Result<WorkspaceSnapshot> {
        let demo_dir = base_dir.join("demo_chest_ct_phantom");
        let marker = demo_dir
            .join("series_01_chest_ct_current")
            .join("slice_001.dcm");
        if !marker.exists() {
            phantom::generate_demo_chest_ct(&demo_dir)?;
        }
        let _ = self.open_path(&demo_dir)?;
        let _ = self.apply_action(json!({
            "action": "goto_slice",
            "viewport": 0,
            "slice": 12
        }));
        let _ = self.apply_action(json!({
            "action": "set_window",
            "viewport": 0,
            "preset": "lung",
            "apply_all": true
        }));
        Ok(self.snapshot())
    }

    /// Unified state mutation & query dispatch shared by both HTTP UI routes and AI tools.
    pub fn apply_action(&self, args: Value) -> Result<Value> {
        let action = args["action"]
            .as_str()
            .ok_or_else(|| anyhow!("missing required `action` field"))?
            .to_owned();

        match action.as_str() {
            "get_state" => Ok(serde_json::to_value(self.snapshot())?),
            "open_study" => {
                let raw = args["path"]
                    .as_str()
                    .ok_or_else(|| anyhow!("missing `path`"))?;
                Ok(serde_json::to_value(self.open_path(Path::new(raw))?)?)
            }
            "load_demo" => {
                let dir = args["cache_dir"]
                    .as_str()
                    .map(PathBuf::from)
                    .unwrap_or_else(|| std::env::temp_dir().join("quickagent_medical_demo"));
                Ok(serde_json::to_value(self.load_demo_phantom(&dir)?)?)
            }
            "set_layout"
            | "select_viewport"
            | "load_series"
            | "goto_slice"
            | "set_window"
            | "set_lut"
            | "set_transform"
            | "set_options"
            | "set_mpr"
            | "set_slab"
            | "set_3d" => self.apply_view_action(&action, args),
            "probe_hu"
            | "measure"
            | "annotate"
            | "remove_annotation"
            | "undo"
            | "redo"
            | "inspect_tags"
            | "anonymize_export" => self.apply_measure_action(&action, args),
            other => bail!("unknown medical action `{other}`"),
        }
    }

    pub fn inspect_series_tags(
        &self,
        series_id: &str,
        slice_index: usize,
        filter: Option<&str>,
    ) -> Result<Vec<DicomTagEntry>> {
        let g = self.inner.read().expect("lock");
        let series = g
            .series_map
            .get(series_id)
            .ok_or_else(|| anyhow!("series `{series_id}` not found"))?;
        let slice = series
            .slices
            .get(slice_index.min(series.slices.len().saturating_sub(1)))
            .ok_or_else(|| anyhow!("series `{series_id}` is empty"))?;
        dicom_io::inspect_tags(&slice.file_path, filter, g.mask_identity)
    }
}

impl WorkspaceInner {
    pub(super) fn bump(&mut self) {
        self.revision = self.revision.saturating_add(1);
    }

    pub(super) fn capture_undo_frame(&self) -> UndoFrame {
        UndoFrame {
            annotations: self.annotations.clone(),
            viewports: self.viewports.clone(),
            layout: self.layout,
            active_viewport: self.active_viewport,
        }
    }

    pub(super) fn push_undo(&mut self) {
        let frame = self.capture_undo_frame();
        self.undo_stack.push(frame);
        if self.undo_stack.len() > 50 {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
    }

    pub(super) fn current_slice(&self, vp_idx: usize) -> Option<&DecodedSlice> {
        let vp = self.viewports.get(vp_idx)?;
        let sid = vp.series_id.as_deref()?;
        let series = self.series_map.get(sid)?;
        series.slices.get(vp.slice_index)
    }

    pub(super) fn bind_series_to_viewport(&mut self, vp_idx: usize, series_id: &str) {
        let Some(series) = self.series_map.get(series_id) else {
            return;
        };
        let mid = series.slices.len() / 2;
        let first = &series.slices[mid];
        let patient_display = if self.mask_identity {
            "ANON-PATIENT".to_string()
        } else if first.patient_id.is_empty() {
            first.patient_name.clone()
        } else {
            format!("{} ({})", first.patient_name, first.patient_id)
        };
        self.viewports[vp_idx] = ViewportState {
            index: vp_idx,
            series_id: Some(series_id.to_string()),
            view_mode: ViewMode::Axial,
            slab_mode: SlabMode::Off,
            slab_thickness_mm: 10.0,
            vr_preset: Volume3dPreset::Bone,
            vr_yaw_deg: 25.0,
            vr_pitch_deg: -12.0,
            vr_clip: 0.0,
            vr_clip_axis: "y".into(),
            show_crosshair: false,
            slice_index: mid,
            slice_count: series.slices.len(),
            window_center: first.default_wc,
            window_width: first.default_ww,
            window_preset: "default".into(),
            lut: LutKind::Grayscale,
            invert: false,
            contrast: 1.0,
            gamma: 1.0,
            sharpen: 0.0,
            black_bg_lock: true,
            zoom: 1.0,
            pan_x: 0.0,
            pan_y: 0.0,
            rotate_deg: 0,
            flip_h: false,
            flip_v: false,
            show_overlay: true,
            show_annotations: true,
            current_slice_z_mm: first.z_position(),
            rows: first.rows,
            cols: first.cols,
            pixel_spacing: first.pixel_spacing,
            modality: first.modality.clone(),
            series_description: series.description.clone(),
            patient_display,
            study_date: first.study_date.clone(),
        };
    }

    pub(super) fn set_viewport_mode(&mut self, vp_idx: usize, mode: ViewMode) {
        let Some(sid) = self.viewports[vp_idx].series_id.clone() else {
            self.viewports[vp_idx].view_mode = mode;
            return;
        };
        let Some(series) = self.series_map.get(&sid) else {
            self.viewports[vp_idx].view_mode = mode;
            return;
        };
        let first = series.slices.first();
        let count = match mode {
            ViewMode::Axial | ViewMode::Volume3d => series.slices.len(),
            ViewMode::Coronal => first.map(|s| s.rows as usize).unwrap_or(1),
            ViewMode::Sagittal => first.map(|s| s.cols as usize).unwrap_or(1),
        };
        let frac = match mode {
            ViewMode::Axial | ViewMode::Volume3d => self.crosshair_norm[2],
            ViewMode::Coronal => self.crosshair_norm[1],
            ViewMode::Sagittal => self.crosshair_norm[0],
        };
        let target_idx = if count > 1 {
            ((count - 1) as f64 * frac).round() as usize
        } else {
            0
        };
        let vp = &mut self.viewports[vp_idx];
        vp.view_mode = mode;
        vp.slice_count = count;
        vp.slice_index = target_idx.min(count.saturating_sub(1));
        if mode == ViewMode::Volume3d {
            vp.show_crosshair = false;
        }
    }

    pub(super) fn sync_crosshair_slices(&mut self) {
        let ch = self.crosshair_norm;
        for vp_idx in 0..4 {
            let mode = self.viewports[vp_idx].view_mode;
            let cnt = self.viewports[vp_idx].slice_count;
            if cnt <= 1 || mode == ViewMode::Volume3d {
                continue;
            }
            let frac = match mode {
                ViewMode::Axial => ch[2],
                ViewMode::Coronal => ch[1],
                ViewMode::Sagittal => ch[0],
                ViewMode::Volume3d => 0.5,
            };
            let target = ((cnt - 1) as f64 * frac).round() as usize;
            self.set_viewport_slice(vp_idx, target);
        }
    }

    pub(super) fn set_viewport_slice(&mut self, vp_idx: usize, slice_idx: usize) {
        let Some(sid) = self.viewports[vp_idx].series_id.clone() else {
            return;
        };
        let Some(series) = self.series_map.get(&sid) else {
            return;
        };
        if series.slices.is_empty() {
            return;
        }
        let mode = self.viewports[vp_idx].view_mode;
        let max_cnt = match mode {
            ViewMode::Axial | ViewMode::Volume3d => series.slices.len(),
            ViewMode::Coronal => series.slices[0].rows as usize,
            ViewMode::Sagittal => series.slices[0].cols as usize,
        };
        let clamped = slice_idx.min(max_cnt.saturating_sub(1));
        let vp = &mut self.viewports[vp_idx];
        vp.slice_count = max_cnt;
        vp.slice_index = clamped;
        if mode == ViewMode::Axial {
            let slice = &series.slices[clamped];
            vp.current_slice_z_mm = slice.z_position();
            vp.rows = slice.rows;
            vp.cols = slice.cols;
            vp.pixel_spacing = slice.pixel_spacing;
        }
    }

    pub(super) fn refresh_patient_labels(&mut self) {
        let mask = self.mask_identity;
        for vp in &mut self.viewports {
            if let Some(ref sid) = vp.series_id
                && let Some(series) = self.series_map.get(sid)
                && let Some(first) = series.slices.first()
            {
                vp.patient_display = if mask {
                    "ANON-PATIENT".to_string()
                } else if first.patient_id.is_empty() {
                    first.patient_name.clone()
                } else {
                    format!("{} ({})", first.patient_name, first.patient_id)
                };
            }
        }
    }

    pub(super) fn snapshot(&self) -> WorkspaceSnapshot {
        let studies = if self.mask_identity {
            self.studies
                .iter()
                .map(|s| StudySummary {
                    patient_name: "ANON-PATIENT".into(),
                    patient_id: "ANON".into(),
                    patient_birth_date: "****".into(),
                    institution: "[MASKED]".into(),
                    ..s.clone()
                })
                .collect()
        } else {
            self.studies.clone()
        };
        WorkspaceSnapshot {
            revision: self.revision,
            loaded_root: self.loaded_root.clone(),
            studies,
            layout: self.layout,
            active_viewport: self.active_viewport,
            sync_scroll: self.sync_scroll,
            mask_identity: self.mask_identity,
            crosshair_norm: self.crosshair_norm,
            viewports: self.viewports.clone(),
            annotations: self.annotations.clone(),
            last_probe: self.last_probe.clone(),
            can_undo: !self.undo_stack.is_empty(),
            can_redo: !self.redo_stack.is_empty(),
            disclaimer: DISCLAIMER.to_string(),
        }
    }
}

pub(super) fn resolve_vp(g: &WorkspaceInner, args: &Value) -> Result<usize> {
    let idx = args["viewport"]
        .as_u64()
        .map(|v| v as usize)
        .unwrap_or(g.active_viewport);
    if idx >= 4 {
        bail!("viewport index {idx} out of range (0..3)");
    }
    Ok(idx)
}

pub(super) fn nearest_slice_for_z(series: &LoadedSeries, target_z: f64) -> usize {
    let mut best_idx = 0usize;
    let mut best_dist = f64::INFINITY;
    for (idx, slice) in series.slices.iter().enumerate() {
        if let Some(z) = slice.z_position() {
            let d = (z - target_z).abs();
            if d < best_dist {
                best_dist = d;
                best_idx = idx;
            }
        }
    }
    best_idx
}
