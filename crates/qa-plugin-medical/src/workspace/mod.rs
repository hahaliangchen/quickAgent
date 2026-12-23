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
    pub next_series_seq: usize,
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
            next_series_seq: 1,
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
        self.open_path_with_mode(path, false)
    }

    /// Open a DICOM file/directory/ZIP. When `append` is true and studies are already loaded,
    /// keeps all existing CT/MR studies open, assigns collision-free series IDs, and automatically
    /// places the newly opened study into an adjacent viewport (`1x2` / `2x2`) for side-by-side comparison.
    pub fn open_path_with_mode(&self, path: &Path, append: bool) -> Result<WorkspaceSnapshot> {
        let mut collection = dicom_io::load_path(path)?;
        let mut g = self.inner.write().expect("medical workspace lock poisoned");
        let root_str = clean_path_display(path);

        if !append || g.studies.is_empty() {
            g.loaded_root = Some(root_str);
            g.studies = collection.studies;
            g.series_map = collection.series_map;
            g.series_order = collection.series_order;
            g.next_series_seq = g.series_order.len() + 1;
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
            return Ok(g.snapshot());
        }

        // Append mode: preserve existing studies and assign collision-free Study UIDs & Series IDs.
        g.push_undo();
        let mut new_primary_sids = Vec::new();
        for mut study in collection.studies {
            // Ensure unique study_uid if the user appends a second copy or overlapping study UID
            let mut uid = study.study_uid.clone();
            let mut suffix = 2usize;
            while g.studies.iter().any(|existing| existing.study_uid == uid) {
                uid = format!("{}#{}", study.study_uid, suffix);
                suffix += 1;
            }
            study.study_uid = uid.clone();

            for s_summary in &mut study.series {
                let old_sid = s_summary.series_id.clone();
                let new_sid = format!("S{:02}", g.next_series_seq);
                g.next_series_seq += 1;
                s_summary.series_id = new_sid.clone();
                s_summary.study_uid = uid.clone();

                if let Some(mut loaded) = collection.series_map.remove(&old_sid) {
                    loaded.series_id = new_sid.clone();
                    loaded.study_uid = uid.clone();
                    g.series_map.insert(new_sid.clone(), loaded);
                    g.series_order.push(new_sid.clone());
                    new_primary_sids.push(new_sid);
                }
            }
            g.studies.push(study);
        }

        // Auto-place the newly appended CT into an adjacent viewport for instant side-by-side comparison.
        if let Some(first_new_sid) = new_primary_sids.first().cloned() {
            let target_vp = match g.layout {
                LayoutMode::Single => {
                    g.layout = LayoutMode::SideBySide;
                    1
                }
                LayoutMode::SideBySide | LayoutMode::Stacked => {
                    if g.viewports[1].series_id.is_none() {
                        1
                    } else {
                        g.layout = LayoutMode::Grid2x2;
                        2
                    }
                }
                LayoutMode::Grid2x2 => (0..4)
                    .find(|&i| g.viewports[i].series_id.is_none())
                    .unwrap_or(3),
            };
            g.bind_series_to_viewport(target_vp, &first_new_sid);
            g.active_viewport = target_vp;
            // If we upgraded to Grid2x2 and have a second new series, populate viewport 3 too.
            if g.layout == LayoutMode::Grid2x2
                && target_vp == 2
                && g.viewports[3].series_id.is_none()
                && let Some(second_sid) = new_primary_sids.get(1)
            {
                g.bind_series_to_viewport(3, second_sid);
            }
        }
        g.loaded_root = Some(root_str);
        g.bump();
        Ok(g.snapshot())
    }

    /// Close a single loaded study by `study_uid` without affecting other open CT/MR studies.
    pub fn close_study(&self, study_uid: &str) -> Result<WorkspaceSnapshot> {
        let mut g = self.inner.write().expect("medical workspace lock poisoned");
        let Some(pos) = g.studies.iter().position(|s| s.study_uid == study_uid) else {
            bail!("未找到对应病例：{study_uid}");
        };
        g.push_undo();
        let removed = g.studies.remove(pos);
        let removed_sids: std::collections::HashSet<String> =
            removed.series.into_iter().map(|s| s.series_id).collect();
        for sid in &removed_sids {
            g.series_map.remove(sid);
        }
        g.series_order.retain(|sid| !removed_sids.contains(sid));
        g.annotations.retain(|a| !removed_sids.contains(&a.series_id));

        if g.studies.is_empty() {
            g.loaded_root = None;
            g.layout = LayoutMode::Single;
            g.active_viewport = 0;
            g.last_probe = None;
            for idx in 0..4 {
                g.viewports[idx] = ViewportState::empty(idx);
            }
            g.bump();
            return Ok(g.snapshot());
        }

        let fallback_sid = g.series_order.first().cloned();
        for idx in 0..4 {
            let needs_clear = g.viewports[idx]
                .series_id
                .as_deref()
                .is_some_and(|sid| removed_sids.contains(sid));
            if needs_clear {
                g.viewports[idx] = ViewportState::empty(idx);
            }
        }
        // Collapse layout cleanly if 0 or 1 visible viewports remain occupied.
        let occupied_indices: Vec<usize> = (0..g.layout.viewport_count())
            .filter(|&i| g.viewports[i].series_id.is_some())
            .collect();
        if occupied_indices.is_empty() {
            if let Some(ref sid) = fallback_sid {
                g.bind_series_to_viewport(0, sid);
            }
            g.layout = LayoutMode::Single;
            g.active_viewport = 0;
        } else if occupied_indices.len() == 1 {
            let only = occupied_indices[0];
            if only != 0 {
                let moved = g.viewports[only].clone();
                g.viewports[0] = moved;
                g.viewports[0].index = 0;
                g.viewports[only] = ViewportState::empty(only);
            }
            g.layout = LayoutMode::Single;
            g.active_viewport = 0;
        } else if g.active_viewport >= g.layout.viewport_count()
            || g.viewports[g.active_viewport].series_id.is_none()
        {
            g.active_viewport = occupied_indices[0];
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
                let append = args["append"].as_bool().unwrap_or(false);
                Ok(serde_json::to_value(
                    self.open_path_with_mode(Path::new(raw), append)?,
                )?)
            }
            "close_study" => {
                let uid = args["study_uid"]
                    .as_str()
                    .ok_or_else(|| anyhow!("missing `study_uid`"))?;
                Ok(serde_json::to_value(self.close_study(uid)?)?)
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
