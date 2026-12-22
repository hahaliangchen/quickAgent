use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum LayoutMode {
    #[default]
    Single,
    SideBySide,
    Stacked,
    Grid2x2,
}

impl LayoutMode {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "1x1" | "single" => Some(Self::Single),
            "1x2" | "side_by_side" | "side-by-side" => Some(Self::SideBySide),
            "2x1" | "stacked" => Some(Self::Stacked),
            "2x2" | "grid2x2" | "grid" => Some(Self::Grid2x2),
            _ => None,
        }
    }

    pub fn viewport_count(self) -> usize {
        match self {
            Self::Single => 1,
            Self::SideBySide | Self::Stacked => 2,
            Self::Grid2x2 => 4,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Single => "1×1",
            Self::SideBySide => "1×2",
            Self::Stacked => "2×1",
            Self::Grid2x2 => "2×2",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum LutKind {
    #[default]
    Grayscale,
    HotIron,
    Pet,
    Rainbow,
    CoolBlue,
    BoneWarm,
}

impl LutKind {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "gray" | "grayscale" | "grey" | "default" => Some(Self::Grayscale),
            "hot" | "hot_iron" | "hot-iron" => Some(Self::HotIron),
            "pet" | "suv" => Some(Self::Pet),
            "rainbow" | "jet" | "spectrum" => Some(Self::Rainbow),
            "cool" | "cool_blue" | "cool-blue" => Some(Self::CoolBlue),
            "bone" | "bone_warm" | "bone-warm" => Some(Self::BoneWarm),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Grayscale => "灰度",
            Self::HotIron => "热铁",
            Self::Pet => "PET",
            Self::Rainbow => "彩虹",
            Self::CoolBlue => "冷蓝",
            Self::BoneWarm => "暖骨",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct WindowPresetSpec {
    pub id: &'static str,
    pub label: &'static str,
    pub center: f64,
    pub width: f64,
}

pub const WINDOW_PRESETS: &[WindowPresetSpec] = &[
    WindowPresetSpec { id: "lung", label: "肺窗", center: -600.0, width: 1500.0 },
    WindowPresetSpec { id: "mediastinum", label: "纵隔窗", center: 50.0, width: 350.0 },
    WindowPresetSpec { id: "bone", label: "骨窗", center: 300.0, width: 2000.0 },
    WindowPresetSpec { id: "brain", label: "脑窗", center: 40.0, width: 80.0 },
    WindowPresetSpec { id: "abdomen", label: "腹窗", center: 40.0, width: 400.0 },
    WindowPresetSpec { id: "soft_tissue", label: "软组织", center: 50.0, width: 400.0 },
    WindowPresetSpec { id: "vessel", label: "血管 CTA", center: 150.0, width: 700.0 },
];

pub fn lookup_window_preset(name: &str) -> Option<WindowPresetSpec> {
    let key = name.trim().to_ascii_lowercase();
    WINDOW_PRESETS.iter().copied().find(|p| {
        p.id == key
            || p.label == name.trim()
            || (key == "soft" && p.id == "soft_tissue")
            || (key == "cta" && p.id == "vessel")
            || (key == "chest" && p.id == "mediastinum")
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DicomTagEntry {
    pub tag: String,
    pub keyword: String,
    pub vr: String,
    pub value: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SeriesSummary {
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
pub struct StudySummary {
    pub study_uid: String,
    pub patient_name: String,
    pub patient_id: String,
    pub patient_sex: String,
    pub patient_birth_date: String,
    pub study_date: String,
    pub study_description: String,
    pub institution: String,
    pub series: Vec<SeriesSummary>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnnotationKind {
    Ruler,
    Recist,
    Angle,
    Cobb,
    RoiEllipse,
    RoiRect,
    RoiPolygon,
    Arrow,
    Text,
    Probe,
    Freehand,
    FreehandLoop,
}

impl AnnotationKind {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "ruler" | "length" | "line" => Some(Self::Ruler),
            "recist" | "bidirectional" => Some(Self::Recist),
            "angle" => Some(Self::Angle),
            "cobb" | "cobb_angle" => Some(Self::Cobb),
            "roi_ellipse" | "ellipse" | "circle" => Some(Self::RoiEllipse),
            "roi_rect" | "rect" | "rectangle" => Some(Self::RoiRect),
            "roi_polygon" | "polygon" => Some(Self::RoiPolygon),
            "arrow" => Some(Self::Arrow),
            "text" | "note" | "callout" => Some(Self::Text),
            "probe" | "point" => Some(Self::Probe),
            "freehand" | "pen" | "brush" | "draw" | "line_draw" => Some(Self::Freehand),
            "freehand_loop" | "circle_mark" | "lasso" | "loop" => Some(Self::FreehandLoop),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoiStats {
    pub pixel_count: usize,
    pub area_mm2: f64,
    pub mean_hu: f64,
    pub min_hu: f64,
    pub max_hu: f64,
    pub std_hu: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Annotation {
    pub id: String,
    pub series_id: String,
    pub slice_index: usize,
    #[serde(default)]
    pub view_mode: ViewMode,
    #[serde(default)]
    pub normalized: bool,
    pub kind: AnnotationKind,
    pub label: String,
    pub points: Vec<[f64; 2]>,
    pub color: String,
    pub length_mm: Option<f64>,
    pub secondary_length_mm: Option<f64>,
    pub angle_deg: Option<f64>,
    pub roi_stats: Option<RoiStats>,
    pub hu_value: Option<f64>,
    pub created_by: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProbeResult {
    pub series_id: String,
    pub slice_index: usize,
    pub x: u32,
    pub y: u32,
    pub hu: f64,
    pub raw_value: f64,
    pub physical_mm: [f64; 3],
    pub unit: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ViewMode {
    #[default]
    Axial,
    Coronal,
    Sagittal,
    Volume3d,
}

impl ViewMode {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "axial" | "ax" | "2d" | "transverse" => Some(Self::Axial),
            "coronal" | "cor" => Some(Self::Coronal),
            "sagittal" | "sag" => Some(Self::Sagittal),
            "volume3d" | "3d" | "vr" | "volume" | "cinematic" => Some(Self::Volume3d),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Axial => "轴位 Axial",
            Self::Coronal => "冠位 Coronal",
            Self::Sagittal => "矢位 Sagittal",
            Self::Volume3d => "3D 容积",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SlabMode {
    #[default]
    Off,
    Mip,
    MinIp,
    Average,
}

impl SlabMode {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "off" | "none" | "thin" => Some(Self::Off),
            "mip" | "max" => Some(Self::Mip),
            "minip" | "min" => Some(Self::MinIp),
            "average" | "avg" | "mean" => Some(Self::Average),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "薄层",
            Self::Mip => "MIP",
            Self::MinIp => "MinIP",
            Self::Average => "AVG",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Volume3dPreset {
    #[default]
    Bone,
    Thorax,
    Vessels,
    Airways,
    SoftTissue,
    Skin,
}

impl Volume3dPreset {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "bone" | "skeleton" | "ribs" => Some(Self::Bone),
            "thorax" | "lung" | "chest" => Some(Self::Thorax),
            "vessels" | "cta" | "angio" => Some(Self::Vessels),
            "airways" | "trachea" | "bronchi" => Some(Self::Airways),
            "soft_tissue" | "soft" | "muscle" => Some(Self::SoftTissue),
            "skin" | "surface" | "body" => Some(Self::Skin),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Bone => "骨骼 3D",
            Self::Thorax => "胸廓肺透视",
            Self::Vessels => "血管 CTA",
            Self::Airways => "气道气管树",
            Self::SoftTissue => "软组织",
            Self::Skin => "体表皮肤",
        }
    }
}

fn default_one() -> f64 {
    1.0
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ViewportState {
    pub index: usize,
    pub series_id: Option<String>,
    pub view_mode: ViewMode,
    pub slab_mode: SlabMode,
    pub slab_thickness_mm: f64,
    pub vr_preset: Volume3dPreset,
    pub vr_yaw_deg: f64,
    pub vr_pitch_deg: f64,
    pub vr_clip: f64,
    pub vr_clip_axis: String,
    pub show_crosshair: bool,
    pub slice_index: usize,
    pub slice_count: usize,
    pub window_center: f64,
    pub window_width: f64,
    pub window_preset: String,
    pub lut: LutKind,
    pub invert: bool,
    #[serde(default = "default_one")]
    pub contrast: f64,
    #[serde(default = "default_one")]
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

impl ViewportState {
    pub fn empty(index: usize) -> Self {
        Self {
            index,
            series_id: None,
            view_mode: ViewMode::Axial,
            slab_mode: SlabMode::Off,
            slab_thickness_mm: 10.0,
            vr_preset: Volume3dPreset::Bone,
            vr_yaw_deg: 25.0,
            vr_pitch_deg: -12.0,
            vr_clip: 0.0,
            vr_clip_axis: "y".into(),
            show_crosshair: false,
            slice_index: 0,
            slice_count: 0,
            window_center: 40.0,
            window_width: 400.0,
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
            current_slice_z_mm: None,
            rows: 0,
            cols: 0,
            pixel_spacing: [1.0, 1.0],
            modality: String::new(),
            series_description: String::new(),
            patient_display: String::new(),
            study_date: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkspaceSnapshot {
    pub revision: u64,
    pub loaded_root: Option<String>,
    pub studies: Vec<StudySummary>,
    pub layout: LayoutMode,
    pub active_viewport: usize,
    pub sync_scroll: bool,
    pub mask_identity: bool,
    pub crosshair_norm: [f64; 3],
    pub viewports: Vec<ViewportState>,
    pub annotations: Vec<Annotation>,
    pub last_probe: Option<ProbeResult>,
    pub can_undo: bool,
    pub can_redo: bool,
    pub disclaimer: String,
}
