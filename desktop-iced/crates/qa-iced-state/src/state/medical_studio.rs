//! State and messages for the native Medical Workbench (医学工作台).

use std::collections::HashMap;
use qa_iced_kernel::{MedicalSnapshot, MedicalTagEntry};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MedicalToolMode {
    #[default]
    Probe,
    Crosshair,
    WindowLevel,
    Freehand,
    FreehandCircle,
    Ruler,
    Recist,
    Angle,
    RoiEllipse,
    RoiRect,
    Arrow,
}

impl MedicalToolMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Probe => "HU 探针",
            Self::Crosshair => "十字定位",
            Self::WindowLevel => "调窗",
            Self::Freehand => "手绘划线",
            Self::FreehandCircle => "圈选病灶",
            Self::Ruler => "测距",
            Self::Recist => "RECIST",
            Self::Angle => "角度",
            Self::RoiEllipse => "椭圆 ROI",
            Self::RoiRect => "矩形 ROI",
            Self::Arrow => "箭头",
        }
    }

    pub fn required_points(self) -> usize {
        match self {
            Self::Probe | Self::Crosshair => 1,
            Self::WindowLevel | Self::Freehand | Self::FreehandCircle => 0,
            Self::Ruler | Self::RoiEllipse | Self::RoiRect | Self::Arrow => 2,
            Self::Angle => 3,
            Self::Recist => 4,
        }
    }

    pub fn api_kind(self) -> Option<&'static str> {
        match self {
            Self::Probe => Some("probe"),
            Self::Crosshair | Self::WindowLevel => None,
            Self::Freehand => Some("freehand"),
            Self::FreehandCircle => Some("freehand_loop"),
            Self::Ruler => Some("ruler"),
            Self::Recist => Some("recist"),
            Self::Angle => Some("angle"),
            Self::RoiEllipse => Some("roi_ellipse"),
            Self::RoiRect => Some("roi_rect"),
            Self::Arrow => Some("arrow"),
        }
    }
}

#[derive(Debug, Clone)]
pub enum MedicalInteractiveOp {
    StepSlice { viewport: usize, delta: i32 },
    DragWindow { viewport: usize, delta_width: f64, delta_center: f64 },
    DragPan { viewport: usize, delta_pan_x: f64, delta_pan_y: f64 },
    Orbit3d { viewport: usize, delta_yaw: f64, delta_pitch: f64 },
}

#[derive(Debug, Clone)]
pub struct MedicalStudioState {
    pub snapshot: Option<MedicalSnapshot>,
    pub viewport_images: [Option<iced::widget::image::Handle>; 4],
    pub viewport_revs: [u64; 4],
    pub series_thumbs: HashMap<String, iced::widget::image::Handle>,
    pub active_tool: MedicalToolMode,
    pub markup_color: String,
    pub pending_viewport: Option<usize>,
    pub pending_points: Vec<[f64; 2]>,
    pub path_input: String,
    pub show_tags_drawer: bool,
    pub tag_filter: String,
    pub tags: Vec<MedicalTagEntry>,
    pub export_alias: String,
    pub cine_playing: bool,
    pub loading: bool,
    pub interactive_in_flight: bool,
    pub pending_interactive: Option<MedicalInteractiveOp>,
    pub pending_hq_viewport: Option<usize>,
    pub error: Option<String>,
    pub status: Option<String>,
    pub action_seq: u64,
    pub action_polling: bool,
}

impl Default for MedicalStudioState {
    fn default() -> Self {
        Self {
            snapshot: None,
            viewport_images: [None, None, None, None],
            viewport_revs: [0; 4],
            series_thumbs: HashMap::new(),
            active_tool: MedicalToolMode::Probe,
            markup_color: "#f43f5e".to_string(),
            pending_viewport: None,
            pending_points: Vec::new(),
            path_input: String::new(),
            show_tags_drawer: false,
            tag_filter: String::new(),
            tags: Vec::new(),
            export_alias: "ANON-CASE".to_string(),
            cine_playing: false,
            loading: false,
            interactive_in_flight: false,
            pending_interactive: None,
            pending_hq_viewport: None,
            error: None,
            status: None,
            action_seq: 0,
            action_polling: false,
        }
    }
}

#[derive(Debug, Clone)]
pub enum MedicalMessage {
    Enter(Option<String>),
    Exit,
    RefreshState,
    StateLoaded(Result<MedicalSnapshot, String>),
    ActionLoaded(Result<MedicalSnapshot, String>),
    ClearError,
    ViewportImageLoaded(usize, u64, Result<Vec<u8>, String>),
    ViewportRgbaLoaded(usize, u64, Result<(u32, u32, Vec<u8>), String>),
    InteractiveFrameDone {
        result: Result<(MedicalSnapshot, Vec<(usize, u32, u32, u64, Vec<u8>)>), String>,
        draft: bool,
    },
    InteractiveDragEnded(usize),
    SeriesThumbLoaded(String, Result<Vec<u8>, String>),
    LoadDemo,
    PathInputChanged(String),
    OpenPath,
    PickFolder,
    PickFile,
    PickFolderAppend,
    PickFileAppend,
    PickedPath(Option<String>),
    PickedPathWithMode { path: Option<String>, append: bool },
    CloseStudy(String),
    SetLayout(String),
    SelectViewport(usize),
    LoadSeries { viewport: usize, series_id: String },
    GotoSlice { viewport: usize, slice: usize },
    StepSlice { viewport: usize, delta: i32 },
    SetWindowPreset { preset: String, apply_all: bool },
    AdjustWindow { delta_center: f64, delta_width: f64 },
    SetLut(String),
    TransformAction(serde_json::Value),
    QuadMpr3d,
    SetViewMode { viewport: usize, mode: String },
    ToggleCrosshair,
    SetSlab { mode: String, thickness_mm: Option<f64> },
    Set3dAction(serde_json::Value),
    ViewportOrbit3d { viewport: usize, delta_yaw: f64, delta_pitch: f64 },
    ToggleSyncScroll,
    ToggleMaskIdentity,
    ToggleOverlay,
    ToggleAnnotations,
    ToggleCine,
    CineTick,
    SetTool(MedicalToolMode),
    SetMarkupColor(String),
    ViewportClick { viewport: usize, norm_x: f64, norm_y: f64 },
    ViewportDragWindow { viewport: usize, delta_width: f64, delta_center: f64 },
    ViewportDragPan { viewport: usize, delta_pan_x: f64, delta_pan_y: f64 },
    ViewportCommitFreehand { viewport: usize, points: Vec<[f64; 2]>, closed: bool },
    SendToDesignStudio,
    DesignHandoffReady(Result<(String, Vec<u8>), String>),
    RemoveAnnotation(String),
    ClearAnnotations,
    Undo,
    Redo,
    ToggleTagsDrawer,
    TagFilterChanged(String),
    TagsLoaded(Result<Vec<MedicalTagEntry>, String>),
    ExportAliasChanged(String),
    AnonymizeExport(String),
    ExportFinished(Result<String, String>),
    ActionPoll(Result<serde_json::Value, String>),
}
