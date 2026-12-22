//! Embedded Vector + UI + Tiled-Raster Design Studio state (`.svg` / `.qdesign`).
//! Borrows Krita's layer-tree & tiled-bitmap model + Illustrator's Bezier SVG tools.

mod reveal;
pub use reveal::DesignRevealAnim;

use iced::widget::{image, text_editor};
use rust_design::{
    ArtboardPreset, BezierPoint, BlendMode, BrushPresetId, BrushSettings, DesignDocument,
    DesignNode, DesignTemplate, NodeKind, Paint, Rgba8, StrokeStyle, TextAlign, TiledBitmap,
    export_svg, smooth_freehand_to_bezier,
};
use std::cell::Cell;
use std::collections::HashMap;

pub const DESIGN_MAX_HISTORY: usize = 32;
/// Maximum deduplicated pixel memory retained across `undo_stack` (160 MB).
/// Untouched 64x64 tiles are shared via `Arc` (Copy-on-Write) so normal painting keeps
/// dozens of undo steps well within budget, while heavy full-canvas repaints never bloat RAM.
pub const DESIGN_MAX_UNDO_BYTES: usize = 160 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DesignTool {
    #[default]
    Select,
    DirectSelect,
    Crop,
    MagicWand,
    Pen,
    Pencil,
    Rect,
    Ellipse,
    Line,
    Text,
    Brush,
    LassoFill,
    Eraser,
    Hand,
}

