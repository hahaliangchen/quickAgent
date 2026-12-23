//! Medical Workbench (医学工作台) HTTP client and DTOs on `KernelClient`.

use crate::KernelClient;
use anyhow::{Context, Result, bail};
use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MedicalTagEntry {
    pub tag: String,
    pub keyword: String,
    pub vr: String,
    pub value: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MedicalSeriesSummary {
    pub series_id: String,
    pub series_uid: String,
    pub study_uid: String,
    pub modality: String,
    pub series_number: i32,
    pub description: String,
    pub slice_count: usize,
    pub rows: u32,
    pub cols: u32,
    pub pixel_spacing: [f64; 2],
    pub slice_thickness: Option<f64>,
    pub default_wc: f64,
    pub default_ww: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MedicalStudySummary {
    pub study_uid: String,
    pub patient_name: String,
    pub patient_id: String,
    pub patient_sex: String,
    pub patient_birth_date: String,
    pub study_date: String,
    pub study_description: String,
    pub institution: String,
    pub series: Vec<MedicalSeriesSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MedicalRoiStats {
    pub pixel_count: usize,
    pub area_mm2: f64,
    pub mean_hu: f64,
    pub min_hu: f64,
    pub max_hu: f64,
    pub std_hu: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MedicalAnnotation {
    pub id: String,
    pub series_id: String,
    pub slice_index: usize,
    #[serde(default = "default_view_mode")]
    pub view_mode: String,
    #[serde(default)]
    pub normalized: bool,
    pub kind: String,
    pub label: String,
    pub points: Vec<[f64; 2]>,
    pub color: String,
    pub length_mm: Option<f64>,
    pub secondary_length_mm: Option<f64>,
    pub angle_deg: Option<f64>,
    pub roi_stats: Option<MedicalRoiStats>,
    pub hu_value: Option<f64>,
    pub created_by: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MedicalProbeResult {
    pub series_id: String,
    pub slice_index: usize,
    pub x: u32,
    pub y: u32,
    pub hu: f64,
    pub raw_value: f64,
    pub physical_mm: [f64; 3],
    pub unit: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MedicalViewportState {
    pub index: usize,
    pub series_id: Option<String>,
    #[serde(default = "default_view_mode")]
    pub view_mode: String,
    #[serde(default = "default_slab_mode")]
    pub slab_mode: String,
    #[serde(default = "default_slab_mm")]
    pub slab_thickness_mm: f64,
    #[serde(default = "default_vr_preset")]
    pub vr_preset: String,
    #[serde(default)]
    pub vr_yaw_deg: f64,
    #[serde(default)]
    pub vr_pitch_deg: f64,
    #[serde(default)]
    pub vr_clip: f64,
    #[serde(default = "default_clip_axis")]
    pub vr_clip_axis: String,
    #[serde(default)]
    pub show_crosshair: bool,
    pub slice_index: usize,
    pub slice_count: usize,
    pub window_center: f64,
    pub window_width: f64,
    pub window_preset: String,
    pub lut: String,
    pub invert: bool,
    #[serde(default = "default_one_f64")]
    pub contrast: f64,
    #[serde(default = "default_one_f64")]
    pub gamma: f64,
    #[serde(default)]
    pub sharpen: f64,
    #[serde(default = "default_true")]
    pub black_bg_lock: bool,
    pub zoom: f64,
    pub pan_x: f64,
    pub pan_y: f64,
    pub rotate_deg: i32,
    pub flip_h: bool,
    pub flip_v: bool,
    pub show_overlay: bool,
    pub show_annotations: bool,
    pub current_slice_z_mm: Option<f64>,
    pub rows: u32,
    pub cols: u32,
    pub pixel_spacing: [f64; 2],
    pub modality: String,
    pub series_description: String,
    pub patient_display: String,
    pub study_date: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MedicalSnapshot {
    pub revision: u64,
    pub loaded_root: Option<String>,
    pub studies: Vec<MedicalStudySummary>,
    pub layout: String,
    pub active_viewport: usize,
    pub sync_scroll: bool,
    pub mask_identity: bool,
    #[serde(default = "default_crosshair")]
    pub crosshair_norm: [f64; 3],
    pub viewports: Vec<MedicalViewportState>,
    pub annotations: Vec<MedicalAnnotation>,
    pub last_probe: Option<MedicalProbeResult>,
    pub can_undo: bool,
    pub can_redo: bool,
    pub disclaimer: String,
}

fn default_view_mode() -> String { "axial".into() }
fn default_slab_mode() -> String { "off".into() }
fn default_slab_mm() -> f64 { 10.0 }
fn default_vr_preset() -> String { "bone".into() }
fn default_clip_axis() -> String { "y".into() }
fn default_crosshair() -> [f64; 3] { [0.5, 0.5, 0.5] }
fn default_one_f64() -> f64 { 1.0 }
fn default_true() -> bool { true }

impl MedicalSnapshot {
    pub fn visible_viewport_count(&self) -> usize {
        match self.layout.as_str() {
            "side_by_side" | "stacked" => 2,
            "grid2x2" => 4,
            _ => 1,
        }
    }
}

impl KernelClient {
    pub fn medical_state(&self) -> Result<MedicalSnapshot> {
        let val: Value = self.get_json("/agent/medical/state", false)?;
        serde_json::from_value(val).context("invalid /agent/medical/state response")
    }

    pub fn medical_action(&self, payload: &Value) -> Result<Value> {
        self.send_json(Method::POST, "/agent/medical/action", payload, false)
    }

    /// Execute a medical action and directly parse the returned `MedicalSnapshot` in one HTTP roundtrip.
    pub fn medical_action_snapshot(&self, payload: &Value) -> Result<MedicalSnapshot> {
        let val = self.medical_action(payload)?;
        if val.get("viewports").is_some() {
            serde_json::from_value(val).context("invalid /agent/medical/action snapshot")
        } else {
            self.medical_state()
        }
    }

    /// Fast zero-PNG raw RGBA viewport fetch (`width * height * 4` bytes) for 60 FPS scrolling & 3D orbit.
    pub fn medical_viewport_rgba(
        &self,
        index: usize,
        width: u32,
        height: u32,
        draft: bool,
    ) -> Result<(u32, u32, u64, Vec<u8>)> {
        let url = format!(
            "{}/agent/medical/viewport/{index}/rgba?width={width}&height={height}&hud=false&draft={draft}",
            self.base_url
        );
        let resp = self.http()?.get(url).send()?;
        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().unwrap_or_default();
            bail!("medical viewport rgba HTTP {status}: {body}");
        }
        let rw = resp
            .headers()
            .get("x-medical-width")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(width);
        let rh = resp
            .headers()
            .get("x-medical-height")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(height);
        let rev = resp
            .headers()
            .get("x-medical-rev")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0);
        let bytes = resp.bytes()?.to_vec();
        Ok((rw, rh, rev, bytes))
    }

    pub fn medical_viewport_image(
        &self,
        index: usize,
        width: u32,
        height: u32,
    ) -> Result<Vec<u8>> {
        let url = format!(
            "{}/agent/medical/viewport/{index}/image?width={width}&height={height}&hud=false",
            self.base_url
        );
        let resp = self.http()?.get(url).send()?;
        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().unwrap_or_default();
            bail!("medical viewport image HTTP {status}: {body}");
        }
        Ok(resp.bytes()?.to_vec())
    }

    pub fn medical_series_thumbnail(&self, series_id: &str) -> Result<Vec<u8>> {
        let sid = urlencoding::encode(series_id);
        let url = format!("{}/agent/medical/series/{sid}/thumbnail", self.base_url);
        let resp = self.http()?.get(url).send()?;
        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().unwrap_or_default();
            bail!("medical series thumbnail HTTP {status}: {body}");
        }
        Ok(resp.bytes()?.to_vec())
    }

    pub fn medical_tags(
        &self,
        series_id: &str,
        slice: usize,
        filter: Option<&str>,
    ) -> Result<Vec<MedicalTagEntry>> {
        let sid = urlencoding::encode(series_id);
        let mut path = format!("/agent/medical/tags/{sid}/{slice}");
        if let Some(q) = filter.map(str::trim).filter(|s| !s.is_empty()) {
            path.push_str(&format!("?filter={}", urlencoding::encode(q)));
        }
        let val: Value = self.get_json(&path, false)?;
        serde_json::from_value(val["tags"].clone()).context("invalid medical tags response")
    }
}
