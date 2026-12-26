//! UI mode enums, dialog states, and lightweight state types.

/// Explicit startup/connection lifecycle for the local or remote kernel.
/// Keeps the desktop UI strictly decoupled from local JSON snapshots so the
/// backend SQLite database remains the single source of truth.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum KernelBootState {
    #[default]
    Connecting,
    LoadingSidebar,
    Ready,
    Failed(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveDock {
    Home,
    Workbench,
    Git,
    Ssh,
    Office,
    Plugins,
    Database,
    Markdown,
    Word,
    Excel,
    Pdf,
    Ppt,
    Design,
    Medical,
    Nes,
    Studio3D,
    SoulsMod,
}

impl ActiveDock {
    pub fn is_office_family(self) -> bool {
        matches!(
            self,
            Self::Office
                | Self::Database
                | Self::Markdown
                | Self::Word
                | Self::Excel
                | Self::Pdf
                | Self::Ppt
                | Self::Design
                | Self::Medical
                | Self::Nes
                | Self::Studio3D
                | Self::SoulsMod
        )
    }

    /// True when viewing one of the concrete studio apps inside the Office Studio family
    /// (excluding the 9-app Office Hub landing view itself).
    pub fn is_office_studio_app(self) -> bool {
        self.is_office_family() && self != Self::Office
    }

    pub fn office_slot_id(self) -> Option<&'static str> {
        match self {
            Self::Word => Some("word"),
            Self::Excel => Some("excel"),
            Self::Ppt => Some("ppt"),
            Self::Pdf => Some("pdf"),
            Self::Markdown => Some("markdown"),
            Self::Database => Some("database"),
            Self::Design => Some("design"),
            Self::Medical => Some("medical"),
            Self::Nes => Some("nes"),
            Self::Studio3D => Some("studio3d"),
            Self::SoulsMod => Some("soulsmod"),
            _ => None,
        }
    }

    pub fn from_office_slot_id(slot_id: &str) -> Option<Self> {
        match slot_id {
            "word" => Some(Self::Word),
            "excel" => Some(Self::Excel),
            "ppt" => Some(Self::Ppt),
            "pdf" => Some(Self::Pdf),
            "markdown" => Some(Self::Markdown),
            "database" => Some(Self::Database),
            "design" => Some(Self::Design),
            "medical" => Some(Self::Medical),
            "nes" => Some(Self::Nes),
            "studio3d" => Some(Self::Studio3D),
            "soulsmod" => Some(Self::SoulsMod),
            _ => None,
        }
    }

    pub fn office_app_title(self) -> Option<&'static str> {
        match self {
            Self::Word => Some("Word 文档"),
            Self::Excel => Some("Excel 表格"),
            Self::Ppt => Some("PPT 演示文稿"),
            Self::Pdf => Some("PDF 阅读与批注"),
            Self::Markdown => Some("Markdown 文档"),
            Self::Database => Some("数据库工作台"),
            Self::Design => Some("矢量绘图与 UI 设计"),
            Self::Medical => Some("医学工作台"),
            Self::Nes => Some("复古游戏机"),
            Self::Studio3D => Some("建模工厂"),
            Self::SoulsMod => Some("魂游 Mod 工坊"),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SidebarMode {
    Code,
    Chat,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum MainDraftKey {
    New(SidebarMode),
    Session(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComposerOrigin {
    pub target: PermissionTarget,
    pub draft: MainDraftKey,
    pub new_side_generation: u64,
}

#[derive(Debug, Default)]
pub struct ComposerDraft {
    pub text: String,
    pub attachments: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RowMenuTarget {
    Session(String),
    Project(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RenameTarget {
    Session(String),
    Project(String),
}

#[derive(Debug, Clone)]
pub struct RenameDialogState {
    pub target: RenameTarget,
    pub title: String,
    pub draft: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatSubView {
    Transcript,
    Flow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InspectorTab {
    Preview,
    Observer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PermissionTarget {
    Main,
    CodeChat,
}

pub const DEFAULT_PERMISSION_MODE: &str = "ask";

pub fn known_permission_mode(mode: &str) -> bool {
    matches!(mode, "ask" | "read_only" | "workspace_write" | "auto_review" | "full_access")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelPickerTarget {
    Main,
    CodeChat,
    Observer,
}

#[derive(Debug, Clone, Default)]
pub struct ModelPickerPopoverState {
    pub target: Option<ModelPickerTarget>,
    /// Currently focused `(provider_id, model_id)` in the floating picker so its
    /// exact supported reasoning effort levels render in the attached right sub-card.
    pub focused_model: Option<(String, String)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArtIntensity {
    Subtle,
    Balanced,
    Vivid,
}

impl ArtIntensity {
    pub fn next(self) -> Self {
        match self {
            ArtIntensity::Subtle => ArtIntensity::Balanced,
            ArtIntensity::Balanced => ArtIntensity::Vivid,
            ArtIntensity::Vivid => ArtIntensity::Subtle,
        }
    }

    pub fn opacity(self, dark: bool) -> f32 {
        match (self, dark) {
            (ArtIntensity::Subtle, false) => 0.06,
            (ArtIntensity::Balanced, false) => 0.11,
            (ArtIntensity::Vivid, false) => 0.19,
            (ArtIntensity::Subtle, true) => 0.06,
            (ArtIntensity::Balanced, true) => 0.11,
            (ArtIntensity::Vivid, true) => 0.18,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ArtIntensity::Subtle => "浓度: 极浅",
            ArtIntensity::Balanced => "浓度: 轻印",
            ArtIntensity::Vivid => "浓度: 清晰",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StampLayout {
    #[default]
    None,
    DiagonalCorners,
    SingleCorner,
    StationeryScatter,
}

impl StampLayout {
    pub fn next(self) -> Self {
        match self {
            StampLayout::None => StampLayout::DiagonalCorners,
            StampLayout::DiagonalCorners => StampLayout::SingleCorner,
            StampLayout::SingleCorner => StampLayout::StationeryScatter,
            StampLayout::StationeryScatter => StampLayout::None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            StampLayout::None => "印花: 关闭",
            StampLayout::DiagonalCorners => "印花: 对角Logo",
            StampLayout::SingleCorner => "印花: 单枚Logo",
            StampLayout::StationeryScatter => "印花: 稀疏暗纹",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WorkbenchMode {
    Flows,
    #[default]
    Blueprint,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SkillCodeTab {
    #[default]
    Original,
    Draft,
    Diff,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlueprintTab {
    Canvas,
    Modules,
    Playbooks,
    Inbox,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BlueprintInspectorMode {
    #[default]
    Entities,
    EditEntity,
    Edges,
    Impact,
    Invariants,
    Scope,
    Distill,
    Playbook,
    ModuleCode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GitTab {
    ChangesAndCommits,
    Files,
    BranchesAndStash,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DailyReportTab {
    Compose,
    Guide,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub enum SshTab {
    Terminal,
    Sftp,
    AiStreams,
    Overview,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTab {
    General,
    Models,
    SpecialModels,
    Usage,
    PluginsAndMcp,
    Import,
    Diagnostics,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryTab {
    All,
    Images,
    Files,
    Dates,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryScope {
    Session,
    All,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModalKind {
    EventTree,
    Weather,
    Settings,
    History,
    Workspace,
    ShellSetup,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionSwitch {
    pub task_id: String,
    pub old_path: String,
    pub target_path: String,
}

#[derive(Debug, Clone)]
pub struct ConfirmDialogState {
    pub title: String,
    pub body: String,
    pub confirm_label: String,
    pub action: ConfirmAction,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub enum ConfirmAction {
    SwitchProject(SessionSwitch),
    DeleteSession(String),
    RemoveProject(String),
    DeleteSshServer(String),
    DeleteSshSftp(String, String),
    DeleteBlueprintGraph(String),
    DeleteBlueprintPlaybook(String),
    DeleteBlueprintEntity(String),
    DeleteBlueprintModule(String),
    RemoveSkillPackage(String),
    UndoTurnChanges(String, usize),
    RewindToTurn(String, usize),
    DeleteWorkspaceEntry(String),
    DiscardDirtyTab(usize),
}

#[derive(Debug, Clone)]
pub struct ToastNotice {
    pub id: u64,
    pub text: String,
    pub is_error: bool,
    pub open_dir: Option<std::path::PathBuf>,
}

// =========================================================================
// TRANSCRIPT PROJECTION (O(1) FINGERPRINT-CACHED)
// =========================================================================

#[derive(Debug, Clone, serde::Deserialize)]
pub struct UserQuestion {
    pub question: String,
    pub options: Vec<QuestionOption>,
}

#[derive(Debug, Clone, serde::Deserialize)]
pub struct QuestionOption {
    pub label: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub recommended: bool,
}