impl DesignTool {
    pub const ALL: [Self; 14] = [
        Self::Select,
        Self::DirectSelect,
        Self::Crop,
        Self::MagicWand,
        Self::Pen,
        Self::Pencil,
        Self::Rect,
        Self::Ellipse,
        Self::Line,
        Self::Text,
        Self::Brush,
        Self::LassoFill,
        Self::Eraser,
        Self::Hand,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Select => "选择",
            Self::DirectSelect => "锚点",
            Self::Crop => "裁剪",
            Self::MagicWand => "魔棒",
            Self::Pen => "钢笔",
            Self::Pencil => "铅笔",
            Self::Rect => "矩形",
            Self::Ellipse => "椭圆",
            Self::Line => "直线",
            Self::Text => "文字",
            Self::Brush => "画笔",
            Self::LassoFill => "套索铺调",
            Self::Eraser => "橡皮",
            Self::Hand => "抓手",
        }
    }

    pub fn shortcut(self) -> &'static str {
        match self {
            Self::Select => "V",
            Self::DirectSelect => "A",
            Self::Crop => "C",
            Self::MagicWand => "K",
            Self::Pen => "P",
            Self::Pencil => "N",
            Self::Rect => "R",
            Self::Ellipse => "O",
            Self::Line => "L",
            Self::Text => "T",
            Self::Brush => "B",
            Self::LassoFill => "W",
            Self::Eraser => "E",
            Self::Hand => "H",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DesignLeftTab {
    #[default]
    Layers,
    Files,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DesignWorkspaceMode {
    #[default]
    Design,
    Inspect,
    Preview,
}

impl DesignWorkspaceMode {
    pub const ALL: [Self; 3] = [Self::Design, Self::Inspect, Self::Preview];

    pub fn label(self) -> &'static str {
        match self {
            Self::Design => "设计",
            Self::Inspect => "标注",
            Self::Preview => "演示",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HandoffCodeLang {
    #[default]
    Css,
    Tailwind,
    Iced,
}

impl HandoffCodeLang {
    pub const ALL: [Self; 3] = [Self::Css, Self::Tailwind, Self::Iced];

    pub fn label(self) -> &'static str {
        match self {
            Self::Css => "CSS",
            Self::Tailwind => "Tailwind",
            Self::Iced => "Rust Iced",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DesignInspectorTab {
    #[default]
    Properties,
    Handoff,
    Brushes,
    RegionFill,
    SvgSource,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RegionFillStyleKind {
    #[default]
    CharcoalHatch,
    CharcoalTone,
    WatercolorWash,
    ImpastoBlock,
    GlowBloom,
    SoftErase,
}

impl RegionFillStyleKind {
    pub const ALL: [Self; 6] = [
        Self::CharcoalHatch,
        Self::CharcoalTone,
        Self::WatercolorWash,
        Self::ImpastoBlock,
        Self::GlowBloom,
        Self::SoftErase,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::CharcoalHatch => "炭笔排线",
            Self::CharcoalTone => "柔炭粉",
            Self::WatercolorWash => "湿边水彩",
            Self::ImpastoBlock => "厚涂色块",
            Self::GlowBloom => "自发光",
            Self::SoftErase => "柔橡皮",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RegionFillShadingKind {
    #[default]
    SphereForm,
    Linear,
    Radial,
    Flat,
}

impl RegionFillShadingKind {
    pub const ALL: [Self; 4] = [Self::SphereForm, Self::Linear, Self::Radial, Self::Flat];

    pub fn label(self) -> &'static str {
        match self {
            Self::SphereForm => "3D五大调",
            Self::Linear => "线性渐变",
            Self::Radial => "径向渐变",
            Self::Flat => "纯色平铺",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RegionLightPreset {
    #[default]
    TopLeft,
    TopRight,
    TopCenter,
    LeftSide,
}

impl RegionLightPreset {
    pub const ALL: [Self; 4] = [
        Self::TopLeft,
        Self::TopRight,
        Self::TopCenter,
        Self::LeftSide,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::TopLeft => "左上45°",
            Self::TopRight => "右上45°",
            Self::TopCenter => "顶光",
            Self::LeftSide => "左侧光",
        }
    }

    pub fn light_dir(self) -> [f32; 3] {
        match self {
            Self::TopLeft => [-0.62, -0.58, 0.53],
            Self::TopRight => [0.62, -0.58, 0.53],
            Self::TopCenter => [0.0, -0.82, 0.57],
            Self::LeftSide => [-0.88, -0.18, 0.44],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegionFillTarget {
    SelectedShape,
    FullCanvas,
    DemoSphere,
}

#[derive(Debug, Clone, Copy)]
pub struct RegionFillConfig {
    pub style: RegionFillStyleKind,
    pub shading: RegionFillShadingKind,
    pub light: RegionLightPreset,
    pub color: Rgba8,
    pub opacity: f32,
    pub hatch_angle_deg: f32,
    pub spacing: f32,
    pub feather_px: f32,
    pub reflected_strength: f32,
    pub grain: f32,
    pub alpha_lock: bool,
}

impl Default for RegionFillConfig {
    fn default() -> Self {
        Self {
            style: RegionFillStyleKind::CharcoalHatch,
            shading: RegionFillShadingKind::SphereForm,
            light: RegionLightPreset::TopLeft,
            color: Rgba8::rgb(0x26, 0x24, 0x21),
            opacity: 0.85,
            hatch_angle_deg: -45.0,
            spacing: 4.0,
            feather_px: 0.0,
            reflected_strength: 0.40,
            grain: 0.48,
            alpha_lock: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DesignAlign {
    Left,
    CenterH,
    Right,
    Top,
    CenterV,
    Bottom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PenMode {
    /// 形状：创建可无限缩放的矢量形状图层
    #[default]
    Shape,
    /// 路径：创建无像素的工作路径，用于高精度抠图、转选区、描边与填充
    Path,
    /// 像素：直接栅格化绘制到当前位图图层
    Pixels,
}

impl PenMode {
    pub const ALL: [Self; 3] = [Self::Shape, Self::Path, Self::Pixels];

    pub fn label(self) -> &'static str {
        match self {
            Self::Shape => "形状",
            Self::Path => "路径",
            Self::Pixels => "像素",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BezierHandleKind {
    Anchor,
    In,
    Out,
}

#[derive(Debug, Clone)]
pub struct DesignFileEntry {
    pub path: String,
    pub rel_path: String,
    pub name: String,
    pub ext: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhotoAdjField {
    Exposure,
    Contrast,
    Highlights,
    Shadows,
    Temperature,
    Saturation,
    Clarity,
    Sharpen,
    Vignette,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DesignFocusTarget {
    Point([f32; 2]),
    Rect([f32; 4]),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DesignColorPickerTarget {
    Foreground,
    Secondary,
}

#[derive(Debug, Clone)]
pub enum DesignPosterMsg {
    // Non-destructive Layer Mask (`图层黑白蒙版`)
    AddLayerMask,
    ToggleEditLayerMask,
    InvertLayerMask,
    RemoveLayerMask,
    SwapMaskBlackWhite,
    // Magic Wand & Selection Mask (`魔棒选区`)
    MagicWandAt([f32; 2]),
    SetWandTolerance(u8),
    ToggleWandContiguous,
    FeatherSelection(f32),
    InvertSelection,
    FillSelection,
    ClearSelectionPixels,
    SelectionToLayerMask,
    ClearSelection,
    // Non-destructive Canvas Value Proof View (`原彩 / 黑白 / 二分 / 四阶`) & Lasso Selection Mode
    SetValueCheckMode(rust_design::ValueCheckMode),
    CycleValueCheckMode,
    SetLassoSelectionMode(bool),
    // Layer & Document Cinema Grading (`亮度/对比度/渐变映射`)
    SetLayerBrightness(f32),
    SetLayerContrast(f32),
    SetLayerGradientMap(rust_design::GradientMapPreset),
    SetLayerGradientMapStrength(f32),
    SetDocGradientMap(rust_design::GradientMapPreset),
    SetDocGradientMapStrength(f32),
    SetDocBrightness(f32),
    SetDocContrast(f32),
    SetDocPaperGrain(f32),
    ResetDocPostGrade,
    // Commercial Poster Typography (`海报字体/字距/行距/竖排/描边/外发光`)
    SetTextFontStyle(rust_design::PosterFontStyle),
    SetTextLetterSpacing(f32),
    SetTextLineHeight(f32),
    ToggleTextVertical,
    SetTextOutlineColor(Option<Rgba8>),
    SetTextOutlineWidth(f32),
    SetTextGlowColor(Option<Rgba8>),
    SetTextGlowRadius(f32),
    // Bottom-left PS/Krita-style Foreground & Secondary/Stroke color popover
    ToggleColorPopover(DesignColorPickerTarget),
    CloseColorPopover,
    ResetDefaultColors,
    SetPopoverHsv { h: f32, s: f32, v: f32 },
    SetPopoverColor(Rgba8),
}

#[derive(Debug, Clone)]
pub enum DesignMessage {
    Enter(Option<String>),
    Exit,
    RefreshFiles,
    FilesScanned(Vec<DesignFileEntry>),
    FilterChanged(String),
    SetLeftTab(DesignLeftTab),
    ToggleLeftPanel,
    ToggleInspector,
    SetInspectorTab(DesignInspectorTab),

    // Document lifecycle
    OpenFile(String),
    Loaded(Result<(String, DesignDocument), String>),
    LoadTemplate(DesignTemplate),
    NewFilePathChanged(String),
    CreateNewFile,
    Save,
    Saved(Result<String, String>),
    ExportPng(f32),
    ExportSvgDownload,
    ApplySvgSource,
    SvgSourceChanged(String),
    CopySvgSource,
    SourceEditorAction(text_editor::Action),
    OpenSourceInMainEditor,

    // Viewport & Tool
    SelectTool(DesignTool),
    ZoomIn,
    ZoomOut,
    ZoomReset,
    PanDelta(f32, f32),
    SetArtboardPreset(ArtboardPreset),
    ArtboardBgHexChanged(String),
    ApplyArtboardBg(Rgba8),

    // Layer operations & multi-selection
    SelectNode(Option<String>),
    ToggleSelectNode(String),
    SetMultiSelection(Vec<String>),
    SelectAllLayers,
    AddRect,
    AddEllipse,
    AddText,
    AddRasterLayer,
    DuplicateSelected,
    DeleteSelected,
    CopySelected,
    PasteClipboard,
    MoveLayerUp(String),
    MoveLayerDown(String),
    BringToFront,
    SendToBack,
    BringForward,
    SendBackward,
    ToggleVisible(String),
    ToggleLocked(String),
    ToggleClippingMask(String),
    RenameSelected(String),

    // Canvas interactions (artboard coordinates)
    CreateShapeFromDrag {
        tool: DesignTool,
        start: [f32; 2],
        end: [f32; 2],
    },
    MoveNode {
        id: String,
        dx: f32,
        dy: f32,
        commit_undo: bool,
    },
    MoveSelectedNodes {
        dx: f32,
        dy: f32,
        commit_undo: bool,
    },
    AltCloneSelectedAndMove {
        dx: f32,
        dy: f32,
    },
    ResizeNode {
        id: String,
        bounds: [f32; 4],
        commit_undo: bool,
    },
    ResizeSelectedGroup {
        orig_union: [f32; 4],
        new_union: [f32; 4],
        snapshots: Vec<(String, [f32; 4])>,
        commit_undo: bool,
    },
    NudgeSelected {
        dx: f32,
        dy: f32,
    },
    FlipSelectedHorizontal,
    FlipSelectedVertical,
    DistributeSelected {
        horizontal: bool,
    },
    StartLayerCrop,
    UpdateCropDraft([f32; 4]),
    ApplyCropDraft,
    CancelCropDraft,
    ClearLayerCrop(String),
    ToggleLockAspectRatio,
    UpdateBezierPoint {
        id: String,
        index: usize,
        handle: BezierHandleKind,
        pos: [f32; 2],
        break_tangent: bool,
        commit_undo: bool,
    },
    PenAddPoint {
        anchor: [f32; 2],
        handle_in: Option<[f32; 2]>,
        handle_out: Option<[f32; 2]>,
    },
    PenCutLastHandleOut,
    InsertBezierPoint {
        id: String,
        seg_index: usize,
        t: f32,
    },
    DeleteBezierPoint {
        id: String,
        index: usize,
    },
    SelectBezierAnchor(Option<(String, usize)>),
    BendBezierSegment {
        id: String,
        seg_index: usize,
        t: f32,
        delta: [f32; 2],
        commit_undo: bool,
    },
    PenFinish {
        closed: bool,
    },
    PenCancel,
    SetPenMode(PenMode),
    TogglePenRubberBand,
    TogglePenAutoAddDelete,
    PenUpdateDraftPoint {
        is_work_path: bool,
        index: usize,
        handle: BezierHandleKind,
        pos: [f32; 2],
        break_tangent: bool,
        commit_undo: bool,
    },
    PenPathToSelection,
    SelectionCopyToNewLayer,
    PenStrokeWorkPath,
    PenFillWorkPath,
    PenWorkPathToShape,
    ClearWorkPath,
    CommitPencilStroke(Vec<[f32; 2]>),
    CommitRasterStroke {
        points: Vec<[f32; 2]>,
        erase: bool,
    },
    CommitLassoFill(Vec<[f32; 2]>),
    PickColorAt([f32; 2]),
    ConvertSelectedToPath,
    SubtractTopShape,
    ToggleBezierAnchorSmooth {
        id: String,
        index: usize,
    },

    // Property inspector
    SetFillColor(Rgba8),
    SetFillNone,
    ToggleLinearGradient,
    FillHexChanged(String),
    ApplyFillHex,
    SetStrokeColor(Rgba8),
    SetStrokeNone,
    StrokeHexChanged(String),
    ApplyStrokeHex,
    AdjustStrokeWidth(f32),
    ToggleStrokeDashed,
    AdjustCornerRadius(f32),
    AdjustOpacity(f32),
    SetBlendMode(BlendMode),
    SetTextContent(String),
    AdjustFontSize(f32),
    ToggleTextBold,
    SetTextAlign(TextAlign),
    AlignSelected(DesignAlign),

    // Brush settings & Krita/Photoshop brush library
    SelectBrushPreset(BrushPresetId),
    LoadBrushLibrary,
    BrushLibraryLoaded(Vec<rust_design::ImportedBrush>),
    ImportBrushPack,
    BrushPackImported(Result<(usize, Vec<rust_design::ImportedBrush>), String>),
    SelectImportedBrush(String),
    SetBrushColor(Rgba8),
    SetBrushRadius(f32),
    SetBrushHardness(f32),
    SetBrushOpacity(f32),
    SetBrushSpacing(f32),
    SetBrushRoundness(f32),
    SetBrushAngle(f32),
    SetBrushTurn(f32),
    SetBrushFlow(rust_design::FlowProfile),
    SetBrushGrain(f32),
    SetBrushScatter(f32),
    SetBrushWetMix(f32),
    SelectWatercolorStyle(rust_design::WatercolorStyle),
    SetWatercolorTexture(rust_design::WatercolorTexture),
    SetBrushWaterLoad(f32),
    SetBrushPigmentDepletion(f32),
    SetBrushHueJitter(f32),
    SetBrushDryEdge(f32),
    SetBrushStabilizer(f32),
    SetLayerBlur(f32),
    SetLayerBloom(f32),
    SetLayerMotionBlur(f32),
    SetLayerChromaticAberration(f32),
    ResetLayerFilters,
    Poster(DesignPosterMsg),
    ToggleBrushTaper,
    ToggleMirrorView,
    PickReferenceImage,
    ReferenceImageLoaded(Result<(String, u32, u32, Vec<u8>, Vec<u8>), String>),
    ToggleReferencePanel,
    ToggleReferenceGrayscale,
    ToggleReferenceGrid,
    SetReferenceOpacity(f32),
    AdjustReferenceWidth(f32),
    ClearReferenceImage,
    SetRegionFillStyle(RegionFillStyleKind),
    SetRegionFillShading(RegionFillShadingKind),
    SetRegionFillLight(RegionLightPreset),
    SetRegionFillColor(Rgba8),
    SetRegionFillOpacity(f32),
    SetRegionFillAngle(f32),
    SetRegionFillSpacing(f32),
    SetRegionFillFeather(f32),
    SetRegionFillReflected(f32),
    ToggleRegionFillAlphaLock,
    ApplyRegionFill(RegionFillTarget),
    AdjustBrushRadius(f32),
    AdjustBrushHardness(f32),

    // Direct slider & HSV color wheel controls
    SetHsv { h: f32, s: f32, v: f32 },
    SwapFillStroke,
    SetOpacity(f32),
    SetStrokeWidth(f32),
    SetCornerRadius(f32),
    ToggleRulers,
    ToggleGrid,
    ToggleSnap,

    // Pure-Rust PS Photo Editing UI
    PickPhotoFile,
    PhotoFilesPicked(Vec<String>),
    CropAspect(&'static str),
    ExtractSubjectLayer,
    ApplyColorGradePreset(&'static str),
    ApplyFrequencySeparation { radius: u32, strength: f32 },
    ApplyKeystoneStep { vertical: f32, horizontal: f32 },
    SetPhotoAdjustment(PhotoAdjField, f32),
    ResetPhotoAdjustments,

    // History, smooth block dissolve & Dynamic Art Textbook step scrubber
    Undo,
    Redo,
    DismissNotice,
    ReplayDrawing,
    RevealTick,
    SkipReveal,
    SelectTextbookStep(Option<usize>),
    ToggleStructureLayer,

    // Interactive AI Drawing Coach (demo / ghost trace / red-pen critique / homework submit)
    CoachToggleDemo,
    CoachToggleGhost,
    CoachToggleCritique,
    CoachSubmitHomework,
    CoachStartQuickLesson,
    CoachDismiss,
    CoachSynced {
        path: String,
        doc: DesignDocument,
        action: String,
        step_title: String,
        instruction: String,
        demo_layer_name: String,
        practice_layer_name: String,
        critique_layer_name: String,
        recommended_tool: Option<DesignTool>,
        recommended_preset: Option<BrushPresetId>,
        recommended_color: Option<Rgba8>,
        recommended_radius: Option<f32>,
    },

    // Live AI studio-actions bridge
    ActionPoll(Result<serde_json::Value, String>),
    AiSyncedReload {
        path: String,
        doc: DesignDocument,
        layer_id: Option<String>,
        tool: Option<DesignTool>,
        zoom: Option<f32>,
        focus_target: Option<DesignFocusTarget>,
        inspector_tab: Option<DesignInspectorTab>,
        show_left_panel: Option<bool>,
        show_inspector: Option<bool>,
        source_tool: String,
        message: Option<String>,
    },

    // Lanhu UI Prototyping, Redline Inspection & Click-Through Preview
    SetWorkspaceMode(DesignWorkspaceMode),
    SetHandoffCodeLang(HandoffCodeLang),
    CopyHandoffCode,
    ExportSelectedSlicePng(f32),
    ExportSelectedSliceSvg,
    ExportPrototypeHtml,
    ProtoAddScreen,
    ProtoFocusScreen(String),
    ProtoNavigateTo(String),
    ProtoPreviewBack,
    ProtoToggleLinks,
    ProtoTogglePrdPins,
    ProtoToggleHotspots,
    ProtoBindLink {
        source_layer_id: String,
        target_screen_id: String,
        label: String,
    },
    ProtoRemoveLink(String),
    ProtoPrdTitleChanged(String),
    ProtoPrdBodyChanged(String),
    ProtoAddAnnotation,
    ProtoDeleteAnnotation(String),
    InspectHoverNode(Option<String>),
    SetHandoffUnit(rust_design::HandoffUnit),
    ExportDesignMd,
    ExportDesignTokensCss,
    ExportBatchSlices,
    ExportSemanticScreenCode(rust_design::SemanticCodeTarget),
    ToggleProtoThemeVariant,
    ToggleSelectedShadow,
    ProtoMoveScreen {
        screen_id: String,
        dx: f32,
        dy: f32,
        commit_undo: bool,
    },

    // Design-as-Code: embedded/linked procedural source script inside `.qdesign`
    SetCodeSubTab(bool),
    CopySourceScript,
    ExportSourceScript,
    PickSourceScriptFile,
    SourceScriptPicked(Option<std::path::PathBuf>),
    ToggleTemplateBar,
}

#[derive(Debug, Clone)]
pub struct DesignCoachState {
    pub active: bool,
    pub phase: String,
    pub step_title: String,
    pub instruction: String,
    pub demo_layer_name: String,
    pub practice_layer_name: String,
    pub critique_layer_name: String,
}

impl Default for DesignCoachState {
    fn default() -> Self {
        Self {
            active: false,
            phase: String::new(),
            step_title: String::new(),
            instruction: String::new(),
            demo_layer_name: "AI 示范层".into(),
            practice_layer_name: "学员练习层".into(),
            critique_layer_name: "AI 红笔批注层".into(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct DesignRefImageState {
    pub open: bool,
    pub label: String,
    pub width: u32,
    pub height: u32,
    pub color_handle: Option<image::Handle>,
    pub gray_handle: Option<image::Handle>,
    pub grayscale: bool,
    pub show_grid: bool,
    pub opacity: f32,
    pub panel_width: f32,
}

impl Default for DesignRefImageState {
    fn default() -> Self {
        Self {
            open: false,
            label: String::new(),
            width: 0,
            height: 0,
            color_handle: None,
            gray_handle: None,
            grayscale: false,
            show_grid: true,
            opacity: 0.96,
            panel_width: 220.0,
        }
    }
}

#[derive(Debug, Clone)]
pub struct CachedRasterTexture {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub handle: image::Handle,
}

#[derive(Debug, Clone)]
pub struct PenPathSnapshot {
    pub pen_draft: Vec<BezierPoint>,
    pub work_path: Option<(Vec<BezierPoint>, bool)>,
}

pub struct DesignStudioState {
    pub doc: DesignDocument,
    pub current_path: Option<String>,
    pub dirty: bool,
    pub loading: bool,
    pub saving: bool,
    pub error: Option<String>,
    pub notice: Option<String>,

    // Navigation & files
    pub files: Vec<DesignFileEntry>,
    pub filter: String,
    pub new_file_path: String,
    pub left_tab: DesignLeftTab,
    pub show_left_panel: bool,
    pub show_inspector: bool,
    pub inspector_tab: DesignInspectorTab,

    // Interactive editor state
    pub tool: DesignTool,
    pub selected_id: Option<String>,
    pub selected_ids: Vec<String>,
    pub selected_anchor: Option<(String, usize)>,
    pub clipboard: Vec<DesignNode>,
    pub crop_rect_draft: Option<[f32; 4]>,
    pub lock_aspect_ratio: bool,
    pub zoom: f32,
    pub pan: [f32; 2],
    /// Optional artboard-space point `[x, y]` pinned to viewport center by `design__focus_view`.
    pub focus_doc_center: Option<[f32; 2]>,
    pub pen_draft: Vec<BezierPoint>,
    pub pen_mode: PenMode,
    pub pen_rubber_band: bool,
    pub pen_auto_add_delete: bool,
    /// Non-pixel working path (`路径` mode): `(points, closed)` used for high-precision cutouts,
    /// `Ctrl+Enter` path-to-selection, stroke/fill path, or conversion to a vector shape layer.
    pub work_path: Option<(Vec<BezierPoint>, bool)>,
    /// Fine-grained Photoshop-style undo/redo history for active pen drafts and working paths
    /// so `Ctrl+Z` / `Ctrl+Alt+Z` rolls back a single anchor/handle edit instead of deleting the whole path.
    pub pen_undo_stack: Vec<PenPathSnapshot>,
    pub pen_redo_stack: Vec<PenPathSnapshot>,
    pub brush: BrushSettings,
    pub brush_color: Rgba8,
    pub brush_radius: f32,
    pub brush_hardness: f32,
    pub brush_stabilizer: f32,
    pub last_brush_doc_pt: Option<[f32; 2]>,
    pub mirror_view: bool,
    pub ref_image: DesignRefImageState,
    pub hsv: [f32; 3],
    pub secondary_hsv: [f32; 3],
    pub color_popover: Option<DesignColorPickerTarget>,
    pub active_fill: Rgba8,
    pub active_stroke: Rgba8,
    pub active_stroke_width: f32,
    pub show_rulers: bool,
    pub show_grid: bool,
    pub snap_enabled: bool,

    // Property inputs & synced SVG source
    pub fill_hex_input: String,
    pub stroke_hex_input: String,
    pub artboard_bg_input: String,
    pub svg_source_draft: String,

    // Cached textures & history
    pub raster_textures: HashMap<String, CachedRasterTexture>,
    pub mirrored_raster_textures: HashMap<String, CachedRasterTexture>,
    /// True Photoshop-grade composited artboard texture (blend modes, raster alpha clip masks,
    /// non-destructive layer filters & paper grain) rendered on demand via `render_document_pixmap`.
    pub composited_canvas: Option<image::Handle>,
    pub composited_canvas_mirror: Option<image::Handle>,
    /// Optional active Magic Wand / Selection mask (`选区`) & its marching-ants overlay.
    pub active_selection: Option<rust_design::SelectionMask>,
    pub active_selection_overlay: Option<image::Handle>,
    pub wand_tolerance: u8,
    pub wand_contiguous: bool,
    /// When true, `DesignTool::LassoFill` creates a Photoshop-style SelectionMask instead of
    /// filling immediately so the artist can paint/feather/invert strictly inside the lasso.
    pub lasso_selection_mode: bool,
    /// Non-destructive viewport value-study mode (`原彩 / 黑白 / 二分 / 四阶`).
    pub value_check_mode: rust_design::ValueCheckMode,
    /// When true, Brush/Eraser strokes paint onto the selected layer's grayscale `LayerMask`.
    pub editing_layer_mask: bool,
    pub undo_stack: Vec<DesignDocument>,
    pub redo_stack: Vec<DesignDocument>,
    pub canvas_revision: u64,

    // Live AI studio-actions poll cursor, smooth block dissolve, textbook steps & brush library
    pub action_seq: u64,
    pub action_polling: bool,
    pub bound_task_id: Option<String>,
    pub auto_entered_task_key: Option<String>,
    pub last_block_note: Option<String>,
    pub reveal_anim: Option<DesignRevealAnim>,
    pub active_step_index: Option<usize>,
    pub step_textures: Vec<Option<image::Handle>>,
    pub coach: DesignCoachState,
    pub imported_brushes: Vec<rust_design::ImportedBrush>,
    pub active_imported_brush_id: Option<String>,
    pub brushes_loaded: bool,
    pub region_fill: RegionFillConfig,

    // Lanhu UI Prototyping, Redline Inspect & Interactive Preview state
    pub workspace_mode: DesignWorkspaceMode,
    pub handoff_lang: HandoffCodeLang,
    pub handoff_unit: rust_design::HandoffUnit,
    pub proto_dark_variant: bool,
    pub show_proto_links: bool,
    pub show_prd_pins: bool,
    pub show_preview_hotspots: bool,
    pub active_screen_id: Option<String>,
    pub preview_history: Vec<String>,
    pub hovered_inspect_id: Option<String>,
    pub new_prd_title: String,
    pub new_prd_body: String,
    /// Sub-tab inside the Code/SVG inspector: `false` = SVG markup, `true` = attached procedural script.
    pub show_source_script_tab: bool,
    /// Shared native code-editor core buffer (`text_editor::Content`) backing the `源码` tab.
    pub source_editor: text_editor::Content,
    pub source_editor_viewport: Cell<Option<iced::Rectangle>>,
    pub source_editor_lang: String,
    pub source_editor_columns: usize,
    pub source_editor_dirty: bool,
    pub source_editor_folded_rasters: usize,
    /// Toggleable clean template drawer beneath the top studio header (`+ 新建`).
    pub show_template_bar: bool,
}

impl Default for DesignStudioState {
    fn default() -> Self {
        let doc = DesignDocument::from_template(DesignTemplate::BlankSvg512);
        let selected_id = None;
        let selected_ids = Vec::new();
        let bg_hex = doc.artboard.background.to_hex();
        let mut st = Self {
            doc,
            current_path: None,
            dirty: false,
            loading: false,
            saving: false,
            error: None,
            notice: None,
            files: Vec::new(),
            filter: String::new(),
            new_file_path: "artwork.svg".into(),
            left_tab: DesignLeftTab::Layers,
            show_left_panel: true,
            show_inspector: true,
            inspector_tab: DesignInspectorTab::Properties,
            tool: DesignTool::Select,
            selected_id,
            selected_ids,
            selected_anchor: None,
            clipboard: Vec::new(),
            crop_rect_draft: None,
            lock_aspect_ratio: false,
            zoom: 1.0,
            pan: [0.0, 0.0],
            focus_doc_center: None,
            pen_draft: Vec::new(),
            pen_mode: PenMode::Shape,
            pen_rubber_band: true,
            pen_auto_add_delete: true,
            work_path: None,
            pen_undo_stack: Vec::new(),
            pen_redo_stack: Vec::new(),
            brush: BrushPresetId::InkPen.default_settings(),
            brush_color: Rgba8::rgb(0x1F, 0x1F, 0x1F),
            brush_radius: 4.5,
            brush_hardness: 0.92,
            brush_stabilizer: 0.35,
            last_brush_doc_pt: None,
            mirror_view: false,
            ref_image: DesignRefImageState::default(),
            hsv: rgb_to_hsv(Rgba8::rgb(0x1F, 0x1F, 0x1F)),
            secondary_hsv: rgb_to_hsv(Rgba8::WHITE),
            color_popover: None,
            active_fill: Rgba8::rgb(0x1F, 0x1F, 0x1F),
            active_stroke: Rgba8::WHITE,
            active_stroke_width: 2.5,
            show_rulers: true,
            show_grid: false,
            snap_enabled: true,
            fill_hex_input: "#1F1F1F".into(),
            stroke_hex_input: "#FFFFFF".into(),
            artboard_bg_input: bg_hex,
            svg_source_draft: String::new(),
            raster_textures: HashMap::new(),
            mirrored_raster_textures: HashMap::new(),
            composited_canvas: None,
            composited_canvas_mirror: None,
            active_selection: None,
            active_selection_overlay: None,
            wand_tolerance: 28,
            wand_contiguous: true,
            lasso_selection_mode: false,
            value_check_mode: rust_design::ValueCheckMode::Color,
            editing_layer_mask: false,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            canvas_revision: 1,
            action_seq: 0,
            action_polling: false,
            bound_task_id: None,
            auto_entered_task_key: None,
            last_block_note: None,
            reveal_anim: None,
            active_step_index: None,
            step_textures: Vec::new(),
            coach: DesignCoachState::default(),
            imported_brushes: Vec::new(),
            active_imported_brush_id: None,
            brushes_loaded: false,
            region_fill: RegionFillConfig::default(),
            workspace_mode: DesignWorkspaceMode::Design,
            handoff_lang: HandoffCodeLang::Css,
            handoff_unit: rust_design::HandoffUnit::Px,
            proto_dark_variant: false,
            show_proto_links: true,
            show_prd_pins: true,
            show_preview_hotspots: true,
            active_screen_id: None,
            preview_history: Vec::new(),
            hovered_inspect_id: None,
            new_prd_title: String::new(),
            new_prd_body: String::new(),
            show_source_script_tab: false,
            source_editor: text_editor::Content::new(),
            source_editor_viewport: Cell::new(None),
            source_editor_lang: "artwork.svg".into(),
            source_editor_columns: 48,
            source_editor_dirty: true,
            source_editor_folded_rasters: 0,
            show_template_bar: false,
        };
        st.sync_inspector_inputs();
        st.rebuild_raster_textures();
        st
    }
}

impl DesignStudioState {
    fn clone_for_history(doc: &DesignDocument) -> DesignDocument {
        let mut snap = doc.clone();
        // Step bookmark PNGs and attached source scripts belong to the live document timeline,
        // not per-stroke undo diffs; stripping them avoids duplicating megabytes of base64 PNGs.
        snap.steps.clear();
        snap.source_script = None;
        snap
    }

    /// Estimate unique raster/image pixel bytes held exclusively by `undo_stack` (deduplicating
    /// shared `Arc<Vec<u8>>` tile buffers against `self.doc` and across undo snapshots).
    pub fn undo_unique_pixel_bytes(&self) -> usize {
        let mut seen_tiles = std::collections::HashSet::<usize>::new();
        self.doc.visit_tile_buffers(|ptr, _| {
            seen_tiles.insert(ptr);
        });
        let mut extra = 0usize;
        for snap in &self.undo_stack {
            snap.visit_tile_buffers(|ptr, len| {
                if seen_tiles.insert(ptr) {
                    extra += len;
                }
            });
            for node in &snap.layers {
                if let NodeKind::Image {
                    png_base64,
                    mask_png_base64,
                    ..
                } = &node.kind
                {
                    extra += png_base64.len()
                        + mask_png_base64.as_ref().map_or(0, String::len);
                }
            }
        }
        extra
    }

    pub fn push_undo(&mut self) {
        self.undo_stack.push(Self::clone_for_history(&self.doc));
        while self.undo_stack.len() > DESIGN_MAX_HISTORY {
            self.undo_stack.remove(0);
        }
        while self.undo_stack.len() > 1 && self.undo_unique_pixel_bytes() > DESIGN_MAX_UNDO_BYTES {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
        self.dirty = true;
    }

    pub fn push_pen_undo(&mut self) {
        const MAX_PEN_HISTORY: usize = 64;
        self.pen_undo_stack.push(PenPathSnapshot {
            pen_draft: self.pen_draft.clone(),
            work_path: self.work_path.clone(),
        });
        if self.pen_undo_stack.len() > MAX_PEN_HISTORY {
            let excess = self.pen_undo_stack.len() - MAX_PEN_HISTORY;
            self.pen_undo_stack.drain(0..excess);
        }
        self.pen_redo_stack.clear();
    }

    pub fn undo_pen(&mut self) -> bool {
        let Some(prev) = self.pen_undo_stack.pop() else {
            return false;
        };
        let cur = PenPathSnapshot {
            pen_draft: std::mem::replace(&mut self.pen_draft, prev.pen_draft),
            work_path: std::mem::replace(&mut self.work_path, prev.work_path),
        };
        self.pen_redo_stack.push(cur);
        self.canvas_revision = self.canvas_revision.wrapping_add(1);
        true
    }

    pub fn redo_pen(&mut self) -> bool {
        let Some(next) = self.pen_redo_stack.pop() else {
            return false;
        };
        let cur = PenPathSnapshot {
            pen_draft: std::mem::replace(&mut self.pen_draft, next.pen_draft),
            work_path: std::mem::replace(&mut self.work_path, next.work_path),
        };
        self.pen_undo_stack.push(cur);
        self.canvas_revision = self.canvas_revision.wrapping_add(1);
        true
    }

    pub fn clear_pen_history(&mut self) {
        self.pen_undo_stack.clear();
        self.pen_redo_stack.clear();
    }

    pub fn undo(&mut self) -> bool {
        let Some(mut prev) = self.undo_stack.pop() else {
            return false;
        };
        std::mem::swap(&mut prev.steps, &mut self.doc.steps);
        std::mem::swap(&mut prev.source_script, &mut self.doc.source_script);
        let current_snap = std::mem::replace(&mut self.doc, prev);
        self.redo_stack.push(current_snap);
        self.dirty = true;
        self.pen_draft.clear();
        self.selected_anchor = None;
        self.ensure_valid_selection();
        self.mark_changed(true);
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(mut next) = self.redo_stack.pop() else {
            return false;
        };
        std::mem::swap(&mut next.steps, &mut self.doc.steps);
        std::mem::swap(&mut next.source_script, &mut self.doc.source_script);
        let current_snap = std::mem::replace(&mut self.doc, next);
        self.undo_stack.push(current_snap);
        self.dirty = true;
        self.pen_draft.clear();
        self.selected_anchor = None;
        self.ensure_valid_selection();
        self.mark_changed(true);
        true
    }

    pub fn mark_changed(&mut self, rebuild_rasters: bool) {
        self.canvas_revision = self.canvas_revision.wrapping_add(1);
        self.source_editor_dirty = true;
        self.sync_inspector_inputs();
        if rebuild_rasters {
            self.rebuild_raster_textures();
        } else {
            self.rebuild_composited_canvas();
        }
        if self.inspector_tab == DesignInspectorTab::SvgSource {
            self.ensure_source_editor_synced();
        }
    }

    /// Lazily populates the shared native `text_editor::Content` buffer for the `源码` tab.
    /// Avoids eager PNG/Base64 serialization on every brush stroke and folds inline raster blobs
    /// so even 30+ layer paintings open in < 2ms with zero UI stutter.
    pub fn ensure_source_editor_synced(&mut self) {
        if !self.source_editor_dirty {
            return;
        }
        self.source_editor_dirty = false;
        self.source_editor_folded_rasters = 0;

        if self.show_source_script_tab {
            if let Some(script) = self.doc.source_script.as_ref() {
                let cols = script
                    .code
                    .lines()
                    .take(2000)
                    .map(|l| l.chars().count())
                    .max()
                    .unwrap_or(32)
                    .clamp(32, 220);
                self.source_editor = text_editor::Content::with_text(&script.code);
                self.source_editor_lang = format!("script.{}", script.file_extension());
                self.source_editor_columns = cols;
                return;
            }
            self.source_editor = text_editor::Content::new();
            self.source_editor_lang = "script.js".into();
            self.source_editor_columns = 32;
            return;
        }

        let raw_svg = export_svg(&self.doc);
        let (compact_svg, folded) = fold_svg_data_uris(&raw_svg);
        self.svg_source_draft = compact_svg.clone();
        self.source_editor_folded_rasters = folded;
        let pretty = pretty_indent_svg_fast(&compact_svg);
        let cols = pretty
            .lines()
            .take(2000)
            .map(|l| l.chars().count())
            .max()
            .unwrap_or(36)
            .clamp(36, 180);
        self.source_editor = text_editor::Content::with_text(&pretty);
        self.source_editor_lang = "artwork.svg".into();
        self.source_editor_columns = cols;
    }

    pub fn doc_needs_true_composite(&self) -> bool {
        if self.value_check_mode != rust_design::ValueCheckMode::Color
            || !self.doc.post_grade.is_default()
            || self.doc.paper_grain > 0.001
        {
            return true;
        }
        if !self.doc.screens.is_empty() {
            // Keep multi-screen UI prototype artboards crisp via vector canvas unless filters/blends/masks are active.
            return self.doc.layers.iter().any(|n| {
                n.visible
                    && (n.blend_mode != BlendMode::Normal
                        || !n.filters.is_default()
                        || n.layer_mask.is_some()
                        || !n.text_style.is_default())
            });
        }
        let mut raster_or_image_count = 0usize;
        for (idx, n) in self.doc.layers.iter().enumerate() {
            if !n.visible || n.opacity <= 0.001 {
                continue;
            }
            if n.is_raster() || n.is_image() {
                raster_or_image_count += 1;
                // Multi-layer paintings (4+ raster/image layers) render through one single
                // composited texture (~14 MB) instead of uploading dozens of per-layer RGBA
                // textures (hundreds of MB in CPU RAM + GPU VRAM).
                if raster_or_image_count >= 4 {
                    return true;
                }
            }
            if n.blend_mode != BlendMode::Normal
                || !n.filters.is_default()
                || n.layer_mask.is_some()
                || !n.text_style.is_default()
            {
                return true;
            }
            if let Some(bi) = self.doc.clip_base_index(idx)
                && let Some(base) = self.doc.layers.get(bi)
                && matches!(
                    base.kind,
                    NodeKind::Raster { .. } | NodeKind::Image { .. } | NodeKind::Text { .. }
                )
            {
                return true;
            }
        }
        false
    }

    pub fn rebuild_selection_overlay(&mut self) {
        self.active_selection_overlay = self
            .active_selection
            .as_ref()
            .filter(|s| !s.is_empty())
            .map(|s| image::Handle::from_rgba(s.width, s.height, s.to_overlay_rgba()));
    }

    /// Render a pixel-exact composited artboard texture when blend modes, raster alpha
    /// clipping masks, layer filters, or paper grain are active so desktop live view matches PNG export.
    pub fn rebuild_composited_canvas(&mut self) {
        if !self.doc_needs_true_composite() {
            self.composited_canvas = None;
            self.composited_canvas_mirror = None;
            return;
        }
        let max_dim = self.doc.artboard.width.max(self.doc.artboard.height).max(1.0);
        let scale = if max_dim > 2048.0 {
            (2048.0 / max_dim).clamp(0.5, 1.0)
        } else {
            1.0
        };
        let Ok(pm) = rust_design::render_document_pixmap(&self.doc, scale) else {
            self.composited_canvas = None;
            self.composited_canvas_mirror = None;
            return;
        };
        let w = pm.width();
        let h = pm.height();
        let mut straight = vec![0u8; pm.data().len()];
        for (sp, dp) in pm.data().chunks_exact(4).zip(straight.chunks_exact_mut(4)) {
            let a = sp[3];
            if a == 255 {
                dp.copy_from_slice(sp);
            } else if a > 0 {
                let inv = 255.0 / a as f32;
                dp[0] = (sp[0] as f32 * inv).min(255.0).round() as u8;
                dp[1] = (sp[1] as f32 * inv).min(255.0).round() as u8;
                dp[2] = (sp[2] as f32 * inv).min(255.0).round() as u8;
                dp[3] = a;
            }
        }
        rust_design::apply_value_check_rgba(&mut straight, self.value_check_mode);
        if self.mirror_view {
            let flipped = flip_rgba_horizontal(&straight, w as usize, h as usize);
            self.composited_canvas_mirror = Some(image::Handle::from_rgba(w, h, flipped));
        } else {
            self.composited_canvas_mirror = None;
        }
        self.composited_canvas = Some(image::Handle::from_rgba(w, h, straight));
    }

    pub fn apply_document(&mut self, path: Option<String>, doc: DesignDocument) {
        self.doc = doc;
        self.current_path = path;
        self.dirty = false;
        self.error = None;
        self.reveal_anim = None;
        self.active_step_index = None;
        self.bound_task_id = None;
        self.last_block_note = None;
        self.rebuild_step_textures();
        self.pen_draft.clear();
        self.work_path = None;
        self.pen_undo_stack.clear();
        self.pen_redo_stack.clear();
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.selected_id = self.doc.layers.last().map(|n| n.id.clone());
        self.selected_ids = self.selected_id.iter().cloned().collect();
        self.crop_rect_draft = None;
        self.zoom = 1.0;
        self.pan = [0.0, 0.0];
        self.focus_doc_center = None;
        self.artboard_bg_input = self.doc.artboard.background.to_hex();
        self.show_source_script_tab = self.doc.source_script.is_some();
        self.source_editor_dirty = true;
        self.mark_changed(true);
    }

    pub fn rebuild_step_textures(&mut self) {
        // Keep lazy placeholders (`None`) matching `doc.steps.len()` instead of eagerly
        // decoding all step PNGs into uncompressed RGBA textures.
        self.step_textures = vec![None; self.doc.steps.len()];
        if let Some(idx) = self.active_step_index {
            if idx >= self.doc.steps.len() {
                self.active_step_index = None;
            } else {
                self.ensure_step_texture(idx);
            }
        }
    }

    /// Lazily decode only the requested Dynamic Art Textbook step into GPU/CPU texture RAM,
    /// releasing any previously decoded step so at most 1 step snapshot is resident at once.
    pub fn ensure_step_texture(&mut self, idx: usize) {
        if idx >= self.doc.steps.len() {
            return;
        }
        if self.step_textures.len() != self.doc.steps.len() {
            self.step_textures.resize(self.doc.steps.len(), None);
        }
        for (i, slot) in self.step_textures.iter_mut().enumerate() {
            if i != idx {
                *slot = None;
            }
        }
        if self.step_textures[idx].is_none() {
            self.step_textures[idx] = rust_design::RgbaImageBuf::from_png_base64(
                &self.doc.steps[idx].png_base64,
            )
            .ok()
            .map(|img| image::Handle::from_rgba(img.width, img.height, img.data));
        }
    }

    /// Release all decoded step snapshot RGBA buffers while keeping bookmark slots intact.
    pub fn release_decoded_step_textures(&mut self) {
        for slot in &mut self.step_textures {
            *slot = None;
        }
    }

    /// Release transient GPU/CPU textures when leaving Design Studio.
    pub fn release_transient_caches(&mut self) {
        self.raster_textures.clear();
        self.mirrored_raster_textures.clear();
        self.composited_canvas = None;
        self.composited_canvas_mirror = None;
        self.release_decoded_step_textures();
        self.reveal_anim = None;
    }

    pub fn structure_layer_state(&self) -> Option<(String, bool)> {
        self.doc
            .layers
            .iter()
            .rev()
            .find(|n| n.name == "结构辅助层" || n.name.contains("结构"))
            .map(|n| (n.id.clone(), n.visible))
    }

    pub fn set_single_selection(&mut self, id: Option<String>) {
        self.selected_id = id.clone();
        self.selected_ids = id.into_iter().collect();
        self.sync_inspector_inputs();
    }

    pub fn set_multi_selection(&mut self, ids: Vec<String>) {
        let mut unique = Vec::new();
        for id in ids {
            if self.doc.find_node(&id).is_some() && !unique.contains(&id) {
                unique.push(id);
            }
        }
        self.selected_id = unique.last().cloned();
        self.selected_ids = unique;
        self.sync_inspector_inputs();
    }

    pub fn toggle_selection(&mut self, id: String) {
        if self.doc.find_node(&id).is_none() {
            return;
        }
        if let Some(pos) = self.selected_ids.iter().position(|x| x == &id) {
            self.selected_ids.remove(pos);
        } else {
            self.selected_ids.push(id);
        }
        self.selected_id = self.selected_ids.last().cloned();
        self.sync_inspector_inputs();
    }

    pub fn is_selected(&self, id: &str) -> bool {
        if self.selected_ids.is_empty() {
            self.selected_id.as_deref() == Some(id)
        } else {
            self.selected_ids.iter().any(|x| x == id)
        }
    }

    pub fn effective_selected_ids(&self) -> Vec<String> {
        if !self.selected_ids.is_empty() {
            self.selected_ids
                .iter()
                .filter(|id| self.doc.find_node(id).is_some())
                .cloned()
                .collect()
        } else {
            self.selected_id
                .iter()
                .filter(|id| self.doc.find_node(id).is_some())
                .cloned()
                .collect()
        }
    }

    pub fn selection_union_bounds(&self) -> Option<[f32; 4]> {
        let ids = self.effective_selected_ids();
        self.doc.union_bounds(&ids)
    }

    pub fn ensure_valid_selection(&mut self) {
        self.selected_ids.retain(|id| self.doc.find_node(id).is_some());
        if let Some(ref id) = self.selected_id
            && self.doc.find_node(id).is_none()
        {
            self.selected_id = self.selected_ids.last().cloned().or_else(|| {
                self.doc.layers.last().map(|n| n.id.clone())
            });
        }
        if self.selected_ids.is_empty()
            && let Some(ref id) = self.selected_id
        {
            self.selected_ids.push(id.clone());
        }
    }

    pub fn selected_node(&self) -> Option<&DesignNode> {
        let id = self.selected_id.as_deref()?;
        self.doc.find_node(id)
    }

    pub fn selected_node_mut(&mut self) -> Option<&mut DesignNode> {
        let id = self.selected_id.clone()?;
        self.doc.find_node_mut(&id)
    }

    pub fn sync_inspector_inputs(&mut self) {
        self.artboard_bg_input = self.doc.artboard.background.to_hex();
        let (fill_hex, stroke_hex) = match self.selected_node().map(|n| &n.kind) {
            Some(
                NodeKind::Rect { fill, stroke, .. }
                | NodeKind::Ellipse { fill, stroke, .. }
                | NodeKind::Path { fill, stroke, .. },
            ) => (
                fill.solid_color().map(|c| c.to_hex()),
                stroke.as_ref().map(|st| st.color.to_hex()),
            ),
            Some(NodeKind::Line { stroke, .. }) => (None, Some(stroke.color.to_hex())),
            Some(NodeKind::Text { color, .. }) => (Some(color.to_hex()), None),
            Some(NodeKind::Raster { .. } | NodeKind::Image { .. }) | None => (None, None),
        };
        if let Some(hex) = fill_hex {
            self.fill_hex_input = hex;
        }
        if let Some(hex) = stroke_hex {
            self.stroke_hex_input = hex;
        }
    }

    pub fn rebuild_raster_textures(&mut self) {
        self.raster_textures.clear();
        self.mirrored_raster_textures.clear();
        if self.doc_needs_true_composite() {
            // Single composited artboard texture avoids flattening dozens of layers into
            // separate uncompressed RGBA textures (saves 300-800 MB on heavy paintings).
            self.rebuild_composited_canvas();
            return;
        }
        let ids: Vec<String> = self
            .doc
            .layers
            .iter()
            .filter(|n| n.is_raster() || n.is_image())
            .map(|n| n.id.clone())
            .collect();
        for id in ids {
            self.rebuild_single_raster_texture(&id);
        }
        self.rebuild_composited_canvas();
    }

    pub fn rebuild_single_raster_texture(&mut self, id: &str) {
        if self.doc_needs_true_composite() {
            self.raster_textures.clear();
            self.mirrored_raster_textures.clear();
            return;
        }
        let Some(node) = self.doc.find_node(id) else {
            self.raster_textures.remove(id);
            self.mirrored_raster_textures.remove(id);
            return;
        };
        let want_mirror = self.mirror_view;
        match &node.kind {
            NodeKind::Raster { bitmap } => {
                if let Some((x, y, w, h, rgba)) = bitmap.flatten_tight() {
                    if want_mirror {
                        let flipped = flip_rgba_horizontal(&rgba, w as usize, h as usize);
                        self.mirrored_raster_textures.insert(
                            id.to_owned(),
                            CachedRasterTexture {
                                x,
                                y,
                                width: w as f32,
                                height: h as f32,
                                handle: image::Handle::from_rgba(w, h, flipped),
                            },
                        );
                    } else {
                        self.mirrored_raster_textures.remove(id);
                    }
                    self.raster_textures.insert(
                        id.to_owned(),
                        CachedRasterTexture {
                            x,
                            y,
                            width: w as f32,
                            height: h as f32,
                            handle: image::Handle::from_rgba(w, h, rgba),
                        },
                    );
                } else {
                    self.raster_textures.remove(id);
                    self.mirrored_raster_textures.remove(id);
                }
            }
            NodeKind::Image {
                x,
                y,
                width,
                height,
                png_base64,
                adjustments,
                ..
            } => {
                if let Ok(raw) = rust_design::RgbaImageBuf::from_png_base64(png_base64) {
                    let graded = rust_design::apply_photo_adjustments(&raw, adjustments, None);
                    if want_mirror {
                        let flipped = flip_rgba_horizontal(
                            &graded.data,
                            graded.width as usize,
                            graded.height as usize,
                        );
                        self.mirrored_raster_textures.insert(
                            id.to_owned(),
                            CachedRasterTexture {
                                x: *x,
                                y: *y,
                                width: *width,
                                height: *height,
                                handle: image::Handle::from_rgba(
                                    graded.width,
                                    graded.height,
                                    flipped,
                                ),
                            },
                        );
                    } else {
                        self.mirrored_raster_textures.remove(id);
                    }
                    self.raster_textures.insert(
                        id.to_owned(),
                        CachedRasterTexture {
                            x: *x,
                            y: *y,
                            width: *width,
                            height: *height,
                            handle: image::Handle::from_rgba(
                                graded.width,
                                graded.height,
                                graded.data,
                            ),
                        },
                    );
                }
            }
            _ => {}
        }
    }

    /// Ensure there is an unlocked visible raster layer for brush/eraser strokes.
    pub fn ensure_active_raster_layer(&mut self) -> String {
        if let Some(id) = self.selected_id.clone()
            && let Some(node) = self.doc.find_node(&id)
            && node.is_raster()
            && !node.locked
        {
            return id;
        }
        if let Some(existing) = self
            .doc
            .layers
            .iter()
            .rev()
            .find(|n| n.is_raster() && !n.locked)
        {
            let id = existing.id.clone();
            self.selected_id = Some(id.clone());
            return id;
        }
        let count = self.doc.layers.iter().filter(|n| n.is_raster()).count() + 1;
        let node = DesignNode::new(
            format!("位图图层 {count}"),
            NodeKind::Raster {
                bitmap: TiledBitmap::new(),
            },
        );
        let id = node.id.clone();
        self.doc.layers.push(node);
        self.selected_id = Some(id.clone());
        id
    }

    pub fn commit_pencil_points(&mut self, raw: &[[f32; 2]]) {
        if raw.is_empty() {
            return;
        }
        let mut points = smooth_freehand_to_bezier(raw, 2.2);
        if points.len() < 2 {
            // Single click or micro-tap: emit a crisp round-capped dot right at the press point
            // so clicking once immediately leaves a visible dot without having to drag first.
            let p = raw[0];
            points = vec![
                BezierPoint::corner(p[0], p[1]),
                BezierPoint::corner(p[0] + 0.25, p[1]),
            ];
        }
        self.push_undo();
        let idx = self.doc.layers.len() + 1;
        let node = DesignNode::new(
            format!("手绘路径 {idx}"),
            NodeKind::Path {
                points,
                closed: false,
                fill: Paint::None,
                stroke: Some(StrokeStyle::new(
                    self.active_fill,
                    self.active_stroke_width.max(2.0),
                )),
            },
        );
        let id = node.id.clone();
        self.doc.layers.push(node);
        self.selected_id = Some(id);
        self.mark_changed(false);
    }

    pub fn align_selected_to_artboard(&mut self, align: DesignAlign) {
        let aw = self.doc.artboard.width;
        let ah = self.doc.artboard.height;
        let Some(id) = self.selected_id.clone() else {
            return;
        };
        let Some(node) = self.doc.find_node(&id) else {
            return;
        };
        if node.locked {
            return;
        }
        let [x, y, w, h] = node.bounds();
        let (dx, dy) = match align {
            DesignAlign::Left => (24.0 - x, 0.0),
            DesignAlign::CenterH => ((aw - w) * 0.5 - x, 0.0),
            DesignAlign::Right => (aw - 24.0 - w - x, 0.0),
            DesignAlign::Top => (0.0, 24.0 - y),
            DesignAlign::CenterV => (0.0, (ah - h) * 0.5 - y),
            DesignAlign::Bottom => (0.0, ah - 24.0 - h - y),
        };
        if dx.abs() < 0.01 && dy.abs() < 0.01 {
            return;
        }
        self.push_undo();
        if let Some(node) = self.doc.find_node_mut(&id) {
            node.translate(dx, dy);
        }
        self.mark_changed(true);
    }

    pub fn display_title(&self) -> String {
        if let Some(path) = &self.current_path {
            crate::kernel::workspace_basename(path)
        } else {
            self.doc.artboard.name.clone()
        }
    }

    pub fn active_imported_brush(&self) -> Option<&rust_design::ImportedBrush> {
        let id = self.active_imported_brush_id.as_deref()?;
        self.imported_brushes.iter().find(|b| b.id == id)
    }

    pub fn active_brush_display_name(&self) -> String {
        if let Some(imp) = self.active_imported_brush() {
            imp.name.clone()
        } else {
            self.brush.preset.label().to_owned()
        }
    }

    pub fn apply_brush_preset(&mut self, preset: BrushPresetId) {
        self.active_imported_brush_id = None;
        let s = preset.default_settings();
        self.brush = s;
        self.brush_radius = s.radius;
        self.brush_hardness = s.hardness;
        if preset == BrushPresetId::SoftEraser {
            self.tool = DesignTool::Eraser;
        } else if self.tool == DesignTool::Eraser || preset == BrushPresetId::FlowLine {
            self.tool = DesignTool::Brush;
        }
    }
}

pub fn flip_rgba_horizontal(rgba: &[u8], width: usize, height: usize) -> Vec<u8> {
    if width == 0 || height == 0 || rgba.len() < width * height * 4 {
        return rgba.to_vec();
    }
    let mut out = vec![0u8; width * height * 4];
    for y in 0..height {
        let row_off = y * width * 4;
        for x in 0..width {
            let src = row_off + x * 4;
            let dst = row_off + (width - 1 - x) * 4;
            out[dst..dst + 4].copy_from_slice(&rgba[src..src + 4]);
        }
    }
    out
}

pub fn rgb_to_hsv(c: Rgba8) -> [f32; 3] {
    let r = c.r as f32 / 255.0;
    let g = c.g as f32 / 255.0;
    let b = c.b as f32 / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let h = if d < 1e-5 {
        0.0
    } else if (max - r).abs() < 1e-5 {
        60.0 * (((g - b) / d).rem_euclid(6.0))
    } else if (max - g).abs() < 1e-5 {
        60.0 * (((b - r) / d) + 2.0)
    } else {
        60.0 * (((r - g) / d) + 4.0)
    };
    let s = if max < 1e-5 { 0.0 } else { d / max };
    [h, s, max]
}

pub fn hsv_to_rgb(h: f32, s: f32, v: f32) -> Rgba8 {
    let h = h.rem_euclid(360.0);
    let s = s.clamp(0.0, 1.0);
    let v = v.clamp(0.0, 1.0);
    let c = v * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = v - c;
    let (r, g, b) = match (h / 60.0).floor() as i32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    Rgba8::rgb(
        ((r + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((g + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((b + m) * 255.0).round().clamp(0.0, 255.0) as u8,
    )
}

/// Collapses huge inline `data:image/...;base64,...` blobs inside SVG markup into compact
/// human-readable placeholders so the Source editor stays instant even on 30+ raster layers.
pub fn fold_svg_data_uris(raw: &str) -> (String, usize) {
    let mut out = String::with_capacity(raw.len().min(64 * 1024));
    let mut rest = raw;
    let mut folded = 0usize;
    while let Some(pos) = rest.find("data:image/") {
        out.push_str(&rest[..pos]);
        let after = &rest[pos..];
        let Some(b64_rel) = after.find(";base64,") else {
            out.push_str("data:image/");
            rest = &after["data:image/".len()..];
            continue;
        };
        let payload_start = b64_rel + ";base64,".len();
        let tail = &after[payload_start..];
        let end_rel = tail
            .find(['"', '\'', ')', ' ', '\n', '\r'])
            .unwrap_or(tail.len());
        if end_rel > 160 {
            let kb = (end_rel * 3 / 4) / 1024;
            out.push_str(&after[..payload_start]);
            out.push_str(&format!("/* 已折叠 ~{} KB 位图数据 */", kb.max(1)));
            folded += 1;
        } else {
            out.push_str(&after[..payload_start + end_rel]);
        }
        rest = &tail[end_rel..];
    }
    out.push_str(rest);
    (out, folded)
}

/// Fast single-pass SVG pretty-indenter for previewing inside the shared code editor.
pub fn pretty_indent_svg_fast(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(128 * 1024) + 512);
    let mut indent: usize = 0;
    let bytes = raw.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    while i < len {
        while i < len && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= len {
            break;
        }
        if bytes[i] == b'<' {
            let start = i;
            let mut in_quote: Option<u8> = None;
            i += 1;
            while i < len {
                let b = bytes[i];
                if let Some(q) = in_quote {
                    if b == q {
                        in_quote = None;
                    }
                } else if b == b'"' || b == b'\'' {
                    in_quote = Some(b);
                } else if b == b'>' {
                    i += 1;
                    break;
                }
                i += 1;
            }
            let tag = &raw[start..i];
            let is_closing = tag.starts_with("</");
            let is_self = tag.ends_with("/>") || tag.starts_with("<?") || tag.starts_with("<!");
            if is_closing {
                indent = indent.saturating_sub(1);
            }
            for _ in 0..indent {
                out.push_str("  ");
            }
            out.push_str(tag);
            out.push('\n');
            if !is_closing && !is_self {
                indent += 1;
            }
        } else {
            let start = i;
            while i < len && bytes[i] != b'<' {
                i += 1;
            }
            let txt = raw[start..i].trim();
            if !txt.is_empty() {
                for _ in 0..indent {
                    out.push_str("  ");
                }
                out.push_str(txt);
                out.push('\n');
            }
        }
    }
    if out.ends_with('\n') {
        out.pop();
    }
    out
}

#[cfg(test)]
mod memory_tests {
    use super::*;
    use base64::{Engine as _, engine::general_purpose::STANDARD as B64};

    #[test]
    fn heavy_raster_docs_use_single_composite_lazy_steps_and_cow_undo() {
        let mut doc = DesignDocument::blank(ArtboardPreset::Icon512);
        for i in 0..5 {
            let mut bm = TiledBitmap::new();
            let offset = (i as f32) * 80.0 + 20.0;
            bm.stroke_segment(
                [offset, offset],
                [offset + 12.0, offset + 12.0],
                8.0,
                1.0,
                Rgba8::rgb(40, 60, 80),
                false,
            );
            doc.layers.push(DesignNode::with_id(
                format!("raster-{i}"),
                format!("图层 {i}"),
                NodeKind::Raster { bitmap: bm },
            ));
        }
        let png = rust_design::export_png(&doc, 0.25).unwrap();
        let b64 = B64.encode(&png);
        for s in 0..3 {
            doc.steps.push(rust_design::DesignStepBookmark {
                title: format!("Step {s}"),
                principle: String::new(),
                png_base64: b64.clone(),
                width: 128,
                height: 128,
            });
        }

        let mut st = DesignStudioState::default();
        st.apply_document(Some("portrait.qdesign".into()), doc);

        // 1. 4+ raster layers must render through 1 composited canvas, keeping per-layer textures empty.
        assert!(st.doc_needs_true_composite());
        assert!(st.composited_canvas.is_some());
        assert!(st.raster_textures.is_empty());

        // 2. Step textures stay lazy (`None`) until explicitly selected, with at most 1 decoded at once.
        assert_eq!(st.step_textures.len(), 3);
        assert!(st.step_textures.iter().all(Option::is_none));
        st.ensure_step_texture(1);
        assert!(st.step_textures[0].is_none());
        assert!(st.step_textures[1].is_some());
        assert!(st.step_textures[2].is_none());
        st.ensure_step_texture(2);
        assert!(st.step_textures[1].is_none());
        assert!(st.step_textures[2].is_some());
        st.release_decoded_step_textures();
        assert!(st.step_textures.iter().all(Option::is_none));

        // 3. Undo clones strip `steps` and share untouched `Arc` tiles (0 extra bytes until modified).
        st.push_undo();
        assert!(st.undo_stack[0].steps.is_empty());
        assert_eq!(st.undo_unique_pixel_bytes(), 0);
        if let NodeKind::Raster { bitmap } = &mut st.doc.layers[0].kind {
            bitmap.stroke_segment([24.0, 24.0], [30.0, 30.0], 6.0, 1.0, Rgba8::rgb(200, 10, 10), false);
        }
        assert!(st.undo_unique_pixel_bytes() > 0 && st.undo_unique_pixel_bytes() <= 64 * 64 * 4 * 2);
        assert!(st.undo());
        assert_eq!(st.doc.steps.len(), 3, "undo must preserve step bookmarks");
    }
}
